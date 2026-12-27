//! SSH-based remote build commands and the server-side RPC entry point.
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand, ValueEnum};
use mosaic_build::{
    CancellationToken,
    remote::{self, JobId, JobRequest, RemoteAction, RemoteClient, Request, Response, RpcRequest},
};
use mosaic_project::{Profile, Selection};
use std::{
    io::{Read, Write},
    path::PathBuf,
};

#[derive(Subcommand)]
pub enum RemoteCommand {
    /// Test an SSH build server and its Mosaic release.
    Check { host: String },
    /// Synchronize the project and submit a detached job; prints the job ID before submission.
    Start(Start),
    /// Read job state and events from a cursor.
    Status {
        #[command(flatten)]
        job: JobArgs,
        #[arg(long, default_value_t = 0)]
        cursor: u64,
    },
    /// Follow a job until completion. Ctrl+C detaches; it does not cancel the job.
    Wait {
        #[command(flatten)]
        job: JobArgs,
        #[arg(long, default_value_t = 0)]
        cursor: u64,
    },
    /// Request cooperative or forced cancellation of this job.
    Cancel {
        #[command(flatten)]
        job: JobArgs,
        #[arg(long)]
        force: bool,
    },
    /// Download and publish verified artifacts from a successful job.
    Fetch {
        #[command(flatten)]
        job: JobArgs,
    },
    /// Delete retained server artifacts for this job.
    DeleteArtifacts {
        #[command(flatten)]
        job: JobArgs,
    },
    #[command(hide = true)]
    Rpc,
    #[command(hide = true)]
    Worker { project: String, job: String },
}

#[derive(Args)]
pub struct JobArgs {
    host: String,
    dir: PathBuf,
    job: String,
}

impl JobArgs {
    fn connect(&self) -> Result<(RemoteClient, JobId)> {
        let id = JobId {
            project: remote::project_id(&self.dir)?,
            job: self.job.clone(),
        };
        id.validate()?;
        Ok((RemoteClient::new(&self.host)?, id))
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Action {
    Image,
    Sdk,
    ImageAndSdk,
    Rebuild,
    CleanSelected,
    CleanProject,
}

impl From<Action> for RemoteAction {
    fn from(action: Action) -> Self {
        match action {
            Action::Image => Self::Image,
            Action::Sdk => Self::Sdk,
            Action::ImageAndSdk => Self::ImageAndSdk,
            Action::Rebuild => Self::Rebuild,
            Action::CleanSelected => Self::CleanSelected,
            Action::CleanProject => Self::CleanProject,
        }
    }
}

#[derive(Args)]
pub struct Start {
    host: String,
    dir: PathBuf,
    #[arg(long, value_enum, default_value = "image")]
    action: Action,
    #[arg(long, default_value = "dev")]
    profile: Profile,
    #[arg(long)]
    variant: Option<String>,
    #[arg(long = "target")]
    targets: Vec<String>,
    #[arg(long)]
    jobs: Option<usize>,
    #[command(flatten)]
    mirrors: crate::project_build::MirrorArgs,
    /// Reuse a previously printed job ID to retry an ambiguous submission.
    #[arg(long)]
    job: Option<String>,
}

impl RemoteCommand {
    pub fn run(self) -> Result<()> {
        match self {
            Self::Check { host } => {
                RemoteClient::new(&host)?.preflight()?;
                println!("Remote Mosaic {} is ready", mosaic_project::RELEASE);
            }
            Self::Start(args) => {
                let id = JobId {
                    project: remote::project_id(&args.dir)?,
                    job: match args.job {
                        Some(id) => id,
                        None => remote::new_id()?,
                    },
                };
                id.validate()?;
                let request = JobRequest {
                    id,
                    action: args.action.into(),
                    selection: Selection {
                        profile: args.profile,
                        variant: args.variant,
                        targets: args.targets,
                    },
                    jobs: args.jobs,
                    mirrors: args.mirrors.into(),
                };
                // Even a lost submission response can be recovered using this ID.
                println!("{}", serde_json::to_string(&request.id)?);
                std::io::stdout().flush()?;
                let client = RemoteClient::new(&args.host)?;
                client.start(
                    &args.dir,
                    &request,
                    &CancellationToken::default(),
                    &mut |event| {
                        if let Ok(line) = serde_json::to_string(&event) {
                            eprintln!("{line}");
                        }
                    },
                )?;
            }
            Self::Status { job, cursor } => {
                let (client, id) = job.connect()?;
                println!("{}", serde_json::to_string(&client.status(&id, cursor)?)?);
            }
            Self::Wait { job, mut cursor } => {
                let (client, id) = job.connect()?;
                loop {
                    let snapshot = client.status(&id, cursor)?;
                    for event in &snapshot.events {
                        println!("{}", serde_json::to_string(event)?);
                    }
                    std::io::stdout().flush()?;
                    if snapshot.state.terminal() && snapshot.next_cursor == cursor {
                        println!("{}", serde_json::to_string(&snapshot.state)?);
                        ensure!(
                            matches!(snapshot.state, remote::JobState::Success),
                            "remote job ended: {:?}: {}",
                            snapshot.state,
                            snapshot.message.unwrap_or_default()
                        );
                        break;
                    }
                    cursor = snapshot.next_cursor;
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            Self::Cancel { job, force } => {
                let (client, id) = job.connect()?;
                client.cancel(&id, force)?;
            }
            Self::Fetch { job } => {
                let (client, id) = job.connect()?;
                let paths = client.fetch(&job.dir, &id, &CancellationToken::default())?;
                println!("{}", serde_json::to_string(&paths)?);
            }
            Self::DeleteArtifacts { job } => {
                let (client, id) = job.connect()?;
                client.delete_artifacts(&id)?;
            }
            Self::Rpc => rpc()?,
            Self::Worker { project, job } => remote::server::worker(JobId { project, job })?,
        }
        Ok(())
    }
}

fn rpc() -> Result<()> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .take((remote::MAX_RPC_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .context("reading remote request")?;
    let response = (|| -> Result<Response> {
        ensure!(
            bytes.len() <= remote::MAX_RPC_BYTES,
            "remote request too large"
        );
        let rpc: RpcRequest = serde_json::from_slice(&bytes).context("invalid remote request")?;
        if rpc.release != mosaic_project::RELEASE {
            if matches!(rpc.request, Request::Preflight) {
                return Ok(Response::Ready {
                    release: mosaic_project::RELEASE.into(),
                });
            }
            anyhow::bail!(
                "remote server runs Mosaic {}; install the matching release (client {})",
                mosaic_project::RELEASE,
                rpc.release
            );
        }
        remote::server::handle(rpc.request)
    })()
    .unwrap_or_else(|error| Response::Error {
        message: format!("{error:#}"),
    });
    let bytes = serde_json::to_vec(&response)?;
    ensure!(
        bytes.len() <= remote::MAX_RPC_BYTES,
        "remote response too large"
    );
    std::io::stdout().write_all(&bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        action: RemoteCommand,
    }

    #[test]
    fn parses_remote_job_commands() {
        let cli = Cli::try_parse_from([
            "remote",
            "start",
            "builder",
            "/some/project",
            "--action",
            "image-and-sdk",
            "--target",
            "qemu",
        ])
        .unwrap();
        assert!(matches!(
            cli.action,
            RemoteCommand::Start(Start {
                action: Action::ImageAndSdk,
                ..
            })
        ));
        assert!(
            Cli::try_parse_from([
                "remote",
                "cancel",
                "builder",
                "/some/project",
                "a-job",
                "--force"
            ])
            .is_ok()
        );
    }
}
