//! Remote jobs are durable on the server. The Studio worker only submits and observes them.

use super::{
    ActiveBuild, BuildAction, BuildRecord, BuildStatus, Completion, Update, compact, profile_name,
};
use crate::{Command, Core, storage::UserStore, workflows::Outcome};
use anyhow::{Context, Result, ensure};
use mosaic_build::{
    BuildEvent, BuildOptions, CancellationToken,
    remote::{
        JobId, JobRequest, JobState, RemoteAction, RemoteClient, RemoteServerError, new_id,
        project_id,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteBuild {
    pub host: String,
    pub job: JobId,
    cursor: u64,
    #[serde(default)]
    pub artifacts_deleted: bool,
    #[serde(default)]
    observed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteConnection {
    Connecting,
    Connected,
    Disconnected(String),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum RemoteControl {
    Cancel { force: bool, detach: bool },
    Detach,
}

type Submit = (BuildOptions, crate::Workspace);

struct Monitor {
    run: u64,
    updates: mpsc::Sender<Update>,
    wake: Arc<dyn Fn() + Send + Sync>,
    controls: mpsc::Receiver<RemoteControl>,
}

impl Monitor {
    fn send(&self, update: Update) {
        let _ = self.updates.send(update);
        (self.wake)();
    }

    fn connection(&self, state: RemoteConnection) {
        self.send(Update::RemoteConnection(self.run, state));
    }

    fn event(&self, event: BuildEvent) {
        self.send(Update::Event(self.run, event));
    }

    fn observe(
        &self,
        store: &UserStore,
        root: &Path,
        record: &mut BuildRecord,
        mut log: String,
        client: &RemoteClient,
        log_limit: usize,
    ) -> Result<Option<Completion>> {
        let mut control = None;
        let mut connection = None;
        let mut missing = false;
        let mut cancelled = false;
        loop {
            match control.take().or_else(|| self.controls.try_recv().ok()) {
                Some(RemoteControl::Detach) => return Ok(None),
                Some(RemoteControl::Cancel { force, detach }) => {
                    cancelled = true;
                    let remote = record.remote.as_ref().expect("remote job");
                    match client.cancel(&remote.job, force) {
                        Ok(()) if detach => return Ok(None),
                        Ok(()) => {}
                        Err(error) => self.send(Update::RemoteCancellationFailed(
                            self.run,
                            format!("{error:#}"),
                        )),
                    }
                }
                None => {}
            }
            let remote = record.remote.as_mut().expect("remote job");
            let delay = match client.status(&remote.job, remote.cursor) {
                Ok(snapshot) => {
                    missing = false;
                    if connection != Some(RemoteConnection::Connected) {
                        self.connection(RemoteConnection::Connected);
                        connection = Some(RemoteConnection::Connected);
                    }
                    let mut changed = false;
                    for event in snapshot.events {
                        match event {
                            BuildEvent::Log { line, .. } => {
                                log.push_str(&line);
                                log.push('\n');
                                changed = true;
                            }
                            other => self.event(other),
                        }
                    }
                    let first_observation = !remote.observed;
                    remote.observed = true;
                    let cursor_changed = remote.cursor != snapshot.next_cursor;
                    remote.cursor = snapshot.next_cursor;
                    // Terminal state can arrive before all of its retained log pages.
                    let status = match snapshot.state {
                        JobState::Queued | JobState::Running => BuildStatus::Running,
                        JobState::Success => BuildStatus::Success,
                        JobState::Failed => BuildStatus::Failed,
                        JobState::Cancelled => BuildStatus::Cancelled,
                        JobState::Interrupted => BuildStatus::Interrupted,
                    };
                    if cursor_changed {
                        if changed {
                            compact(&mut log);
                        }
                        store.checkpoint_remote_build(record, &log)?;
                        if changed {
                            self.send(Update::RemoteLog(self.run, log.clone()));
                        }
                        continue;
                    }
                    record.status = status;
                    if record.status != BuildStatus::Running
                        && let Some(message) = snapshot.message
                    {
                        log.push_str(&message);
                        log.push('\n');
                        changed = true;
                    }
                    if changed {
                        compact(&mut log);
                    }
                    if changed || first_observation || record.status != BuildStatus::Running {
                        store.checkpoint_remote_build(record, &log)?;
                    }
                    if record.status != BuildStatus::Running {
                        let _ = store.prune_logs(log_limit);
                        return Ok(Some(Completion {
                            history: store.build_history(root)?,
                            log,
                            id: record.id,
                        }));
                    }
                    if changed {
                        self.send(Update::RemoteLog(self.run, log.clone()));
                    }
                    Duration::from_secs(1)
                }
                Err(error) if job_missing(&error) && missing => {
                    record.status = if remote.observed {
                        BuildStatus::Interrupted
                    } else if cancelled {
                        BuildStatus::Cancelled
                    } else {
                        BuildStatus::Failed
                    };
                    log.push_str(&format!("Error: {error:#}\n"));
                    store.checkpoint_remote_build(record, &log)?;
                    let _ = store.prune_logs(log_limit);
                    return Ok(Some(Completion {
                        history: store.build_history(root)?,
                        log,
                        id: record.id,
                    }));
                }
                Err(error) => {
                    missing = job_missing(&error);
                    let state = RemoteConnection::Disconnected(format!("{error:#}"));
                    if connection.as_ref() != Some(&state) {
                        self.connection(state.clone());
                        connection = Some(state);
                    }
                    Duration::from_secs(4)
                }
            };
            match self.controls.recv_timeout(delay) {
                Ok(next) => control = Some(next),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

fn job_missing(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<RemoteServerError>()
        .is_some_and(|error| {
            error.message.starts_with("unknown remote build job")
                || error
                    .message
                    .starts_with("remote job has not been submitted")
        })
}

impl BuildRecord {
    pub fn has_remote_artifacts(&self) -> bool {
        self.status == BuildStatus::Success
            && self
                .remote
                .as_ref()
                .is_some_and(|remote| !remote.artifacts_deleted)
            && !matches!(
                self.action,
                BuildAction::CleanSelected | BuildAction::CleanProject
            )
    }
}

fn action_for(action: BuildAction) -> RemoteAction {
    match action {
        BuildAction::Image => RemoteAction::Image,
        BuildAction::Sdk => RemoteAction::Sdk,
        BuildAction::ImageAndSdk => RemoteAction::ImageAndSdk,
        BuildAction::CleanSelected => RemoteAction::CleanSelected,
        BuildAction::CleanProject => RemoteAction::CleanProject,
        BuildAction::Rebuild => RemoteAction::Rebuild,
    }
}

pub(super) fn describe(host: &str, options: &BuildOptions, action: BuildAction) -> String {
    let targets = if options.selection.targets.is_empty() {
        "default targets".into()
    } else {
        options.selection.targets.join(", ")
    };
    let variant = options.selection.variant.as_deref().unwrap_or("base");
    format!(
        "{action:?} on {host} · {} · {variant} · {targets}",
        profile_name(options.selection.profile)
    )
}

impl Core {
    pub fn set_build_server(&mut self, host: Option<String>) {
        if self.state.busy || self.state.stopping || self.state.build.active.is_some() {
            return;
        }
        let Some(project) = &self.state.project else {
            return;
        };
        if host
            .as_ref()
            .is_some_and(|host| !self.state.build.settings.servers.contains(host))
        {
            return;
        }
        let root = project.root.clone();
        self.run_workflow(move |path| {
            path.open()?.set_build_location(&root, host.as_deref())?;
            Ok(Outcome::BuildLocation(host))
        });
    }

    pub fn watching_remote_build(&self) -> bool {
        self.remote_control.is_some()
    }

    pub fn detach_remote_build(&mut self) {
        if let Some(control) = &self.remote_control {
            let _ = control.send(RemoteControl::Detach);
            if let Some(token) = &self.build_token {
                token.cancel();
            }
        }
    }

    pub(crate) fn resume_remote_build(&mut self) {
        let Some(record) = self
            .state
            .build
            .history
            .iter()
            .find(|record| record.status == BuildStatus::Running && record.remote.is_some())
            .cloned()
        else {
            return;
        };
        let project = self.state.project.as_ref().expect("project");
        self.watch_remote(project.root.clone(), record, None);
    }

    pub fn cancel_remote_build_and_detach(&mut self) {
        self.request_remote_cancellation(false, true);
    }

    fn request_remote_cancellation(&mut self, force: bool, detach: bool) -> bool {
        let Some(control) = &self.remote_control else {
            return false;
        };
        if control
            .send(RemoteControl::Cancel { force, detach })
            .is_ok()
            && let Some(active) = &mut self.state.build.active
        {
            if let Some(token) = &self.build_token {
                token.cancel();
            }
            active.cancelling = true;
            active.phase = "Requesting cancellation".into();
            self.state.build.remote_force_after =
                Some(std::time::Instant::now() + Duration::from_secs(10));
            self.state.build.remote_cancel_error = None;
        }
        true
    }

    pub(super) fn remote_build_command(&mut self, command: Command) -> bool {
        if matches!(command, Command::CancelBuild | Command::ForceStopBuild) {
            return self.request_remote_cancellation(command == Command::ForceStopBuild, false);
        }
        let Some(host) = self.state.build.server.clone() else {
            return false;
        };
        let Some(action) = BuildAction::from_command(command) else {
            return false;
        };
        if !self.availability(command).is_enabled() {
            return true;
        }
        let Some(options) = self.build_options() else {
            return true;
        };
        let project = self.state.project.as_ref().expect("project");
        let record = BuildRecord {
            id: 0,
            action,
            status: BuildStatus::Running,
            targets: if action == BuildAction::CleanProject {
                project.targets.clone()
            } else {
                options.selection.targets.clone()
            },
            profile: profile_name(options.selection.profile).into(),
            variant: options.selection.variant.clone(),
            revision: None,
            project_version: project.version.clone(),
            mosaic_version: project.mosaic_version.clone(),
            command: describe(&host, &options, action),
            artifacts: Vec::new(),
            started: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            has_log: false,
            remote: Some(RemoteBuild {
                host,
                job: JobId {
                    project: String::new(),
                    job: String::new(),
                },
                cursor: 0,
                artifacts_deleted: false,
                observed: false,
            }),
        };
        let workspace = project.workspace.clone();
        self.watch_remote(project.root.clone(), record, Some((options, workspace)));
        true
    }

    fn watch_remote(&mut self, root: PathBuf, mut record: BuildRecord, submit: Option<Submit>) {
        let (control, controls) = mpsc::channel();
        let run = self.state.allocate();
        self.remote_control = Some(control);
        let token = CancellationToken::default();
        self.build_token = Some(token.clone());
        self.build_run = Some(run);
        self.build_log_request = None;
        self.state.build.active = Some(ActiveBuild {
            kind: record.action,
            phase: if submit.is_some() {
                "Preparing remote build"
            } else {
                "Reconnecting to remote build"
            }
            .into(),
            percent: None,
            command: record.command.clone(),
            cancelling: false,
        });
        self.state.build.remote_connection = Some(RemoteConnection::Connecting);
        self.state.build.remote_transferring = submit.is_some();
        if submit.is_some() {
            self.state.error = None;
        }
        self.state.build.selected_log = None;
        self.state.build.log.clear();
        self.state.build.log_revision = self.state.build.log_revision.wrapping_add(1);
        self.state.build.diagnostics.clear();
        self.state.busy = true;
        let monitor = Monitor {
            run,
            updates: self.build_sender.clone(),
            wake: self.wake.clone(),
            controls,
        };
        let store = self.store.clone();
        let log_limit = self.state.build.settings.log_limit;
        let updates = self.build_sender.clone();
        let wake = self.wake.clone();
        let outcome = std::thread::Builder::new().name("mosaic-remote-build".into()).spawn(move || {
            let result = (|| -> Result<Option<Completion>> {
                let store = store.open()?;
                let remote = record.remote.as_ref().expect("remote job");
                let client = RemoteClient::new(&remote.host)?;
                let mut log = if record.id == 0 {
                    format!("{}\n", record.command)
                } else if record.has_log {
                    store.read_log(record.id)?
                } else {
                    String::new()
                };
                if let Some((options, workspace)) = submit {
                    ensure!(!options.source && options.image == mosaic_build::DEFAULT_IMAGE,
                        "Remote builds use the server's published builder. Restore the default Local Docker settings before using this server.");
                    workspace.save(&root)?;
                    let resolved = mosaic_project::open_for_edit(&root, &options.selection)?;
                    if record.action != BuildAction::CleanProject {
                        record.targets = resolved.targets;
                    }
                    let history = store.build_history(&root)?;
                    ensure!(
                        !history.iter().any(|old| old.status == BuildStatus::Running && old.remote.is_some()),
                        "A remote job is already recorded. Reopen this project to reconnect."
                    );
                    monitor.event(BuildEvent::Progress {
                        phase: "Checking build server".into(),
                        percent: None,
                    });
                    let preflight = client.preflight_with_cancel(&token);
                    if token.is_cancelled() {
                        return Ok(None);
                    }
                    preflight?;
                    let remote = record.remote.as_mut().expect("remote job");
                    remote.job = JobId { project: project_id(&root)?, job: new_id()? };
                    let action = action_for(record.action);
                    let request = JobRequest {
                        id: remote.job.clone(),
                        action,
                        selection: options.selection,
                        jobs: options.jobs,
                        mirrors: if action.is_cleanup() {
                            Default::default()
                        } else {
                            options.mirrors
                        },
                    };
                    // Commit the pointer before start, including failures whose outcome is ambiguous.
                    record.id = store.begin_build(&root, &record)?;
                    let mut emit = |event| match event {
                        BuildEvent::Log { line, .. } => {
                            log.push_str(&line);
                            log.push('\n');
                            monitor.send(Update::RemoteLog(run, log.clone()));
                        }
                        _ => monitor.event(event),
                    };
                    if let Err(error) = client.start(&root, &request, &token, &mut emit) {
                        log.push_str(&format!("Error submitting remote build: {error:#}\n"));
                    }
                    store.checkpoint_remote_build(&record, &log)?;
                }
                if !log.is_empty() {
                    monitor.send(Update::RemoteLog(run, log.clone()));
                }
                monitor.send(Update::RemoteWatching(run));
                monitor.observe(&store, &root, &mut record, log, &client, log_limit)
            })();
            let update = match result {
                Ok(None) => Update::RemoteDetached(run),
                Ok(Some(completion)) => Update::Finished(run, Ok(completion)),
                Err(error) => Update::Finished(run, Err(format!("{error:#}"))),
            };
            let _ = updates.send(update);
            wake();
        });
        if let Err(error) = outcome {
            self.finish_build(run, Err(format!("{error:#}")));
        }
    }

    pub fn fetch_remote_artifacts(&mut self, id: i64) {
        self.remote_artifact_operation(id, false);
    }

    pub fn delete_remote_artifacts(&mut self, id: i64) {
        self.remote_artifact_operation(id, true);
    }

    fn remote_artifact_operation(&mut self, id: i64, delete: bool) {
        if self.state.busy || self.state.stopping {
            return;
        }
        let Some(project) = &self.state.project else {
            return;
        };
        let root = project.root.clone();
        self.run_workflow(move |path| {
            let store = path.open()?;
            let mut record = store
                .build_history(&root)?
                .into_iter()
                .find(|record| record.id == id && record.has_remote_artifacts())
                .context("Remote artifacts are unavailable")?;
            let remote = record.remote.as_mut().expect("remote job");
            let client = RemoteClient::new(&remote.host)?;
            if delete {
                client.delete_artifacts(&remote.job)?;
                remote.artifacts_deleted = true;
            } else {
                record.artifacts =
                    client.fetch(&root, &remote.job, &CancellationToken::default())?;
            }
            store.finish_build(&root, &record)?;
            Ok(Outcome::RemoteArtifacts(store.build_history(&root)?))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example_record(remote: bool) -> BuildRecord {
        BuildRecord {
            id: 0,
            action: BuildAction::Image,
            status: BuildStatus::Running,
            targets: vec!["qemu".into()],
            profile: "dev".into(),
            variant: None,
            revision: None,
            project_version: "1.0.0".into(),
            mosaic_version: mosaic_project::RELEASE.into(),
            command: "Example build".into(),
            artifacts: Vec::new(),
            started: 0,
            has_log: false,
            remote: remote.then(|| RemoteBuild {
                host: "builder".into(),
                job: JobId {
                    project: "1".repeat(32),
                    job: "2".repeat(32),
                },
                cursor: 0,
                artifacts_deleted: false,
                observed: false,
            }),
        }
    }

    #[test]
    fn reopening_recovers_local_orphans_and_keeps_remote_pointer_with_its_log() {
        let data = tempfile::tempdir().unwrap();
        let database = data.path().join("studio.sqlite3");
        let project = data.path().join("project");
        let other = data.path().join("other");
        let store = UserStore::open(&database).unwrap();
        let local_id = store.begin_build(&project, &example_record(false)).unwrap();
        let mut remote = example_record(true);
        remote.id = store.begin_build(&project, &remote).unwrap();
        remote.remote.as_mut().unwrap().cursor = 11;
        store
            .checkpoint_remote_build(&remote, "remote log\n")
            .unwrap();
        store.set_build_location(&project, Some("builder")).unwrap();
        drop(store);

        let store = UserStore::open(&database).unwrap();
        let history = store.recover_build_history(&project).unwrap();
        assert_eq!(history[0].status, BuildStatus::Running);
        assert_eq!(history[0].remote, remote.remote);
        assert_eq!(history[1].id, local_id);
        assert_eq!(history[1].status, BuildStatus::Failed);
        assert_eq!(store.read_log(remote.id).unwrap(), "remote log\n");
        assert_eq!(
            store.build_location(&project).unwrap().as_deref(),
            Some("builder")
        );
        assert_eq!(store.build_location(&other).unwrap(), None);
    }

    #[test]
    fn remote_success_keeps_local_ownership_until_download_succeeds() {
        let data = tempfile::tempdir().unwrap();
        let project = data.path().join("project");
        let store = UserStore::open(&data.path().join("studio.sqlite3")).unwrap();
        let mut local = example_record(false);
        local.id = store.begin_build(&project, &local).unwrap();
        local.status = BuildStatus::Success;
        local.artifacts = vec![project.join("build/artifacts/base/qemu/dev")];
        store.finish_build(&project, &local).unwrap();

        let mut remote = example_record(true);
        remote.id = store.begin_build(&project, &remote).unwrap();
        remote.status = BuildStatus::Success;
        store.checkpoint_remote_build(&remote, "success\n").unwrap();
        let history = store.build_history(&project).unwrap();
        assert!(history[0].has_remote_artifacts());
        assert!(history[0].artifacts.is_empty());
        assert_eq!(history[1].artifacts, local.artifacts);

        remote.artifacts = local.artifacts;
        store.finish_build(&project, &remote).unwrap();
        let history = store.build_history(&project).unwrap();
        assert_eq!(history[0].artifacts, remote.artifacts);
        assert!(history[1].artifacts.is_empty());
    }
}
