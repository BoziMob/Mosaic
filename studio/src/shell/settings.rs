use super::{CLOSE_AUXILIARY_PANE, SHORTCUTS, Studio, forms::form_text_edit};
use eframe::egui;
use studio_core::{BuildSettings, Command, Theme};

#[derive(Default)]
pub(super) struct Settings {
    pub(super) active: bool,
    query: String,
    confirmation: Option<Command>,
    focused: bool,
    build: Option<BuildSettings>,
}

impl Studio {
    pub(super) fn open_settings(&mut self, confirmation: Option<Command>) {
        let settings = self.settings.get_or_insert_with(Settings::default);
        settings.active = true;
        settings.focused = false;
        if let Some(command) = confirmation {
            settings.query.clear();
            settings.confirmation = Some(command);
        }
        self.editor.reveal_active_tab = true;
    }

    pub(super) fn settings_active(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.active)
    }

    pub(super) fn settings_page(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(settings) = &mut self.settings {
                settings.active = true;
            }
            let (_, close) = super::workspace::editor_tab(
                ui,
                egui::Id::new("standalone-settings-tab"),
                "Settings",
                true,
            );
            if close.clicked() {
                self.settings = None;
                return;
            }
            ui.separator();
            self.settings(ui);
        });
    }

    pub(super) fn settings(&mut self, ui: &mut egui::Ui) {
        let Some(mut settings) = self.settings.take() else {
            return;
        };
        let mut chosen = None;
        let mut theme = self.core.state().theme;
        let mut advanced = self.core.state().advanced;
        let build = settings
            .build
            .get_or_insert_with(|| self.core.state().build.settings.clone());
        let mut save_build = None;
        let response = form_text_edit(
            ui,
            egui::TextEdit::singleline(&mut settings.query)
                .hint_text("Search settings")
                .desired_width(f32::INFINITY),
        );
        if !settings.focused {
            response.request_focus();
            settings.focused = true;
        }
        let query = settings.query.trim().to_lowercase();
        let matches = |keywords: &str| query.split_whitespace().all(|word| keywords.contains(word));
        if let Some(command) = settings.confirmation {
            let message = if command == Command::ResetPreferences {
                "Restore the default theme and advanced mode?"
            } else {
                "Remove all projects from the recent list?"
            };
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(message);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        settings.confirmation = None;
                    }
                    if ui
                        .add_enabled(
                            self.core.availability(command).is_enabled(),
                            egui::Button::new(command.title()),
                        )
                        .clicked()
                    {
                        chosen = Some(command);
                        settings.confirmation = None;
                    }
                });
            });
        }
        ui.separator();
        let writable = self
            .core
            .availability(Command::ResetPreferences)
            .is_enabled();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut matched = false;
                if matches("appearance theme system light dark") {
                    matched = true;
                    ui.heading("Appearance");
                    ui.add_enabled_ui(writable, |ui| {
                        let label = ui.label("Theme");
                        egui::ComboBox::from_id_salt("settings-theme")
                            .icon(super::icons::combo_icon)
                            .selected_text(theme_name(theme))
                            .show_ui(ui, |ui| {
                                for option in [Theme::System, Theme::Light, Theme::Dark] {
                                    ui.selectable_value(&mut theme, option, theme_name(option));
                                }
                            }).response.labelled_by(label.id);
                    });
                    ui.add_space(10.0);
                }
                if matches("general advanced mode preferences reset recent projects clear storage") {
                    matched = true;
                    ui.heading("General");
                    ui.add_enabled(writable, egui::Checkbox::new(&mut advanced, "Advanced mode"));
                    ui.horizontal_wrapped(|ui| {
                        for (command, title) in [
                            (Command::ResetPreferences, "Reset Preferences…"),
                            (Command::ClearRecents, "Clear Recent Projects…"),
                        ] {
                            if self.command_button(ui, command, title) {
                                settings.confirmation = Some(command);
                            }
                        }
                    });
                    ui.add_space(10.0);
                }
                let shortcut_keywords = SHORTCUTS.iter()
                    .map(|(command, _, _)| command.title().to_lowercase())
                    .collect::<Vec<_>>().join(" ");
                if matches(&format!("keyboard shortcuts assignments edit close active pane {shortcut_keywords}")) {
                    matched = true;
                    ui.heading("Keyboard Shortcuts");
                    egui::Grid::new("shortcut-assignments").show(ui, |ui| {
                        for (command, modifiers, key) in SHORTCUTS {
                            ui.label(command.title());
                            ui.label(ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(modifiers, key)));
                            ui.end_row();
                        }
                        ui.label("Close Active Pane");
                        ui.label(ui.ctx().format_shortcut(&CLOSE_AUXILIARY_PANE));
                        ui.end_row();
                    });
                    ui.add_enabled(false, egui::Button::new("Edit Shortcuts"))
                        .on_disabled_hover_text("Shortcut assignments are read-only.");
                    ui.add_space(10.0);
                }
                if matches("about mosaic studio version release bozimob engineering website") {
                    matched = true;
                    ui.heading("About");
                    self.about_content(ui);
                }
                if matches("build jobs parallelism docker image source published builder storage log retention history") {
                    matched = true;
                    ui.heading("Build");
                    ui.add_enabled_ui(writable, |ui| {
                        let mut jobs = build.jobs.unwrap_or(0);
                        ui.horizontal(|ui| {
                            ui.label("Parallel jobs");
                            if ui.add(egui::DragValue::new(&mut jobs).range(0..=1024)).changed() {
                                build.jobs = (jobs != 0).then_some(jobs);
                            }
                            ui.weak("0 uses the builder default");
                        });
                        ui.heading("Docker");
                        ui.radio_value(&mut build.source, false, "Published builder image");
                        ui.radio_value(&mut build.source, true, "Build from framework source");
                        ui.add_enabled_ui(!build.source, |ui| {
                            form_text_edit(ui, egui::TextEdit::singleline(&mut build.image).hint_text("Builder image"));
                        });
                        ui.heading("Storage");
                        ui.horizontal(|ui| {
                            ui.label("Retained build logs");
                            ui.add(egui::DragValue::new(&mut build.log_limit).range(1..=500));
                        });
                        if ui.add_enabled(*build != self.core.state().build.settings, egui::Button::new("Save Build Settings")).clicked() {
                            save_build = Some(build.clone());
                        }
                    });
                    ui.add_space(10.0);
                }
                for (section, message) in [
                    ("Editor", "Source tabs use a monospaced font and manual saving."),
                    ("Devices", "Use Tools → Devices to discover Mosaic devices and launch QEMU."),
                ] {
                    if matches(&format!("{} {}", section.to_lowercase(), message.to_lowercase())) {
                        matched = true;
                        ui.heading(section);
                        ui.weak(message);
                        ui.add_space(10.0);
                    }
                }
                if !matched {
                    ui.weak("No matching settings.");
                }
            });
        if theme != self.core.state().theme {
            self.core.set_theme(theme);
        }
        if advanced != self.core.state().advanced {
            self.core.set_advanced(advanced);
        }
        if let Some(build) = save_build {
            self.core.set_build_settings(build);
        }
        if let Some(command) = chosen {
            self.core.execute(command);
        }
        self.settings = Some(settings);
    }
}

fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "System",
        Theme::Light => "Light",
        Theme::Dark => "Dark",
    }
}
