use super::{Studio, onboarding::validation_result};
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};
use studio_core::{Profile, ProjectSession, Workspace};

const PROJECT_FILE: &str = "mosaic-project.json";

impl Studio {
    pub(super) fn workspace(&mut self, ctx: &egui::Context) {
        let state = self.core.state();
        let project = state.project.as_ref().expect("open project");
        let session = egui::Id::new(("workspace", state.session));
        let mut workspace = project.workspace.clone();
        egui::TopBottomPanel::top(session.with("toolbar")).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&project.name).strong());
                ui.separator();
                ui.toggle_value(&mut workspace.explorer_visible, "Project");
                ui.toggle_value(&mut workspace.details_visible, "Details");
                targets_picker(ui, &project.targets, &mut workspace.targets);
                egui::ComboBox::from_id_salt(session.with("profile"))
                    .selected_text(profile_name(workspace.profile))
                    .show_ui(ui, |ui| {
                        for profile in [Profile::Dev, Profile::Prod] {
                            ui.selectable_value(
                                &mut workspace.profile,
                                profile,
                                profile_name(profile),
                            );
                        }
                    })
                    .response
                    .on_hover_text("Build profile");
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
    }
}

fn targets_picker(ui: &mut egui::Ui, targets: &[String], selected: &mut Vec<String>) {
    let count = if selected.is_empty() {
        targets.len()
    } else {
        selected.len()
    };
    egui::ComboBox::from_id_salt("workspace-targets")
        .selected_text(format!("Targets ({count})"))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(selected.is_empty(), "All targets")
                .clicked()
            {
                selected.clear();
            }
            ui.separator();
            for target in targets {
                let mut checked = selected.is_empty() || selected.contains(target);
                if ui
                    .add_enabled(
                        count > 1 || !checked,
                        egui::Checkbox::new(&mut checked, target),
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
        });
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
                    for (index, path) in workspace.tabs.iter().enumerate() {
                        let title = document_title(path);
                        if ui
                            .selectable_label(workspace.active_tab.as_ref() == Some(path), &title)
                            .clicked()
                        {
                            activate = Some(index);
                        }
                        if ui
                            .push_id(path, |ui| {
                                ui.small_button("×").on_hover_text(format!("Close {title}"))
                            })
                            .inner
                            .clicked()
                        {
                            close = Some(index);
                        }
                        ui.separator();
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
