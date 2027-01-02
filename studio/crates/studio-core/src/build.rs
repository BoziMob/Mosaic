//! Build commands, progress, and retained diagnostics.

use crate::{Command, Core};
use anyhow::Result;
use mosaic_build::{Backend, BuildEvent, BuildOptions, CancellationToken};
use mosaic_project::{Profile, Selection};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command as Process,
};

mod log;
mod remote;
use log::{RetainedLog, compact};
pub use mosaic_build::BuildKind;
pub(crate) use remote::RemoteControl;
pub use remote::{RemoteBuild, RemoteConnection};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildAction {
    Image,
    Sdk,
    ImageAndSdk,
    CleanSelected,
    CleanProject,
    Rebuild,
}

impl BuildAction {
    fn kind(self) -> BuildKind {
        match self {
            Self::Sdk => BuildKind::Sdk,
            Self::ImageAndSdk => BuildKind::ImageAndSdk,
            _ => BuildKind::Image,
        }
    }

    pub fn from_command(command: Command) -> Option<Self> {
        Some(match command {
            Command::BuildImage => Self::Image,
            Command::BuildSdk => Self::Sdk,
            Command::BuildImageAndSdk => Self::ImageAndSdk,
            Command::CleanSelected => Self::CleanSelected,
            Command::CleanProject => Self::CleanProject,
            Command::RebuildProject => Self::Rebuild,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildStatus {
    Running,
    Success,
    Failed,
    Cancelled,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildRecord {
    pub id: i64,
    pub action: BuildAction,
    pub status: BuildStatus,
    pub targets: Vec<String>,
    pub profile: String,
    pub variant: Option<String>,
    pub revision: Option<String>,
    pub project_version: String,
    pub mosaic_version: String,
    pub command: String,
    /// Only outputs still owned by this build appear here.
    pub artifacts: Vec<PathBuf>,
    pub started: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteBuild>,
    /// Derived from storage when loading history, since retention can remove logs.
    #[serde(skip)]
    pub has_log: bool,
}

#[derive(Debug, Clone)]
pub struct ActiveBuild {
    pub kind: BuildAction,
    pub phase: String,
    pub percent: Option<u8>,
    pub command: String,
    pub cancelling: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub origin: String,
    pub message: String,
    pub explanation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildSettings {
    pub source: bool,
    pub image: String,
    pub jobs: Option<usize>,
    /// Number of most recent logs to retain. History metadata remains available.
    pub log_limit: usize,
    pub servers: Vec<String>,
    pub mirrors: mosaic_build::BuildMirrors,
}

impl Default for BuildSettings {
    fn default() -> Self {
        Self {
            source: false,
            image: mosaic_build::DEFAULT_IMAGE.into(),
            jobs: None,
            log_limit: 50,
            servers: Vec::new(),
            mirrors: Default::default(),
        }
    }
}

#[derive(Debug, Default)]
pub struct BuildState {
    pub active: Option<ActiveBuild>,
    pub history: Vec<BuildRecord>,
    pub selected_log: Option<i64>,
    pub log: String,
    pub log_revision: u64,
    pub diagnostics: Vec<Diagnostic>,
    pub settings: BuildSettings,
    pub server: Option<String>,
    pub remote_connection: Option<RemoteConnection>,
    pub remote_transferring: bool,
    pub remote_cancel_error: Option<String>,
    pub(crate) remote_force_after: Option<std::time::Instant>,
}

pub(crate) enum Update {
    Event(u64, BuildEvent),
    Finished(u64, Result<Completion, String>),
    LogLoaded(u64, i64, Result<String, String>),
    RemoteConnection(u64, RemoteConnection),
    RemoteCancellationFailed(u64, String),
    RemoteWatching(u64),
    RemoteDetached(u64),
    RemoteLog(u64, String),
}

pub(crate) struct Completion {
    history: Vec<BuildRecord>,
    log: String,
    id: i64,
}

fn diagnostics(log: &str) -> Vec<Diagnostic> {
    log.lines()
        .filter(|line| line.contains("ERROR:") || line.contains("Error:") || line.contains("error:"))
        .take(100)
        .map(|line| Diagnostic {
            origin: if line.contains("/project/layers/") {
                "Layer"
            } else if line.contains("/project/") {
                "Project"
            } else if line.contains("/workspace/") {
                "Framework"
            } else if line.contains("meta-") {
                "Layer"
            } else {
                "Unknown"
            }
            .into(),
            message: line.to_owned(),
            explanation: line.contains("Nothing PROVIDES").then(|| {
                "BitBake could not find a recipe providing this name. Check the recipe name and whether its layer is enabled.".into()
            }),
        })
        .collect()
}

pub(crate) fn profile_name(profile: Profile) -> &'static str {
    match profile {
        Profile::Dev => "dev",
        Profile::Prod => "prod",
    }
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn command_for(options: &BuildOptions, action: BuildAction) -> String {
    match action {
        BuildAction::CleanSelected | BuildAction::CleanProject => {
            let scope = if action == BuildAction::CleanSelected {
                "selected"
            } else {
                "project"
            };
            let mut command = format!(
                "mosaic project clean {} --scope {scope}",
                quote(&options.project.to_string_lossy())
            );
            if action == BuildAction::CleanSelected {
                command.push_str(&format!(
                    " --profile {}",
                    profile_name(options.selection.profile)
                ));
                if options.source {
                    command.push_str(" --source");
                } else if options.image != mosaic_build::DEFAULT_IMAGE {
                    command.push_str(&format!(" --image {}", quote(&options.image)));
                }
                if let Some(variant) = &options.selection.variant {
                    command.push_str(&format!(" --variant {}", quote(variant)));
                }
                for target in &options.selection.targets {
                    command.push_str(&format!(" --target {}", quote(target)));
                }
            }
            command
        }
        _ => options.command(action.kind(), action == BuildAction::Rebuild),
    }
}

pub(crate) fn artifact_directory(
    root: &Path,
    variant: Option<&str>,
    target: &str,
    profile: &str,
) -> PathBuf {
    let artifacts = root.join("build/artifacts");
    let namespace = match variant {
        Some(name) => artifacts.join("variants").join(name),
        None => artifacts.join("base"),
    };
    namespace.join(target).join(profile)
}

fn artifacts(
    root: &Path,
    selection: &Selection,
    action: BuildAction,
    targets: &[String],
) -> Vec<PathBuf> {
    let variant = selection.variant.as_deref();
    let profile = profile_name(selection.profile);
    let mut paths = Vec::new();
    for target in targets {
        if !matches!(action, BuildAction::Sdk) {
            paths.push(artifact_directory(root, variant, target, profile));
        }
        if matches!(action, BuildAction::Sdk | BuildAction::ImageAndSdk) {
            paths.push(artifact_directory(
                root,
                variant,
                target,
                &format!("{profile}-sdk"),
            ));
        }
    }
    paths
}

fn execute_backend(
    id: i64,
    options: &BuildOptions,
    action: BuildAction,
    token: &CancellationToken,
    emit: &mut dyn FnMut(BuildEvent),
) -> Result<()> {
    let backend = Backend::discover()?.with_build_label(format!("Studio #{id}"));
    match action {
        BuildAction::CleanSelected => backend.clean_selected_with_options(options, token),
        BuildAction::CleanProject => backend.clean_project_with_cancel(&options.project, token),
        BuildAction::Rebuild => backend.rebuild(options, action.kind(), token, emit),
        _ => backend.execute(options, action.kind(), token, emit),
    }
}

impl Core {
    pub fn build_close_confirmation(&self) -> bool {
        self.state.build.active.is_some()
    }

    pub fn preview_build_command(&self, action: BuildAction) -> Option<String> {
        self.build_options()
            .map(|options| match &self.state.build.server {
                Some(host) => remote::describe(host, &options, action),
                None => command_for(&options, action),
            })
    }

    fn build_options(&self) -> Option<BuildOptions> {
        let project = self.state.project.as_ref()?;
        let workspace = &project.workspace;
        let settings = &self.state.build.settings;
        Some(BuildOptions {
            project: project.root.clone(),
            selection: Selection {
                variant: workspace.variant.clone(),
                profile: workspace.profile,
                targets: workspace.targets.clone(),
            },
            jobs: settings.jobs,
            mirrors: settings.mirrors.clone(),
            source: settings.source,
            image: settings.image.clone(),
        })
    }

    pub(crate) fn build_command(&mut self, command: Command) {
        if self.remote_build_command(command) {
            return;
        }
        self.start_build(command, execute_backend);
    }

    fn start_build(
        &mut self,
        command: Command,
        execute: impl FnOnce(
            i64,
            &BuildOptions,
            BuildAction,
            &CancellationToken,
            &mut dyn FnMut(BuildEvent),
        ) -> Result<()>
        + Send
        + 'static,
    ) {
        if !self.availability(command).is_enabled() {
            return;
        }
        if matches!(command, Command::CancelBuild | Command::ForceStopBuild) {
            if let Some(token) = &self.build_token {
                if command == Command::ForceStopBuild {
                    token.force();
                } else {
                    token.cancel();
                }
                if let Some(active) = &mut self.state.build.active {
                    active.cancelling = true;
                    active.phase = "Stopping build".into();
                }
            }
            return;
        }
        let Some(action) = BuildAction::from_command(command) else {
            return;
        };
        let Some(options) = self.build_options() else {
            return;
        };
        let project = self.state.project.as_ref().expect("project");
        let version = project.version.clone();
        let mosaic_version = project.mosaic_version.clone();
        let workspace = project.workspace.clone();
        let workspace_targets = project.targets.clone();
        let settings = self.state.build.settings.clone();
        let store_path = self.store.clone();
        let token = CancellationToken::default();
        self.build_token = Some(token.clone());
        let run = self.state.allocate();
        self.build_run = Some(run);
        let command = command_for(&options, action);
        self.state.build.active = Some(ActiveBuild {
            kind: action,
            phase: "Preparing build".into(),
            percent: None,
            command: command.clone(),
            cancelling: false,
        });
        self.build_log_request = None;
        self.state.build.selected_log = None;
        self.state.build.log.clear();
        self.state.build.log_revision = self.state.build.log_revision.wrapping_add(1);
        self.state.build.diagnostics.clear();
        self.state.busy = true;
        self.state.error = None;

        let updates = self.build_sender.clone();
        let logs = self.build_logs_sender.clone();
        let wake = self.wake.clone();
        let finished = self.build_sender.clone();
        let finished_wake = self.wake.clone();
        let result = self.tasks.run_workflow(
            move || {
                workspace.save(&options.project)?;
                let store = store_path.open()?;
                let targets = if action == BuildAction::CleanProject {
                    workspace_targets
                } else {
                    mosaic_project::open(&options.project, &options.selection)
                        .map(|resolved| resolved.targets)
                        .unwrap_or_else(|_| options.selection.targets.clone())
                };
                let revision = Process::new("git")
                    .args([
                        "-C",
                        &options.project.to_string_lossy(),
                        "rev-parse",
                        "HEAD",
                    ])
                    .output()
                    .ok()
                    .filter(|output| output.status.success())
                    .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                    .filter(|value| !value.is_empty());
                let mut record = BuildRecord {
                    id: 0,
                    action,
                    status: BuildStatus::Running,
                    targets: targets.clone(),
                    profile: profile_name(options.selection.profile).into(),
                    variant: options.selection.variant.clone(),
                    revision,
                    project_version: version,
                    mosaic_version,
                    command: command.clone(),
                    artifacts: Vec::new(),
                    started: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs(),
                    has_log: false,
                    remote: None,
                };
                record.id = store.begin_build(&options.project, &record)?;
                let mut log_error = None;
                let mut writer = match store
                    .log_path(record.id)
                    .and_then(|path| Ok(RetainedLog::create(path)?))
                {
                    Ok(mut writer) => {
                        if let Err(error) = writer.line(&format!("$ {command}")) {
                            log_error = Some(error.to_string());
                        }
                        Some(writer)
                    }
                    Err(error) => {
                        log_error = Some(format!("{error:#}"));
                        None
                    }
                };
                let _ = updates.send(Update::Event(
                    run,
                    BuildEvent::Progress {
                        phase: "Checking build environment".into(),
                        percent: None,
                    },
                ));
                wake();
                let mut emit = |event: BuildEvent| {
                    match &event {
                        BuildEvent::Log { line, .. } => {
                            if let Some(writer) = writer.as_mut()
                                && log_error.is_none()
                                && let Err(error) = writer.line(line)
                            {
                                log_error = Some(error.to_string());
                            }
                            let _ = logs.try_send((run, line.clone()));
                        }
                        _ => {
                            let _ = updates.send(Update::Event(run, event));
                        }
                    }
                    wake();
                };
                let result = execute(record.id, &options, action, &token, &mut emit);
                if let Some(writer) = writer.as_mut() {
                    if let Err(error) = &result {
                        let _ = writer.line(&format!("Error: {error:#}"));
                    }
                    if let Err(error) = writer.flush() {
                        log_error = Some(error.to_string());
                    }
                }
                record.status = if result.is_ok() {
                    BuildStatus::Success
                } else if token.is_cancelled() {
                    BuildStatus::Cancelled
                } else {
                    BuildStatus::Failed
                };
                if record.status == BuildStatus::Success
                    && !matches!(
                        action,
                        BuildAction::CleanSelected | BuildAction::CleanProject
                    )
                {
                    record.artifacts =
                        artifacts(&options.project, &options.selection, action, &targets);
                }
                store.finish_build(&options.project, &record)?;
                // Retention is best effort once the build and ownership are recorded.
                let retention_error = store.prune_logs(settings.log_limit).err();
                Ok(Completion {
                    history: store.build_history(&options.project)?,
                    log: match log_error {
                        Some(error) => format!("Build log could not be retained: {error}"),
                        None => {
                            let mut log = store
                                .read_log(record.id)
                                .unwrap_or_else(|error| format!("Reading build log: {error:#}"));
                            if let Some(error) = retention_error {
                                log.push_str(&format!(
                                    "\nLog retention could not be applied: {error:#}\n"
                                ));
                            }
                            log
                        }
                    },
                    id: record.id,
                })
            },
            move |result| {
                let result = result.map_err(|error| format!("{error:#}"));
                let _ = finished.send(Update::Finished(run, result));
                finished_wake();
            },
        );
        if let Err(error) = result {
            self.finish_build(run, Err(format!("{error:#}")));
        }
    }

    pub(crate) fn apply_build_update(&mut self, update: Update) {
        match update {
            Update::Event(run, event) if self.build_run == Some(run) => {
                if let Some(active) = &mut self.state.build.active
                    && !active.cancelling
                {
                    match event {
                        BuildEvent::Progress { phase, percent } => {
                            active.phase = phase;
                            active.percent = percent;
                        }
                        BuildEvent::Preparing { .. } => active.phase = "Preparing build".into(),
                        _ => {}
                    }
                }
            }
            Update::Finished(run, result) => self.finish_build(run, result),
            Update::RemoteConnection(run, connection) if self.build_run == Some(run) => {
                if matches!(connection, RemoteConnection::Disconnected(_))
                    && let Some(active) = &mut self.state.build.active
                {
                    active.percent = None;
                }
                self.state.build.remote_connection = Some(connection);
            }
            Update::RemoteCancellationFailed(run, error) if self.build_run == Some(run) => {
                if let Some(active) = &mut self.state.build.active {
                    active.cancelling = false;
                }
                self.state.build.remote_cancel_error = Some(error);
            }
            Update::RemoteWatching(run) if self.build_run == Some(run) => {
                self.state.build.remote_transferring = false;
            }
            Update::RemoteDetached(run) if self.build_run == Some(run) => {
                self.finish_build(run, Err("Remote job detached".into()));
                self.state.error = None;
            }
            Update::RemoteLog(run, log) if self.build_run == Some(run) => {
                self.state.build.diagnostics = diagnostics(&log);
                self.state.build.log = log;
                self.state.build.log_revision = self.state.build.log_revision.wrapping_add(1);
            }
            Update::LogLoaded(request, id, result) if self.build_log_request == Some(request) => {
                self.build_log_request = None;
                match result {
                    Ok(log) => {
                        self.state.build.selected_log = Some(id);
                        self.state.build.diagnostics = diagnostics(&log);
                        self.state.build.log = log;
                        self.state.build.log_revision =
                            self.state.build.log_revision.wrapping_add(1);
                    }
                    Err(error) => self.state.error = Some(error),
                }
            }
            _ => {}
        }
    }

    fn finish_build(&mut self, run: u64, result: Result<Completion, String>) {
        if self.build_run != Some(run) {
            return;
        }
        self.build_run = None;
        self.build_token = None;
        self.remote_control = None;
        self.state.build.remote_connection = None;
        self.state.build.remote_transferring = false;
        self.state.build.remote_cancel_error = None;
        self.state.build.remote_force_after = None;
        self.state.build.active = None;
        self.state.busy = false;
        match result {
            Ok(completion) => {
                self.state.build.history = completion.history;
                self.state.build.selected_log = Some(completion.id);
                self.state.build.diagnostics = diagnostics(&completion.log);
                self.state.build.log = completion.log;
                self.state.build.log_revision = self.state.build.log_revision.wrapping_add(1);
            }
            Err(error) => self.state.error = Some(error),
        }
    }

    pub(crate) fn apply_build_log(&mut self, run: u64, line: String) {
        if self.build_run == Some(run) {
            self.state.build.log.push_str(&line);
            self.state.build.log.push('\n');
            compact(&mut self.state.build.log);
            self.state.build.log_revision = self.state.build.log_revision.wrapping_add(1);
        }
    }

    pub fn open_build_log(&mut self, id: i64) {
        if self.state.busy
            || !self
                .state
                .build
                .history
                .iter()
                .any(|record| record.id == id && record.has_log)
        {
            return;
        }
        let request = self.state.allocate();
        self.build_log_request = Some(request);
        let store = self.store.clone();
        let sender = self.build_sender.clone();
        let wake = self.wake.clone();
        let result = self.tasks.run_workflow(
            move || store.open()?.read_log(id),
            move |result| {
                let _ = sender.send(Update::LogLoaded(
                    request,
                    id,
                    result.map_err(|error| format!("{error:#}")),
                ));
                wake();
            },
        );
        if let Err(error) = result {
            self.build_log_request = None;
            self.state.error = Some(format!("{error:#}"));
        }
    }

    pub(crate) fn clear_build_logs(&mut self) {
        let project = self
            .state
            .project
            .as_ref()
            .expect("an open project")
            .root
            .clone();
        self.build_log_request = None;
        self.run_workflow(move |path| {
            let store = path.open()?;
            let mut history = store.build_history(&project)?;
            let error = store.clear_build_logs(&mut history);
            Ok(crate::workflows::Outcome::BuildLogsCleared { history, error })
        });
    }

    pub fn set_build_settings(&mut self, mut settings: BuildSettings) {
        if self.state.busy || self.state.stopping {
            return;
        }
        if settings.jobs == Some(0) || settings.image.trim().is_empty() || settings.log_limit == 0 {
            self.state.error = Some("Build settings require a builder image, positive jobs and at least one retained log".into());
            return;
        }
        settings.servers = settings
            .servers
            .into_iter()
            .map(|host| host.trim().to_owned())
            .filter(|host| !host.is_empty())
            .collect();
        settings.servers.sort();
        settings.servers.dedup();
        for host in &settings.servers {
            if let Err(error) = mosaic_build::remote::RemoteClient::new(host) {
                self.state.error = Some(format!("{error:#}"));
                return;
            }
        }
        for mirrors in [&mut settings.mirrors.sstate, &mut settings.mirrors.sources] {
            mirrors.retain_mut(|url| {
                *url = url.trim().to_owned();
                !url.is_empty()
            });
        }
        settings.mirrors.hash_server_upstream = settings
            .mirrors
            .hash_server_upstream
            .take()
            .map(|server| server.trim().to_owned())
            .filter(|server| !server.is_empty());
        if let Err(error) = settings.mirrors.validate() {
            self.state.error = Some(error.to_string());
            return;
        }
        self.run_workflow(move |path| {
            path.open()?.save_build_settings(&settings)?;
            Ok(crate::workflows::Outcome::BuildSettings(settings))
        });
    }

    pub(crate) fn load_build_history(&mut self, history: Vec<BuildRecord>) {
        self.state.build.history = history;
        self.state.build.active = None;
        self.state.build.selected_log = None;
        self.state.build.log.clear();
        self.state.build.log_revision = self.state.build.log_revision.wrapping_add(1);
        self.state.build.diagnostics.clear();
    }
}

#[cfg(test)]
mod tests;
