use super::{
    build::{BuildPanel, BuildPanelAction},
    onboarding::validation_result,
};
use eframe::egui::{self, RichText};
use std::{
    thread,
    time::{Duration, Instant},
};
use studio_core::{
    Command, TaskStatus, Workspace,
    terminal::{Input, Session, Shell, Status},
};

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    Validation,
    Builds,
    Host,
    Builder,
}

pub(super) enum DetailsAction {
    Minimize,
    Validate,
    Build(BuildPanelAction),
}

#[derive(Default)]
pub(super) struct Terminals {
    project: Option<u64>,
    tab: Tab,
    host: Terminal,
    builder: Terminal,
}

impl Terminals {
    pub(super) fn builder_active(&self) -> bool {
        self.builder
            .session
            .as_ref()
            .is_some_and(|session| session.status().active())
    }

    pub(super) fn show_validation(&mut self) {
        self.tab = Tab::Validation;
    }

    pub(super) fn show_build(&mut self) {
        self.tab = Tab::Builds;
    }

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
        workspace: &Workspace,
        builds: &mut BuildPanel,
        core: &studio_core::Core,
        operations_available: bool,
    ) -> Option<DetailsAction> {
        let project = core.state().project.as_ref().expect("open project");
        let validation = core.state().result.as_ref();
        ui.add_space(5.5);
        let minimize = ui
            .allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Layout::right_to_left(egui::Align::Min),
                |ui| {
                    let response = ui
                        .add_enabled_ui(
                            core.availability(Command::ToggleDetails).is_enabled(),
                            |ui| {
                                super::icons::icon_button(
                                    ui,
                                    super::icons::Icon::Minus,
                                    egui::vec2(24.0, 0.0),
                                )
                            },
                        )
                        .inner;
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            response.enabled(),
                            "Minimize Details Pane",
                        )
                    });
                    ui.with_layout(
                        egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                        |ui| {
                            ui.selectable_value(&mut self.tab, Tab::Validation, "Validation");
                            ui.selectable_value(&mut self.tab, Tab::Builds, "Builds");
                            ui.selectable_value(&mut self.tab, Tab::Host, "Host Terminal");
                            ui.selectable_value(&mut self.tab, Tab::Builder, "Builder Terminal");
                        },
                    );
                    response.on_hover_text("Minimize Details Pane").clicked()
                },
            )
            .inner;
        if minimize {
            return Some(DetailsAction::Minimize);
        }
        ui.add_space(1.5);
        ui.separator();
        match self.tab {
            Tab::Builds => {
                return builds
                    .show(ui, core, operations_available)
                    .map(DetailsAction::Build);
            }
            Tab::Validation => {
                let mut validate = false;
                ui.horizontal(|ui| {
                    ui.heading("Project Validation");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        validate = ui
                            .add_enabled(
                                operations_available
                                    && core.availability(Command::ValidateProject).is_enabled(),
                                egui::Button::new("Validate Project"),
                            )
                            .clicked();
                    });
                });
                if let Some(TaskStatus::Running { progress, .. }) = &core.state().task {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(progress);
                    });
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if validation.is_some() || core.state().task.is_none() {
                        validation_result(ui, validation);
                    }
                });
                if validate {
                    return Some(DetailsAction::Validate);
                }
            }
            Tab::Host => self
                .host
                .show(ui, "host", true, || Shell::Host(project.root.clone())),
            Tab::Builder => self.builder.show(ui, "builder", operations_available, || {
                Shell::Builder(
                    project.root.clone(),
                    studio_core::Selection {
                        variant: workspace.variant.clone(),
                        profile: workspace.profile,
                        targets: workspace.targets.clone(),
                    },
                )
            }),
        }
        None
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

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        can_start: bool,
        shell: impl FnOnce() -> Shell,
    ) {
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
            } else if ui
                .add_enabled(can_start, egui::Button::new("Start Shell"))
                .on_disabled_hover_text("Stop the build before starting the builder terminal.")
                .clicked()
            {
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
            match &status {
                Some(Status::Stopped) => {
                    ui.label("Shell stopped");
                }
                Some(Status::Exited(status)) => {
                    ui.label(format!("Shell exited with {status}"));
                }
                Some(Status::Failed(error)) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                _ => {}
            }
        });
        if let Some(error) = self.error.as_ref() {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let Some(session) = &self.session else { return };
        let running = matches!(session.status(), Status::Running);
        let input_height = if running {
            ui.spacing().interact_size.y + ui.spacing().item_spacing.y
        } else {
            0.0
        };
        egui::ScrollArea::vertical()
            .id_salt((id, "output"))
            .stick_to_bottom(true)
            .max_height((ui.available_height() - input_height).max(0.0_f32))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let output = session.output();
                if !output.is_empty() {
                    ui.add(egui::Label::new(RichText::new(output).monospace()).selectable(true));
                }
            });
        if running {
            ui.horizontal_wrapped(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.input)
                        .id_salt((id, "input"))
                        .font(egui::TextStyle::Monospace)
                        .hint_text("Shell input")
                        .desired_width((ui.available_width() - 180.0_f32).max(8.0_f32)),
                );
                if std::mem::take(&mut self.focus_input) {
                    response.request_focus();
                }
                let submitted =
                    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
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
    }
}
