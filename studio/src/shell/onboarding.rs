use super::{AUTHORS, ORANGE, Studio, VERSION, forms::DialogForm, icons};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::{
    path::PathBuf,
    sync::Arc,
    task::{Context, Poll, Waker},
};
use studio_core::{Command, RecentProject, Template, ValidationResult};

pub(super) enum WelcomeAction {
    Command(Command),
    Open(PathBuf),
    Locate(PathBuf),
    Remove(PathBuf),
}

pub(super) struct Creation {
    name: String,
    location: String,
    picked_path: Option<PathBuf>,
    example: bool,
    form: DialogForm,
    submitted: bool,
}

impl Creation {
    pub(super) fn new(example: bool) -> Self {
        Self {
            name: if example {
                "Hello World".into()
            } else {
                String::new()
            },
            location: String::new(),
            picked_path: None,
            example,
            form: DialogForm::default(),
            submitted: false,
        }
    }

    fn destination(&self) -> Option<PathBuf> {
        if self.name.trim().is_empty() {
            return None;
        }
        let path = self
            .picked_path
            .clone()
            .unwrap_or_else(|| PathBuf::from(self.location.trim()));
        (path.is_absolute() && path.file_name().is_some()).then_some(path)
    }
}

impl Studio {
    pub(super) fn welcome(&mut self, ctx: &egui::Context) -> Option<WelcomeAction> {
        let mut action = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let width = ui.available_width().min(650.0);
                ui.vertical_centered(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(width);
                            ui.add_space(28.0);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                let command = Command::Settings;
                                let response = ui.add_enabled(
                                    self.availability(command).is_enabled(),
                                    |ui: &mut egui::Ui| {
                                        icons::icon_button(
                                            ui,
                                            icons::Icon::Settings,
                                            Vec2::splat(28.0),
                                        )
                                    },
                                );
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        response.enabled(),
                                        command.title(),
                                    )
                                });
                                if response.on_hover_text(command.title()).clicked() {
                                    action = Some(WelcomeAction::Command(command));
                                }

                                ui.with_layout(
                                    egui::Layout::left_to_right(egui::Align::Min)
                                        .with_main_wrap(true),
                                    |ui| {
                                        ui.add(egui::Image::new((
                                            self.logo.id(),
                                            Vec2::splat(50.0),
                                        )));
                                        ui.vertical(|ui| {
                                            ui.heading(
                                                RichText::new("Welcome to Mosaic Studio")
                                                    .size(24.0),
                                            );
                                            ui.weak(AUTHORS);
                                            ui.weak(format!("Version {VERSION}"));
                                        });
                                    },
                                );
                            });
                            ui.add_space(14.0);
                            ui.weak("Create or open a project to configure your embedded product.");
                            ui.add_space(12.0);
                            ui.horizontal_wrapped(|ui| {
                                if primary(
                                    ui,
                                    self.core.availability(Command::NewProject).is_enabled(),
                                    "New Project…",
                                ) {
                                    action = Some(WelcomeAction::Command(Command::NewProject));
                                }
                                for (command, label) in [
                                    (Command::OpenProject, "Open Project…"),
                                    (Command::NewExample, "New From Template…"),
                                ] {
                                    if self.command_button(ui, command, label) {
                                        action = Some(WelcomeAction::Command(command));
                                    }
                                }
                            });
                            ui.add_space(20.0);
                            ui.separator();
                            ui.heading("Recent Projects");
                            let recents = &self.core.state().recents;
                            if recents.is_empty() {
                                ui.weak("Your recently opened projects will appear here.");
                            }
                            let enabled = self.core.availability(Command::OpenProject).is_enabled();
                            for (index, recent) in recents.iter().enumerate() {
                                if index > 0 {
                                    ui.add(egui::Separator::default().spacing(2.0));
                                }
                                if let Some(chosen) = recent_row(ui, recent, enabled) {
                                    action = Some(chosen);
                                }
                            }
                            ui.add_space(14.0);
                            if self.command_button(ui, Command::Documentation, "Read Documentation")
                            {
                                action = Some(WelcomeAction::Command(Command::Documentation));
                            }
                            if self.core.state().result.is_some()
                                || self.core.state().details_visible
                            {
                                ui.separator();
                                ui.heading("Project Validation");
                                validation_result(ui, self.core.state().result.as_ref());
                                if matches!(
                                    self.core.state().result.as_ref(),
                                    Some(ValidationResult::UpgradeAvailable { .. })
                                ) {
                                    ui.add_space(6.0);
                                    if primary(ui, enabled, "Upgrade Project…") {
                                        self.confirm_project_upgrade = true;
                                    }
                                }
                            }
                        },
                    );
                });
            });
        });
        if self.confirm_project_upgrade {
            self.project_upgrade_dialog(ctx);
        }
        action
    }

    fn project_upgrade_dialog(&mut self, ctx: &egui::Context) {
        let Some(ValidationResult::UpgradeAvailable { path, mismatch }) =
            self.core.state().result.as_ref()
        else {
            self.confirm_project_upgrade = false;
            return;
        };
        let enabled = self.core.availability(Command::OpenProject).is_enabled();
        let modal = egui::Modal::new(egui::Id::new("upgrade-project")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 36.0).clamp(200.0, 400.0));
            ui.heading("Upgrade Project");
            ui.label(path.display().to_string());
            ui.label(format!(
                "Change the Mosaic version pin in mosaic-project.json from {} to {} and open the project.",
                mismatch.required, mismatch.installed
            ));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let cancel = ui.button("Cancel").clicked();
                let upgrade = primary(ui, enabled, "Upgrade and Open");
                (cancel, upgrade)
            })
            .inner
        });
        let (cancel, upgrade) = modal.inner;
        if upgrade {
            self.core
                .upgrade_project(path.clone(), mismatch.required.clone());
        }
        if upgrade || cancel || modal.should_close() {
            self.confirm_project_upgrade = false;
        }
    }

    pub(super) fn creation(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.core.state().project.is_some() {
            self.creation = None;
        }
        let Some(creation) = &mut self.creation else {
            return;
        };
        if let Some(future) = &mut self.folder_picker {
            let waker = Waker::from(Arc::new(super::Repaint(ctx.clone())));
            if let Poll::Ready(picked) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
                if let Some(folder) = picked {
                    creation.location = folder.path().display().to_string();
                    creation.picked_path = Some(folder.path().to_owned());
                }
                self.folder_picker = None;
            }
        }
        let mut close = false;
        let mut submit = false;
        let picking = self.folder_picker.is_some();
        let submitting = creation.submitted && self.core.state().busy;
        let enabled =
            !picking && !submitting && self.core.availability(Command::NewProject).is_enabled();
        let modal = egui::Modal::new(egui::Id::new("new-project")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 36.0).clamp(200.0, 440.0));
            egui::ScrollArea::vertical()
                .max_height(ctx.content_rect().height() - 60.0)
                .show(ui, |ui| {
                    ui.heading("New Project");
                    ui.weak("Choose a location and starting point.");
                    ui.add_space(8.0);
                    if creation.submitted {
                        if submitting {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Creating project…");
                            });
                        } else if let Some(error) = &self.core.state().error {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                    }
                    ui.add_enabled_ui(!picking && !submitting, |ui| {
                        let name = ui.label("Project name");
                        creation
                            .form
                            .text_edit(
                                ui,
                                egui::TextEdit::singleline(&mut creation.name)
                                    .desired_width(f32::INFINITY),
                            )
                            .labelled_by(name.id);
                        let location = ui.label("Location");
                        if creation
                            .form
                            .text_edit(
                                ui,
                                egui::TextEdit::singleline(&mut creation.location)
                                    .hint_text("/path/to/project")
                                    .desired_width(f32::INFINITY),
                            )
                            .labelled_by(location.id)
                            .changed()
                        {
                            creation.picked_path = None;
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Browse…").clicked() {
                                self.folder_picker = Some(Box::pin(
                                    rfd::AsyncFileDialog::new()
                                        .set_parent(frame)
                                        .set_title("Choose Project Folder")
                                        .pick_folder(),
                                ));
                                ctx.request_repaint();
                            }
                            ui.weak("Use a new or empty folder.");
                        });
                        ui.add_space(8.0);
                        let template = ui.label("Template");
                        egui::ComboBox::from_id_salt("project-template")
                            .icon(super::icons::combo_icon)
                            .selected_text(if creation.example {
                                "Hello World"
                            } else {
                                "Empty project"
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut creation.example, false, "Empty project");
                                ui.selectable_value(&mut creation.example, true, "Hello World");
                            })
                            .response
                            .labelled_by(template.id);
                        ui.add_space(8.0);
                        ui.label(format!("This project will use Mosaic {VERSION}."));
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            close = ui.button("Cancel").clicked();
                            submit = primary(
                                ui,
                                enabled && creation.destination().is_some(),
                                "Create Project",
                            );
                        });
                    });
                });
        });
        if submit && let Some(root) = creation.destination() {
            let template = if creation.example {
                Template::HelloWorld
            } else {
                Template::Empty
            };
            self.core
                .create_project(root, creation.name.trim().to_owned(), template);
            creation.submitted = true;
        } else if close || (!picking && !submitting && modal.should_close()) {
            self.creation = None;
        }
    }
}

fn recent_row(ui: &mut egui::Ui, recent: &RecentProject, enabled: bool) -> Option<WelcomeAction> {
    ui.push_id(&recent.path, |ui| {
        let mut row = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(8, 6))
            .corner_radius(4)
            .begin(ui);
        let remove_width = 28.0;
        let locate = row
            .content_ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(remove_width);
                let locate = !recent.available
                    && ui
                        .add_enabled(enabled, egui::Button::new("Locate…"))
                        .clicked();
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    recent_row_content(ui, recent);
                });
                locate
            })
            .inner;

        let rect = row.allocate_space(ui).rect;
        let mut remove_rect = rect;
        remove_rect.min.x = rect.right() - remove_width - f32::from(row.frame.inner_margin.right);
        let mut open_rect = rect;
        open_rect.max.x = remove_rect.left();
        let open_enabled = recent.available && enabled;
        let open_sense = if open_enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let open = ui.interact(open_rect, ui.id().with("open"), open_sense);
        if open_enabled {
            open.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Open {}", recent.name),
                )
            });
        }
        let remove_sense = if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let remove = ui.interact(remove_rect, ui.id().with("remove"), remove_sense);
        remove.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                enabled,
                format!("Remove {} from Recent Projects", recent.name),
            )
        });

        if open_enabled
            && (open.hovered() || open.has_focus() || remove.hovered() || remove.has_focus())
        {
            let visuals = ui.visuals();
            row.frame.fill = visuals
                .panel_fill
                .lerp_to_gamma(visuals.widgets.hovered.weak_bg_fill, 0.6);
            row.paint(ui);
        }
        let mut icon_rect = remove_rect;
        icon_rect.max.x -= f32::from(row.frame.inner_margin.right);
        super::icons::paint(
            ui,
            egui::Rect::from_center_size(icon_rect.center(), egui::Vec2::splat(14.0)),
            super::icons::Icon::X,
            ui.style().interact(&remove).text_color(),
        );

        if enabled
            && remove
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            Some(WelcomeAction::Remove(recent.path.clone()))
        } else if locate {
            Some(WelcomeAction::Locate(recent.path.clone()))
        } else if open_enabled
            && open
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            Some(WelcomeAction::Open(recent.path.clone()))
        } else {
            None
        }
    })
    .inner
}

fn recent_row_content(ui: &mut egui::Ui, recent: &RecentProject) {
    ui.set_width(ui.available_width());
    ui.add(
        egui::Label::new(RichText::new(&recent.name).strong())
            .wrap()
            .selectable(false),
    );
    ui.add(
        egui::Label::new(RichText::new(recent.path.display().to_string()).weak())
            .wrap()
            .selectable(false),
    );
    if !recent.available {
        ui.colored_label(ui.visuals().error_fg_color, "Project path unavailable");
    }
}

fn primary(ui: &mut egui::Ui, enabled: bool, label: &str) -> bool {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
            .fill(ORANGE)
            .stroke(egui::Stroke::NONE),
    );
    if response.has_focus() {
        let rect = response.rect.shrink2(egui::vec2(5.0, 3.0));
        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            egui::Stroke::new(1.0_f32, Color32::WHITE),
        );
    }
    response.clicked()
}

pub(super) fn validation_result(ui: &mut egui::Ui, result: Option<&ValidationResult>) {
    match result {
        Some(ValidationResult::Valid { path, name }) => {
            ui.label(RichText::new("Valid project").strong());
            ui.label(name);
            ui.weak(path.display().to_string());
        }
        Some(ValidationResult::Failed { path, error }) => {
            ui.colored_label(ui.visuals().error_fg_color, "Validation failed");
            ui.weak(path.display().to_string());
            ui.label(error);
        }
        Some(ValidationResult::UpgradeAvailable { path, mismatch }) => {
            ui.strong("Project upgrade required");
            ui.weak(path.display().to_string());
            ui.label(format!(
                "This project uses Mosaic {}. This installation is Mosaic {}.",
                mismatch.required, mismatch.installed
            ));
        }
        Some(ValidationResult::Cancelled) => {
            ui.label("Validation cancelled");
        }
        None => {
            ui.weak("No project has been validated in this session.");
        }
    }
}
