use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    ValidateProject,
    Cancel,
    ToggleTheme,
    About,
    CommandPalette,
    ToggleDetails,
}

impl Command {
    pub const ALL: [Self; 6] = [
        Self::ValidateProject,
        Self::Cancel,
        Self::ToggleTheme,
        Self::About,
        Self::CommandPalette,
        Self::ToggleDetails,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::ValidateProject => "Validate Project",
            Self::Cancel => "Cancel",
            Self::ToggleTheme => "Toggle Theme",
            Self::About => "About Mosaic Studio",
            Self::CommandPalette => "Command Palette",
            Self::ToggleDetails => "Toggle Details",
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
pub enum Theme {
    Light,
    Dark,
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
    Valid { path: PathBuf, name: String },
    Failed { path: PathBuf, error: String },
    Cancelled,
}

/// Effects that require presentation by the host application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    PickProject { request: u64 },
    About,
    CommandPalette,
}

#[derive(Debug)]
pub struct State {
    pub theme: Theme,
    pub details_visible: bool,
    pub session: u64,
    pub task: Option<TaskStatus>,
    pub result: Option<ValidationResult>,
    next_id: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            theme: Theme::Light,
            details_visible: false,
            session: 0,
            task: None,
            result: None,
            next_id: 0,
        }
    }
}

impl State {
    pub fn availability(&self, command: Command) -> Availability {
        match command {
            Command::ValidateProject if self.task.is_some() => {
                Availability::Disabled("A validation is already in progress")
            }
            Command::Cancel if self.task.is_none() => {
                Availability::Disabled("No validation is in progress")
            }
            _ => Availability::Enabled,
        }
    }

    fn allocate(&mut self) -> u64 {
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
            Command::ToggleTheme => {
                self.theme = match self.theme {
                    Theme::Light => Theme::Dark,
                    Theme::Dark => Theme::Light,
                };
                None
            }
            Command::ToggleDetails => {
                self.details_visible = !self.details_visible;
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
        let id = TaskId {
            session: self.session,
            task: self.allocate(),
        };
        self.result = None;
        self.task = Some(TaskStatus::Running {
            id,
            progress: "Validating project".into(),
        });
        Some(id)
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
        state.execute(Command::ToggleTheme);
        state.execute(Command::ToggleDetails);
        assert_eq!(state.theme, Theme::Dark);
        assert!(state.details_visible);
        assert_eq!(state.execute(Command::About), Some(Effect::About));
        assert_eq!(
            state.execute(Command::CommandPalette),
            Some(Effect::CommandPalette)
        );
    }
}
