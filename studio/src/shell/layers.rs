//! Managed Git layer picker and review dialog.
use super::managed::Request;
mod branches;
mod picker;
use branches::BranchPicker;
use eframe::egui;
use std::sync::{
    Arc, Mutex,
    mpsc::{Receiver, TryRecvError},
};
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
            if project
                .managed_layers
                .iter()
                .zip(&project.managed_ready)
                .any(|(source, ready)| !source.is_bundled() && !ready)
                && ui.button("Restore Missing Layers").clicked()
            {
                request = Some(Request::RestoreExternal);
            }
        });
        for (index, source) in project.managed_layers.iter().enumerate() {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(&source.url);
                ui.monospace(source_revision(source, &project.mosaic_version));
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
                } else if source.is_bundled() {
                    "Layer missing from the Mosaic framework"
                } else {
                    "Checkout missing (restore required)"
                });
                if !source.is_bundled() && ui.button("Check for Updates").clicked() {
                    request = Some(Request::UpdateExternal(source.url.clone()));
                }
            });
        }
    });
    request
}

fn source_revision(source: &studio_core::ManagedSource, mosaic_version: &str) -> String {
    if source.is_bundled() {
        format!("Bundled with Mosaic {mosaic_version}")
    } else {
        format!("{} ({})", source.branch, source.commit)
    }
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
    progress: Arc<Mutex<String>>,
    plan_job: Option<Receiver<Result<Plan, String>>>,
    plan: Option<Plan>,
    error: Option<String>,
    token: CancellationToken,
    applying: bool,
}

impl Dialog {
    fn clear_selection(&mut self) {
        self.token.cancel();
        self.branch.cancel();
        self.token = CancellationToken::default();
        self.branch = BranchPicker::default();
        self.selected.clear();
        self.subdir.clear();
        self.plan_job = None;
        self.plan = None;
    }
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
            progress: Default::default(),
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
                dialog.catalog_job =
                    Some(if matches!(dialog.request, Request::UpdateExternal(_)) {
                        core.refresh_layer_catalog(dialog.token.clone())
                    } else {
                        core.layer_catalog(dialog.token.clone())
                    });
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
                    |_| {},
                    dialog.token.clone(),
                ));
            }
        }
        if let Some(result) = dialog
            .plan_job
            .as_ref()
            .and_then(|job| match job.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err(
                    "Layer preview stopped unexpectedly. Retry the preview.".into(),
                )),
            })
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
        let modal = egui::Modal::new(egui::Id::new("managed-layers"));
        let modal = if matches!(dialog.request, Request::AddExternal) {
            modal.frame(egui::Frame::popup(&ctx.style()).inner_margin(egui::Margin::same(12)))
        } else {
            modal
        };
        let modal = modal.show(ctx, |ui| {
            let max_width = if matches!(dialog.request, Request::AddExternal) {
                610.0_f32
            } else {
                640.0_f32
            };
            ui.set_width((ctx.content_rect().width() - 40.0_f32).clamp(200.0_f32, max_width));
            ui.heading(match dialog.request {
                Request::AddExternal => "Add Managed Layer",
                Request::UpdateExternal(_) => "Update Managed Source",
                Request::RemoveExternal(..) => "Remove Managed Layer",
                _ => "Restore Managed Sources",
            });
            let picker_open = matches!(dialog.request, Request::AddExternal)
                && dialog.plan.is_none()
                && !dialog.applying;
            let body_height = (ctx.content_rect().height() - 150.0_f32)
                .clamp(100.0_f32, if picker_open { 408.0_f32 } else { 620.0_f32 });
            let body = egui::ScrollArea::vertical()
                .id_salt("managed-layer-body")
                .max_height(body_height);
            let body = if picker_open {
                body.min_scrolled_height(body_height)
                    .auto_shrink([true, false])
            } else {
                body
            };
            body.show(ui, |ui| {
                if dialog.catalog_job.is_some() || dialog.plan_job.is_some() || dialog.applying {
                    ui.spinner();
                    let progress = dialog.progress.lock().unwrap();
                    ui.label(if dialog.applying {
                        "Validating and applying layers…"
                    } else if dialog.plan_job.is_some() {
                        if progress.is_empty() {
                            "Resolving sources and required dependencies…"
                        } else {
                            progress.as_str()
                        }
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
                                ui.label(if matches!(dialog.request, Request::AddExternal) {
                                    "Layer is already enabled for the selected scope."
                                } else {
                                    "Source is up to date."
                                });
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
                                let mosaic_version = core
                                    .state()
                                    .project
                                    .as_ref()
                                    .map_or(env!("CARGO_PKG_VERSION"), |project| {
                                        project.mosaic_version.as_str()
                                    });
                                ui.monospace(format!(
                                    "{}\n{}",
                                    source.url,
                                    source_revision(source, mosaic_version)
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
                } else if matches!(dialog.request, Request::AddExternal) && !dialog.applying {
                    dialog.show_picker(ui, core);
                }
            });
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
