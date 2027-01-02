//! UI-independent Studio commands, projects, and background tasks.
mod artifact_job;
pub use artifact_job::ArtifactJob;
pub mod analysis;
mod build;
mod configuration;
pub mod device;
pub mod discovery;
mod explorer;
pub mod flash;
pub mod flash_jobs;
mod git_status;
mod layers;
mod qemu;
pub mod sbom;
mod state;
pub mod storage;
mod tasks;
pub mod terminal;
mod workflows;
pub mod workspace;

pub use build::{
    ActiveBuild, BuildAction, BuildKind, BuildRecord, BuildSettings, BuildState, BuildStatus,
    Diagnostic, RemoteBuild, RemoteConnection,
};
pub use configuration::{ConfigurationChange, GitBundleJob};
pub use layers::{
    CancellationToken, Candidate, Catalog, LayerRequest, ManagedSource, Plan, bundled_url,
};
pub use mosaic_project::operations::{
    BundleTemplate, GitBundleImport, GitBundleSource, ServiceTemplate, custom_layer_path,
};
pub use state::{Availability, Command, Effect, State, TaskId, TaskStatus, ValidationResult};

pub use explorer::{
    Bundle, BundleSource, EntryKind, ExplorerEntry, ExplorerView, FileChange, ProjectFiles,
    is_finder_metadata,
};
pub use git_status::GitStatus;
pub use mosaic_project::{Profile, Selection, Template};
pub use qemu::QemuState;
pub use storage::{RecentProject, Shortcut, Theme};
pub use workflows::ProjectSession;
pub use workspace::Workspace;

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, mpsc as blocking_channel},
};
use storage::Preferences;
use tokio::sync::mpsc;
use workflows::{Event as WorkflowEvent, Outcome, StorePath};

enum OpenAction {
    Open,
    Create(PathBuf, String, Template),
    Upgrade(String),
}

/// Owns the Studio state and its background worker.
pub struct Core {
    state: State,
    tasks: tasks::Tasks,
    store: StorePath,
    wake: Arc<dyn Fn() + Send + Sync>,
    workflow_events: mpsc::UnboundedReceiver<WorkflowEvent>,
    workflow_sender: mpsc::UnboundedSender<WorkflowEvent>,
    open_picker: Option<(u64, Option<PathBuf>)>,
    upgrade_relocated_from: Option<PathBuf>,
    shutdown_ready: bool,
    closing_project: bool,
    system_dark: bool,
    configuration_undo: Vec<mosaic_project::operations::Undo>,
    configuration_redo: Vec<mosaic_project::operations::Undo>,
    configuration_archive: Vec<mosaic_project::operations::Undo>,
    configuration_direction: Option<bool>,
    layer_validation: Option<mosaic_build::CancellationToken>,
    build_sender: blocking_channel::Sender<build::Update>,
    build_events: blocking_channel::Receiver<build::Update>,
    build_logs_sender: blocking_channel::SyncSender<(u64, String)>,
    build_logs: blocking_channel::Receiver<(u64, String)>,
    remote_control: Option<blocking_channel::Sender<build::RemoteControl>>,
    build_token: Option<mosaic_build::CancellationToken>,
    build_run: Option<u64>,
    build_log_request: Option<u64>,
    qemu_job: Option<qemu::QemuJob>,
}

impl Core {
    /// The callback requests a host repaint when a worker publishes an event.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> anyhow::Result<Self> {
        Self::with_store(StorePath::Default, wake)
    }

    /// Use an explicit SQLite file for an isolated Studio instance.
    pub fn with_store_path(
        path: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        Self::with_store(StorePath::Explicit(path), wake)
    }

    fn with_store(
        store: StorePath,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let task_wake = wake.clone();
        let (workflow_sender, workflow_events) = mpsc::unbounded_channel();
        let (build_sender, build_events) = blocking_channel::channel();
        let (build_logs_sender, build_logs) = blocking_channel::sync_channel(256);
        let mut core = Self {
            state: State::default(),
            tasks: tasks::Tasks::new(move || task_wake())?,
            store,
            wake,
            workflow_events,
            workflow_sender,
            open_picker: None,
            upgrade_relocated_from: None,
            shutdown_ready: false,
            closing_project: false,
            system_dark: false,
            configuration_undo: Vec::new(),
            configuration_redo: Vec::new(),
            configuration_archive: Vec::new(),
            configuration_direction: None,
            layer_validation: None,
            build_sender,
            build_events,
            build_logs_sender,
            build_logs,
            build_token: None,
            remote_control: None,
            build_run: None,
            build_log_request: None,
            qemu_job: None,
        };
        core.run_workflow(|path| {
            let store = path.open()?;
            let (overrides, shortcut_warning) = match store.shortcut_overrides() {
                Ok(overrides) => (overrides, None),
                Err(error) => (
                    BTreeMap::new(),
                    Some(format!("Could not load keyboard shortcuts: {error:#}. Reset Preferences to restore defaults.")),
                ),
            };
            Ok(Outcome::Loaded(
                store.preferences()?,
                store.recents()?,
                store.build_settings()?,
                overrides,
                shortcut_warning,
            ))
        });
        Ok(core)
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn availability(&self, command: Command) -> Availability {
        self.state.availability(command)
    }

    /// Launch QEMU offline by default, or forward a loopback TCP port to guest SSH.
    pub fn launch_qemu_with_ssh(&mut self, port: Option<u16>) -> Option<Effect> {
        if !self.availability(Command::LaunchQemu).is_enabled() {
            return None;
        }
        let project = self.state.project.as_ref().expect("an open project");
        if port == Some(0) {
            self.state.error = Some("Choose a host SSH port between 1 and 65535".into());
            return None;
        }
        if port.is_some() && project.workspace.profile != Profile::Dev {
            self.state.error = Some("SSH forwarding requires a development image".into());
            return None;
        }
        self.state.qemu = match qemu::QemuJob::start(project, port, self.wake.clone()) {
            Ok(job) => {
                self.qemu_job = Some(job);
                QemuState::Starting
            }
            Err(error) => QemuState::Failed(format!("{error:#}")),
        };
        Some(Effect::Devices)
    }

    /// Rechecks availability before changing state or returning a host effect.
    pub fn execute(&mut self, command: Command) -> Option<Effect> {
        if !self.availability(command).is_enabled() {
            return None;
        }
        match command {
            Command::Cancel => {
                if let Some(job) = &self.state.git_bundle {
                    job.cancel();
                    None
                } else {
                    self.tasks.cancel();
                    self.state.execute(command)
                }
            }
            Command::ValidateProject if self.state.project.is_some() => {
                self.validate_current_project();
                None
            }
            Command::BuildImage
            | Command::BuildSdk
            | Command::BuildImageAndSdk
            | Command::CleanSelected
            | Command::CleanProject
            | Command::RebuildProject
            | Command::CancelBuild
            | Command::ForceStopBuild => {
                self.build_command(command);
                None
            }
            Command::LaunchQemu => self.launch_qemu_with_ssh(None),
            Command::OpenProject => Some(self.pick_open(None)),
            Command::CloseProject => {
                self.close_project();
                None
            }
            Command::ToggleTheme => {
                self.set_theme(match self.state.theme {
                    Theme::System if self.system_dark => Theme::Light,
                    Theme::System | Theme::Light => Theme::Dark,
                    Theme::Dark => Theme::Light,
                });
                None
            }
            Command::ResetPreferences => {
                self.run_workflow(|path| {
                    let store = path.open()?;
                    store.reset_preferences()?;
                    Ok(Outcome::PreferencesReset(store.preferences()?))
                });
                None
            }
            Command::ClearRecents => {
                self.run_workflow(|path| {
                    let store = path.open()?;
                    store.clear_recents()?;
                    Ok(Outcome::Recents(store.recents()?))
                });
                None
            }
            Command::ClearBuildLogs => {
                self.clear_build_logs();
                None
            }
            _ => self.state.execute(command),
        }
    }

    /// Complete a picker request with the selected project JSON file, or None on dismissal.
    pub fn project_picked(&mut self, request: u64, path: Option<PathBuf>) {
        if self
            .open_picker
            .as_ref()
            .is_some_and(|(id, _)| *id == request)
        {
            let (_, replaced) = self.open_picker.take().expect("pending open picker");
            self.state.busy = false;
            if let Some(path) = path {
                self.open_project(path, replaced, OpenAction::Open);
            }
            return;
        }
        let Some(id) = self.state.picked(request, path.is_some()) else {
            return;
        };
        let path = path.expect("selected path");
        self.upgrade_relocated_from = None;
        if let Err(error) = self
            .tasks
            .validate(id, path.clone(), Selection::default(), false)
        {
            self.state
                .finish(id, ValidationResult::Failed { path, error });
        }
    }

    /// Apply at most one bounded batch of worker events. Returns the number consumed.
    pub fn drain(&mut self) -> usize {
        let mut count = 0;
        for _ in 0..256 {
            let Ok((run, line)) = self.build_logs.try_recv() else {
                break;
            };
            self.apply_build_log(run, line);
            count += 1;
        }
        for _ in 0..32 {
            let Ok(update) = self.build_events.try_recv() else {
                break;
            };
            self.apply_build_update(update);
            count += 1;
        }
        let task_start = count;
        while count - task_start < tasks::DRAIN_LIMIT - 1 {
            let Some(event) = self.tasks.next_event() else {
                break;
            };
            count += 1;
            match event {
                tasks::Event::Progress(id, message) => self.state.progress(id, message),
                tasks::Event::Finished(id, result) => self.state.finish(id, result),
            }
        }
        for _ in 0..32 {
            let Ok(event) = self.workflow_events.try_recv() else {
                break;
            };
            count += 1;
            match event {
                WorkflowEvent::GitBundleProgress(progress) => {
                    if let Some(job) = &mut self.state.git_bundle {
                        job.progress = progress;
                    }
                }
                WorkflowEvent::Finished(result) => self.apply_workflow(*result),
            }
        }
        while let Some(event) = self.qemu_job.as_ref().and_then(qemu::QemuJob::next_event) {
            if !event.is_active() {
                self.qemu_job = None;
            }
            self.state.qemu = event;
            count += 1;
        }
        if self.state.stopping && !self.state.busy {
            if self.state.project.is_some() {
                self.close_project();
            } else if self.qemu_job.is_none() {
                self.shutdown_ready = true;
            }
        }
        count
    }

    /// Invalidate outstanding validation and picker requests.
    pub fn replace_session(&mut self) {
        if self.state.build.active.is_some() {
            return;
        }
        self.build_log_request = None;
        self.upgrade_relocated_from = None;
        self.tasks.cancel();
        if let Some(cancel) = &self.layer_validation {
            cancel.cancel();
        }
        if let Some(job) = &self.state.git_bundle {
            job.cancel();
        }
        self.stop_qemu();
        self.state.replace_session();
        if self.open_picker.take().is_some() {
            self.state.busy = false;
        }
    }

    /// Release the runtime after graceful shutdown. Safe to call more than once.
    pub fn shutdown(&mut self) {
        self.replace_session();
        self.state.stopping = true;
        if let Some(job) = self.qemu_job.take() {
            job.shutdown();
        }
        self.tasks.shutdown();
    }

    /// Starts graceful application shutdown. A subsequent drain completes the save.
    pub fn request_shutdown(&mut self) -> bool {
        if self.state.build.active.is_some() {
            // The host must confirm cancellation before requesting shutdown.
            return false;
        }
        if self.state.stopping {
            return self.shutdown_ready;
        }
        self.state.stopping = true;
        self.replace_session();
        if !self.state.busy {
            if self.state.project.is_some() {
                self.close_project();
            } else if self.qemu_job.is_none() {
                self.shutdown_ready = true;
            }
        }
        self.shutdown_ready
    }

    pub fn create_project(&mut self, root: PathBuf, name: String, template: Template) {
        if self.availability(Command::NewProject).is_enabled() {
            self.open_project(
                root.join("mosaic-project.json"),
                None,
                OpenAction::Create(root, name, template),
            );
        }
    }

    pub fn open_recent(&mut self, path: PathBuf) {
        if self.availability(Command::OpenProject).is_enabled() {
            self.open_project(path, None, OpenAction::Open);
        }
    }

    /// Upgrade the current candidate and open it after explicit confirmation.
    pub fn upgrade_project(&mut self, path: PathBuf, expected_release: String) {
        if self.availability(Command::OpenProject).is_enabled()
            && matches!(
                &self.state.result,
                Some(ValidationResult::UpgradeAvailable { path: candidate, mismatch })
                    if candidate == &path && mismatch.required == expected_release
            )
        {
            let relocated_from = self.upgrade_relocated_from.take();
            self.open_project(path, relocated_from, OpenAction::Upgrade(expected_release));
        }
    }

    /// Remove one recent entry while leaving the project on disk.
    pub fn remove_recent(&mut self, path: PathBuf) {
        if self.availability(Command::OpenProject).is_enabled() {
            self.run_workflow(move |path_to_store| {
                let store = path_to_store.open()?;
                store.remove_recent(&path)?;
                Ok(Outcome::Recents(store.recents()?))
            });
        }
    }

    pub fn locate_recent(&mut self, path: PathBuf) -> Option<Effect> {
        self.availability(Command::OpenProject)
            .is_enabled()
            .then(|| self.pick_open(Some(path)))
    }

    pub fn workspace_mut(&mut self) -> Option<&mut Workspace> {
        if self.state.busy || self.state.stopping {
            return None;
        }
        self.state
            .project
            .as_mut()
            .map(|project| &mut project.workspace)
    }

    pub fn read_directory(
        &self,
        path: PathBuf,
        framework: bool,
    ) -> blocking_channel::Receiver<Result<Vec<ExplorerEntry>, String>> {
        self.run_file_task(move |files| files.directory(&path, framework))
    }

    /// Request project-relative Git statuses, including containing directories, on the worker.
    pub fn git_status(
        &self,
    ) -> blocking_channel::Receiver<Result<HashMap<PathBuf, GitStatus>, String>> {
        self.run_file_task(|files| Ok(git_status::snapshot(files.root())))
    }

    /// Run project file I/O on Studio's bounded worker and repaint on completion.
    pub fn run_file_task<T: Send + 'static>(
        &self,
        read: impl FnOnce(ProjectFiles) -> anyhow::Result<T> + Send + 'static,
    ) -> blocking_channel::Receiver<Result<T, String>> {
        let (send, receive) = blocking_channel::channel();
        let sender = send.clone();
        let wake = self.wake.clone();
        let started = self.state.project.as_ref().map_or_else(
            || Err(anyhow::anyhow!("No project is open")),
            |project| {
                let files = project.file_policy().clone();
                self.tasks.run_workflow(
                    move || read(files),
                    move |result| {
                        let _ = send.send(result.map_err(|error| format!("{error:#}")));
                        wake();
                    },
                )
            },
        );
        if let Err(error) = started {
            let _ = sender.send(Err(format!("{error:#}")));
        }
        receive
    }

    pub fn change_file(&mut self, change: FileChange) {
        if self.state.busy || self.state.stopping {
            return;
        }
        if let Some(project) = &self.state.project {
            let files = project.file_policy().clone();
            let tabs = project.workspace.tabs.clone();
            self.run_workflow(move |_| {
                files.change(change, &tabs)?;
                Ok(Outcome::FilesChanged)
            });
        }
    }

    pub fn dismiss_error(&mut self) {
        self.state.error = None;
    }

    /// Supply the host appearance for toggling away from the System preference.
    pub fn set_system_dark(&mut self, dark: bool) {
        self.system_dark = dark;
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.set_preferences(Preferences {
            theme,
            advanced: self.state.advanced,
        });
    }

    pub fn set_advanced(&mut self, advanced: bool) {
        self.set_preferences(Preferences {
            theme: self.state.theme,
            advanced,
        });
    }

    /// Persist the complete shortcut map on the worker. Completion and errors
    /// are reflected in state after the next drain.
    pub fn set_shortcut_overrides(
        &mut self,
        overrides: BTreeMap<String, Vec<Shortcut>>,
    ) -> Result<(), String> {
        if self.state.busy || self.state.stopping {
            return Err("Studio is busy".into());
        }
        let expected = self.state.shortcut_overrides.clone();
        self.run_workflow(move |path| {
            let mut store = path.open()?;
            match store.save_shortcut_overrides(&expected, &overrides)? {
                Some(current) => Ok(Outcome::ShortcutConflict(current)),
                None => Ok(Outcome::ShortcutOverrides(overrides)),
            }
        });
        Ok(())
    }

    fn set_preferences(&mut self, preferences: Preferences) {
        if self.state.busy || self.state.stopping {
            return;
        }
        self.run_workflow(move |path| {
            path.open()?.save_preferences(&preferences)?;
            Ok(Outcome::Preferences(preferences))
        });
    }

    fn pick_open(&mut self, replaced: Option<PathBuf>) -> Effect {
        let request = self.state.allocate();
        self.open_picker = Some((request, replaced));
        self.state.busy = true;
        Effect::PickProject { request }
    }

    fn validate_current_project(&mut self) {
        let project = self.state.project.as_ref().expect("project");
        let path = project.root.join("mosaic-project.json");
        let selection = Selection {
            variant: project.workspace.variant.clone(),
            targets: project.workspace.targets.clone(),
            profile: project.workspace.profile,
        };
        let id = self.state.start_validation();
        if let Err(error) = self.tasks.validate(
            id,
            path.clone(),
            selection,
            self.state.build.server.is_some(),
        ) {
            self.state
                .finish(id, ValidationResult::Failed { path, error });
        }
    }

    fn open_project(&mut self, path: PathBuf, replaced: Option<PathBuf>, action: OpenAction) {
        self.upgrade_relocated_from = None;
        if matches!(
            self.state.result,
            Some(ValidationResult::UpgradeAvailable { .. })
        ) {
            self.state.result = None;
        }
        self.run_workflow(move |store| {
            let opened = match action {
                OpenAction::Open => workflows::open_project(&path),
                OpenAction::Create(root, name, template) => {
                    mosaic_project::create(&root, Some(&name), template)?;
                    workflows::open_project(&path)
                }
                OpenAction::Upgrade(expected_release) => {
                    workflows::upgrade_project(&path, &expected_release)
                }
            };
            let (project, warning) = match opened {
                Ok(project) => project,
                Err(error) => {
                    let recents = store.open().and_then(|store| store.recents()).ok();
                    return Ok(Outcome::OpenFailed {
                        result: ValidationResult::from_error(path, error),
                        recents,
                        replaced,
                    });
                }
            };
            let recent = RecentProject {
                name: project.name.clone(),
                path: project.root.join("mosaic-project.json"),
                available: true,
            };
            let recents: anyhow::Result<_> = (|| {
                let store = store.open()?;
                store.record_open(&recent, replaced.as_deref())?;
                store.recents()
            })();
            let (warning, recents) = match recents {
                Ok(recents) => (warning, Some(recents)),
                Err(error) => {
                    let message = format!("Updating recent projects: {error:#}");
                    (
                        Some(warning.map_or_else(
                            || message.clone(),
                            |warning| format!("{warning}\n{message}"),
                        )),
                        None,
                    )
                }
            };
            let preferences = store.open()?;
            let history = preferences.recover_build_history(&project.root)?;
            let server = preferences.build_location(&project.root)?;
            Ok(Outcome::Opened(
                Box::new(project),
                warning,
                recents,
                history,
                server,
            ))
        });
    }

    fn close_project(&mut self) {
        let project = self.state.project.as_ref().expect("an open project");
        let root = project.root.clone();
        let workspace = project.workspace.clone();
        self.stop_qemu();
        self.closing_project = true;
        self.run_workflow(move |_| {
            workspace.save(&root)?;
            workflows::prune_layer_cache(&root);
            Ok(Outcome::Closed)
        });
    }

    fn stop_qemu(&mut self) {
        if let Some(job) = &mut self.qemu_job {
            job.stop();
        } else {
            self.state.qemu = QemuState::Idle;
        }
    }

    fn run_workflow(
        &mut self,
        operation: impl FnOnce(StorePath) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        debug_assert!(!self.state.busy);
        self.state.busy = true;
        self.state.error = None;
        let store = self.store.clone();
        let wake = self.wake.clone();
        let sender = self.workflow_sender.clone();
        if let Err(error) = self.tasks.run_workflow(
            move || operation(store),
            move |result| {
                let _ = sender.send(WorkflowEvent::Finished(Box::new(result)));
                wake();
            },
        ) {
            self.apply_workflow(Err(error));
        }
    }

    fn apply_workflow(&mut self, result: anyhow::Result<Outcome>) {
        self.state.busy = false;
        self.state.git_bundle = None;
        self.layer_validation = None;
        let closing = std::mem::take(&mut self.closing_project);
        match result {
            Ok(Outcome::Loaded(preferences, recents, build_settings, overrides, warning)) => {
                self.state.build.settings = build_settings;
                self.apply_preferences(preferences);
                self.state.recents = recents;
                self.state.shortcut_overrides = overrides;
                self.state.error = warning;
            }
            Ok(Outcome::Opened(project, warning, recents, history, server)) => {
                self.configuration_undo.clear();
                self.configuration_redo.clear();
                self.configuration_archive.clear();
                self.replace_session();
                self.state.project = Some(*project);
                self.load_build_history(history);
                self.state.build.server = server;
                self.validate_current_project();
                self.state.error = warning;
                self.resume_remote_build();
                if let Some(recents) = recents {
                    self.state.recents = recents;
                }
            }
            Ok(Outcome::OpenFailed {
                result,
                recents,
                replaced,
            }) => {
                match result {
                    ValidationResult::UpgradeAvailable { .. } => {
                        self.upgrade_relocated_from = replaced;
                        self.state.result = Some(result);
                    }
                    ValidationResult::Failed { error, .. } => self.state.error = Some(error),
                    _ => unreachable!("an open failure cannot be a successful validation"),
                }
                if let Some(recents) = recents {
                    self.state.recents = recents;
                }
            }
            Ok(Outcome::Closed) => {
                self.configuration_undo.clear();
                self.configuration_redo.clear();
                self.configuration_archive.clear();
                self.state.project = None;
                self.load_build_history(Vec::new());
                self.state.build.server = None;
                self.replace_session();
            }
            Ok(Outcome::Preferences(preferences)) => self.apply_preferences(preferences),
            Ok(Outcome::PreferencesReset(preferences)) => {
                self.apply_preferences(preferences);
                self.state.build.settings = Default::default();
                self.state.shortcut_overrides.clear();
            }
            Ok(Outcome::ShortcutOverrides(overrides)) => self.state.shortcut_overrides = overrides,
            Ok(Outcome::ShortcutConflict(current)) => {
                self.state.shortcut_overrides = current;
                self.state.error = Some(
                    "Keyboard shortcuts changed in another Studio window. The latest shortcuts were loaded. Review them and retry.".into(),
                );
            }
            Ok(Outcome::BuildSettings(settings)) => self.state.build.settings = settings,
            Ok(Outcome::BuildLocation(host)) => {
                self.state.build.server = host;
                self.validate_current_project();
            }
            Ok(Outcome::RemoteArtifacts(history)) => self.state.build.history = history,
            Ok(Outcome::BuildLogsCleared { history, error }) => {
                self.load_build_history(history);
                self.state.error = error;
            }
            Ok(Outcome::Recents(recents)) => self.state.recents = recents,
            Ok(Outcome::FilesChanged) => {}
            Ok(Outcome::GitBundleCancelled) => {}
            Ok(Outcome::ConfigurationHistoryDiscarded) => {
                self.configuration_undo.clear();
                self.configuration_redo.clear();
                self.configuration_archive.clear();
            }
            Ok(Outcome::ManagedLayersValidated) => {}
            Ok(Outcome::ConfigurationChanged(mut project, undo)) => {
                if let Some(previous) = self.state.project.as_mut() {
                    project._lock = previous._lock.take();
                    configuration::reconcile_workspace(previous, &mut project);
                }
                self.state.project = Some(*project);
                self.state.configuration_revision += 1;
                match (self.configuration_direction.take(), undo) {
                    (Some(false), Some(redo)) => {
                        self.configuration_undo.pop();
                        self.configuration_redo.push(redo);
                    }
                    (Some(true), Some(undo)) => {
                        self.configuration_redo.pop();
                        self.configuration_undo.push(undo);
                    }
                    (None, Some(undo)) => {
                        self.configuration_undo.push(undo);
                        self.configuration_archive
                            .append(&mut self.configuration_redo);
                    }
                    _ => {}
                }
            }
            Err(error) => {
                self.configuration_direction = None;
                self.state.error = Some(format!("{error:#}"));
                if closing {
                    self.state.stopping = false;
                }
            }
        }
    }

    fn apply_preferences(&mut self, preferences: Preferences) {
        self.state.theme = preferences.theme;
        self.state.advanced = preferences.advanced;
    }
}
