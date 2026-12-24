use super::{ORANGE, Studio, build::BuildPanelAction, icons::paint_icon, terminal::DetailsAction};
use eframe::egui::{self, RichText};
use std::path::Path;
use studio_core::{Command, Profile, Workspace};

const PROJECT_FILE: &str = "mosaic-project.json";

impl Studio {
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
        let state = self.core.state();
        let project = state.project.as_ref().expect("open project");
        let session = egui::Id::new(("workspace", state.session));
        let mut workspace = project.workspace.clone();
        let locked = self.build.locked() || state.build.active.is_some();
        let mut build_action = None;
        let mut details_action = None;
        let style = ctx.style();
        let toolbar_fill = style
            .visuals
            .panel_fill
            .lerp_to_gamma(style.visuals.widgets.inactive.weak_bg_fill, 0.55);
        egui::TopBottomPanel::top(session.with("toolbar"))
            .show_separator_line(false)
            .frame(
                egui::Frame::side_top_panel(&style)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .fill(toolbar_fill),
            )
            .show(ctx, |ui| {
                let spacing = ui.spacing_mut();
                spacing.interact_size.y = 28.0;
                spacing.item_spacing = egui::vec2(8.0, 6.0);
                spacing.button_padding = egui::vec2(10.0, 6.0);
                if !ui.visuals().dark_mode {
                    let visuals = ui.visuals_mut();
                    visuals.widgets.inactive.weak_bg_fill = visuals.extreme_bg_color;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!locked, |ui| {
                        ui.menu_button("Build actions", |ui| {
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
                                    build_action = Some(command);
                                    ui.close();
                                }
                            }
                        });
                        let command = Command::BuildImage;
                        let availability = self.availability(command);
                        let button = if availability.is_enabled() {
                            egui::Button::new(
                                RichText::new("Build Image")
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(ORANGE)
                            .stroke(egui::Stroke::NONE)
                        } else {
                            egui::Button::new("Build Image")
                        };
                        let mut response = ui.add_enabled(availability.is_enabled(), button);
                        if let studio_core::Availability::Disabled(reason) = availability {
                            response = response.on_disabled_hover_text(reason);
                        } else if let Some(preview) = self
                            .core
                            .preview_build_command(studio_core::BuildAction::Image)
                        {
                            response = response.on_hover_text(preview);
                        }
                        if response.clicked() {
                            build_action = Some(command);
                        }
                        build_configuration(ui, project, &mut workspace);
                    });
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&project.name).strong()).truncate());
                    });
                });
            });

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
                    file_change = self.explorer.show(
                        ui,
                        &self.core,
                        project,
                        session,
                        &mut workspace,
                        self.forms.dirty_count() > 0 || self.editor.dirty_count() > 0,
                    );
                });
            if workspace.explorer_width <= max_width
                || panel.response.rect.width() < max_width - 1.0
            {
                workspace.explorer_width = panel.response.rect.width();
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            if locked {
                ui.disable();
            }
            editor(
                ui,
                &self.core,
                &mut self.editor,
                &mut self.forms,
                session,
                &mut workspace,
            );
        });
        if workspace != project.workspace
            && let Some(current) = self.core.workspace_mut()
        {
            *current = workspace;
        }
        if let Some(path) = self.forms.take_navigation()
            && let Some(workspace) = self.core.workspace_mut()
        {
            open_tab(workspace, &path);
        }
        if let Some(request) = self.explorer.take_request() {
            self.managed.open(request, &mut self.core);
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
            Some(DetailsAction::Build(BuildPanelAction::OpenLog(id))) => {
                self.core.open_build_log(id)
            }
            Some(DetailsAction::Build(BuildPanelAction::ClearLogs)) => {
                build_action = Some(Command::ClearBuildLogs);
            }
            None => {}
        }
        self.pending_command = build_action;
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
    egui::ComboBox::from_id_salt("build-configuration")
        .selected_text(&summary)
        .width(0.0)
        .wrap_mode(egui::TextWrapMode::Truncate)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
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
                    ui.selectable_value(&mut workspace.variant, Some(variant.clone()), variant);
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
        })
        .response
        .on_hover_text(format!("Build configuration\n{summary}"));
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

fn profile_name(profile: Profile) -> &'static str {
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
) {
    let project = core.state().project.as_ref().expect("open project");
    let advanced = core.state().advanced;
    let reveal_active_tab = std::mem::take(&mut editor.reveal_active_tab);
    let mut activate = None;
    let mut close = None;
    if !workspace.tabs.is_empty() {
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
                            let mut title =
                                document_title(path, project.file_policy().framework_root());
                            if editor.is_dirty(path) || forms.is_dirty(path) {
                                title.push_str(" *");
                            }
                            let selected = workspace.active_tab.as_ref() == Some(path);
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
                        }
                    });
                });
        });
        ui.separator();
    }
    let activated = reveal_active_tab
        || activate.is_some()
        || workspace.active_tab != project.workspace.active_tab;
    if let Some(path) = activate {
        workspace.active_tab = Some(path);
    }
    if let Some(path) = close
        && editor.availability(Command::CloseTab, core).is_enabled()
    {
        if forms.is_dirty(&path) {
            editor.request_close_dirty(super::editor::CloseTarget::Tab(path.clone()));
        } else if editor.request_close(super::editor::CloseTarget::Tab(path.clone())) {
            editor.forget(&path);
            forms.forget(&path);
            close_tab(workspace, &path);
        }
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

fn editor_tab(
    ui: &mut egui::Ui,
    id: egui::Id,
    title: &str,
    selected: bool,
) -> (egui::Response, egui::Response) {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let painter = ui.painter();
    let title_galley =
        painter.layout_no_wrap(title.into(), font.clone(), egui::Color32::PLACEHOLDER);
    let cross_galley = painter.layout_no_wrap("×".into(), font, egui::Color32::PLACEHOLDER);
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
        let cross_pos = close_rect.center() - cross_galley.size() * 0.5;
        painter.galley(title_pos, title_galley, title_color);
        painter.galley(
            cross_pos,
            cross_galley,
            ui.style().interact(&close).text_color(),
        );
    }

    (tab, close.on_hover_text(close_label))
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
