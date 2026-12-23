use super::onboarding::validation_result;
use eframe::egui::{self, RichText};
use std::{
    thread,
    time::{Duration, Instant},
};
use studio_core::{
    ProjectSession, ValidationResult, Workspace,
    terminal::{Input, Session, Shell, Status},
};

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    Validation,
    Host,
    Builder,
}

#[derive(Default)]
pub(super) struct Terminals {
    project: Option<u64>,
    tab: Tab,
    host: Terminal,
    builder: Terminal,
}

impl Terminals {
    pub(super) fn sync_project(&mut self, project: Option<u64>) {
        if self.project != project {
            self.project = project;
            self.tab = Tab::Validation;
            for terminal in [&mut self.host, &mut self.builder] {
                terminal.reset();
            }
        }
    }

    pub(super) fn shutdown(&mut self) {
        self.sync_project(None);
        let deadline = Instant::now() + Duration::from_millis(2200);
        while [&self.host, &self.builder].iter().any(|terminal| {
            terminal
                .session
                .as_ref()
                .is_some_and(|session| !session.finished())
        }) && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        project: &ProjectSession,
        workspace: &Workspace,
        validation: Option<&ValidationResult>,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Validation, "Validation");
            ui.selectable_value(&mut self.tab, Tab::Host, "Host Terminal");
            ui.selectable_value(&mut self.tab, Tab::Builder, "Builder Terminal");
        });
        ui.separator();
        match self.tab {
            Tab::Validation => {
                egui::ScrollArea::vertical()
                    .show(ui, |ui| {
                        ui.heading("Project Validation");
                        validation_result(ui, validation);
                    })
                    .inner
            }
            Tab::Host => self
                .host
                .show(ui, "host", || Shell::Host(project.root.clone())),
            Tab::Builder => self.builder.show(ui, "builder", || {
                Shell::Builder(
                    project.root.clone(),
                    studio_core::Selection {
                        variant: None,
                        profile: workspace.profile,
                        targets: workspace.targets.clone(),
                    },
                )
            }),
        }
    }
}

#[derive(Default)]
struct Terminal {
    session: Option<Session>,
    retiring: bool,
    input: String,
    error: Option<String>,
    focus_input: bool,
}

impl Terminal {
    fn reset(&mut self) {
        if let Some(session) = &self.session {
            session.stop();
            self.retiring = true;
        }
        self.input.clear();
        self.error = None;
        self.focus_input = false;
    }

    fn show(&mut self, ui: &mut egui::Ui, id: &str, shell: impl FnOnce() -> Shell) {
        if self.retiring {
            if self
                .session
                .as_ref()
                .is_some_and(|session| !session.finished())
            {
                ui.label("Closing previous terminal…");
                return;
            }
            self.session = None;
            self.retiring = false;
        }
        let status = self.session.as_ref().map(Session::status);
        ui.horizontal_wrapped(|ui| {
            if let Some(status) = &status
                && status.active()
            {
                let session = self.session.as_ref().expect("active terminal session");
                if ui
                    .add_enabled(
                        !matches!(status, Status::Stopping),
                        egui::Button::new("Stop Shell"),
                    )
                    .clicked()
                {
                    session.stop();
                }
                match status {
                    Status::Starting => {
                        ui.label("Starting shell…");
                    }
                    Status::Stopping => {
                        ui.label("Stopping shell…");
                    }
                    _ => {}
                }
            } else if ui.button("Start Shell").clicked() {
                self.error = None;
                self.input.clear();
                let ctx = ui.ctx().clone();
                match Session::start(shell(), move || ctx.request_repaint()) {
                    Ok(session) => {
                        self.session = Some(session);
                        self.focus_input = true;
                    }
                    Err(error) => self.error = Some(format!("Starting terminal: {error:#}")),
                }
            }
        });
        if let Some(error) = self.error.as_ref() {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let Some(session) = &self.session else { return };
        let status = session.status();
        let running = matches!(status, Status::Running);
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if running {
                ui.horizontal_wrapped(|ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.input)
                            .id_salt((id, "input"))
                            .font(egui::TextStyle::Monospace)
                            .hint_text("Shell input")
                            .desired_width((ui.available_width() - 158.0_f32).max(48.0_f32)),
                    );
                    if std::mem::take(&mut self.focus_input) {
                        response.request_focus();
                    }
                    let submitted = response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    let send = ui.button("Send").clicked();
                    let interrupt = ui
                        .button("Interrupt")
                        .on_hover_text("Send Ctrl+C")
                        .clicked();
                    let eof = ui.button("EOF").on_hover_text("Send Ctrl+D").clicked();
                    let event = if submitted || send {
                        response.request_focus();
                        Some(Input::Line(self.input.clone()))
                    } else if interrupt {
                        Some(Input::Interrupt)
                    } else if eof {
                        Some(Input::EndOfInput)
                    } else {
                        None
                    };
                    if let Some(event) = event {
                        let clear_input = matches!(event, Input::Line(_));
                        let result = session.send(event);
                        if clear_input && result.is_ok() {
                            self.input.clear();
                        }
                        self.error = result.err().map(|error| error.to_string());
                    }
                });
            }
            egui::ScrollArea::vertical()
                .id_salt((id, "output"))
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let output = session.output();
                    if !output.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(output).monospace()).selectable(true),
                        );
                    }
                    match status {
                        Status::Stopped => {
                            ui.label("Shell stopped");
                        }
                        Status::Exited(status) => {
                            ui.label(format!("Shell exited with {status}"));
                        }
                        Status::Failed(error) => {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        _ => {}
                    }
                });
        });
    }
}
