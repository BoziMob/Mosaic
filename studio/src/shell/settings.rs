use super::{Studio, forms::form_text_edit};
use eframe::egui;
use studio_core::{BuildSettings, Command, Theme};

mod shortcuts;

#[derive(Default)]
pub(super) struct Settings {
    pub(super) active: bool,
    query: String,
    confirmation: Option<Command>,
    focused: bool,
    scroll_to_top: bool,
    section: Section,
    build: Option<BuildSettings>,
    shortcuts: shortcuts::Editor,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Section {
    #[default]
    Appearance,
    General,
    KeyboardShortcuts,
    Build,
    Editor,
    Devices,
    About,
}

impl Section {
    const ALL: [Self; 7] = [
        Self::Appearance,
        Self::General,
        Self::KeyboardShortcuts,
        Self::Build,
        Self::Editor,
        Self::Devices,
        Self::About,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::General => "General",
            Self::KeyboardShortcuts => "Keyboard Shortcuts",
            Self::Build => "Build",
            Self::Editor => "Editor",
            Self::Devices => "Devices",
            Self::About => "About",
        }
    }
}

impl Settings {
    fn section_picker(&mut self, ui: &mut egui::Ui) {
        let searching = !self.query.trim().is_empty();
        let title = if searching {
            "Search results"
        } else {
            self.section.title()
        };
        let sections = |ui: &mut egui::Ui| {
            for section in Section::ALL {
                if ui
                    .selectable_label(!searching && self.section == section, section.title())
                    .clicked()
                {
                    self.section = section;
                    self.query.clear();
                }
            }
        };
        if ui.available_width() < 400.0 {
            egui::ComboBox::from_id_salt("settings-section")
                .icon(super::icons::combo_icon)
                .selected_text(title)
                .show_ui(ui, sections);
        } else {
            egui::SidePanel::left(ui.id().with("settings-sections"))
                .exact_width(150.0)
                .resizable(false)
                .show_inside(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.with_layout(
                            egui::Layout::top_down_justified(egui::Align::Min),
                            sections,
                        );
                    });
                });
        }
    }
}

impl Studio {
    pub(super) fn open_settings(&mut self, confirmation: Option<Command>) {
        let settings = self.settings.get_or_insert_with(Settings::default);
        settings.active = true;
        settings.focused = false;
        if let Some(command) = confirmation {
            settings.section = Section::General;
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

    pub(super) fn open_build_server_settings(&mut self) {
        self.open_settings(None);
        let settings = self.settings.as_mut().expect("settings opened");
        settings.section = Section::Build;
        settings.query.clear();
        settings.scroll_to_top = true;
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
        if let Some(command) = settings.confirmation {
            let message = if command == Command::ResetPreferences {
                "Restore default appearance, advanced mode, build settings and keyboard shortcuts?"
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
        settings.section_picker(ui);
        let query = settings.query.trim().to_lowercase();
        let section = query.is_empty().then_some(settings.section);
        let visible = |candidate, keywords: &str| {
            section.map_or_else(
                || query.split_whitespace().all(|word| keywords.contains(word)),
                |selected| selected == candidate,
            )
        };
        let writable = self
            .core
            .availability(Command::ResetPreferences)
            .is_enabled();
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("settings-content", section))
            .auto_shrink([false, false]);
        if response.changed() || std::mem::take(&mut settings.scroll_to_top) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| scroll.show(ui, |ui| {
                let mut matched = false;
                if visible(Section::Appearance, "appearance theme system light dark") {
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
                if visible(Section::General, "general advanced mode preferences reset recent projects clear storage") {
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
                if section.is_none_or(|selected| selected == Section::KeyboardShortcuts) {
                    matched |= settings.shortcuts.show(ui, &mut self.core, &query, writable);
                }
                if visible(Section::About, "about mosaic studio version release bozimob engineering website") {
                    matched = true;
                    ui.heading("About");
                    self.about_content(ui);
                }
                if visible(Section::Build, "build jobs parallelism docker image source published builder storage log retention history server ssh remote host mirrors shared state sstate cache downloads hash equivalence upstream") {
                    matched = true;
                    ui.heading("Build");
                    let build = settings
                        .build
                        .get_or_insert_with(|| self.core.state().build.settings.clone());
                    ui.add_enabled_ui(writable, |ui| {
                        let mut jobs = build.jobs.unwrap_or(0);
                        ui.horizontal(|ui| {
                            ui.label("Parallel jobs");
                            if ui.add(egui::DragValue::new(&mut jobs).range(0..=1024)).changed() {
                                build.jobs = (jobs != 0).then_some(jobs);
                            }
                            ui.weak("0 uses the builder default");
                        });
                        ui.heading("Build Servers");
                        ui.weak("Use an OpenSSH host alias or user@host. Choose the build location in the project toolbar.");
                        location_fields(ui, &mut build.servers, "SSH host", "Add Build Server");
                        ui.heading("Yocto Mirrors");
                        ui.weak("Mirror URLs must be reachable from the selected builder.");
                        ui.label("Shared-state cache");
                        location_fields(ui, &mut build.mirrors.sstate, "https://cache.example.com/sstate", "Add shared-state mirror");
                        ui.label("Source downloads");
                        location_fields(ui, &mut build.mirrors.sources, "https://cache.example.com/sources", "Add source mirror");
                        let label = ui.label("Upstream hash equivalence server");
                        let mut server = build.mirrors.hash_server_upstream.clone().unwrap_or_default();
                        if form_text_edit(ui, egui::TextEdit::singleline(&mut server).hint_text("Optional host:port or WebSocket URL"))
                            .labelled_by(label.id)
                            .changed()
                        {
                            build.mirrors.hash_server_upstream = (!server.is_empty()).then_some(server);
                        }
                        ui.heading("Local Docker");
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
                if visible(Section::Editor, "editor source tabs monospaced font manual saving") {
                    matched = true;
                    ui.heading("Editor");
                    ui.weak("Source tabs use a monospaced font and manual saving.");
                    ui.add_space(10.0);
                }
                if visible(Section::Devices, "devices discovery discover mounted root filesystem refresh mosaic os version launch qemu virtual machine connect deploy app service control live logs terminal monitor debug flash image") {
                    matched = true;
                    ui.heading("Devices");
                    if let Some(command) = self.show_device_controls(ui) {
                        chosen = Some(command);
                    }
                    ui.add_space(10.0);
                }
                if !matched {
                    ui.weak("No matching settings.");
                }
            }));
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
            // QEMU status is already visible here, so keep Settings open when launching.
            if command == Command::LaunchQemu {
                self.devices.launch_qemu(&mut self.core);
            } else {
                self.core.execute(command);
            }
        }
        self.settings = Some(settings);
    }
}

fn location_fields(ui: &mut egui::Ui, values: &mut Vec<String>, hint: &str, add_label: &str) {
    let mut remove = None;
    for (index, value) in values.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            form_text_edit(ui, egui::TextEdit::singleline(value).hint_text(hint));
            if ui.button("Remove").clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        values.remove(index);
    }
    if ui.button(add_label).clicked() {
        values.push(String::new());
    }
}

fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "System",
        Theme::Light => "Light",
        Theme::Dark => "Dark",
    }
}
