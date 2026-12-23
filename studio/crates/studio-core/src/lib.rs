//! UI-independent Studio commands, state and background validation.
mod state;
pub mod storage;
mod tasks;
pub mod workspace;

pub use state::{
    Availability, Command, Effect, State, TaskId, TaskStatus, Theme, ValidationResult,
};

use std::path::PathBuf;

/// Owns the Studio state and its background worker.
pub struct Core {
    state: State,
    tasks: tasks::Tasks,
}

impl Core {
    /// The callback requests a host repaint when a worker publishes an event.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> anyhow::Result<Self> {
        Ok(Self {
            state: State::default(),
            tasks: tasks::Tasks::new(wake)?,
        })
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn availability(&self, command: Command) -> Availability {
        self.state.availability(command)
    }

    /// Rechecks availability before changing state or returning a host effect.
    pub fn execute(&mut self, command: Command) -> Option<Effect> {
        if command == Command::Cancel && self.availability(command).is_enabled() {
            self.tasks.cancel();
        }
        self.state.execute(command)
    }

    /// Complete a picker request with the selected project JSON file, or None on dismissal.
    pub fn project_picked(&mut self, request: u64, path: Option<PathBuf>) {
        let Some(id) = self.state.picked(request, path.is_some()) else {
            return;
        };
        let path = path.expect("selected path");
        if let Err(error) = self.tasks.validate(id, path.clone()) {
            self.state
                .finish(id, ValidationResult::Failed { path, error });
        }
    }

    /// Apply at most one bounded batch of worker events. Returns the number consumed.
    pub fn drain(&mut self) -> usize {
        let mut count = 0;
        while count < tasks::DRAIN_LIMIT {
            let Some(event) = self.tasks.next_event() else {
                break;
            };
            count += 1;
            match event {
                tasks::Event::Progress(id, message) => self.state.progress(id, message),
                tasks::Event::Finished(id, result) => self.state.finish(id, result),
            }
        }
        count
    }

    /// Invalidate outstanding work when replacing the host session.
    pub fn replace_session(&mut self) {
        self.tasks.cancel();
        self.state.replace_session();
    }

    /// Stop accepting work and release the runtime. Safe to call more than once.
    pub fn shutdown(&mut self) {
        self.replace_session();
        self.tasks.shutdown();
    }
}
