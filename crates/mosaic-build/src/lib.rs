//! Local Docker builds for independent Mosaic projects.
mod config;
mod export;
mod process;
mod terminal;

use anyhow::{Context, Result, ensure};
use mosaic_project::{Profile, Selection};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub const DEFAULT_IMAGE: &str = "ghcr.io/bozimob/mosaic-builder:0.1.0";
use config::{Lock, Storage, check_disk, host_ids};
pub use terminal::BuilderTerminal;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BuildEvent {
    Preparing { targets: Vec<String> },
    Progress { phase: String, percent: Option<u8> },
    Log { line: String, stderr: bool },
    Published { targets: Vec<String> },
    Failed { phase: String, message: String },
}

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub project: PathBuf,
    pub selection: Selection,
    pub jobs: Option<usize>,
    pub source: bool,
    pub image: String,
}

#[derive(Debug, Clone)]
pub struct Backend {
    framework: PathBuf,
    docker: PathBuf,
}

impl Backend {
    /// The framework directory must contain prepared Yocto sources.
    pub fn new(framework: PathBuf, docker: PathBuf) -> Self {
        Self { framework, docker }
    }

    pub fn discover() -> Result<Self> {
        let framework = if let Some(root) = std::env::var_os("MOSAIC_ROOT") {
            PathBuf::from(root)
        } else {
            let exe = std::env::current_exe()?;
            let cwd = std::env::current_dir()?;
            cwd.ancestors()
                .chain(exe.ancestors())
                .find(|p| p.join("setup-build-env").is_file())
                .context("cannot locate framework; set MOSAIC_ROOT to the Mosaic installation")?
                .to_path_buf()
        };
        Ok(Self::new(framework, "docker".into()))
    }

    pub fn framework(&self) -> &Path {
        &self.framework
    }

    fn docker(&self) -> Command {
        Command::new(&self.docker)
    }

    fn checked(&self, command: &mut Command) -> Result<String> {
        let output = command
            .output()
            .context("starting Docker CLI; install Docker with Compose")?;
        ensure!(
            output.status.success(),
            "Docker command failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    fn ready(&self) -> Result<()> {
        let endpoint = if std::env::var_os("DOCKER_CONTEXT").is_none() {
            std::env::var("DOCKER_HOST").ok()
        } else {
            None
        };
        let endpoint = match endpoint {
            Some(endpoint) => endpoint,
            None => self.checked(self.docker().args([
                "context",
                "inspect",
                "--format",
                "{{.Endpoints.docker.Host}}",
            ]))?,
        };
        ensure!(
            endpoint.starts_with("unix://") || endpoint.starts_with("npipe://"),
            "only local Docker endpoints are supported, got {endpoint:?}"
        );
        let output = self
            .docker()
            .args(["info", "--format", "{{.ServerVersion}}"])
            .output()
            .context(
                "Docker is unavailable; install Docker Desktop or Docker Engine with Compose",
            )?;
        ensure!(
            output.status.success(),
            "Docker is stopped or inaccessible. Start Docker and check permissions: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        self.checked(self.docker().args(["compose", "version"]))?;
        Ok(())
    }

    pub fn build(&self, options: &BuildOptions, mut emit: impl FnMut(BuildEvent)) -> Result<()> {
        let mut phase = "build";
        let result = self.build_impl(options, &mut emit, &mut phase);
        if let Err(error) = &result {
            emit(BuildEvent::Failed {
                phase: phase.into(),
                message: format!("{error:#}"),
            });
        }
        result
    }

    fn build_impl(
        &self,
        options: &BuildOptions,
        emit: &mut impl FnMut(BuildEvent),
        phase: &mut &str,
    ) -> Result<()> {
        let root = options.project.canonicalize().context("locating project")?;
        let (resolved, manifests) = mosaic_project::open_with_manifests(&root, &options.selection)?;
        for manifest in manifests
            .iter()
            .filter(|m| resolved.bundles.iter().any(|id| id == m.id()))
        {
            ensure!(
                !manifest.is_draft(),
                "bundle {} is an incomplete draft",
                manifest.id()
            );
            for reference in manifest.service_refs() {
                let owner = manifests
                    .iter()
                    .find(|m| m.id() == reference.bundle())
                    .context("referenced service owner does not exist")?;
                ensure!(
                    owner.enabled()
                        && (resolved.profile != Profile::Prod || owner.include_in_prod()),
                    "bundle {} references ineligible bundle {}",
                    manifest.id(),
                    owner.id()
                );
            }
        }
        let _lock = Lock::acquire(&root)?;
        ensure!(
            options.jobs.is_none_or(|n| n > 0),
            "jobs must be greater than zero"
        );
        emit(BuildEvent::Preparing {
            targets: resolved.targets.clone(),
        });
        self.ready()?;
        let storage = Storage::new(&self.framework, &root, &options.selection, &resolved)?;
        storage.require_sources()?;
        check_disk(&root)?;
        let stage = export::Stage::new(&root)?;
        let (uid, gid) = host_ids()?;
        ensure!(uid != 0, "run Mosaic as a non-root host user");
        let image = if options.source {
            format!(
                "mosaic-builder-local:{}-{}",
                mosaic_project::RELEASE,
                config::digest(storage.framework.as_os_str().as_encoded_bytes())
            )
        } else {
            options.image.clone()
        };
        let compose = storage.compose_file(&root, Some(stage.path()), &image, uid, gid)?;
        let mut base = self.compose_command(&storage.framework, &compose, &root);
        if options.source {
            emit(BuildEvent::Progress {
                phase: "building builder image".into(),
                percent: None,
            });
            process::stream(base.arg("build").arg("builder"), emit)?;
        } else if !self
            .docker()
            .args(["image", "inspect", &image])
            .output()?
            .status
            .success()
        {
            emit(BuildEvent::Progress {
                phase: "pulling builder image".into(),
                percent: None,
            });
            process::stream(base.arg("pull").arg("builder"), emit)
                .context("pulling builder image; use --source to build it from the framework")?;
        }
        self.create_volumes(&storage)?;
        // Named volumes are initially root-owned. Set ownership using the builder image.
        let mut init = self.compose_command(&storage.framework, &compose, &root);
        init.args([
            "run",
            "-T",
            "--rm",
            "--no-deps",
            "--user",
            "0",
            "--entrypoint",
            "/bin/sh",
            "builder",
            "-c",
        ])
        .arg(config::init_script(uid, gid));
        process::stream(&mut init, emit).context("initializing build volumes")?;
        let mut run = self.compose_command(&storage.framework, &compose, &root);
        let name = format!(
            "mosaic-job-{}",
            config::digest(stage.path().as_os_str().as_encoded_bytes())
        );
        run.args(["run", "-T", "--rm", "--no-deps", "--name", &name, "builder"]);
        if let Some(variant) = &options.selection.variant {
            run.args(["--variant", variant]);
        }
        run.args([
            "--profile",
            match options.selection.profile {
                Profile::Dev => "dev",
                Profile::Prod => "prod",
            },
        ]);
        for target in &resolved.targets {
            run.args(["--target", target]);
        }
        if let Some(jobs) = options.jobs {
            run.args(["--jobs", &jobs.to_string()]);
        }
        emit(BuildEvent::Progress {
            phase: "building".into(),
            percent: None,
        });
        let result = process::stream(&mut run, emit);
        // A failed Docker client may leave its container running.
        if result.is_err() {
            let _ = self.docker().args(["rm", "-f", &name]).output();
        }
        if result
            .as_ref()
            .err()
            .is_some_and(|error| error.is::<process::ExportFailure>())
        {
            *phase = "export";
        }
        result.context("building project")?;
        *phase = "export";
        emit(BuildEvent::Progress {
            phase: "exporting".into(),
            percent: None,
        });
        stage
            .publish(
                options.selection.variant.as_deref(),
                options.selection.profile,
                &resolved.targets,
            )
            .context("exporting build artifacts")?;
        emit(BuildEvent::Published {
            targets: resolved.targets,
        });
        Ok(())
    }

    fn compose_command(
        &self,
        framework: &Path,
        generated: &tempfile::NamedTempFile,
        root: &Path,
    ) -> Command {
        let mut cmd = self.docker();
        cmd.args([
            "compose",
            "--project-name",
            &format!("mosaic-{}", config::project_id(root)),
            "-f",
        ])
        .arg(framework.join("compose.project.yml"))
        .arg("-f")
        .arg(generated.path());
        let override_file = root.join(".mosaic/compose.override.yml");
        if override_file.is_file() {
            cmd.arg("-f").arg(override_file);
        }
        cmd
    }

    fn create_volumes(&self, storage: &Storage) -> Result<()> {
        for volume in [&storage.workspace, &storage.downloads, &storage.sstate] {
            self.checked(self.docker().args([
                "volume",
                "create",
                "--label",
                "org.bozimob.mosaic.managed=true",
                volume,
            ]))?;
        }
        Ok(())
    }

    /// Remove this project's selected workspace. Shared caches require explicit opt-in.
    pub fn clean(&self, project: &Path, selection: &Selection, shared_cache: bool) -> Result<()> {
        let root = project.canonicalize()?;
        let resolved = mosaic_project::open(&root, selection)?;
        let _lock = Lock::acquire(&root)?;
        self.ready()?;
        let storage = Storage::new(&self.framework, &root, selection, &resolved)?;
        let names = self.checked(
            self.docker()
                .args(["volume", "ls", "--format", "{{.Name}}"]),
        )?;
        for name in std::iter::once(&storage.workspace)
            .chain(shared_cache.then_some(&storage.downloads))
            .chain(shared_cache.then_some(&storage.sstate))
        {
            if names.lines().any(|existing| existing == name) {
                self.checked(self.docker().args(["volume", "rm", name]))?;
            }
        }
        Ok(())
    }
}
