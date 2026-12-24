//! Build commands, progress, and retained diagnostics.

use crate::{Command, Core};
use anyhow::Result;
use mosaic_build::{Backend, BuildEvent, BuildOptions, CancellationToken};
use mosaic_project::{Profile, Selection};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::Command as Process,
};

pub use mosaic_build::BuildKind;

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
}

impl Default for BuildSettings {
    fn default() -> Self {
        Self {
            source: false,
            image: mosaic_build::DEFAULT_IMAGE.into(),
            jobs: None,
            log_limit: 50,
        }
    }
}

#[derive(Debug, Default)]
pub struct BuildState {
    pub active: Option<ActiveBuild>,
    pub history: Vec<BuildRecord>,
    pub selected_log: Option<i64>,
    pub log: String,
    pub diagnostics: Vec<Diagnostic>,
    pub settings: BuildSettings,
}

pub(crate) enum Update {
    Event(u64, BuildEvent),
    Finished(u64, Result<Completion, String>),
    LogLoaded(u64, i64, Result<String, String>),
}

pub(crate) struct Completion {
    history: Vec<BuildRecord>,
    log: String,
    id: i64,
}

const MAX_LOG_BYTES: usize = 8 * 1024 * 1024;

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

fn profile_name(profile: Profile) -> &'static str {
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

fn artifacts(
    root: &Path,
    selection: &Selection,
    action: BuildAction,
    targets: &[String],
) -> Vec<PathBuf> {
    let namespace = match &selection.variant {
        Some(name) => PathBuf::from("build/artifacts/variants").join(name),
        None => PathBuf::from("build/artifacts/base"),
    };
    let profile = profile_name(selection.profile);
    let mut paths = Vec::new();
    for target in targets {
        if !matches!(action, BuildAction::Sdk) {
            paths.push(root.join(&namespace).join(target).join(profile));
        }
        if matches!(action, BuildAction::Sdk | BuildAction::ImageAndSdk) {
            paths.push(
                root.join(&namespace)
                    .join(target)
                    .join(format!("{profile}-sdk")),
            );
        }
    }
    paths
}

fn execute_backend(
    options: &BuildOptions,
    action: BuildAction,
    token: &CancellationToken,
    emit: &mut dyn FnMut(BuildEvent),
) -> Result<()> {
    let backend = Backend::discover()?;
    match action {
        BuildAction::CleanSelected => {
            backend.clean_selected_with_cancel(&options.project, &options.selection, token)
        }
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
            .map(|options| command_for(&options, action))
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
            source: settings.source,
            image: settings.image.clone(),
        })
    }

    pub(crate) fn build_command(&mut self, command: Command) {
        self.start_build(command, execute_backend);
    }

    fn start_build(
        &mut self,
        command: Command,
        execute: impl FnOnce(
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
                };
                record.id = store.begin_build(&options.project, &record)?;
                let mut log_error = None;
                let mut writer = match store
                    .log_path(record.id)
                    .and_then(|path| Ok(BufWriter::new(fs::File::create(path)?)))
                {
                    Ok(mut writer) => {
                        if let Err(error) = writeln!(writer, "$ {command}") {
                            log_error = Some(error.to_string());
                        }
                        Some(writer)
                    }
                    Err(error) => {
                        log_error = Some(format!("{error:#}"));
                        None
                    }
                };
                let mut bytes = command.len() + 3;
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
                            if bytes < MAX_LOG_BYTES {
                                if let Some(writer) = writer.as_mut()
                                    && let Err(error) = writeln!(writer, "{line}")
                                {
                                    log_error = Some(error.to_string());
                                }
                                bytes += line.len() + 1;
                                if bytes >= MAX_LOG_BYTES
                                    && let Some(writer) = writer.as_mut()
                                {
                                    let _ =
                                        writeln!(writer, "[Log truncated at the retention limit]");
                                }
                            }
                            let _ = logs.try_send((run, line.clone()));
                        }
                        _ => {
                            let _ = updates.send(Update::Event(run, event));
                        }
                    }
                    wake();
                };
                let result = execute(&options, action, &token, &mut emit);
                if let Some(writer) = writer.as_mut() {
                    if let Err(error) = &result {
                        let _ = writeln!(writer, "Error: {error:#}");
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
            Update::LogLoaded(request, id, result) if self.build_log_request == Some(request) => {
                self.build_log_request = None;
                match result {
                    Ok(log) => {
                        self.state.build.selected_log = Some(id);
                        self.state.build.diagnostics = diagnostics(&log);
                        self.state.build.log = log;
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
        self.state.build.active = None;
        self.state.busy = false;
        match result {
            Ok(completion) => {
                self.state.build.history = completion.history;
                self.state.build.selected_log = Some(completion.id);
                self.state.build.diagnostics = diagnostics(&completion.log);
                self.state.build.log = completion.log;
            }
            Err(error) => self.state.error = Some(error),
        }
    }

    pub(crate) fn apply_build_log(&mut self, run: u64, line: String) {
        if self.build_run == Some(run) && self.state.build.log.len() < MAX_LOG_BYTES {
            self.state.build.log.push_str(&line);
            self.state.build.log.push('\n');
        }
    }

    pub fn open_build_log(&mut self, id: i64) {
        if self.state.busy
            || !self
                .state
                .build
                .history
                .iter()
                .any(|record| record.id == id)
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

    pub fn set_build_settings(&mut self, settings: BuildSettings) {
        if self.state.busy || self.state.stopping {
            return;
        }
        if settings.jobs == Some(0) || settings.image.trim().is_empty() || settings.log_limit == 0 {
            self.state.error = Some("Build settings require a builder image, positive jobs and at least one retained log".into());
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
        self.state.build.diagnostics.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_explain_missing_providers_and_keep_original() {
        let found = diagnostics("note: processing\nERROR: Nothing PROVIDES 'widget'\n");
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("Nothing PROVIDES"));
        assert!(found[0].explanation.is_some());
        assert_eq!(found[0].origin, "Unknown");
    }

    #[test]
    fn outputs_are_scoped_by_variant_profile_and_kind() {
        let selection = Selection {
            variant: Some("small".into()),
            profile: Profile::Prod,
            targets: vec![],
        };
        let paths = artifacts(
            Path::new("/project"),
            &selection,
            BuildAction::ImageAndSdk,
            &["qemu".into()],
        );
        assert_eq!(
            paths,
            [
                PathBuf::from("/project/build/artifacts/variants/small/qemu/prod"),
                PathBuf::from("/project/build/artifacts/variants/small/qemu/prod-sdk"),
            ]
        );
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use crate::Template;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    fn settle(core: &mut Core) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            core.drain();
            if !core.state.busy {
                return;
            }
            assert!(Instant::now() < deadline, "worker did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn successful(
        options: &BuildOptions,
        action: BuildAction,
        _: &CancellationToken,
        emit: &mut dyn FnMut(BuildEvent),
    ) -> Result<()> {
        emit(BuildEvent::Progress {
            phase: "Building".into(),
            percent: Some(50),
        });
        emit(BuildEvent::Log {
            line: "Build complete".into(),
            stderr: false,
        });
        let targets = vec!["qemu".to_owned()];
        for path in artifacts(&options.project, &options.selection, action, &targets) {
            fs::create_dir_all(&path)?;
            fs::write(path.join("output"), "complete")?;
        }
        Ok(())
    }

    #[test]
    fn simulated_builds_reopen_with_owned_outputs_and_retained_logs() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        let db = temp.path().join("studio.sqlite");
        let mut core = Core::with_store_path(db.clone(), || {}).unwrap();
        settle(&mut core);
        core.create_project(root.clone(), "Example".into(), Template::HelloWorld);
        settle(&mut core);
        core.set_build_settings(BuildSettings {
            log_limit: 3,
            ..Default::default()
        });
        settle(&mut core);

        core.start_build(Command::BuildImage, successful);
        settle(&mut core);
        let first = core.state.build.history[0].id;
        assert_eq!(core.state.build.history[0].status, BuildStatus::Success);
        assert_eq!(core.state.build.history[0].artifacts.len(), 1);

        core.start_build(Command::BuildImage, successful);
        settle(&mut core);
        let second = core.state.build.history[0].id;
        assert!(core.state.build.history[1].artifacts.is_empty());

        core.start_build(Command::BuildImage, |_, _, _, emit| {
            emit(BuildEvent::Log {
                line: "ERROR: Nothing PROVIDES 'missing'".into(),
                stderr: true,
            });
            anyhow::bail!("build failed")
        });
        settle(&mut core);
        assert_eq!(core.state.build.history[0].status, BuildStatus::Failed);
        assert!(core.state.build.diagnostics[0].explanation.is_some());
        assert_eq!(core.state.build.history[1].id, second);
        assert_eq!(core.state.build.history[1].artifacts.len(), 1);

        let (started, started_rx) = mpsc::channel();
        core.start_build(Command::BuildImage, move |_, _, token, _| {
            started.send(()).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !token.is_cancelled() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            anyhow::bail!("cancelled")
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(core.build_close_confirmation());
        assert!(!core.request_shutdown());
        assert!(!core.availability(Command::BuildImage).is_enabled());
        assert!(!core.availability(Command::SaveFile).is_enabled());
        core.execute(Command::CancelBuild);
        assert!(core.state.build.active.as_ref().unwrap().cancelling);
        settle(&mut core);
        assert_eq!(core.state.build.history[0].status, BuildStatus::Cancelled);
        assert!(
            core.state
                .build
                .history
                .iter()
                .find(|record| record.id == second)
                .unwrap()
                .artifacts[0]
                .join("output")
                .is_file()
        );
        assert!(!core.request_shutdown());
        settle(&mut core);
        assert!(core.request_shutdown());
        drop(core);

        let mut reopened = Core::with_store_path(db, || {}).unwrap();
        settle(&mut reopened);
        reopened.open_recent(root.join("mosaic-project.json"));
        settle(&mut reopened);
        assert_eq!(reopened.state.build.history.len(), 4);
        assert_eq!(reopened.state.build.settings.log_limit, 3);
        assert!(
            reopened
                .state
                .build
                .history
                .iter()
                .find(|record| record.id == first)
                .unwrap()
                .artifacts
                .is_empty()
        );
        reopened.open_build_log(second);
        let deadline = Instant::now() + Duration::from_secs(5);
        while reopened.state.build.selected_log != Some(second) {
            reopened.drain();
            assert!(Instant::now() < deadline, "log was not loaded");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(reopened.state.build.log.contains("Build complete"));
        assert!(reopened.store.open().unwrap().read_log(first).is_err());
    }

    #[test]
    fn publication_wins_late_cancellation() {
        let temp = tempfile::tempdir().unwrap();
        let mut core = Core::with_store_path(temp.path().join("studio.sqlite"), || {}).unwrap();
        settle(&mut core);
        core.create_project(
            temp.path().join("project"),
            "Example".into(),
            Template::HelloWorld,
        );
        settle(&mut core);
        core.start_build(Command::BuildImage, |options, action, token, emit| {
            successful(options, action, token, emit)?;
            token.cancel();
            Ok(())
        });
        settle(&mut core);
        assert_eq!(core.state.build.history[0].status, BuildStatus::Success);
        assert_eq!(core.state.build.history[0].artifacts.len(), 1);
    }
}
