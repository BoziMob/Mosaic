use eframe::egui::{self, Color32, RichText, Vec2};
use std::{
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
};
use studio_core::{Command, Core, Effect, TaskStatus, Theme};

mod analysis;
mod build;
mod devices;
mod editor;
mod explorer;
mod forms;
mod icons;
mod keybindings;
mod layers;
mod managed;
mod menu;
mod onboarding;
mod palette;
mod sbom;
mod settings;
mod shutdown;
mod terminal;
mod workspace;

const ORANGE: Color32 = Color32::from_rgb(166, 66, 0);
pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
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

enum ProjectPicker {
    Core(u64),
    Switch(u64),
}

use icons::command_row;

fn limit_popup_width(ui: &mut egui::Ui, maximum: f32) {
    let viewport_width = ui.ctx().content_rect().width();
    ui.set_max_width(maximum.min((viewport_width - 36.0).max(0.0)));
}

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
    #[cfg(target_os = "macos")]
    native_menu: Option<menu::macos::NativeMenu>,
    logo: egui::TextureHandle,
    picker: Option<(ProjectPicker, Picker)>,
    open_after_close: Option<PathBuf>,
    about: bool,
    palette: Option<palette::Palette>,
    applied_theme: Option<egui::Theme>,
    creation: Option<onboarding::Creation>,
    confirm_project_upgrade: bool,
    folder_picker: Option<Picker>,
    settings: Option<settings::Settings>,
    quit: shutdown::Quit,
    editor: editor::Editor,
    explorer: explorer::Explorer,
    last_auxiliary_pane: Option<(u64, Command)>,
    forms: forms::Forms,
    managed: managed::Managed,
    terminals: terminal::Terminals,
    build: build::BuildUi,
    devices: devices::Devices,
    analysis: Option<analysis::Viewer>,
    sbom: Option<sbom::Viewer>,
    pending_command: Option<Command>,
}

impl Studio {
    pub(crate) fn new(
        ctx: &egui::Context,
        image: image::RgbaImage,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let wake = ctx.clone();
        let core = Core::new(move || wake.request_repaint())?;
        let studio = Self::with_core(ctx, image, core);
        #[cfg(target_os = "macos")]
        let studio = Self {
            native_menu: menu::macos::NativeMenu::install(ctx),
            ..studio
        };
        Ok(studio)
    }

    fn with_core(ctx: &egui::Context, image: image::RgbaImage, core: Core) -> Self {
        ctx.all_styles_mut(|style| style.spacing.scroll.bar_width = 5.0);
        let size = [image.width() as usize, image.height() as usize];
        let logo = ctx.load_texture(
            "mosaic-logo",
            egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
            egui::TextureOptions::LINEAR,
        );
        Self {
            core,
            #[cfg(target_os = "macos")]
            native_menu: None,
            logo,
            picker: None,
            open_after_close: None,
            about: false,
            palette: None,
            applied_theme: None,
            creation: None,
            confirm_project_upgrade: false,
            folder_picker: None,
            settings: None,
            quit: shutdown::Quit::Idle,
            editor: editor::Editor::default(),
            explorer: explorer::Explorer::default(),
            last_auxiliary_pane: None,
            forms: forms::Forms::default(),
            managed: managed::Managed::default(),
            terminals: terminal::Terminals::default(),
            build: build::BuildUi::default(),
            devices: devices::Devices::default(),
            analysis: None,
            sbom: None,
            pending_command: None,
        }
    }

    fn availability(&self, command: Command) -> studio_core::Availability {
        if command == Command::CloseProject && self.devices.flash.flashing() {
            return studio_core::Availability::Disabled("Wait for the SD card flash to finish");
        }
        if build::action(command).is_some() && self.terminals.builder_active() {
            return studio_core::Availability::Disabled(
                "Stop the Builder Terminal before building",
            );
        }
        if command == Command::CloseProject
            && (self.build.locked() || self.core.build_close_confirmation())
            && !self.core.state().shutting_down()
        {
            return studio_core::Availability::Enabled;
        }
        if self.build.locked()
            && (build::action(command).is_some()
                || matches!(
                    command,
                    Command::LaunchQemu
                        | Command::CloseProject
                        | Command::CloseTab
                        | Command::NextTab
                        | Command::PreviousTab
                        | Command::SaveFile
                        | Command::Undo
                        | Command::Redo
                        | Command::FindInProject
                        | Command::ValidateProject
                        | Command::ClearBuildLogs
                ))
        {
            return studio_core::Availability::Disabled("Preparing build");
        }
        if self.settings_active() {
            match command {
                Command::CloseTab
                    if !self.core.state().shutting_down()
                        && self.core.state().build.active.is_none() =>
                {
                    return studio_core::Availability::Enabled;
                }
                Command::SaveFile | Command::Undo | Command::Redo => {
                    return studio_core::Availability::Disabled("No source or form tab is active");
                }
                _ => {}
            }
        }
        if matches!(command, Command::NextTab | Command::PreviousTab)
            && self.settings.is_some()
            && !self.core.state().busy
            && self.core.state().build.active.is_none()
            && !self.core.state().shutting_down()
            && self
                .core
                .state()
                .project
                .as_ref()
                .is_some_and(|project| !project.workspace.tabs.is_empty())
        {
            return studio_core::Availability::Enabled;
        }
        let availability = self.core.availability(command);
        if !availability.is_enabled() {
            return availability;
        }
        if let Some(path) = self
            .core
            .state()
            .project
            .as_ref()
            .and_then(|p| p.workspace.active_tab.as_deref())
            && self.is_form(path)
        {
            return match command {
                Command::SaveFile if self.core.state().busy => {
                    studio_core::Availability::Disabled("Workspace operation in progress")
                }
                Command::SaveFile if !self.forms.is_dirty(path) => {
                    studio_core::Availability::Disabled("No unsaved changes")
                }
                Command::Undo if !self.forms.available(path, true) => {
                    studio_core::Availability::Disabled("Nothing to undo")
                }
                Command::Redo if !self.forms.available(path, false) => {
                    studio_core::Availability::Disabled("Nothing to redo")
                }
                _ => availability,
            };
        }
        self.editor.availability(command, &self.core)
    }

    fn is_form(&self, path: &std::path::Path) -> bool {
        self.core.state().project.as_ref().is_some_and(|p| {
            path == std::path::Path::new("mosaic-project.json")
                || p.manifest_text.contains_key(path)
        })
    }

    fn dispatch(&mut self, command: Command, ctx: &egui::Context, frame: &eframe::Frame) {
        if command == Command::CancelBuild && self.build.locked() {
            self.build.cancel_preparation();
            return;
        }
        if !self.availability(command).is_enabled()
            || self.build_command(command)
            || self.editor_command(command)
        {
            return;
        }
        if command == Command::LaunchQemu {
            self.devices.launch_qemu(&mut self.core);
            return;
        }
        if matches!(command, Command::ResetPreferences | Command::ClearRecents) {
            self.open_settings(Some(command));
            return;
        }
        if command == Command::Cancel {
            self.picker = None;
        }
        match self.core.execute(command) {
            Some(Effect::PickProject { request }) => {
                let title = if command == Command::ValidateProject {
                    "Validate Project"
                } else {
                    "Open Project"
                };
                self.pick_project(ctx, frame, ProjectPicker::Core(request), title);
            }
            Some(Effect::NewProject { example }) => {
                self.creation = Some(onboarding::Creation::new(example));
            }
            Some(Effect::Settings) => self.open_settings(None),
            Some(Effect::Devices) => {
                self.devices.open(&self.core);
                ctx.request_repaint();
            }
            Some(Effect::ImageAnalysis) => self.analysis = analysis::Viewer::open(&self.core),
            Some(Effect::SoftwareBillOfMaterials) => self.sbom = sbom::Viewer::open(&self.core),
            Some(Effect::Documentation) => {
                ctx.open_url(egui::OpenUrl::new_tab("https://docs.bozi.no/Mosaic"));
            }
            Some(Effect::About) => self.about = true,
            Some(Effect::CommandPalette) => self.palette = Some(palette::Palette::default()),
            None => {}
        }
    }

    fn pick_project(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        request: ProjectPicker,
        title: &str,
    ) {
        let dialog = rfd::AsyncFileDialog::new()
            .set_parent(frame)
            .set_title(title)
            .set_file_name("mosaic-project.json")
            .add_filter("Project JSON", &["json"]);
        self.picker = Some((request, Box::pin(dialog.pick_file())));
        ctx.request_repaint();
    }

    fn can_switch_project(&self) -> bool {
        self.picker.is_none()
            && !self.editor.close_pending()
            && !self.devices.flash.flashing()
            && !self.build.locked()
            && !self.core.build_close_confirmation()
            && self.core.availability(Command::CloseProject).is_enabled()
    }

    fn request_project_switch(&mut self, path: PathBuf) {
        if !self.can_switch_project()
            || self
                .core
                .state()
                .project
                .as_ref()
                .is_some_and(|project| project.root.join("mosaic-project.json") == path)
        {
            return;
        }
        if self.forms.dirty_count() > 0 {
            self.editor
                .request_close_dirty(editor::CloseTarget::SwitchProject(path));
        } else if self
            .editor
            .request_close(editor::CloseTarget::SwitchProject(path.clone()))
        {
            self.close_for_project_switch(path);
        }
    }

    fn close_for_project_switch(&mut self, path: PathBuf) {
        if self.can_switch_project() {
            self.core.execute(Command::CloseProject);
            self.open_after_close = Some(path);
        }
    }

    fn finish_project_switch(&mut self) {
        if !self.core.state().busy
            && let Some(path) = self.open_after_close.take()
            && self.core.state().project.is_none()
        {
            self.core.open_recent(path);
        }
    }

    fn shortcut_label(&self, ctx: &egui::Context, command: Command) -> Option<String> {
        keybindings::bindings(
            &self.core.state().shortcut_overrides,
            keybindings::Target::Command(command),
        )
        .first()
        .map(|binding| keybindings::format(ctx, binding))
    }

    fn command_button(&self, ui: &mut egui::Ui, command: Command, label: &str) -> bool {
        let shortcut = self.shortcut_label(ui.ctx(), command);
        let response = command_row(ui, command, self.availability(command), label, |button| {
            if let Some(shortcut) = shortcut {
                button.shortcut_text(shortcut)
            } else {
                button
            }
        });
        let response = if let Some(preview) =
            build::action(command).and_then(|action| self.core.preview_build_command(action))
        {
            response.on_hover_text(preview)
        } else {
            response
        };
        response.clicked()
    }

    fn menu(&self, ctx: &egui::Context) -> Option<Command> {
        #[cfg(target_os = "macos")]
        if self.native_menu.is_some() {
            return None;
        }
        let mut chosen = None;
        egui::TopBottomPanel::top("menu")
            .show_separator_line(false)
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .show(ctx, |ui| {
                egui::MenuBar::new()
                    .style(|style: &mut egui::Style| {
                        egui::containers::menu::menu_style(style);
                        style.spacing.button_padding = egui::vec2(10.0, 4.0);
                        style.spacing.item_spacing.x = 2.0;
                        style.spacing.interact_size.y = 28.0;
                    })
                    .ui(ui, |ui| {
                        for (title, entries) in menu::MENUS {
                            ui.menu_button(*title, |ui| {
                                for entry in *entries {
                                    match entry {
                                        menu::Entry::Item(command, label) => {
                                            if self.command_button(
                                                ui,
                                                *command,
                                                label.unwrap_or_else(|| command.title()),
                                            ) {
                                                chosen = Some(*command);
                                                ui.close();
                                            }
                                        }
                                        menu::Entry::Separator => {
                                            ui.separator();
                                        }
                                    };
                                }
                            });
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(VERSION).small().weak());
                        });
                    });
            });
        chosen
    }

    fn status(&self, ctx: &egui::Context) -> Option<Command> {
        let mut chosen = None;
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if let Some(active) = &self.core.state().build.active {
                    ui.spinner();
                    match &self.core.state().build.remote_connection {
                        Some(studio_core::RemoteConnection::Disconnected(error)) => {
                            ui.label("Remote build disconnected").on_hover_text(error);
                        }
                        _ => {
                            ui.label(&active.phase);
                        }
                    }
                    if let Some(error) = &self.core.state().build.remote_cancel_error {
                        ui.label("Remote cancellation unconfirmed")
                            .on_hover_text(error);
                    }
                    if active.cancelling && self.core.watching_remote_build() {
                        ctx.request_repaint_after(std::time::Duration::from_secs(1));
                    }
                    if let Some(percent) = active.percent {
                        ui.add(
                            egui::ProgressBar::new(f32::from(percent) / 100.0).show_percentage(),
                        );
                    }
                    for command in [Command::CancelBuild, Command::ForceStopBuild] {
                        if self.core.availability(command).is_enabled()
                            && self.command_button(ui, command, command.title())
                        {
                            chosen = Some(command);
                        }
                    }
                } else if self.build.locked() {
                    ui.spinner();
                    ui.label(if self.build.preparing_validation() {
                        "Preparing project validation"
                    } else {
                        "Saving drafts before build"
                    });
                    if ui.button("Cancel preparation").clicked() {
                        chosen = Some(Command::CancelBuild);
                    }
                } else if let Some(job) = &self.core.state().git_bundle {
                    ui.spinner();
                    ui.label(if job.cancelling() {
                        "Cancelling Git bundle operation"
                    } else {
                        &job.progress
                    });
                } else {
                    match &self.core.state().task {
                        Some(TaskStatus::Picking { .. }) => {
                            ui.label("Choosing project");
                        }
                        Some(TaskStatus::Running { progress, .. }) => {
                            ui.spinner();
                            ui.label(progress);
                        }
                        None if self.core.state().busy => {
                            ui.spinner();
                            ui.label("Working…");
                        }
                        None => {
                            ui.label("Ready");
                        }
                    }
                }
                ui.separator();
                ui.label("Tasks");
                if self.availability(Command::Cancel).is_enabled()
                    && self.command_button(ui, Command::Cancel, "Cancel")
                {
                    chosen = Some(Command::Cancel);
                }
                if !self.devices.is_open()
                    && let Some(status) = self.devices.flash.status()
                    && self.command_button(ui, Command::Devices, status)
                {
                    chosen = Some(Command::Devices);
                }
                if let Some(project) = &self.core.state().project {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let command = Command::ToggleDetails;
                        let visible = project.workspace.details_visible;
                        if command_row(
                            ui,
                            command,
                            self.core.availability(command),
                            "Details",
                            |button| button.selected(visible).frame_when_inactive(visible),
                        )
                        .on_hover_text("Show or hide validation and terminals")
                        .clicked()
                        {
                            chosen = Some(command);
                        }
                    });
                }
            });
        });
        chosen
    }

    fn error_bar(&mut self, ctx: &egui::Context) {
        if let Some(error) = &self.core.state().error {
            let mut dismiss = false;
            egui::TopBottomPanel::top("project-error").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                    dismiss = ui.button("Dismiss").clicked();
                });
            });
            if dismiss {
                self.core.dismiss_error();
            }
        }
    }

    fn about_content(&self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((self.logo.id(), Vec2::splat(44.0))));
                    ui.vertical(|ui| {
                        ui.heading("Mosaic Studio");
                        ui.label(format!("Version {VERSION}"));
                    });
                });
                ui.add_space(6.0);
                ui.label(AUTHORS);
                ui.hyperlink_to("bozi.no", "https://bozi.no");
                icons::collapsing(ui, "Lucide icons license", |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(160.0)
                        .show(ui, |ui| {
                            ui.label(icons::LICENSE);
                        });
                });
                icons::collapsing(ui, "Syntax grammar licenses", |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(160.0)
                        .show(ui, |ui| {
                            ui.label(studio_editor::grammar_notices());
                        });
                });
            });
    }

    fn about(&mut self, ctx: &egui::Context) {
        if self.about {
            let mut close = false;
            egui::Modal::new(egui::Id::new("about")).show(ctx, |ui| {
                ui.set_max_width(360.0);
                self.about_content(ui);
                ui.add_space(12.0);
                close = ui.button("Close").clicked();
            });
            if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.about = false;
            }
        }
    }

    fn commands_blocked(&self) -> bool {
        self.quit != shutdown::Quit::Idle
            || self.editor.close_pending()
            || self.editor.search_open()
            || self.shortcut_recording()
            || self.about
            || self.palette.is_some()
            || self.creation.is_some()
            || self.confirm_project_upgrade
            || self.managed.pending()
            || self.devices.is_open()
            || self.analysis.is_some()
            || self.sbom.is_some()
            || matches!(self.core.state().task, Some(TaskStatus::Picking { .. }))
    }

    fn local_text_focus(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|memory| memory.focused())
            .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
            && !self.editor.text_focused(ctx, &self.core)
    }

    #[cfg(target_os = "macos")]
    fn native_command_enabled(&self, ctx: &egui::Context, command: Command) -> bool {
        !self.commands_blocked()
            && self.availability(command).is_enabled()
            && !(matches!(command, Command::Undo | Command::Redo) && self.local_text_focus(ctx))
    }

    fn keyboard(&self, ctx: &egui::Context) -> Option<Command> {
        if self.commands_blocked() {
            return None;
        }
        let local_text_focus = self.local_text_focus(ctx);
        let details_visible = self
            .core
            .state()
            .project
            .as_ref()
            .is_some_and(|project| project.workspace.details_visible);
        let terminal_focus = details_visible && self.terminals.input_focused(ctx);
        let close_pane = self.auxiliary_pane_to_close(ctx, terminal_focus);
        let overrides = &self.core.state().shortcut_overrides;
        let mut command = None;
        let mut consumed_tab = false;
        let mut consumed_key = false;
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                if std::mem::take(&mut consumed_key) && matches!(event, egui::Event::Text(_)) {
                    // Alt shortcuts can also generate a text event for the same press.
                    return false;
                }
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = *event
                else {
                    return true;
                };
                let Some(target) = keybindings::Target::all()
                    .find(|&target| keybindings::matches(overrides, target, key, modifiers))
                else {
                    return true;
                };
                let candidate = match target {
                    keybindings::Target::Command(command) => command,
                    keybindings::Target::CloseActivePane => {
                        let Some(command) = close_pane else {
                            return true;
                        };
                        command
                    }
                };
                if local_text_focus
                    && matches!(
                        candidate,
                        Command::Undo | Command::Redo | Command::SaveFile | Command::FindInProject
                    )
                {
                    return true;
                }
                if terminal_focus
                    && modifiers.ctrl
                    && !modifiers.mac_cmd
                    && !matches!(
                        candidate,
                        Command::NextTab | Command::PreviousTab | Command::CommandPalette
                    )
                {
                    return true;
                }
                consumed_key = true;
                consumed_tab |= key == egui::Key::Tab;
                if (!repeat
                    || matches!(
                        candidate,
                        Command::Undo | Command::Redo | Command::NextTab | Command::PreviousTab
                    ))
                    && self.availability(candidate).is_enabled()
                {
                    command.get_or_insert(candidate);
                }
                false
            });
        });
        if consumed_tab {
            // egui registers Tab for focus traversal before the app handles shortcuts.
            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        }
        command
    }

    fn palette(&mut self, ctx: &egui::Context) -> Option<Command> {
        let mut palette = self.palette.take()?;
        let (close, command) = palette.show(
            ctx,
            |command| self.availability(command),
            |command| self.shortcut_label(ctx, command),
        );
        if !close {
            self.palette = Some(palette);
        }
        command
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some((_, future)) = &mut self.picker {
            let waker = Waker::from(Arc::new(Repaint(ctx.clone())));
            let mut context = Context::from_waker(&waker);
            if let Poll::Ready(file) = future.as_mut().poll(&mut context) {
                let (request, _) = self.picker.take().expect("active picker");
                let path = file.map(|f| f.path().to_owned());
                match request {
                    ProjectPicker::Core(request) => self.core.project_picked(request, path),
                    ProjectPicker::Switch(session) if session == self.core.state().session => {
                        if let Some(path) = path {
                            self.request_project_switch(path);
                        }
                    }
                    ProjectPicker::Switch(_) => {}
                }
            }
        }
        self.core.drain();
        self.editor.update(&mut self.core);
        self.advance_build();
        self.devices.flash.poll(&self.core);
        #[cfg(target_os = "macos")]
        let actions = self
            .native_menu
            .as_ref()
            .map_or_else(Vec::new, menu::macos::NativeMenu::take_actions);
        #[cfg(target_os = "macos")]
        let quit_from_menu = actions
            .iter()
            .any(|action| matches!(action, menu::macos::Action::Quit));
        #[cfg(not(target_os = "macos"))]
        let quit_from_menu = false;
        self.handle_close_request(ctx, quit_from_menu);
        self.finish_project_switch();
        self.core
            .set_system_dark(ctx.system_theme() == Some(egui::Theme::Dark));

        let theme = match self.core.state().theme {
            Theme::System => ctx.system_theme().unwrap_or(egui::Theme::Light),
            Theme::Light => egui::Theme::Light,
            Theme::Dark => egui::Theme::Dark,
        };
        if self.applied_theme != Some(theme) {
            let mut visuals = match theme {
                egui::Theme::Light => egui::Visuals::light(),
                egui::Theme::Dark => egui::Visuals {
                    text_edit_bg_color: Some(Color32::from_gray(24)),
                    ..egui::Visuals::dark()
                },
            };
            let (selection, text) = match theme {
                egui::Theme::Light => (Color32::from_gray(205), Color32::from_gray(20)),
                egui::Theme::Dark => (Color32::from_gray(75), Color32::WHITE),
            };
            visuals.error_fg_color = match theme {
                egui::Theme::Light => Color32::from_rgb(164, 66, 66),
                egui::Theme::Dark => Color32::from_rgb(229, 139, 139),
            };
            visuals.selection.bg_fill = selection;
            visuals.selection.stroke = egui::Stroke::new(1.0_f32, text);
            visuals.widgets.active.bg_stroke = egui::Stroke::NONE;
            visuals.indent_has_left_vline = false;
            ctx.set_visuals(visuals);
            self.applied_theme = Some(theme);
        }
        #[cfg(target_os = "macos")]
        for action in actions {
            if let menu::macos::Action::Command(command) = action
                && !quit_from_menu
                && self.native_command_enabled(ctx, command)
            {
                self.dispatch(command, ctx, frame);
            }
        }
        if self.shortcut_recording() {
            self.shortcut_dialog(ctx);
        } else if let Some(command) = self.keyboard(ctx) {
            self.dispatch(command, ctx, frame);
        }
        let menu = self.menu(ctx);
        let status = self.status(ctx);
        if let Some(command) = menu.or(status) {
            self.dispatch(command, ctx, frame);
        }
        self.error_bar(ctx);
        self.build_notice(ctx);
        let state = self.core.state();
        self.terminals
            .sync_project(state.project.as_ref().map(|_| state.session));
        if self.core.state().project.is_some() {
            self.workspace(ctx);
            if let Some(command) = self.pending_command.take() {
                if command == Command::OpenProject {
                    if self.can_switch_project() {
                        let request = ProjectPicker::Switch(self.core.state().session);
                        self.pick_project(ctx, frame, request, "Open Project");
                    }
                } else {
                    self.dispatch(command, ctx, frame);
                }
            }
        } else if self.settings.is_some() {
            self.settings_page(ctx);
        } else if let Some(action) = self.welcome(ctx) {
            match action {
                onboarding::WelcomeAction::Command(command) => self.dispatch(command, ctx, frame),
                onboarding::WelcomeAction::Open(path) => self.core.open_recent(path),
                onboarding::WelcomeAction::Remove(path) => self.core.remove_recent(path),
                onboarding::WelcomeAction::Locate(path) => {
                    if let Some(Effect::PickProject { request }) = self.core.locate_recent(path) {
                        self.pick_project(
                            ctx,
                            frame,
                            ProjectPicker::Core(request),
                            "Locate Project",
                        );
                    }
                }
            }
        }
        self.creation(ctx, frame);
        let git_blocked = self.configuration_edits_pending() || self.build.locked();
        self.managed.show(
            ctx,
            &mut self.core,
            self.forms
                .is_dirty(std::path::Path::new("mosaic-project.json")),
            git_blocked,
        );
        self.build_dialogs(ctx);
        self.about(ctx);
        if let Some(command) = self.show_devices(ctx) {
            self.dispatch(command, ctx, frame);
        }
        if let Some(viewer) = &mut self.analysis
            && viewer.show(ctx, frame, &self.core)
        {
            self.analysis = None;
        }
        if let Some(viewer) = &mut self.sbom
            && viewer.show(ctx, frame, &self.core)
        {
            self.sbom = None;
        }
        if let Some(command) = self.palette(ctx) {
            self.dispatch(command, ctx, frame);
        }
        self.editor_dialogs(ctx);
        if self.quit == shutdown::Quit::Idle && !self.editor.close_pending() {
            self.devices.flash.show_dialogs(ctx, &self.core);
        }
        self.quit_recovery(ctx);
        #[cfg(target_os = "macos")]
        if let Some(menu) = &self.native_menu {
            menu.refresh(|command| self.native_command_enabled(ctx, command));
        }
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.devices.shutdown();
        self.terminals.shutdown();
        self.core.shutdown();
    }
}

#[cfg(test)]
mod tests;
