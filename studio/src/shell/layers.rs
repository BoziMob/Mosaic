//! Managed Git layer picker and review dialog.
use super::{forms::form_text_edit, managed::Request};
mod branches;
use branches::BranchPicker;
use eframe::egui;
use std::sync::{Arc, mpsc::Receiver};
use studio_core::{
    CancellationToken, Catalog, ConfigurationChange, Core, LayerRequest, Plan, ProjectSession,
};

pub(super) fn table(ui: &mut egui::Ui, project: &ProjectSession, dirty: bool) -> Option<Request> {
    let mut request = None;
    ui.separator();
    ui.heading("Managed Layers");
    if dirty {
        ui.weak("Save or discard the project draft before changing managed layers.");
    }
    ui.add_enabled_ui(!dirty, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Add Layer…").clicked() {
                request = Some(Request::AddExternal);
            }
            if project.managed_ready.contains(&false)
                && ui.button("Restore Missing Layers").clicked()
            {
                request = Some(Request::RestoreExternal);
            }
        });
        for (index, source) in project.managed_layers.iter().enumerate() {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(&source.url);
                ui.monospace(format!("{} ({})", source.branch, source.commit));
                for (layer_index, layer) in source.layers.iter().enumerate() {
                    let scope = if layer.variants.is_empty() {
                        "Whole project".to_owned()
                    } else {
                        layer.variants.join(", ")
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{} ({scope})", layer.name));
                        if ui.button("Remove…").clicked() {
                            request =
                                Some(Request::RemoveExternal(source.url.clone(), layer_index));
                        }
                    });
                }
                ui.label(if project.managed_ready.get(index) == Some(&true) {
                    "Ready"
                } else {
                    "Checkout missing (restore required)"
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Check for Updates").clicked() {
                        request = Some(Request::UpdateExternal(source.url.clone()));
                    }
                });
            });
        }
    });
    request
}

#[derive(Default)]
pub(super) struct Layers {
    dialog: Option<Dialog>,
}
struct Dialog {
    request: Request,
    expected: String,
    query: String,
    selected: String,
    branch: BranchPicker,
    subdir: String,
    dependencies: bool,
    whole: bool,
    variants: Vec<String>,
    catalog: Option<Arc<Catalog>>,
    catalog_job: Option<Receiver<Result<Arc<Catalog>, String>>>,
    plan_job: Option<Receiver<Result<Plan, String>>>,
    plan: Option<Plan>,
    error: Option<String>,
    token: CancellationToken,
    applying: bool,
}
impl Layers {
    pub(super) fn pending(&self) -> bool {
        self.dialog.is_some()
    }
    pub(super) fn open(&mut self, request: Request, core: &mut Core) {
        let Some(project) = &core.state().project else {
            return;
        };
        let token = CancellationToken::default();
        let mut dialog = Dialog {
            request,
            expected: project.project_text.clone(),
            query: String::new(),
            selected: String::new(),
            branch: BranchPicker::default(),
            subdir: String::new(),
            dependencies: true,
            whole: true,
            variants: Vec::new(),
            catalog: None,
            catalog_job: None,
            plan_job: None,
            plan: None,
            error: None,
            token,
            applying: false,
        };
        match &dialog.request {
            Request::RemoveExternal(url, layer_index) => {
                let mut sources = project.managed_layers.clone();
                let Some(source) = sources.iter_mut().find(|source| &source.url == url) else {
                    return;
                };
                if *layer_index >= source.layers.len() {
                    return;
                }
                let layer = source.layers.remove(*layer_index);
                sources.retain(|source| !source.layers.is_empty());
                dialog.plan = Some(Plan {
                    sources,
                    affected: vec![format!("Remove {}", layer.name)],
                    warnings: vec![
                        "Dependent layers will be checked before the change is saved.".into(),
                    ],
                    needs_bitbake: true,
                });
            }
            Request::RestoreExternal => {
                core.change_configuration(ConfigurationChange::RestoreManagedLayers {
                    cancel: dialog.token.clone(),
                });
                dialog.applying = true;
            }
            _ => {
                dialog.catalog_job = Some(core.layer_catalog(dialog.token.clone()));
            }
        }
        self.dialog = Some(dialog);
    }
    pub(super) fn show(&mut self, ctx: &egui::Context, core: &mut Core, dirty: bool) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        dialog.branch.poll();
        if let Some(job) = &dialog.catalog_job
            && let Ok(result) = job.try_recv()
        {
            dialog.catalog_job = None;
            match result {
                Ok(catalog) => dialog.catalog = Some(catalog),
                Err(error) => dialog.error = Some(error),
            }
            if let Request::UpdateExternal(url) = &dialog.request
                && let Some(catalog) = &dialog.catalog
            {
                dialog.plan_job = Some(core.preview_layer(
                    catalog.clone(),
                    LayerRequest::Update {
                        url: url.clone(),
                        dependencies: true,
                    },
                    dialog.token.clone(),
                ));
            }
        }
        if let Some(job) = &dialog.plan_job
            && let Ok(result) = job.try_recv()
        {
            dialog.plan_job = None;
            match result {
                Ok(plan) => dialog.plan = Some(plan),
                Err(error) => dialog.error = Some(error),
            }
        }
        if dialog.applying && !core.state().busy {
            if let Some(error) = &core.state().error {
                dialog.error = Some(error.clone());
                dialog.applying = false;
            } else {
                self.dialog = None;
                return;
            }
        }
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::new("managed-layers")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 40.0).clamp(260.0, 640.0));
            ui.heading(match dialog.request {
                Request::AddExternal => "Add Managed Layer",
                Request::UpdateExternal(_) => "Update Managed Source",
                Request::RemoveExternal(..) => "Remove Managed Layer",
                _ => "Restore Managed Sources",
            });
            if dialog.catalog_job.is_some() || dialog.plan_job.is_some() || dialog.applying {
                ui.spinner();
                ui.label(if dialog.applying {
                    "Validating and applying layers…"
                } else if dialog.plan_job.is_some() {
                    "Resolving sources and required dependencies…"
                } else {
                    "Loading release-matching layer catalog…"
                });
            }
            if let Some(error) = &dialog.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if dirty {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    "Save or discard the project draft before applying layers.",
                );
            }
            if let Some(plan) = &dialog.plan {
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        if core
                            .state()
                            .project
                            .as_ref()
                            .is_some_and(|project| project.managed_layers == plan.sources)
                        {
                            ui.label("Source is up to date.");
                        }
                        for affected in &plan.affected {
                            ui.label(affected);
                        }
                        for source in &plan.sources {
                            if let Some(previous) =
                                core.state().project.as_ref().and_then(|project| {
                                    project
                                        .managed_layers
                                        .iter()
                                        .find(|old| old.url == source.url)
                                })
                                && previous.commit != source.commit
                            {
                                ui.monospace(format!("Previous revision: {}", previous.commit));
                            }
                            ui.monospace(format!(
                                "{}\n{} ({})",
                                source.url, source.branch, source.commit
                            ));
                            for layer in &source.layers {
                                ui.label(format!(
                                    "{} ({})",
                                    layer.name,
                                    if layer.variants.is_empty() {
                                        "Whole project".to_owned()
                                    } else {
                                        layer.variants.join(", ")
                                    }
                                ));
                            }
                        }
                        for warning in &plan.warnings {
                            ui.label(warning);
                        }
                        if plan.needs_bitbake {
                            ui.weak("BitBake will validate dependencies before saving.");
                        }
                    });
            } else if matches!(dialog.request, Request::AddExternal)
                && !dialog.applying
                && let Some(catalog) = &dialog.catalog
            {
                let response = form_text_edit(
                    ui,
                    egui::TextEdit::singleline(&mut dialog.query).hint_text("Search layers"),
                );
                if response.changed() {
                    dialog.error = None;
                }
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for candidate in catalog.search(&dialog.query).into_iter().take(100) {
                            let label = format!(
                                "{} ({})",
                                candidate.name,
                                candidate.branch.as_deref().unwrap_or("choose branch")
                            );
                            if ui
                                .selectable_label(dialog.selected == candidate.name, label)
                                .clicked()
                            {
                                dialog.selected = candidate.name.clone();
                                dialog.token.cancel();
                                dialog.token = CancellationToken::default();
                                dialog.plan_job = None;
                                dialog.plan = None;
                                dialog.subdir.clear();
                                dialog.branch.choose(&candidate, core);
                            }
                            if dialog.selected == candidate.name {
                                ui.weak(candidate.summary);
                            }
                        }
                    });
                if dialog.branch.show(ui, core) {
                    dialog.token.cancel();
                    dialog.token = CancellationToken::default();
                    dialog.plan_job = None;
                }
                ui.label("Repository subdirectory (optional override)");
                form_text_edit(
                    ui,
                    egui::TextEdit::singleline(&mut dialog.subdir)
                        .hint_text("Use . for repository root"),
                );
                ui.checkbox(&mut dialog.dependencies, "Add required dependencies");
                ui.radio_value(&mut dialog.whole, true, "Whole project");
                ui.radio_value(&mut dialog.whole, false, "Specific variants");
                if !dialog.whole
                    && let Some(project) = &core.state().project
                {
                    for variant in &project.variants {
                        let mut checked = dialog.variants.contains(variant);
                        if ui.checkbox(&mut checked, variant).changed() {
                            if checked {
                                dialog.variants.push(variant.clone());
                            } else {
                                dialog.variants.retain(|name| name != variant);
                            }
                        }
                    }
                }
                let valid = !dialog.selected.is_empty()
                    && dialog.branch.valid()
                    && (dialog.whole || !dialog.variants.is_empty())
                    && dialog.plan_job.is_none();
                if ui
                    .add_enabled(valid, egui::Button::new("Preview"))
                    .clicked()
                {
                    dialog.error = None;
                    dialog.plan_job = Some(
                        core.preview_layer(
                            catalog.clone(),
                            LayerRequest::Add {
                                name: dialog.selected.clone(),
                                branch: dialog.branch.override_branch(),
                                subdir: (!dialog.subdir.trim().is_empty())
                                    .then(|| dialog.subdir.trim().to_owned()),
                                variants: if dialog.whole {
                                    Vec::new()
                                } else {
                                    dialog.variants.clone()
                                },
                                dependencies: dialog.dependencies,
                            },
                            dialog.token.clone(),
                        ),
                    );
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .button(if dialog.applying {
                        "Cancel Operation"
                    } else {
                        "Cancel"
                    })
                    .clicked()
                {
                    dialog.token.cancel();
                    dialog.branch.cancel();
                    close = !dialog.applying;
                }
                if ui
                    .add_enabled(
                        !dirty
                            && !core.state().busy
                            && dialog.plan.as_ref().is_some_and(|plan| {
                                core.state()
                                    .project
                                    .as_ref()
                                    .is_some_and(|project| plan.sources != project.managed_layers)
                            }),
                        egui::Button::new("Apply"),
                    )
                    .clicked()
                {
                    let plan = dialog.plan.as_ref().expect("preview");
                    core.change_configuration(ConfigurationChange::SaveManagedLayers {
                        expected: dialog.expected.clone(),
                        sources: plan.sources.clone(),
                        cancel: dialog.token.clone(),
                        needs_bitbake: plan.needs_bitbake,
                    });
                    dialog.applying = true;
                }
            });
        });
        if modal.should_close() {
            dialog.token.cancel();
            dialog.branch.cancel();
            close = !dialog.applying;
        }
        if dialog.catalog_job.is_some() || dialog.plan_job.is_some() || dialog.branch.pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if close {
            self.dialog = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::{finish_work, frame, test_studio, text_position};

    #[test]
    fn project_drafts_block_managed_layer_actions() {
        let ctx = egui::Context::default();
        let (mut studio, directory) = test_studio(&ctx);
        studio.core.create_project(
            directory.path().join("project"),
            "Project".into(),
            studio_core::Template::Empty,
        );
        finish_work(&mut studio);
        let project = studio.core.state().project.as_ref().unwrap();
        for dirty in [true, false] {
            let mut request = None;
            let mut draw = |ctx: &egui::Context| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(action) = table(ui, project, dirty) {
                        request = Some(action);
                    }
                });
            };
            let output = frame(&ctx, vec![], &mut draw);
            let position = text_position(&output, "Add Layer…");
            frame(&ctx, vec![egui::Event::PointerMoved(position)], &mut draw);
            for pressed in [true, false] {
                frame(
                    &ctx,
                    vec![egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    &mut draw,
                );
            }
            assert_eq!(matches!(request, Some(Request::AddExternal)), !dirty);
        }
    }
}
