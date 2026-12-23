use super::{Studio, icons::paint_icon, onboarding::validation_result};
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};
use studio_core::{Command, Profile, ProjectSession, Workspace};

const PROJECT_FILE: &str = "mosaic-project.json";

impl Studio {
    pub(super) fn workspace(&mut self, ctx: &egui::Context) {
        let state = self.core.state();
        let project = state.project.as_ref().expect("open project");
        let session = egui::Id::new(("workspace", state.session));
        let mut workspace = project.workspace.clone();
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
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width() * 0.60, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| build_configuration(ui, &project.targets, &mut workspace),
                    );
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
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.heading("Project Validation");
                        validation_result(ui, state.result.as_ref());
                    });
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

        if workspace.explorer_visible {
            let max_width = (ctx.content_rect().width() * 0.46).clamp(120.0, 600.0);
            let panel = egui::SidePanel::left(session.with("explorer"))
                .resizable(true)
                .min_width(120.0)
                .max_width(max_width)
                .default_width(workspace.explorer_width.min(max_width))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .show(ui, |ui| explorer(ui, project, session, &mut workspace));
                });
            if workspace.explorer_width <= max_width
                || panel.response.rect.width() < max_width - 1.0
            {
                workspace.explorer_width = panel.response.rect.width();
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            editor(ui, project, session, &mut workspace);
        });
        if workspace != project.workspace
            && let Some(current) = self.core.workspace_mut()
        {
            *current = workspace;
        }
        if toggle_explorer {
            self.core.execute(explorer_command);
            ctx.request_repaint();
        }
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

fn build_configuration(ui: &mut egui::Ui, targets: &[String], workspace: &mut Workspace) {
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
            ui.separator();
            ui.strong("Targets");
            target_checklist(ui, targets, &mut workspace.targets);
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

fn explorer(
    ui: &mut egui::Ui,
    project: &ProjectSession,
    session: egui::Id,
    workspace: &mut Workspace,
) {
    ui.heading("Project");
    ui.separator();
    if ui
        .selectable_label(
            workspace.active_tab.as_deref() == Some(Path::new(PROJECT_FILE)),
            "Project Settings",
        )
        .clicked()
    {
        open_tab(workspace, Path::new(PROJECT_FILE));
    }
    ui.add_space(4.0);
    if project.manifests.is_empty() {
        ui.weak("No bundles");
        return;
    }
    let directory = PathBuf::from("apps");
    let open = workspace.expanded.contains(&directory);
    let header = egui::CollapsingHeader::new("Bundles")
        .id_salt(session.with("bundles"))
        .default_open(open)
        .show(ui, |ui| {
            for manifest in &project.manifests {
                let label = document_title(manifest);
                if ui
                    .selectable_label(workspace.active_tab.as_ref() == Some(manifest), label)
                    .clicked()
                {
                    open_tab(workspace, manifest);
                }
            }
        });
    if let Some(state) =
        egui::collapsing_header::CollapsingState::load(ui.ctx(), header.header_response.id)
        && state.is_open() != open
    {
        if state.is_open() {
            workspace.expanded.push(directory);
        } else {
            workspace.expanded.retain(|path| path != &directory);
        }
    }
}

fn editor(
    ui: &mut egui::Ui,
    project: &ProjectSession,
    session: egui::Id,
    workspace: &mut Workspace,
) {
    let mut activate = None;
    let mut close = None;
    if !workspace.tabs.is_empty() {
        egui::ScrollArea::horizontal()
            .id_salt(session.with("tabs"))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for (index, path) in workspace.tabs.iter().enumerate() {
                        let (tab, cross) = editor_tab(
                            ui,
                            session.with(("tab", path)),
                            &document_title(path),
                            workspace.active_tab.as_ref() == Some(path),
                        );
                        if tab.clicked() {
                            activate = Some(index);
                        }
                        if cross.clicked() {
                            close = Some(index);
                        }
                    }
                });
            });
        ui.separator();
    }
    if let Some(index) = activate {
        workspace.active_tab = Some(workspace.tabs[index].clone());
    }
    if let Some(index) = close {
        close_tab(workspace, index);
    }
    egui::ScrollArea::vertical()
        .id_salt(session.with("summary"))
        .show(ui, |ui| {
            ui.add_space(8.0);
            match workspace.active_tab.as_deref() {
                Some(path) if path == Path::new(PROJECT_FILE) => {
                    ui.heading("Project Settings");
                    ui.label(&project.name);
                    ui.label(format!("Project version {}", project.version));
                    ui.label(format!("Mosaic release {}", project.mosaic_version));
                    ui.weak(project.root.join(path).display().to_string());
                    ui.add_space(8.0);
                    ui.label("Configured targets");
                    for target in &project.targets {
                        ui.label(target);
                    }
                }
                Some(path) => {
                    ui.heading(document_title(path));
                    ui.weak(path.display().to_string());
                    if let Some(text) = project.manifest_text.get(path) {
                        ui.add_space(8.0);
                        ui.add(egui::Label::new(RichText::new(text).monospace()).selectable(true));
                    }
                }
                None => {
                    ui.heading(&project.name);
                    ui.weak(project.root.display().to_string());
                    ui.add_space(8.0);
                    if ui.button("Open Project Settings").clicked() {
                        open_tab(workspace, Path::new(PROJECT_FILE));
                    }
                }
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

fn document_title(path: &Path) -> String {
    if path == Path::new(PROJECT_FILE) {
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

fn open_tab(workspace: &mut Workspace, path: &Path) {
    if !workspace.tabs.iter().any(|tab| tab == path) {
        workspace.tabs.push(path.to_path_buf());
    }
    workspace.active_tab = Some(path.to_path_buf());
}

fn close_tab(workspace: &mut Workspace, index: usize) {
    let removed = workspace.tabs.remove(index);
    if workspace.active_tab.as_ref() == Some(&removed) {
        workspace.active_tab = workspace
            .tabs
            .get(index)
            .or_else(|| workspace.tabs.last())
            .cloned();
    }
}
