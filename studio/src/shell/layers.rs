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
            if ui.button("Validate Saved Layers…").clicked() {
                request = Some(Request::ValidateExternal);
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
    cancelling: bool,
    validation: Option<Validation>,
}

enum Validation {
    Ready,
    Running(Receiver<Result<(), String>>),
    Passed,
    Failed(String),
    Cancelled,
}

fn poll_job<T>(job: &Receiver<Result<T, String>>, fallback: &str) -> Option<Result<T, String>> {
    match job.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err(fallback.into())),
    }
}

fn show_progress(ui: &mut egui::Ui, phase: &str) {
    ui.label(phase);
    let (track, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(track, 3.0, ui.visuals().extreme_bg_color);
    let time = ui.input(|input| input.time);
    let fraction = ((time * std::f64::consts::PI).cos() * 0.5 + 0.5) as f32;
    let width = track.width() * 0.24;
    let left = track.left() + fraction * (track.width() - width);
    let segment = egui::Rect::from_min_size(
        egui::pos2(left, track.top()),
        egui::vec2(width, track.height()),
    );
    ui.painter()
        .rect_filled(segment, 3.0, ui.visuals().selection.bg_fill);
    ui.ctx().request_repaint();
}

impl Dialog {
    fn start_progress(&mut self) -> impl Fn(String) + Send + 'static + use<> {
        self.progress = Default::default();
        let progress = self.progress.clone();
        move |phase| *progress.lock().unwrap() = phase
    }

    fn start_validation(&mut self, core: &mut Core) {
        self.token = CancellationToken::default();
        let progress = self.start_progress();
        self.validation = Some(Validation::Running(
            core.validate_managed_layers(progress, self.token.clone()),
        ));
    }

    fn poll_validation(&mut self) {
        let Some(Validation::Running(job)) = &self.validation else {
            return;
        };
        if let Some(result) = poll_job(
            job,
            "Layer validation stopped unexpectedly. Retry validation.",
        ) {
            self.validation = Some(match result {
                Ok(()) => Validation::Passed,
                Err(_) if self.cancelling => Validation::Cancelled,
                Err(error) => Validation::Failed(error),
            });
            self.cancelling = false;
        }
    }

    fn ongoing(&self) -> bool {
        self.applying || matches!(self.validation, Some(Validation::Running(_)))
    }

    fn cancel(&mut self) -> bool {
        self.token.cancel();
        self.branch.cancel();
        self.cancelling = self.ongoing();
        !self.cancelling
    }

    fn show_current_progress(&self, ui: &mut egui::Ui, fallback: &str) {
        let progress = self.progress.lock().unwrap();
        show_progress(
            ui,
            if self.cancelling {
                "Cancelling operation…"
            } else if progress.is_empty() {
                fallback
            } else {
                progress.as_str()
            },
        );
    }

    fn show_validation(&mut self, ui: &mut egui::Ui, core: &mut Core, dirty: bool) -> bool {
        if !matches!(self.request, Request::ValidateExternal) {
            ui.strong("Managed layers saved.");
        }
        match self.validation.as_ref().expect("validation view") {
            Validation::Ready => {
                if let Some(server) = &core.state().build.server {
                    ui.label(format!("Run BitBake on the selected builder ({server}) to validate the saved layers."));
                } else {
                    ui.label("Run BitBake in local Docker to validate the saved layers.");
                }
            }
            Validation::Running(_) => {
                self.show_current_progress(ui, "Preparing BitBake validation…");
            }
            Validation::Passed => {
                ui.strong("BitBake validation passed.");
            }
            Validation::Failed(error) => {
                ui.colored_label(ui.visuals().error_fg_color, "BitBake validation failed.");
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() - 200.0).clamp(72.0, 280.0))
                    .show(ui, |ui| ui.label(error));
            }
            Validation::Cancelled => {
                ui.label("BitBake validation cancelled.");
            }
        }
        if dirty {
            ui.weak("Save or discard the project draft before validating layers.");
        }
        ui.separator();
        ui.horizontal(|ui| {
            if self.ongoing() {
                if ui
                    .add_enabled(!self.cancelling, egui::Button::new("Cancel Validation"))
                    .clicked()
                {
                    self.cancel();
                }
                return false;
            }
            let done = ui.button("Done").clicked();
            let label = match self.validation {
                Some(Validation::Ready) => "Validate",
                Some(Validation::Passed) => "Validate Again",
                _ => "Retry Validation",
            };
            if ui
                .add_enabled(
                    !dirty
                        && !core.state().busy
                        && !core.state().shutting_down()
                        && core.state().build.active.is_none(),
                    egui::Button::new(label),
                )
                .clicked()
            {
                self.start_validation(core);
            }
            done
        })
        .inner
    }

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
            cancelling: false,
            validation: None,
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
                    warnings: Vec::new(),
                    needs_bitbake: true,
                });
            }
            Request::RestoreExternal => {
                let progress = dialog.start_progress();
                core.change_configuration_with_progress(
                    ConfigurationChange::RestoreManagedLayers {
                        cancel: dialog.token.clone(),
                    },
                    progress,
                );
                dialog.applying = true;
            }
            Request::ValidateExternal => dialog.validation = Some(Validation::Ready),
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
            && let Some(result) = poll_job(job, "Layer catalog loading stopped unexpectedly.")
        {
            dialog.catalog_job = None;
            match result {
                Ok(catalog) => dialog.catalog = Some(catalog),
                Err(error) => dialog.error = Some(error),
            }
            if let Request::UpdateExternal(url) = &dialog.request
                && let Some(catalog) = dialog.catalog.clone()
            {
                let url = url.clone();
                let progress = dialog.start_progress();
                dialog.plan_job = Some(core.preview_layer(
                    catalog,
                    LayerRequest::Update {
                        url,
                        dependencies: true,
                    },
                    progress,
                    dialog.token.clone(),
                ));
            }
        }
        if let Some(result) = dialog.plan_job.as_ref().and_then(|job| {
            poll_job(
                job,
                "Layer preview stopped unexpectedly. Retry the preview.",
            )
        }) {
            dialog.plan_job = None;
            match result {
                Ok(plan) => dialog.plan = Some(plan),
                Err(error) => dialog.error = Some(error),
            }
        }
        dialog.poll_validation();
        if dialog.applying && !core.state().busy {
            dialog.applying = false;
            dialog.cancelling = false;
            if let Some(error) = &core.state().error {
                dialog.error = Some(error.clone());
            } else if dialog.plan.is_some() {
                dialog.plan = None;
                dialog.validation = Some(Validation::Ready);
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
                Request::ValidateExternal => "Validate Saved Layers",
                _ => "Restore Managed Sources",
            });
            if dialog.validation.is_some() {
                return dialog.show_validation(ui, core, dirty);
            }
            if dialog.applying {
                dialog.show_current_progress(
                    ui,
                    if matches!(dialog.request, Request::RestoreExternal) {
                        "Restoring managed layers…"
                    } else {
                        "Saving managed layers…"
                    },
                );
            } else if dialog.plan_job.is_some() {
                dialog.show_current_progress(ui, "Resolving sources and required dependencies…");
            } else if dialog.catalog_job.is_some() {
                show_progress(ui, "Loading release-matching layer catalog…");
            }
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
                            ui.weak(if plan.needs_bitbake {
                                "Validate after applying to check dependencies with BitBake."
                            } else {
                                "Optional BitBake validation is available after applying."
                            });
                        });
                } else if matches!(dialog.request, Request::AddExternal) && !dialog.applying {
                    dialog.show_picker(ui, core);
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !dialog.cancelling,
                        egui::Button::new(if dialog.applying {
                            "Cancel Operation"
                        } else {
                            "Cancel"
                        }),
                    )
                    .clicked()
                {
                    close = dialog.cancel();
                }
                if ui
                    .add_enabled(
                        !dirty
                            && !dialog.applying
                            && !core.state().busy
                            && !core.state().shutting_down()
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
                    dialog.error = None;
                    dialog.token = CancellationToken::default();
                    let progress = dialog.start_progress();
                    let plan = dialog.plan.as_ref().expect("preview");
                    core.change_configuration_with_progress(
                        ConfigurationChange::SaveManagedLayers {
                            expected: dialog.expected.clone(),
                            sources: plan.sources.clone(),
                            cancel: dialog.token.clone(),
                        },
                        progress,
                    );
                    dialog.applying = true;
                }
            });
            close
        });
        close = modal.inner;
        if modal.should_close() {
            close = dialog.cancel();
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
    use crate::shell::tests::{click, finish_work, frame, test_studio, text_position};

    #[test]
    fn applying_layer_changes_saves_before_optional_validation() {
        let ctx = egui::Context::default();
        let (mut studio, directory) = test_studio(&ctx);
        let root = directory.path().join("project");
        studio
            .core
            .create_project(root.clone(), "Project".into(), studio_core::Template::Empty);
        finish_work(&mut studio);
        studio.core.execute(studio_core::Command::CloseProject);
        finish_work(&mut studio);

        let project_file = root.join("mosaic-project.json");
        let url = "https://example.org/layer.git";
        let mut project: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&project_file).unwrap()).unwrap();
        project["managed_layers"] = serde_json::json!([{
            "url": url,
            "branch": "stable",
            "commit": "a".repeat(40),
            "layers": [{ "name": "meta-example", "subdir": ".", "variants": [] }],
        }]);
        std::fs::write(&project_file, serde_json::to_vec(&project).unwrap()).unwrap();
        studio.core.open_recent(project_file.clone());
        finish_work(&mut studio);

        let mut layers = Layers::default();
        layers.open(Request::RemoveExternal(url.into(), 0), &mut studio.core);
        {
            let mut draw = |ctx: &egui::Context| layers.show(ctx, &mut studio.core, false);
            frame(&ctx, vec![], &mut draw);
            let preview = frame(&ctx, vec![], &mut draw);
            click(&ctx, text_position(&preview, "Apply"), &mut draw);
        }
        finish_work(&mut studio);
        let saved = frame(&ctx, vec![], |ctx| {
            layers.show(ctx, &mut studio.core, false)
        });
        text_position(&saved, "Managed layers saved.");
        text_position(&saved, "Validate");
        assert!(
            studio
                .core
                .state()
                .project
                .as_ref()
                .unwrap()
                .managed_layers
                .is_empty()
        );
        let saved_bytes = std::fs::read(&project_file).unwrap();

        let (send, receive) = std::sync::mpsc::channel();
        let dialog = layers.dialog.as_mut().unwrap();
        dialog.start_progress()("Checking scope 2 of 3".into());
        dialog.validation = Some(Validation::Running(receive));
        let running = frame(&ctx, vec![], |ctx| {
            layers.show(ctx, &mut studio.core, false)
        });
        text_position(&running, "Checking scope 2 of 3");
        send.send(Err("Dependency missing".into())).unwrap();

        let mut draw = |ctx: &egui::Context| layers.show(ctx, &mut studio.core, false);
        frame(&ctx, vec![], &mut draw);
        let failed = frame(&ctx, vec![], &mut draw);
        text_position(&failed, "BitBake validation failed.");
        text_position(&failed, "Dependency missing");
        text_position(&failed, "Retry Validation");
        click(&ctx, text_position(&failed, "Done"), &mut draw);
        assert!(!layers.pending());
        assert_eq!(std::fs::read(&project_file).unwrap(), saved_bytes);
        assert!(studio.core.can_undo_configuration());
    }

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
