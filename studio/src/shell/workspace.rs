use super::{
    ORANGE, Studio,
    build::BuildPanelAction,
    icons::{self, paint_icon},
    terminal::DetailsAction,
};
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};
use studio_core::{Command, Profile, Workspace};

const PROJECT_FILE: &str = "mosaic-project.json";

impl Studio {
    pub(super) fn configuration_edits_pending(&self) -> bool {
        self.forms.dirty_count() > 0 || self.editor.dirty_count() > 0 || self.editor.writing()
    }

    pub(super) fn auxiliary_pane_to_close(
        &self,
        ctx: &egui::Context,
        terminal_focus: bool,
    ) -> Option<Command> {
        let state = self.core.state();
        let workspace = &state.project.as_ref()?.workspace;
        if ctx.memory(|memory| memory.top_modal_layer().is_some()) {
            return None;
        }
        let details = Command::ToggleDetails;
        let explorer = Command::ToggleProjectExplorer;
        let last = self
            .last_auxiliary_pane
            .filter(|(session, _)| *session == state.session)
            .map(|(_, command)| command);
        terminal_focus
            .then_some(details)
            .into_iter()
            .chain(last)
            .chain([details, explorer])
            .find(|&command| {
                let visible = if command == details {
                    workspace.details_visible
                } else {
                    workspace.explorer_visible
                };
                visible && self.availability(command).is_enabled()
            })
    }

    pub(super) fn workspace(&mut self, ctx: &egui::Context) {
        self.forms.poll_picker(ctx);
        if let Some(project) = self.core.state().project.as_ref() {
            self.forms.sync(
                project,
                self.core.state().session,
                self.core.state().busy,
                self.core.state().error.as_deref(),
            );
        }
        let configuration_blocked = self.configuration_edits_pending();
        let state = self.core.state();
        let project = state.project.as_ref().expect("open project");
        let session = egui::Id::new(("workspace", state.session));
        let mut workspace = project.workspace.clone();
        let locked =
            self.build.locked() || state.build.active.is_some() || state.git_bundle.is_some();
        let mut toolbar_command = None;
        let mut server_changed = None;
        let mut build_server_settings_opened = false;
        let mut recent_project = None;
        let mut details_action = None;
        let mut project_settings_opened = false;
        let pane_click = if ctx.memory(|memory| memory.top_modal_layer().is_none()) {
            ctx.input(|input| {
                input
                    .pointer
                    .interact_pos()
                    .filter(|_| input.pointer.any_pressed())
            })
        } else {
            None
        };
        if pane_click.is_some() {
            self.last_auxiliary_pane = None;
        }
        let style = ctx.style();
        let toolbar = egui::TopBottomPanel::top(session.with("toolbar"))
            .show_separator_line(false)
            .frame(
                egui::Frame::side_top_panel(&style)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .fill(style.visuals.panel_fill),
            )
            .show(ctx, |ui| {
                let spacing = ui.spacing_mut();
                spacing.interact_size.y = 28.0;
                spacing.item_spacing = egui::vec2(4.0, 4.0);
                spacing.button_padding = egui::vec2(7.0, 3.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!locked, |ui| {
                        toolbar_command = self.build_toolbar(ui, project, &mut workspace);
                        let mut host = state.build.server.clone();
                        ui.add_enabled_ui(!state.busy && !self.terminals.builder_active(), |ui| {
                            egui::ComboBox::from_id_salt("build-location")
                                .selected_text(host.as_deref().unwrap_or("Local"))
                                .width(84.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut host, None, "Local");
                                    for server in &state.build.settings.servers {
                                        ui.selectable_value(
                                            &mut host,
                                            Some(server.clone()),
                                            server,
                                        );
                                    }
                                    ui.separator();
                                    if ui.selectable_label(false, "+ Add remote builder").clicked()
                                    {
                                        build_server_settings_opened = true;
                                        ui.close();
                                    }
                                })
                                .response
                                .on_hover_text("Build location");
                        });
                        if host != state.build.server {
                            server_changed = Some(host);
                        }
                    });
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        project_settings_opened = self.project_menu(
                            ui,
                            project,
                            &mut workspace,
                            &mut toolbar_command,
                            &mut recent_project,
                        );
                    });
                });
            });
        let rect = toolbar.response.rect;
        let border = style
            .visuals
            .panel_fill
            .lerp_to_gamma(style.visuals.widgets.noninteractive.bg_stroke.color, 0.65);
        ctx.layer_painter(toolbar.response.layer_id).hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(1.0_f32, border),
        );

        if workspace.details_visible {
            let max_height = (ctx.content_rect().height() * 0.40).clamp(80.0, 500.0);
            let panel = egui::TopBottomPanel::bottom(session.with("details"))
                .resizable(true)
                .min_height(80.0)
                .max_height(max_height)
                .default_height(workspace.details_height.min(max_height))
                .show(ctx, |ui| {
                    // Let the panel occupy its allocated height even when the
                    // selected tab has little content, so the resize edge
                    // matches the visible boundary.
                    ui.set_min_height(ui.available_height());
                    details_action = self.terminals.show(
                        ui,
                        &workspace,
                        &mut self.build.panel,
                        &self.core,
                        !locked && !state.busy,
                    );
                });
            if pane_click.is_some_and(|pos| panel.response.rect.contains(pos)) {
                self.last_auxiliary_pane = Some((state.session, Command::ToggleDetails));
            }
            if workspace.details_height <= max_height
                || panel.response.rect.height() < max_height - 1.0
            {
                workspace.details_height = panel.response.rect.height();
            }
        }

        let explorer_command = Command::ToggleProjectExplorer;
        let toggle_explorer = egui::SidePanel::left(session.with("tools"))
            .exact_width(34.0)
            .resizable(false)
            .frame(egui::Frame::side_top_panel(&style).inner_margin(egui::Margin::symmetric(4, 6)))
            .show(ctx, |ui| {
                ui.add_enabled_ui(
                    self.core.availability(explorer_command).is_enabled(),
                    |ui| explorer_button(ui, workspace.explorer_visible),
                )
                .inner
            })
            .inner;

        let mut file_change = None;
        let mut file_opened = false;
        if workspace.explorer_visible {
            let min_width = 80.0;
            let max_width = (ctx.content_rect().width() * 0.46).clamp(min_width, 600.0);
            let panel = egui::SidePanel::left(session.with("explorer"))
                .resizable(true)
                .min_width(min_width)
                .max_width(max_width)
                .default_width(workspace.explorer_width.min(max_width))
                .show(ctx, |ui| {
                    if locked {
                        ui.disable();
                    }
                    (file_change, file_opened) = self.explorer.show(
                        ui,
                        &self.core,
                        project,
                        session,
                        &mut workspace,
                        configuration_blocked,
                    );
                });
            if pane_click.is_some_and(|pos| panel.response.rect.contains(pos)) {
                self.last_auxiliary_pane = Some((state.session, explorer_command));
            }
            if workspace.explorer_width <= max_width
                || panel.response.rect.width() < max_width - 1.0
            {
                workspace.explorer_width = panel.response.rect.width();
            }
        }

        let editor_frame =
            egui::Frame::central_panel(&style).fill(style.visuals.text_edit_bg_color());
        if (project_settings_opened || file_opened)
            && let Some(settings) = &mut self.settings
            && settings.active
        {
            settings.active = false;
            self.editor.reveal_active_tab = true;
        }
        if build_server_settings_opened {
            self.open_build_server_settings();
        }
        egui::CentralPanel::default()
            .frame(editor_frame)
            .show(ctx, |ui| {
                ui.add_enabled_ui(!locked, |ui| {
                    editor(
                        ui,
                        &self.core,
                        &mut self.editor,
                        &mut self.forms,
                        session,
                        &mut workspace,
                        &mut self.settings,
                    );
                });
                if self.settings_active() {
                    self.settings(ui);
                }
            });
        if self
            .core
            .state()
            .project
            .as_ref()
            .is_some_and(|project| workspace != project.workspace)
            && let Some(current) = self.core.workspace_mut()
        {
            *current = workspace;
        }
        if let Some(path) = self.forms.take_navigation()
            && let Some(workspace) = self.core.workspace_mut()
        {
            open_tab(workspace, &path);
        }
        if let Some(request) = self
            .forms
            .layer_request
            .take()
            .or_else(|| self.explorer.take_request())
        {
            if self.forms.is_dirty(Path::new(PROJECT_FILE)) {
                self.managed.block_dirty();
            } else if !request.is_git() || !self.configuration_edits_pending() {
                self.managed.open(request, &mut self.core);
            }
            ctx.request_repaint();
        }
        if let Some(change) = file_change {
            self.core.change_file(change);
        }
        if toggle_explorer {
            self.core.execute(explorer_command);
            ctx.request_repaint();
        }
        match details_action {
            Some(DetailsAction::Minimize) => {
                self.core.execute(Command::ToggleDetails);
                ctx.request_repaint();
            }
            Some(DetailsAction::Validate) => {
                toolbar_command = Some(Command::ValidateProject);
            }
            Some(DetailsAction::Build(BuildPanelAction::OpenLog(id))) => {
                self.core.open_build_log(id)
            }
            Some(DetailsAction::Build(BuildPanelAction::Fetch(id))) => {
                self.core.fetch_remote_artifacts(id);
            }
            Some(DetailsAction::Build(BuildPanelAction::Delete(id))) => {
                self.build.confirm_delete_artifacts(id);
            }
            Some(DetailsAction::Build(BuildPanelAction::ClearLogs)) => {
                toolbar_command = Some(Command::ClearBuildLogs);
            }
            None => {}
        }
        if let Some(host) = server_changed {
            self.core.set_build_server(host);
        }
        self.pending_command = toolbar_command;
        if let Some(path) = recent_project {
            self.request_project_switch(path);
            ctx.request_repaint();
        }
    }

    fn project_menu(
        &self,
        ui: &mut egui::Ui,
        project: &studio_core::ProjectSession,
        workspace: &mut Workspace,
        command: &mut Option<Command>,
        recent_project: &mut Option<PathBuf>,
    ) -> bool {
        let mut opened_settings = false;
        let name = RichText::new(&project.name).font(crate::fonts::medium_ui(ui.ctx(), 13.0));
        let button = dropdown_button(ui, egui::Button::new((name, chevron())));
        let can_switch = self.can_switch_project();
        egui::Popup::menu(&button).width(220.0).show(|ui| {
            if ui
                .add_enabled(
                    !self.build.locked()
                        && self.core.state().build.active.is_none()
                        && !self.core.state().busy
                        && !self.core.state().shutting_down(),
                    egui::Button::new("Project Settings"),
                )
                .clicked()
            {
                open_tab(workspace, Path::new(PROJECT_FILE));
                opened_settings = true;
                ui.close();
            }
            ui.separator();
            ui.strong("Recent Projects");
            let current_file = project.root.join(PROJECT_FILE);
            let mut recents = self
                .core
                .state()
                .recents
                .iter()
                .filter(|recent| recent.path != current_file)
                .peekable();
            if recents.peek().is_none() {
                ui.weak("No other recent projects");
            } else {
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .show(ui, |ui| {
                        for recent in recents {
                            let response = ui.add_enabled(
                                can_switch && recent.available,
                                egui::Button::new(&recent.name).truncate(),
                            );
                            let path = recent.path.display().to_string();
                            let response = if recent.available {
                                response.on_hover_text(path).on_disabled_hover_text(
                                    "Project switching is unavailable during an operation",
                                )
                            } else {
                                response
                                    .on_disabled_hover_text(format!("Project unavailable\n{path}"))
                            };
                            if response.clicked() {
                                *recent_project = Some(recent.path.clone());
                                ui.close();
                            }
                        }
                    });
            }
            ui.separator();
            let availability = if can_switch {
                studio_core::Availability::Enabled
            } else {
                studio_core::Availability::Disabled(
                    "Project switching is unavailable during an operation",
                )
            };
            if super::command_row(
                ui,
                Command::OpenProject,
                availability,
                "Open Project…",
                |button| button,
            )
            .clicked()
            {
                *command = Some(Command::OpenProject);
                ui.close();
            }
            if self.command_button(ui, Command::CloseProject, "Close Project") {
                *command = Some(Command::CloseProject);
                ui.close();
            }
        });
        button.on_hover_text(&project.name);
        opened_settings
    }

    fn build_toolbar(
        &self,
        ui: &mut egui::Ui,
        project: &studio_core::ProjectSession,
        workspace: &mut Workspace,
    ) -> Option<Command> {
        let dots = egui::Id::new("build-overflow");
        let button = egui::Button::new(egui::Atom::custom(dots, egui::vec2(14.0, 14.0)))
            .min_size(egui::vec2(28.0, 28.0))
            .frame_when_inactive(false)
            .atom_ui(ui);
        if let Some(rect) = button.rect(dots) {
            let color = ui.style().interact(&button.response).text_color();
            icons::paint(ui, rect, icons::Icon::Ellipsis, color);
        }
        let overflow = button.response;
        overflow.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "Build actions")
        });
        let mut chosen = None;
        egui::Popup::menu(&overflow)
            .align(egui::RectAlign::BOTTOM_END)
            .show(|ui| {
                for command in [
                    Command::BuildSdk,
                    Command::BuildImageAndSdk,
                    Command::ValidateProject,
                    Command::CleanSelected,
                    Command::CleanProject,
                    Command::RebuildProject,
                    Command::BuildHistory,
                    Command::BuildArtifacts,
                ] {
                    if self.command_button(ui, command, command.title()) {
                        chosen = Some(command);
                        ui.close();
                    }
                }
            });
        overflow.on_hover_text("Build actions");

        let command = Command::BuildImage;
        let availability = self.availability(command);
        let enabled = ui.is_enabled() && availability.is_enabled();
        let slot = egui::Id::new("build-icon");
        let mut label = RichText::new("Build Image").size(13.0);
        if enabled {
            label = label.strong().color(egui::Color32::WHITE);
        }
        let button = egui::Button::new((egui::Atom::custom(slot, egui::vec2(14.0, 14.0)), label));
        let button = if enabled {
            button.fill(ORANGE).stroke(egui::Stroke::NONE)
        } else {
            button
        };
        let mut response = ui.add_enabled(enabled, |ui: &mut egui::Ui| {
            let row = button.atom_ui(ui);
            if let Some(rect) = row.rect(slot) {
                let color = if enabled {
                    egui::Color32::WHITE
                } else {
                    ui.style().interact(&row.response).text_color()
                };
                paint_icon(ui, rect, command, color);
            }
            row.response
        });
        if let studio_core::Availability::Disabled(reason) = availability {
            response = response.on_disabled_hover_text(reason);
        } else if let Some(preview) = self
            .core
            .preview_build_command(studio_core::BuildAction::Image)
        {
            response = response.on_hover_text(preview);
        }
        if response.clicked() {
            chosen = Some(command);
        }
        build_configuration(ui, project, workspace);
        chosen
    }
}

fn explorer_button(ui: &mut egui::Ui, selected: bool) -> bool {
    let command = Command::ToggleProjectExplorer;
    let icon = egui::Id::new("explorer-icon");
    let button = egui::Button::new(egui::Atom::custom(icon, egui::Vec2::splat(15.0)))
        .min_size(egui::Vec2::splat(26.0))
        .selected(selected)
        .frame_when_inactive(selected)
        .atom_ui(ui);
    if let Some(rect) = button.rect(icon) {
        let color = ui
            .style()
            .interact_selectable(&button.response, selected)
            .text_color();
        paint_icon(ui, rect, command, color);
    }
    button.response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            selected,
            command.title(),
        )
    });
    button.response.on_hover_text(command.title()).clicked()
}

fn build_configuration(
    ui: &mut egui::Ui,
    project: &studio_core::ProjectSession,
    workspace: &mut Workspace,
) {
    let targets = project.targets_for_variant(workspace.variant.as_deref());
    let selected = if workspace.targets.is_empty() {
        targets
    } else {
        &workspace.targets
    };
    let target_summary = match selected {
        [] => "No targets".to_owned(),
        [target] => target_name(target).to_owned(),
        targets => format!("{} targets", targets.len()),
    };
    let summary = format!("{} ({target_summary})", profile_name(workspace.profile));
    let target = egui::Id::new("target-icon");
    let text_width = (ui.available_width() - 108.0).clamp(0.0, 215.0);
    let label = egui::WidgetText::from(RichText::new(&summary).size(13.0)).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        text_width,
        egui::TextStyle::Button,
    );
    let button = egui::Button::new((
        egui::Atom::custom(target, egui::vec2(14.0, 14.0)),
        label,
        chevron(),
    ));
    let row = button.truncate().frame_when_inactive(false).atom_ui(ui);
    paint_chevron(ui, &row);
    if let Some(rect) = row.rect(target) {
        icons::paint(
            ui,
            rect,
            icons::Icon::Target,
            ui.style().interact(&row.response).text_color(),
        );
    }
    let menu_height = ui.spacing().combo_height;
    egui::Popup::menu(&row.response)
        .align(egui::RectAlign::BOTTOM_END)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(menu_height)
                .show(ui, |ui| {
                    ui.strong("Build profile");
                    for profile in [Profile::Dev, Profile::Prod] {
                        ui.selectable_value(&mut workspace.profile, profile, profile_name(profile));
                    }
                    if !project.variants.is_empty() {
                        ui.separator();
                        ui.strong("Variant");
                        let previous = workspace.variant.clone();
                        ui.selectable_value(&mut workspace.variant, None, "Default");
                        for variant in &project.variants {
                            ui.selectable_value(
                                &mut workspace.variant,
                                Some(variant.clone()),
                                variant,
                            );
                        }
                        if previous != workspace.variant {
                            workspace.targets.clear();
                        }
                    }
                    ui.separator();
                    ui.strong("Targets");
                    target_checklist(
                        ui,
                        project.targets_for_variant(workspace.variant.as_deref()),
                        &mut workspace.targets,
                    );
                });
        });
    row.response
        .on_hover_text(format!("Build configuration\n{summary}"));
}

fn chevron() -> egui::Atom<'static> {
    egui::Atom::custom(egui::Id::new("chevron"), egui::vec2(10.0, 10.0))
}

fn dropdown_button(ui: &mut egui::Ui, button: egui::Button<'_>) -> egui::Response {
    let row = button.truncate().frame_when_inactive(false).atom_ui(ui);
    paint_chevron(ui, &row);
    row.response
}

fn paint_chevron(ui: &egui::Ui, row: &egui::AtomLayoutResponse) {
    if let Some(rect) = row.rect(egui::Id::new("chevron")) {
        icons::paint(
            ui,
            rect,
            icons::Icon::ChevronDown,
            ui.style().interact(&row.response).text_color(),
        );
    }
}

fn target_checklist(ui: &mut egui::Ui, targets: &[String], selected: &mut Vec<String>) {
    if targets.is_empty() {
        ui.weak("No targets configured");
        return;
    }
    if ui
        .selectable_label(selected.is_empty(), "All targets")
        .clicked()
    {
        selected.clear();
    }
    for target in targets {
        let count = if selected.is_empty() {
            targets.len()
        } else {
            selected.len()
        };
        let mut checked = selected.is_empty() || selected.contains(target);
        if ui
            .add_enabled(
                count > 1 || !checked,
                egui::Checkbox::new(&mut checked, target_name(target)),
            )
            .changed()
        {
            if selected.is_empty() {
                selected.extend_from_slice(targets);
            }
            if checked {
                selected.push(target.clone());
            } else {
                selected.retain(|value| value != target);
            }
            if selected.len() == targets.len() {
                selected.clear();
            }
        }
    }
}

fn target_name(target: &str) -> &str {
    if target == "qemu" { "QEMU" } else { target }
}

pub(super) fn profile_name(profile: Profile) -> &'static str {
    match profile {
        Profile::Dev => "Development",
        Profile::Prod => "Production",
    }
}

fn editor(
    ui: &mut egui::Ui,
    core: &studio_core::Core,
    editor: &mut super::editor::Editor,
    forms: &mut super::forms::Forms,
    session: egui::Id,
    workspace: &mut Workspace,
    settings: &mut Option<super::settings::Settings>,
) {
    let project = core.state().project.as_ref().expect("open project");
    let advanced = core.state().advanced;
    let framework_root = project.file_policy().framework_root();
    let can_close_tab = editor.availability(Command::CloseTab, core).is_enabled();
    let reveal_active_tab = std::mem::take(&mut editor.reveal_active_tab);
    let mut activate = None;
    let mut close = None;
    let mut close_settings = false;
    let mut settings_active = settings.as_ref().is_some_and(|settings| settings.active);
    if !workspace.tabs.is_empty() || settings.is_some() {
        ui.scope(|ui| {
            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                bar_width: 4.0,
                bar_inner_margin: 2.0,
                dormant_handle_opacity: 0.6,
                ..egui::style::ScrollStyle::solid()
            };
            egui::ScrollArea::horizontal()
                .id_salt(session.with("tabs"))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for path in &workspace.tabs {
                            let mut title = document_title(path, framework_root);
                            if editor.is_dirty(path) || forms.is_dirty(path) {
                                title.push_str(" *");
                            }
                            let selected =
                                !settings_active && workspace.active_tab.as_ref() == Some(path);
                            let (tab, cross) =
                                editor_tab(ui, session.with(("tab", path)), &title, selected);
                            if selected && reveal_active_tab {
                                tab.scroll_to_me(None);
                            }
                            if tab.clicked() {
                                activate = Some(path.clone());
                            }
                            if cross.clicked() {
                                close = Some(path.clone());
                            }
                            tab.union(cross).context_menu(|ui| {
                                let root = framework_root
                                    .filter(|root| path.starts_with(root))
                                    .unwrap_or(&project.root);
                                copy_path_actions(ui, root, path);
                                ui.separator();
                                if ui
                                    .add_enabled(can_close_tab, egui::Button::new("Close"))
                                    .clicked()
                                {
                                    close = Some(path.clone());
                                    ui.close();
                                }
                            });
                        }
                        if settings.is_some() {
                            let (tab, cross) = editor_tab(
                                ui,
                                session.with("settings-tab"),
                                "Settings",
                                settings_active,
                            );
                            if settings_active && reveal_active_tab {
                                tab.scroll_to_me(None);
                            }
                            if tab.clicked() {
                                settings_active = true;
                            }
                            close_settings = cross.clicked();
                        }
                    });
                });
        });
        ui.separator();
    }
    let activated = reveal_active_tab
        || activate.is_some()
        || workspace.active_tab != project.workspace.active_tab
        || (close_settings && settings_active);
    if let Some(path) = activate {
        workspace.active_tab = Some(path);
        settings_active = false;
    }
    if close_settings {
        *settings = None;
    } else if let Some(settings) = settings {
        settings.active = settings_active;
    }
    if let Some(path) = close
        && can_close_tab
    {
        if forms.is_dirty(&path) {
            editor.request_close_dirty(super::editor::CloseTarget::Tab(path.clone()));
        } else if editor.request_close(super::editor::CloseTarget::Tab(path.clone())) {
            editor.forget(&path);
            forms.forget(&path);
            close_tab(workspace, &path);
        }
    }
    if settings.is_some() && settings_active {
        return;
    }
    super::editor::editor_notice(ui, editor);
    if let Some(path) = workspace.active_tab.as_deref()
        && path != Path::new(PROJECT_FILE)
        && !project.manifest_text.contains_key(path)
    {
        if activated {
            editor.focus_source();
        }
        editor.show_source(ui, core, path);
        return;
    }
    if let Some(path) = workspace.active_tab.as_deref()
        && (path == Path::new(PROJECT_FILE) || project.manifest_text.contains_key(path))
    {
        egui::ScrollArea::vertical()
            .id_salt(session.with(("form", path)))
            .show(ui, |ui| {
                forms.show(ui, project, path, advanced);
            });
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt(session.with("summary"))
        .show(ui, |ui| {
            ui.add_space(8.0);
            ui.heading(&project.name);
            ui.weak(project.root.display().to_string());
            ui.add_space(8.0);
            if ui.button("Open Project Settings").clicked() {
                open_tab(workspace, Path::new(PROJECT_FILE));
            }
        });
}

pub(super) fn editor_tab(
    ui: &mut egui::Ui,
    id: egui::Id,
    title: &str,
    selected: bool,
) -> (egui::Response, egui::Response) {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let painter = ui.painter();
    let title_galley =
        painter.layout_no_wrap(title.into(), font.clone(), egui::Color32::PLACEHOLDER);
    let height = ui
        .spacing()
        .interact_size
        .y
        .max(title_galley.size().y + 6.0);
    let title_width = title_galley.size().x + 16.0;
    let (_, rect) = ui.allocate_space(egui::vec2(title_width + height, height));
    let mut title_rect = rect;
    title_rect.max.x -= height;
    let mut close_rect = rect;
    close_rect.min.x = title_rect.max.x;

    let tab = ui.interact(title_rect, id, egui::Sense::click());
    tab.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            title,
        )
    });
    let close_label = format!("Close {title}");
    let close = ui.interact(close_rect, id.with("close"), egui::Sense::click());
    close.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &close_label)
    });

    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let painter = ui.painter();
        if selected {
            let fill = visuals
                .panel_fill
                .lerp_to_gamma(visuals.selection.bg_fill, 0.5);
            painter.rect_filled(rect, 4, fill);
        }
        let title_color = ui.style().interact_selectable(&tab, selected).text_color();
        let title_pos = title_rect.center() - title_galley.size() * 0.5;
        if tab.has_focus() {
            painter.hline(
                title_pos.x..=title_pos.x + title_galley.size().x,
                title_pos.y + title_galley.size().y,
                egui::Stroke::new(1.0_f32, title_color),
            );
        }
        painter.galley(title_pos, title_galley, title_color);
        icons::paint(
            ui,
            egui::Rect::from_center_size(close_rect.center(), egui::Vec2::splat(14.0)),
            icons::Icon::X,
            ui.style().interact(&close).text_color(),
        );
    }

    (tab, close.on_hover_text(close_label))
}

pub(super) fn copy_path_actions(ui: &mut egui::Ui, root: &Path, path: &Path) {
    let relative = if path.is_absolute() {
        path.strip_prefix(root).ok()
    } else {
        Some(path)
    };
    if ui
        .add_enabled(relative.is_some(), egui::Button::new("Copy Relative Path"))
        .clicked()
        && let Some(relative) = relative
    {
        let relative = if relative.as_os_str().is_empty() {
            Path::new(".")
        } else {
            relative
        };
        ui.ctx().copy_text(relative.to_string_lossy().into_owned());
        ui.close();
    }
    if ui.button("Copy Path").clicked() {
        ui.ctx()
            .copy_text(root.join(path).to_string_lossy().into_owned());
        ui.close();
    }
}

fn document_title(path: &Path, framework: Option<&Path>) -> String {
    if let Some(relative) = framework.and_then(|root| path.strip_prefix(root).ok()) {
        format!("Framework/{}", relative.display())
    } else if path == Path::new(PROJECT_FILE) {
        "Project Settings".into()
    } else if path
        .file_name()
        .is_some_and(|name| name == "mosaic-app.json")
        && let Some(folder) = path.parent().and_then(Path::file_name)
    {
        format!("{} Manifest", folder.to_string_lossy())
    } else {
        path.display().to_string()
    }
}

pub(super) fn open_tab(workspace: &mut Workspace, path: &Path) {
    if !workspace.tabs.iter().any(|tab| tab == path) {
        workspace.tabs.push(path.to_path_buf());
    }
    workspace.active_tab = Some(path.to_path_buf());
}

pub(super) fn close_tab(workspace: &mut Workspace, path: &Path) {
    let Some(index) = workspace.tabs.iter().position(|tab| tab == path) else {
        return;
    };
    workspace.tabs.remove(index);
    if workspace.active_tab.as_deref() == Some(path) {
        workspace.active_tab = workspace
            .tabs
            .get(index)
            .or_else(|| workspace.tabs.last())
            .cloned();
    }
}
