use super::{
    InputManifest, JobId, JobRequest, JobSnapshot, JobState, RemoteAction, Request, Response,
    manifest::{artifact_manifest, validate_manifest, verify_manifest},
    validate_id,
};
use crate::{
    Backend, BuildEvent, BuildKind, BuildOptions, CancellationToken, DEFAULT_IMAGE,
    config::{check_disk, digest, host_ids, require_sources},
};
use anyhow::{Context, Result, bail, ensure};
use mosaic_project::{Profile, managed_layers::ManagedSource};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    fs::File,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod storage;
use storage::{Events, directory, lock, read, remove_dir, write};

const CONTAINER_LABEL: &str = "org.bozimob.mosaic.remote-job";
const DEFAULT_RETAINED_ARTIFACTS: usize = 5;

#[derive(Deserialize, Serialize)]
struct Prepared {
    request: JobRequest,
    inputs: InputManifest,
    candidate: Option<Vec<ManagedSource>>,
}

#[derive(Deserialize, Serialize)]
struct State {
    state: JobState,
    message: Option<String>,
    finished: u64,
}

#[derive(Deserialize, Serialize)]
struct Artifacts {
    manifest: InputManifest,
    targets: Vec<String>,
}

struct Project {
    directory: PathBuf,
    workspace: PathBuf,
}

struct Job {
    id: JobId,
    directory: PathBuf,
    tag: String,
}

impl Project {
    fn open(root: &Path, project: &str) -> Result<Self> {
        validate_id(project)?;
        let directory = directory(&root.join(project))?;
        storage::directory(&directory.join("jobs"))?;
        Ok(Self {
            workspace: directory.join("workspace"),
            directory,
        })
    }

    fn lock(&self) -> Result<File> {
        lock(&self.directory.join("admission.lock"))
    }

    fn job(&self, id: &JobId, create: bool) -> Result<Job> {
        validate_id(&id.job)?;
        let path = self.directory.join("jobs").join(&id.job);
        let directory = if create {
            directory(&path)?
        } else {
            storage::existing_directory(&path).context("unknown remote build job")?;
            path
        };
        let tag = digest(directory.as_os_str().as_encoded_bytes());
        Ok(Job {
            id: id.clone(),
            directory,
            tag,
        })
    }

    fn active(&self, project: &str) -> Result<Option<Job>> {
        read::<String>(&self.directory.join("active.json"))?
            .map(|job| {
                self.job(
                    &JobId {
                        project: project.to_owned(),
                        job,
                    },
                    false,
                )
            })
            .transpose()
    }

    fn prepare(
        &self,
        request: JobRequest,
        manifest: InputManifest,
        candidate: Option<Vec<ManagedSource>>,
    ) -> Result<Response> {
        validate_request(&request)?;
        ensure!(
            (request.action == RemoteAction::ValidateLayers) == candidate.is_some(),
            "managed layer validation requires a candidate"
        );
        validate_manifest(&manifest)?;
        let _lock = self.lock()?;
        let job = self.job(&request.id, true)?;
        let upload = job.directory.join("upload");
        if let Some(prepared) = read::<Prepared>(&job.directory.join("request.json"))? {
            ensure!(
                prepared.request == request
                    && prepared.inputs == manifest
                    && prepared.candidate == candidate,
                "remote request ID already has different inputs or options"
            );
            if job.state()?.is_some() {
                return Ok(Response::Accepted);
            }
            storage::existing_directory(&upload)?;
            return Ok(Response::Prepared {
                path: path_string(&upload)?,
            });
        }

        remove_dir(&upload)?;
        directory(&upload)?;
        storage::seed(&self.workspace, &upload, &manifest)?;
        write(
            &job.directory.join("request.json"),
            &Prepared {
                request,
                inputs: manifest,
                candidate,
            },
        )?;
        Ok(Response::Prepared {
            path: path_string(&upload)?,
        })
    }

    fn submit(&self, job: &Job, launch: impl FnOnce(&Job) -> Result<()>) -> Result<Response> {
        let _lock = self.lock()?;
        if job.state()?.is_some() {
            return Ok(Response::Accepted);
        }
        if let Some(active) = self.active(&job.id.project)? {
            reconcile(&active, 0)?;
            ensure!(
                active.state()?.is_some_and(|state| state.state.terminal()),
                "another remote job is active for this project"
            );
        }

        let upload = job.directory.join("upload");
        let prepared = job.prepared()?;
        let verified = tempfile::tempdir_in(&job.directory)?;
        storage::copy_upload(&upload, verified.path())?;
        verify_manifest(verified.path(), &prepared.inputs)
            .context("verifying staged build inputs")?;
        job.set_state(JobState::Queued, None)?;
        let admission = (|| {
            write(&self.directory.join("active.json"), &job.id.job)?;
            if prepared.candidate.is_some() {
                fs::rename(verified.path(), job.directory.join("validation"))?;
            } else {
                self.promote(verified.path())?;
            }
            remove_dir(&upload)?;
            launch(job)
        })();
        if let Err(error) = admission {
            job.set_state(JobState::Failed, Some(format!("{error:#}")))?;
            return Err(error);
        }
        Ok(Response::Accepted)
    }

    fn promote(&self, upload: &Path) -> Result<()> {
        let previous = self.directory.join("previous-workspace");
        if previous.try_exists()? {
            storage::existing_directory(&previous)?;
            if self.workspace.try_exists()? {
                let old_metadata = previous.join(".mosaic");
                let metadata = self.workspace.join(".mosaic");
                if old_metadata.try_exists()? && !metadata.try_exists()? {
                    storage::existing_directory(&old_metadata)?;
                    fs::rename(old_metadata, metadata)?;
                }
                remove_dir(&previous)?;
            } else {
                fs::rename(&previous, &self.workspace)?;
            }
        }

        let had_workspace = self.workspace.try_exists()?;
        if had_workspace {
            storage::existing_directory(&self.workspace)?;
            fs::rename(&self.workspace, &previous)?;
        }
        if let Err(error) = fs::rename(upload, &self.workspace) {
            if had_workspace {
                fs::rename(&previous, &self.workspace)
                    .context("restoring previous workspace after failed promotion")?;
            }
            return Err(error).context("promoting verified build inputs");
        }
        let old_metadata = previous.join(".mosaic");
        if old_metadata.try_exists()? {
            storage::existing_directory(&old_metadata)?;
            fs::rename(old_metadata, self.workspace.join(".mosaic"))?;
        }
        remove_dir(&previous)?;
        Ok(())
    }

    fn prune_artifacts(&self, retain: usize) -> Result<()> {
        let mut retained = Vec::new();
        for entry in fs::read_dir(self.directory.join("jobs"))? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir()
                && path.join("artifacts").is_dir()
                && let Some(state) = read::<State>(&path.join("state.json"))?
                && state.state.terminal()
            {
                if state.state == JobState::Success {
                    retained.push((state.finished, path));
                } else {
                    remove_dir(&path.join("artifacts"))?;
                }
            }
        }
        retained.sort_unstable();
        let remove = retained.len().saturating_sub(retain);
        for (_, job) in retained.into_iter().take(remove) {
            remove_dir(&job.join("artifacts"))?;
        }
        Ok(())
    }
}

impl Job {
    fn unit(&self) -> String {
        format!("mosaic-remote-{}.service", self.tag)
    }

    fn label(&self) -> String {
        format!("{CONTAINER_LABEL}={}", self.tag)
    }

    fn state(&self) -> Result<Option<State>> {
        read(&self.directory.join("state.json"))
    }

    fn set_state(&self, state: JobState, message: Option<String>) -> Result<()> {
        let finished = if state.terminal() {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)?
                .as_millis()
                .try_into()?
        } else {
            0
        };
        write(
            &self.directory.join("state.json"),
            &State {
                state,
                message,
                finished,
            },
        )
    }

    fn prepared(&self) -> Result<Prepared> {
        read(&self.directory.join("request.json"))?.context("remote job was not prepared")
    }

    fn submitted(&self) -> Result<State> {
        self.state()?.context("remote job has not been submitted")
    }

    fn cancel_path(&self) -> PathBuf {
        self.directory.join("cancel.json")
    }

    fn worker_lock_path(&self) -> PathBuf {
        self.directory.join("worker.lock")
    }

    fn artifacts(&self) -> Result<Response> {
        ensure!(
            self.submitted()?.state == JobState::Success,
            "remote job did not succeed"
        );
        let path = self.directory.join("artifacts");
        storage::existing_directory(&path).context("remote artifacts are missing or expired")?;
        let Artifacts { manifest, targets } = read(&self.directory.join("artifacts.json"))?
            .context("remote artifact manifest is missing")?;
        Ok(Response::Artifacts {
            path: path_string(&path)?,
            manifest,
            request: Box::new(self.prepared()?.request),
            targets,
        })
    }
}

fn path_string(path: &Path) -> Result<String> {
    let string = path.to_str().context("remote data path must be UTF-8")?;
    ensure!(
        path.is_absolute() && !string.chars().any(char::is_control),
        "invalid remote data path"
    );
    Ok(string.to_owned())
}

fn server_root() -> Result<PathBuf> {
    let data_home = env::var_os("XDG_DATA_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .map(Ok)
        .unwrap_or_else(|| {
            env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".local/share"))
                .context("set HOME or XDG_DATA_HOME for the Mosaic build account")
        })?;
    ensure!(
        data_home.is_absolute(),
        "Mosaic remote data home must be absolute"
    );
    fs::create_dir_all(&data_home)?;
    let root = directory(&data_home.join("mosaic-remote"))?.canonicalize()?;
    path_string(&root)?;
    Ok(root)
}

fn validate_request(request: &JobRequest) -> Result<()> {
    validate_id(&request.id.project)?;
    validate_id(&request.id.job)?;
    ensure!(
        request.jobs.is_none_or(|jobs| (1..=4096).contains(&jobs)),
        "jobs must be between 1 and 4096"
    );
    request.mirrors.validate()?;
    let valid_name = |name: &str| {
        name.len() <= 64
            && name
                .bytes()
                .next()
                .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
            && name.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
            })
    };
    ensure!(
        request.selection.targets.len() <= 64
            && request
                .selection
                .targets
                .iter()
                .all(|target| valid_name(target))
            && request.selection.variant.as_deref().is_none_or(valid_name),
        "invalid remote target or variant selection"
    );
    Ok(())
}

fn retention() -> Result<usize> {
    let Some(value) = env::var_os("MOSAIC_REMOTE_KEEP_ARTIFACTS") else {
        return Ok(DEFAULT_RETAINED_ARTIFACTS);
    };
    let count: usize = value
        .to_str()
        .context("invalid artifact retention count")?
        .parse()?;
    ensure!(
        count > 0,
        "MOSAIC_REMOTE_KEEP_ARTIFACTS must be greater than zero"
    );
    Ok(count)
}

fn systemctl() -> Command {
    let mut command = Command::new("systemctl");
    command.args(["--user", "--no-pager"]);
    command
}

fn command_output(command: &mut Command, description: &str) -> Result<String> {
    let output = command.output().with_context(|| description.to_owned())?;
    ensure!(
        output.status.success(),
        "{description}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn require_server_host() -> Result<u32> {
    ensure!(
        cfg!(all(target_os = "linux", target_arch = "x86_64")),
        "Mosaic remote builds require an x86-64 Linux server"
    );
    let (uid, _) = host_ids()?;
    ensure!(
        uid != 0,
        "run the Mosaic remote builder under a non-root account"
    );
    Ok(uid)
}

fn preflight(root: &Path) -> Result<Response> {
    let uid = require_server_host()?;
    command_output(
        systemctl().arg("show-environment"),
        "connecting to the systemd user manager",
    )?;
    command_output(
        Command::new("systemd-run").arg("--version"),
        "checking systemd-run",
    )?;
    let linger = command_output(
        Command::new("loginctl").args([
            "show-user",
            &uid.to_string(),
            "--property=Linger",
            "--value",
        ]),
        "checking build account persistence",
    )?;
    ensure!(
        linger == "yes",
        "enable systemd lingering for the remote build account"
    );
    command_output(Command::new("git").arg("--version"), "checking Git")?;
    command_output(Command::new("rsync").arg("--version"), "checking rsync")?;
    let backend = Backend::discover()?;
    require_sources(backend.framework())?;
    backend.ready()?;
    check_disk(root)?;
    retention()?;
    Ok(Response::Ready {
        release: mosaic_project::RELEASE.to_owned(),
    })
}

fn launch_worker(job: &Job) -> Result<()> {
    require_server_host()?;
    let framework = Backend::discover()?.framework().canonicalize()?;
    let executable = env::current_exe()?.canonicalize()?;
    let mut command = Command::new("systemd-run");
    command.args(["--user", "--collect", "--quiet", "--property=Type=exec"]);
    command.arg(format!("--unit={}", job.unit()));
    command.arg(format!("--setenv=MOSAIC_ROOT={}", path_string(&framework)?));
    for name in [
        "HOME",
        "XDG_DATA_HOME",
        "PATH",
        "DOCKER_CONFIG",
        "DOCKER_CONTEXT",
        "DOCKER_HOST",
        "BUILD_PLATFORM",
        "MOSAIC_REMOTE_KEEP_ARTIFACTS",
    ] {
        if let Some(value) = env::var_os(name) {
            let mut argument = std::ffi::OsString::from(format!("--setenv={name}="));
            argument.push(value);
            command.arg(argument);
        }
    }
    command
        .arg("--")
        .arg(executable)
        .args(["remote", "worker", &job.id.project, &job.id.job]);
    command.stdin(Stdio::null());
    command_output(&mut command, "starting detached Mosaic build worker")?;
    Ok(())
}

fn unit_running(job: &Job) -> Result<bool> {
    let output = systemctl()
        .args([
            "show",
            "--property=LoadState",
            "--property=ActiveState",
            "--",
            &job.unit(),
        ])
        .output()
        .context("querying detached Mosaic build worker")?;
    let fields = std::str::from_utf8(&output.stdout)?;
    if fields.lines().any(|line| line == "LoadState=not-found") {
        return Ok(false);
    }
    ensure!(
        output.status.success(),
        "cannot determine detached Mosaic worker state: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let active = fields
        .lines()
        .find_map(|line| line.strip_prefix("ActiveState="))
        .context("systemd did not report remote worker state")?;
    match active {
        "inactive" | "failed" => Ok(false),
        "active" | "reloading" | "activating" | "deactivating" | "maintenance" | "refreshing" => {
            Ok(true)
        }
        _ => bail!("unrecognized systemd worker state {active:?}"),
    }
}

fn reconcile(job: &Job, cancellation: u8) -> Result<()> {
    reconcile_with(
        job,
        cancellation,
        || unit_running(job),
        |force| {
            let backend = Backend::discover()?;
            backend.ready()?;
            let output = command_output(
                backend.docker().args([
                    "ps",
                    "-q",
                    "--no-trunc",
                    "--filter",
                    &format!("label={}", job.label()),
                ]),
                "checking job-owned Docker containers",
            )?;
            let containers: Vec<_> = output.lines().collect();
            ensure!(
                containers
                    .iter()
                    .all(|id| id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit())),
                "Docker returned invalid job container identifiers"
            );
            if containers.is_empty() || force == 0 {
                return Ok(!containers.is_empty());
            }
            let mut command = backend.docker();
            if force == 2 {
                command.args(["rm", "-f"]);
            } else {
                command.args(["stop", "--time", "10"]);
            }
            command_output(
                command.args(containers),
                "stopping orphaned job-owned Docker containers",
            )?;
            Ok(false)
        },
    )
}

fn reconcile_with(
    job: &Job,
    cancellation: u8,
    unit_is_running: impl FnOnce() -> Result<bool>,
    owned_containers_remain: impl FnOnce(u8) -> Result<bool>,
) -> Result<()> {
    let state = job.submitted()?;
    if state.state.terminal() {
        return Ok(());
    }
    if cancellation > 0 {
        let previous = read::<u8>(&job.cancel_path())?.unwrap_or(0);
        write(&job.cancel_path(), &previous.max(cancellation))?;
    }
    let Some(_worker) = storage::try_lock(&job.worker_lock_path())? else {
        return Ok(());
    };
    if unit_is_running()? || owned_containers_remain(cancellation)? {
        return Ok(());
    }
    remove_dir(&job.directory.join("validation"))?;
    remove_dir(&job.directory.join("artifacts"))?;
    if cancellation > 0 {
        Events::new(job).append(BuildEvent::Cancelled)?;
        job.set_state(JobState::Cancelled, None)?;
    } else {
        let message = "The detached worker stopped before recording a result.";
        Events::new(job).append(BuildEvent::Failed {
            phase: "worker".into(),
            message: message.into(),
        })?;
        job.set_state(JobState::Interrupted, Some(message.into()))?;
    }
    Ok(())
}

/// Execute one request from the fixed SSH RPC entry point.
pub fn handle(request: Request) -> Result<Response> {
    let root = server_root()?;
    if matches!(request, Request::Preflight) {
        return preflight(&root);
    }
    let id = match &request {
        Request::Prepare { request, .. } | Request::PrepareValidation { request, .. } => {
            &request.id
        }
        Request::Submit { job }
        | Request::Status { job, .. }
        | Request::Cancel { job, .. }
        | Request::Artifacts { job }
        | Request::DeleteArtifacts { job } => job,
        Request::Preflight => unreachable!(),
    };
    validate_id(&id.job)?;
    let project = Project::open(&root, &id.project)?;
    match request {
        Request::Preflight => unreachable!(),
        Request::Prepare { request, manifest } => project.prepare(request, manifest, None),
        Request::PrepareValidation {
            request,
            manifest,
            sources,
        } => project.prepare(request, manifest, Some(sources)),
        Request::Submit { job } => project.submit(&project.job(&job, false)?, launch_worker),
        Request::Status { job, cursor } => {
            let _lock = project.lock()?;
            let job = project.job(&job, false)?;
            reconcile(&job, 0)?;
            let state = job.submitted()?;
            let (events, next_cursor) = Events::new(&job).page(cursor)?;
            Ok(Response::Status {
                snapshot: JobSnapshot {
                    state: state.state,
                    message: state.message,
                    events,
                    next_cursor,
                },
            })
        }
        Request::Cancel { job, force } => {
            let _lock = project.lock()?;
            reconcile(&project.job(&job, false)?, if force { 2 } else { 1 })?;
            Ok(Response::Ok)
        }
        Request::Artifacts { job } => {
            let _lock = project.lock()?;
            project.job(&job, false)?.artifacts()
        }
        Request::DeleteArtifacts { job } => {
            let _lock = project.lock()?;
            let job = project.job(&job, false)?;
            ensure!(
                job.submitted()?.state.terminal(),
                "remote job is still active"
            );
            remove_dir(&job.directory.join("artifacts"))?;
            Ok(Response::Ok)
        }
    }
}

fn retain_artifacts(
    job: &Job,
    workspace: &Path,
    request: &JobRequest,
    kind: BuildKind,
    targets: Vec<String>,
    cancel: &CancellationToken,
) -> Result<()> {
    let temporary = tempfile::tempdir_in(&job.directory)?;
    let stage = temporary.path().join("artifacts");
    fs::create_dir(&stage)?;
    let mut exports = workspace.join("build/artifacts");
    if let Some(variant) = &request.selection.variant {
        exports = exports.join("variants").join(variant);
    } else {
        exports.push("base");
    }
    let profile = match request.selection.profile {
        Profile::Dev => "dev",
        Profile::Prod => "prod",
    };
    for target in &targets {
        let source = exports.join(target);
        let destination = stage.join(target);
        if kind == BuildKind::Sdk {
            fs::create_dir(&destination)?;
        } else {
            fs::rename(source.join(profile), &destination)?;
        }
        if kind != BuildKind::Image {
            fs::rename(
                source.join(format!("{profile}-sdk")),
                destination.join("sdk"),
            )?;
        }
    }
    let manifest = artifact_manifest(&stage)?;
    if cancel.is_cancelled() {
        return Err(crate::process::Cancelled.into());
    }
    write(
        &job.directory.join("artifacts.json"),
        &Artifacts { manifest, targets },
    )?;
    fs::rename(&stage, job.directory.join("artifacts"))?;
    Ok(())
}

fn execute(
    job: &Job,
    workspace: &Path,
    prepared: &Prepared,
    cancel: &CancellationToken,
    mut emit: impl FnMut(BuildEvent),
) -> Result<Option<Vec<String>>> {
    let request = &prepared.request;
    ensure!(
        !workspace
            .join(".mosaic/compose.override.yml")
            .try_exists()?,
        "remote build workspaces must use the published Mosaic builder without Compose overrides"
    );
    let mut backend = Backend::discover()?;
    backend.remote_job = Some(job.label());
    let options = BuildOptions {
        project: workspace.to_path_buf(),
        selection: request.selection.clone(),
        jobs: request.jobs,
        mirrors: request.mirrors.clone(),
        source: false,
        image: DEFAULT_IMAGE.into(),
    };
    match request.action {
        RemoteAction::CleanSelected => backend
            .clean_selected_with_options(&options, cancel)
            .map(|()| None),
        RemoteAction::CleanProject => backend
            .clean_project_with_cancel(workspace, cancel)
            .map(|()| None),
        RemoteAction::ValidateLayers => {
            let candidate = prepared
                .candidate
                .as_deref()
                .context("missing managed layer candidate")?;
            backend
                .validate_managed_layers(&options, candidate, cancel, emit)
                .map(|()| None)
        }
        _ => {
            let kind = request.action.kind();
            let mut published = None;
            let mut capture = |event| match event {
                BuildEvent::Published { targets } => published = Some(targets),
                event => emit(event),
            };
            if request.action == RemoteAction::Rebuild {
                backend.rebuild(&options, kind, cancel, &mut capture)?;
            } else {
                backend.execute(&options, kind, cancel, &mut capture)?;
            }
            let targets = published.context("build did not publish artifact targets")?;
            retain_artifacts(job, workspace, request, kind, targets.clone(), cancel)
                .context("retaining remote artifacts")?;
            Ok(Some(targets))
        }
    }
}

/// Run an admitted build in the detached systemd service.
pub fn worker(id: JobId) -> Result<()> {
    require_server_host()?;
    let project = Project::open(&server_root()?, &id.project)?;
    let job = project.job(&id, false)?;
    run_job(&project, &job, |workspace, prepared, cancel, emit| {
        execute(&job, workspace, prepared, cancel, emit)
    })
}

fn run_job(
    project: &Project,
    job: &Job,
    run: impl FnOnce(
        &Path,
        &Prepared,
        &CancellationToken,
        &mut dyn FnMut(BuildEvent),
    ) -> Result<Option<Vec<String>>>,
) -> Result<()> {
    let _worker = {
        let _lock = project.lock()?;
        ensure!(
            project
                .active(&job.id.project)?
                .is_some_and(|active| active.id.job == job.id.job),
            "remote job is not admitted for this project"
        );
        let lease = storage::try_lock(&job.worker_lock_path())?
            .context("remote job already has a worker")?;
        ensure!(
            job.submitted()?.state == JobState::Queued,
            "remote job is not queued"
        );
        job.set_state(JobState::Running, None)?;
        lease
    };

    let prepared = job.prepared()?;
    let cancel = CancellationToken::default();
    let cancel_path = job.cancel_path();
    let listener_token = cancel.clone();
    let (finished, stop) = mpsc::channel();
    let watcher = thread::spawn(move || -> Result<()> {
        loop {
            match read::<u8>(&cancel_path)? {
                Some(2) => listener_token.force(),
                Some(1) => listener_token.cancel(),
                _ => {}
            }
            match stop.recv_timeout(Duration::from_millis(100)) {
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                _ => return Ok(()),
            }
        }
    });
    let events = Events::new(job);
    let mut event_error = None;
    let mut reported_terminal = false;
    let validation = job.directory.join("validation");
    let workspace = if prepared.candidate.is_some() {
        &validation
    } else {
        &project.workspace
    };
    match read::<u8>(&job.cancel_path())? {
        Some(2) => cancel.force(),
        Some(1) => cancel.cancel(),
        _ => {}
    }
    let result = run(workspace, &prepared, &cancel, &mut |event| {
        reported_terminal |= matches!(event, BuildEvent::Failed { .. } | BuildEvent::Cancelled);
        if event_error.is_none()
            && let Err(error) = events.append(event)
        {
            event_error = Some(error.context("persisting remote build events"));
            cancel.cancel();
        }
    });
    let _ = finished.send(());
    let watcher_result = watcher
        .join()
        .map_err(|_| anyhow::anyhow!("remote cancellation watcher stopped unexpectedly"))?;
    let _lock = project.lock()?;
    if prepared.candidate.is_some() {
        remove_dir(&validation)?;
    }
    let mut result = watcher_result.and(result);
    if read::<u8>(&job.cancel_path())?.unwrap_or(0) > 0 && result.is_ok() {
        cancel.cancel();
        result = Err(crate::process::Cancelled.into());
    }
    if let Some(error) = event_error {
        job.set_state(JobState::Failed, Some(format!("{error:#}")))?;
        return Err(error);
    }
    match result {
        Ok(targets) => {
            if let Some(targets) = targets {
                events.append(BuildEvent::Published { targets })?;
            }
            job.set_state(JobState::Success, None)?;
            project.prune_artifacts(retention()?)?;
        }
        Err(error) if cancel.is_cancelled() || error.is::<crate::process::Cancelled>() => {
            remove_dir(&job.directory.join("artifacts"))?;
            if !reported_terminal {
                events.append(BuildEvent::Cancelled)?;
            }
            job.set_state(JobState::Cancelled, None)?;
        }
        Err(error) => {
            let message = format!("{error:#}");
            if !reported_terminal {
                events.append(BuildEvent::Failed {
                    phase: "worker".into(),
                    message: message.clone(),
                })?;
            }
            job.set_state(JobState::Failed, Some(message))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
