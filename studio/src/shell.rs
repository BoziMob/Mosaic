use eframe::egui::{self, Color32, RichText, Vec2};
use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
};
use studio_core::{Command, Core, Effect, TaskStatus, Theme, ValidationResult};

mod icons;
mod palette;

const SHORTCUTS: [(Command, egui::Modifiers, egui::Key); 2] = [
    (
        Command::CommandPalette,
        egui::Modifiers {
            shift: true,
            ..egui::Modifiers::COMMAND
        },
        egui::Key::P,
    ),
    (
        Command::ValidateProject,
        egui::Modifiers::COMMAND,
        egui::Key::O,
    ),
];

fn shortcut_label(ctx: &egui::Context, command: Command) -> Option<String> {
    SHORTCUTS
        .iter()
        .find(|(candidate, _, _)| *candidate == command)
        .map(|(_, modifiers, key)| {
            ctx.format_shortcut(&egui::KeyboardShortcut::new(*modifiers, *key))
        })
}

const ORANGE: Color32 = Color32::from_rgb(166, 66, 0);
const VERSION: &str = env!("CARGO_PKG_VERSION");
const AUTHORS: &str = env!("CARGO_PKG_AUTHORS");

struct Repaint(egui::Context);
impl Wake for Repaint {
    fn wake(self: Arc<Self>) {
        self.0.request_repaint();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.request_repaint();
    }
}

type Picker = Pin<Box<dyn Future<Output = Option<rfd::FileHandle>>>>;

use icons::paint_icon;

pub(crate) fn logo_image() -> image::DynamicImage {
    image::load_from_memory_with_format(
        include_bytes!("../../docs/mosaic-logo.jpg"),
        image::ImageFormat::Jpeg,
    )
    .expect("bundled Mosaic logo must be a JPEG")
    .resize_exact(128, 128, image::imageops::FilterType::Lanczos3)
}

pub(crate) struct Studio {
    core: Core,
    logo: egui::TextureHandle,
    picker: Option<(u64, Picker)>,
    about: bool,
    palette: Option<palette::Palette>,
    applied_theme: Option<Theme>,
}

impl Studio {
    pub(crate) fn new(
        ctx: &egui::Context,
        image: image::RgbaImage,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let wake = ctx.clone();
        let core = Core::new(move || wake.request_repaint())?;
        let size = [image.width() as usize, image.height() as usize];
        let logo = ctx.load_texture(
            "mosaic-logo",
            egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
            egui::TextureOptions::LINEAR,
        );
        Ok(Self {
            core,
            logo,
            picker: None,
            about: false,
            palette: None,
            applied_theme: None,
        })
    }

    fn dispatch(&mut self, command: Command, ctx: &egui::Context, frame: &eframe::Frame) {
        if !self.core.availability(command).is_enabled() {
            return;
        }
        if command == Command::Cancel {
            self.picker = None;
        }
        match self.core.execute(command) {
            Some(Effect::PickProject { request }) => {
                let dialog = rfd::AsyncFileDialog::new()
                    .set_parent(frame)
                    .set_title("Validate Project")
                    .set_file_name("mosaic-project.json")
                    .add_filter("Project JSON", &["json"]);
                self.picker = Some((request, Box::pin(dialog.pick_file())));
                ctx.request_repaint();
            }
            Some(Effect::About) => self.about = true,
            Some(Effect::CommandPalette) => self.palette = Some(palette::Palette::default()),
            None => {}
        }
    }

    fn command_button(&self, ui: &mut egui::Ui, command: Command, label: &str) -> bool {
        let availability = self.core.availability(command);
        let mut button = egui::Button::new(format!("    {label}"));
        if let Some(shortcut) = shortcut_label(ui.ctx(), command) {
            button = button.shortcut_text(shortcut);
        }
        let response = ui.add_enabled(availability.is_enabled(), button);
        let center = egui::pos2(response.rect.left() + 11.0, response.rect.center().y);
        paint_icon(
            ui,
            egui::Rect::from_center_size(center, Vec2::splat(15.0)),
            command,
            ui.visuals().text_color(),
        );
        let response = match availability {
            studio_core::Availability::Disabled(reason) => response.on_disabled_hover_text(reason),
            _ => response,
        };
        response.clicked()
    }

    fn menu(&self, ctx: &egui::Context) -> Option<Command> {
        let mut chosen = None;
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.menu_button("File", |ui| {
                    if self.command_button(ui, Command::ValidateProject, "Validate Project…") {
                        chosen = Some(Command::ValidateProject);
                        ui.close();
                    }
                });
                ui.menu_button("View", |ui| {
                    for command in [
                        Command::CommandPalette,
                        Command::ToggleTheme,
                        Command::ToggleDetails,
                    ] {
                        if self.command_button(ui, command, command.title()) {
                            chosen = Some(command);
                            ui.close();
                        }
                    }
                });
                ui.menu_button("Help", |ui| {
                    if self.command_button(ui, Command::About, "About Mosaic Studio") {
                        chosen = Some(Command::About);
                        ui.close();
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(VERSION).small().weak());
                });
            });
        });
        chosen
    }

    fn status(&self, ctx: &egui::Context) -> Option<Command> {
        let mut cancel = false;
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                match &self.core.state().task {
                    Some(TaskStatus::Picking { .. }) => {
                        ui.label("Choosing project");
                    }
                    Some(TaskStatus::Running { progress, .. }) => {
                        ui.spinner();
                        ui.label(progress);
                    }
                    None => {
                        ui.label("Ready");
                    }
                }
                ui.separator();
                ui.label("Tasks");
                if self.command_button(ui, Command::Cancel, "Cancel") {
                    cancel = true;
                }
            });
        });
        cancel.then_some(Command::Cancel)
    }

    fn welcome(&self, ctx: &egui::Context) -> Option<Command> {
        let mut validate = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let width = ui.available_width().min(680.0);
                ui.vertical_centered(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.add_space(32.0);
                            ui.horizontal(|ui| {
                                ui.add(egui::Image::new((self.logo.id(), Vec2::splat(52.0))));
                                ui.vertical(|ui| {
                                    ui.heading(
                                        RichText::new("Welcome to Mosaic Studio").size(25.0),
                                    );
                                    ui.label(RichText::new(AUTHORS).weak());
                                });
                            });
                            ui.add_space(18.0);
                            ui.label("Check a project file against the installed Mosaic release.");
                            ui.add_space(12.0);
                            let enabled = self
                                .core
                                .availability(Command::ValidateProject)
                                .is_enabled();
                            let button = egui::Button::new(
                                RichText::new("    Validate Project…")
                                    .color(Color32::WHITE)
                                    .strong(),
                            )
                            .fill(ORANGE)
                            .stroke(egui::Stroke::NONE);
                            let response = ui.add_enabled(enabled, button);
                            let center =
                                egui::pos2(response.rect.left() + 11.0, response.rect.center().y);
                            paint_icon(
                                ui,
                                egui::Rect::from_center_size(center, Vec2::splat(15.0)),
                                Command::ValidateProject,
                                Color32::WHITE,
                            );
                            if response.has_focus() {
                                let rect = response.rect.shrink2(egui::vec2(5.0, 3.0));
                                ui.painter().line_segment(
                                    [rect.left_bottom(), rect.right_bottom()],
                                    egui::Stroke::new(1.0_f32, Color32::WHITE),
                                );
                            }
                            if response.clicked() {
                                validate = true;
                            }
                            ui.add_space(24.0);
                            ui.separator();
                            ui.add_space(12.0);
                            ui.heading("Project validation");
                            match &self.core.state().result {
                                Some(ValidationResult::Valid { path, name }) => {
                                    ui.label(RichText::new("Valid project").strong());
                                    ui.label(name);
                                    ui.label(path.display().to_string());
                                }
                                Some(ValidationResult::Failed { path, error }) => {
                                    ui.label(
                                        RichText::new("Validation failed")
                                            .color(ui.visuals().error_fg_color),
                                    );
                                    ui.label(path.display().to_string());
                                    ui.label(error);
                                }
                                Some(ValidationResult::Cancelled) => {
                                    ui.label("Validation cancelled");
                                }
                                None => {
                                    ui.label(
                                        RichText::new(
                                            "No project has been validated in this session.",
                                        )
                                        .weak(),
                                    );
                                }
                            }
                        },
                    );
                });
            });
        });
        validate.then_some(Command::ValidateProject)
    }

    fn details(&self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Details");
            ui.separator();
            ui.label("Session");
            ui.label("Project validation is read-only.");
            if let Some(result) = &self.core.state().result {
                match result {
                    ValidationResult::Valid { path, .. }
                    | ValidationResult::Failed { path, .. } => {
                        ui.label(path.display().to_string());
                    }
                    ValidationResult::Cancelled => {
                        ui.label("Cancelled");
                    }
                }
            }
        });
    }

    fn about(&mut self, ctx: &egui::Context) {
        if self.about {
            let mut close = false;
            egui::Modal::new(egui::Id::new("about")).show(ctx, |ui| {
                ui.set_max_width(360.0);
                ui.heading("About Mosaic Studio");
                ui.add_space(8.0);
                ui.label(format!("Mosaic Studio {VERSION}"));
                ui.label(AUTHORS);
                ui.hyperlink_to("bozi.no", "https://bozi.no");
                ui.add_space(12.0);
                close = ui.button("Close").clicked();
            });
            if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.about = false;
            }
        }
    }

    fn keyboard(&self, ctx: &egui::Context) -> Option<Command> {
        if self.about
            || self.palette.is_some()
            || matches!(self.core.state().task, Some(TaskStatus::Picking { .. }))
        {
            return None;
        }
        let command = ctx.input_mut(|input| {
            for (command, modifiers, key) in SHORTCUTS {
                let mut found = false;
                input.events.retain(|event| {
                    if let egui::Event::Key {
                        key: event_key,
                        pressed: true,
                        modifiers: actual,
                        ..
                    } = event
                        && *event_key == key
                        && actual.matches_exact(modifiers)
                    {
                        found = true;
                        return false;
                    }
                    true
                });
                if found {
                    return Some(command);
                }
            }
            None
        });
        command.filter(|command| self.core.availability(*command).is_enabled())
    }

    fn palette(&mut self, ctx: &egui::Context) -> Option<Command> {
        let palette = self.palette.as_mut()?;
        let (close, command) = palette.show(ctx, &self.core);
        if close {
            self.palette = None;
        }
        command
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some((request, future)) = &mut self.picker {
            let waker = Waker::from(Arc::new(Repaint(ctx.clone())));
            let mut context = Context::from_waker(&waker);
            if let Poll::Ready(file) = future.as_mut().poll(&mut context) {
                self.core
                    .project_picked(*request, file.map(|f| f.path().to_owned()));
                self.picker = None;
            }
        }
        self.core.drain();
        let theme = self.core.state().theme;
        if self.applied_theme != Some(theme) {
            let mut visuals = match theme {
                Theme::Light => egui::Visuals::light(),
                Theme::Dark => egui::Visuals::dark(),
            };
            let (selection, text) = match theme {
                Theme::Light => (Color32::from_gray(205), Color32::from_gray(20)),
                Theme::Dark => (Color32::from_gray(75), Color32::WHITE),
            };
            visuals.selection.bg_fill = selection;
            visuals.selection.stroke = egui::Stroke::new(1.0_f32, text);
            visuals.widgets.active.bg_stroke = egui::Stroke::NONE;
            visuals.indent_has_left_vline = false;
            ctx.set_visuals(visuals);
            self.applied_theme = Some(theme);
        }
        if let Some(command) = self.keyboard(ctx) {
            self.dispatch(command, ctx, frame);
        }
        let menu = self.menu(ctx);
        let status = self.status(ctx);
        if let Some(command) = menu.or(status) {
            self.dispatch(command, ctx, frame);
        }
        if self.core.state().details_visible {
            if ctx.content_rect().width() < 700.0 {
                egui::TopBottomPanel::bottom("details-narrow")
                    .resizable(true)
                    .default_height(110.0)
                    .max_height(ctx.content_rect().height() * 0.35)
                    .show(ctx, |ui| self.details(ui));
            } else {
                egui::SidePanel::right("details")
                    .resizable(true)
                    .default_width(220.0)
                    .min_width(140.0)
                    .max_width(ctx.content_rect().width() * 0.35)
                    .show(ctx, |ui| self.details(ui));
            }
        }
        if let Some(command) = self.welcome(ctx) {
            self.dispatch(command, ctx, frame);
        }
        self.about(ctx);
        if let Some(command) = self.palette(ctx) {
            self.dispatch(command, ctx, frame);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.core.shutdown();
    }
}

#[cfg(test)]
mod tests;
