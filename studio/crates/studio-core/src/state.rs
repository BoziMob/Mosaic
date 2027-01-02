use crate::{ProjectSession, QemuState, RecentProject, Shortcut, Theme};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    NewProject,
    NewExample,
    OpenProject,
    CloseProject,
    CloseTab,
    NextTab,
    PreviousTab,
    SaveFile,
    Undo,
    Redo,
    FindInProject,
    Settings,
    Documentation,
    ResetPreferences,
    ClearRecents,
    ValidateProject,
    BuildImage,
    BuildSdk,
    BuildImageAndSdk,
    CleanSelected,
    CleanProject,
    RebuildProject,
    BuildHistory,
    BuildArtifacts,
    ClearBuildLogs,
    Devices,
    ImageAnalysis,
    SoftwareBillOfMaterials,
    LaunchQemu,
    CancelBuild,
    ForceStopBuild,
    Cancel,
    ToggleTheme,
    About,
    CommandPalette,
    ToggleDetails,
    ToggleProjectExplorer,
}

impl Command {
    /// Stable identifier used in user shortcut preferences.
    pub fn id(self) -> &'static str {
        match self {
            Self::NewProject => "new_project",
            Self::NewExample => "new_example",
            Self::OpenProject => "open_project",
            Self::CloseProject => "close_project",
            Self::CloseTab => "close_tab",
            Self::NextTab => "next_tab",
            Self::PreviousTab => "previous_tab",
            Self::SaveFile => "save_file",
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::FindInProject => "find_in_project",
            Self::Settings => "settings",
            Self::Documentation => "documentation",
            Self::ResetPreferences => "reset_preferences",
            Self::ClearRecents => "clear_recents",
            Self::ValidateProject => "validate_project",
            Self::BuildImage => "build_image",
            Self::BuildSdk => "build_sdk",
            Self::BuildImageAndSdk => "build_image_and_sdk",
            Self::CleanSelected => "clean_selected",
            Self::CleanProject => "clean_project",
            Self::RebuildProject => "rebuild_project",
            Self::BuildHistory => "build_history",
            Self::BuildArtifacts => "build_artifacts",
            Self::ClearBuildLogs => "clear_build_logs",
            Self::Devices => "devices",
            Self::ImageAnalysis => "image_analysis",
            Self::SoftwareBillOfMaterials => "software_bill_of_materials",
            Self::LaunchQemu => "launch_qemu",
            Self::CancelBuild => "cancel_build",
            Self::ForceStopBuild => "force_stop_build",
            Self::Cancel => "cancel",
            Self::ToggleTheme => "toggle_theme",
            Self::About => "about",
            Self::CommandPalette => "command_palette",
            Self::ToggleDetails => "toggle_details",
            Self::ToggleProjectExplorer => "toggle_project_explorer",
        }
    }

    pub const ALL: [Self; 37] = [
        Self::NewProject,
        Self::NewExample,
        Self::OpenProject,
        Self::CloseProject,
        Self::CloseTab,
        Self::NextTab,
        Self::PreviousTab,
        Self::SaveFile,
        Self::Undo,
        Self::Redo,
        Self::FindInProject,
        Self::Settings,
        Self::Documentation,
        Self::ResetPreferences,
        Self::ClearRecents,
        Self::ValidateProject,
        Self::BuildImage,
        Self::BuildSdk,
        Self::BuildImageAndSdk,
        Self::CleanSelected,
        Self::CleanProject,
        Self::RebuildProject,
        Self::BuildHistory,
        Self::BuildArtifacts,
        Self::ClearBuildLogs,
        Self::Devices,
        Self::ImageAnalysis,
        Self::SoftwareBillOfMaterials,
        Self::LaunchQemu,
        Self::CancelBuild,
        Self::ForceStopBuild,
        Self::Cancel,
        Self::ToggleTheme,
        Self::About,
        Self::CommandPalette,
        Self::ToggleDetails,
        Self::ToggleProjectExplorer,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::NewProject => "New Project",
            Self::NewExample => "New From Template",
            Self::OpenProject => "Open Project",
            Self::CloseProject => "Close Project",
            Self::CloseTab => "Close Tab",
            Self::NextTab => "Next Tab",
            Self::PreviousTab => "Previous Tab",
            Self::SaveFile => "Save File",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::FindInProject => "Find in Project",
            Self::Settings => "Settings",
            Self::Documentation => "Documentation",
            Self::ResetPreferences => "Reset Preferences",
            Self::ClearRecents => "Clear Recent Projects",
            Self::ValidateProject => "Validate Project",
            Self::BuildImage => "Build Image",
            Self::BuildSdk => "Build SDK",
            Self::BuildImageAndSdk => "Build Image and SDK",
            Self::CleanSelected => "Clean Selected Targets",
            Self::CleanProject => "Clean Project",
            Self::RebuildProject => "Rebuild Project",
            Self::BuildHistory => "Build History",
            Self::BuildArtifacts => "Build Artifacts",
            Self::ClearBuildLogs => "Clear Build Logs",
            Self::Devices => "Devices",
            Self::ImageAnalysis => "Image Analysis",
            Self::SoftwareBillOfMaterials => "Software Bill of Materials",
            Self::LaunchQemu => "Launch QEMU",
            Self::CancelBuild => "Cancel Build",
            Self::ForceStopBuild => "Force Stop Build",
            Self::Cancel => "Cancel",
            Self::ToggleTheme => "Toggle Theme",
            Self::About => "About Mosaic Studio",
            Self::CommandPalette => "Command Palette",
            Self::ToggleDetails => "Toggle Details Panel",
            Self::ToggleProjectExplorer => "Toggle Project Explorer",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Enabled,
    Disabled(&'static str),
}

impl Availability {
    pub fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskId {
    pub session: u64,
    pub task: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskStatus {
    Picking { request: u64 },
    Running { id: TaskId, progress: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationResult {
    Valid {
        path: PathBuf,
        name: String,
    },
    Failed {
        path: PathBuf,
        error: String,
    },
    UpgradeAvailable {
        path: PathBuf,
        mismatch: mosaic_project::ReleaseMismatch,
    },
    Cancelled,
}

impl ValidationResult {
    pub(crate) fn from_error(path: PathBuf, error: anyhow::Error) -> Self {
        if let Some(mismatch) = error.downcast_ref::<mosaic_project::ReleaseMismatch>()
            && mismatch.can_upgrade
        {
            return Self::UpgradeAvailable {
                path,
                mismatch: mismatch.clone(),
            };
        }
        Self::Failed {
            path,
            error: format!("{error:#}"),
        }
    }
}

/// Effects that require presentation by the host application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    PickProject { request: u64 },
    NewProject { example: bool },
    Settings,
    Documentation,
    About,
    CommandPalette,
    Devices,
    ImageAnalysis,
    SoftwareBillOfMaterials,
}

pub struct State {
    pub build: crate::build::BuildState,
    pub qemu: QemuState,
    pub theme: Theme,
    pub advanced: bool,
    /// Overrides keyed by command ID, with an empty list disabling a shortcut.
    pub shortcut_overrides: BTreeMap<String, Vec<Shortcut>>,
    pub busy: bool,
    pub git_bundle: Option<crate::GitBundleJob>,
    pub configuration_revision: u64,
    pub error: Option<String>,
    pub project: Option<ProjectSession>,
    pub recents: Vec<RecentProject>,
    pub(crate) stopping: bool,
    pub details_visible: bool,
    pub session: u64,
    pub task: Option<TaskStatus>,
    pub result: Option<ValidationResult>,
    next_id: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            build: crate::build::BuildState::default(),
            qemu: QemuState::default(),
            theme: Theme::System,
            advanced: false,
            shortcut_overrides: BTreeMap::new(),
            busy: false,
            git_bundle: None,
            configuration_revision: 0,
            error: None,
            project: None,
            recents: Vec::new(),
            stopping: false,
            details_visible: false,
            session: 0,
            task: None,
            result: None,
            next_id: 0,
        }
    }
}

impl State {
    pub fn shutting_down(&self) -> bool {
        self.stopping
    }

    pub fn availability(&self, command: Command) -> Availability {
        match command {
            Command::CancelBuild
                if self
                    .build
                    .active
                    .as_ref()
                    .is_some_and(|job| !job.cancelling) =>
            {
                Availability::Enabled
            }
            Command::ForceStopBuild
                if self.build.active.as_ref().is_some_and(|job| job.cancelling)
                    && self
                        .build
                        .remote_force_after
                        .is_none_or(|deadline| deadline <= std::time::Instant::now()) =>
            {
                Availability::Enabled
            }
            _ if self.stopping => Availability::Disabled("Studio is shutting down"),
            Command::SaveFile | Command::Undo | Command::Redo | Command::CloseTab
                if self.git_bundle.is_some() =>
            {
                Availability::Disabled("Git bundle operation in progress")
            }
            Command::CloseTab
            | Command::NextTab
            | Command::PreviousTab
            | Command::SaveFile
            | Command::Undo
            | Command::Redo
                if self.build.active.is_some() =>
            {
                Availability::Disabled("The project is building")
            }
            Command::BuildHistory
            | Command::BuildArtifacts
            | Command::ClearBuildLogs
            | Command::ImageAnalysis
            | Command::SoftwareBillOfMaterials
                if self.project.is_none() =>
            {
                Availability::Disabled("No project is open")
            }
            Command::ClearBuildLogs if self.busy || self.build.active.is_some() => {
                Availability::Disabled("Another operation is in progress")
            }
            Command::ClearBuildLogs if !self.build.history.iter().any(|record| record.has_log) => {
                Availability::Disabled("No retained build logs")
            }
            Command::ImageAnalysis | Command::SoftwareBillOfMaterials if self.busy => {
                Availability::Disabled("Workspace operation in progress")
            }
            Command::LaunchQemu if self.project.is_none() => {
                Availability::Disabled("No project is open")
            }
            Command::LaunchQemu if self.qemu.is_active() => {
                Availability::Disabled("QEMU is already starting or running")
            }
            Command::LaunchQemu if self.busy || self.build.active.is_some() => {
                Availability::Disabled("Another operation is in progress")
            }
            Command::LaunchQemu
                if self.project.as_ref().is_some_and(|project| {
                    let workspace = &project.workspace;
                    let targets = if workspace.targets.is_empty() {
                        project.targets_for_variant(workspace.variant.as_deref())
                    } else {
                        &workspace.targets
                    };
                    !targets.iter().any(|target| target == "qemu")
                }) =>
            {
                Availability::Disabled("Select the QEMU target for this variant")
            }
            Command::BuildImage
            | Command::BuildSdk
            | Command::BuildImageAndSdk
            | Command::CleanSelected
            | Command::CleanProject
            | Command::RebuildProject
                if self.project.is_none() =>
            {
                Availability::Disabled("No project is open")
            }
            Command::BuildImage
            | Command::BuildSdk
            | Command::BuildImageAndSdk
            | Command::CleanSelected
            | Command::CleanProject
            | Command::RebuildProject
                if self.busy
                    || self.task.is_some()
                    || self.build.active.is_some()
                    || self.qemu == QemuState::Starting =>
            {
                Availability::Disabled("Another operation is in progress")
            }
            Command::CancelBuild | Command::ForceStopBuild => {
                Availability::Disabled("No matching build operation")
            }
            Command::NewProject | Command::NewExample | Command::OpenProject
                if self.project.is_some() =>
            {
                Availability::Disabled("Close the current project first")
            }
            Command::CloseProject
            | Command::ToggleProjectExplorer
            | Command::CloseTab
            | Command::NextTab
            | Command::PreviousTab
            | Command::SaveFile
            | Command::Undo
            | Command::Redo
            | Command::FindInProject
                if self.project.is_none() =>
            {
                Availability::Disabled("No project is open")
            }
            Command::NextTab | Command::PreviousTab if self.busy => {
                Availability::Disabled("Workspace operation in progress")
            }
            Command::NextTab | Command::PreviousTab
                if self
                    .project
                    .as_ref()
                    .is_some_and(|project| project.workspace.tabs.len() < 2) =>
            {
                Availability::Disabled("Fewer than two tabs are open")
            }
            Command::NewProject
            | Command::NewExample
            | Command::OpenProject
            | Command::CloseProject
                if self.busy || self.task.is_some() =>
            {
                Availability::Disabled("Another operation is in progress")
            }
            Command::ToggleTheme | Command::ResetPreferences | Command::ClearRecents
                if self.busy =>
            {
                Availability::Disabled("Another operation is in progress")
            }
            Command::ToggleDetails
                if self.project.is_some() && self.busy && self.build.active.is_none() =>
            {
                Availability::Disabled("Another operation is in progress")
            }
            Command::ClearRecents if self.recents.is_empty() => {
                Availability::Disabled("No recent projects")
            }
            Command::ValidateProject if self.task.is_some() || self.busy => {
                Availability::Disabled("Another operation is in progress")
            }
            Command::Cancel if self.git_bundle.is_some() => {
                if self
                    .git_bundle
                    .as_ref()
                    .is_some_and(crate::GitBundleJob::cancelling)
                {
                    Availability::Disabled("Cancelling Git bundle operation")
                } else {
                    Availability::Enabled
                }
            }
            Command::Cancel if self.task.is_none() => {
                Availability::Disabled("No validation is in progress")
            }
            _ => Availability::Enabled,
        }
    }

    pub(crate) fn allocate(&mut self) -> u64 {
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("task identity exhausted");
        self.next_id
    }

    pub(crate) fn execute(&mut self, command: Command) -> Option<Effect> {
        if !self.availability(command).is_enabled() {
            return None;
        }
        match command {
            Command::NewProject => Some(Effect::NewProject { example: false }),
            Command::NewExample => Some(Effect::NewProject { example: true }),
            Command::Settings => Some(Effect::Settings),
            Command::Documentation => Some(Effect::Documentation),
            Command::Devices => Some(Effect::Devices),
            Command::ImageAnalysis => Some(Effect::ImageAnalysis),
            Command::SoftwareBillOfMaterials => Some(Effect::SoftwareBillOfMaterials),
            Command::LaunchQemu => None,
            Command::BuildHistory | Command::BuildArtifacts | Command::ClearBuildLogs => None,
            Command::BuildImage
            | Command::BuildSdk
            | Command::BuildImageAndSdk
            | Command::CleanSelected
            | Command::CleanProject
            | Command::RebuildProject
            | Command::CancelBuild
            | Command::ForceStopBuild => None,
            Command::OpenProject
            | Command::CloseProject
            | Command::ClearRecents
            | Command::ResetPreferences
            | Command::ToggleTheme => None,
            Command::CloseTab
            | Command::NextTab
            | Command::PreviousTab
            | Command::SaveFile
            | Command::Undo
            | Command::Redo
            | Command::FindInProject => None,
            Command::ValidateProject => {
                let request = self.allocate();
                self.task = Some(TaskStatus::Picking { request });
                Some(Effect::PickProject { request })
            }
            Command::Cancel => {
                self.task = None;
                self.result = Some(ValidationResult::Cancelled);
                None
            }
            Command::ToggleDetails => {
                if let Some(project) = &mut self.project {
                    project.workspace.details_visible = !project.workspace.details_visible;
                } else {
                    self.details_visible = !self.details_visible;
                }
                None
            }
            Command::ToggleProjectExplorer => {
                if let Some(project) = &mut self.project {
                    project.workspace.explorer_visible = !project.workspace.explorer_visible;
                }
                None
            }
            Command::About => Some(Effect::About),
            Command::CommandPalette => Some(Effect::CommandPalette),
        }
    }

    pub(crate) fn picked(&mut self, request: u64, selected: bool) -> Option<TaskId> {
        if self.task != Some(TaskStatus::Picking { request }) {
            return None;
        }
        self.task = None;
        if !selected {
            return None;
        }
        Some(self.start_validation())
    }

    pub(crate) fn start_validation(&mut self) -> TaskId {
        let id = TaskId {
            session: self.session,
            task: self.allocate(),
        };
        self.result = None;
        self.task = Some(TaskStatus::Running {
            id,
            progress: "Validating project".into(),
        });
        id
    }

    pub(crate) fn progress(&mut self, id: TaskId, message: String) {
        if let Some(TaskStatus::Running {
            id: current,
            progress,
        }) = &mut self.task
            && *current == id
        {
            *progress = message;
        }
    }

    pub(crate) fn finish(&mut self, id: TaskId, result: ValidationResult) {
        if matches!(self.task, Some(TaskStatus::Running { id: current, .. }) if current == id) {
            self.task = None;
            self.result = Some(result);
        }
    }

    pub(crate) fn replace_session(&mut self) {
        self.session = self
            .session
            .checked_add(1)
            .expect("session identity exhausted");
        self.task = None;
        self.result = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(state: &mut State) -> u64 {
        match state.execute(Command::ValidateProject) {
            Some(Effect::PickProject { request }) => request,
            _ => panic!("expected picker"),
        }
    }

    #[test]
    fn execution_rechecks_availability_and_picker_cancel_releases_it() {
        let mut state = State::default();
        assert!(state.availability(Command::ValidateProject).is_enabled());
        let id = request(&mut state);
        assert!(!state.availability(Command::ValidateProject).is_enabled());
        assert_eq!(state.execute(Command::ValidateProject), None);
        assert_eq!(state.picked(id, false), None);
        assert!(state.availability(Command::ValidateProject).is_enabled());
        assert!(!state.availability(Command::Cancel).is_enabled());
    }

    #[test]
    fn old_picker_and_task_events_cannot_change_a_new_session() {
        let mut state = State::default();
        let old_request = request(&mut state);
        let old = state.picked(old_request, true).unwrap();
        state.replace_session();
        let new_request = request(&mut state);
        assert_eq!(state.picked(old_request, true), None);
        let new = state.picked(new_request, true).unwrap();
        state.progress(old, "stale".into());
        state.finish(old, ValidationResult::Cancelled);
        assert!(
            matches!(&state.task, Some(TaskStatus::Running { id, progress }) if *id == new && progress != "stale")
        );
        state.progress(new, "current".into());
        state.finish(new, ValidationResult::Cancelled);
        assert_eq!(state.result, Some(ValidationResult::Cancelled));
    }

    #[test]
    fn cancel_invalidates_running_task_and_late_completion() {
        let mut state = State::default();
        let request = request(&mut state);
        let id = state.picked(request, true).unwrap();
        state.execute(Command::Cancel);
        state.finish(
            id,
            ValidationResult::Valid {
                path: "x".into(),
                name: "x".into(),
            },
        );
        assert_eq!(state.result, Some(ValidationResult::Cancelled));
    }

    #[test]
    fn presentation_commands_share_availability() {
        let mut state = State::default();
        state.execute(Command::ToggleDetails);
        assert!(state.details_visible);
        assert_eq!(state.execute(Command::About), Some(Effect::About));
        assert_eq!(
            state.execute(Command::CommandPalette),
            Some(Effect::CommandPalette)
        );
    }
}
