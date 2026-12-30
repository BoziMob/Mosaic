//! Layer search, descriptions, and selection options.
use super::{Core, Dialog, LayerRequest};
use crate::shell::forms::form_text_edit;
use eframe::egui;
use studio_core::{CancellationToken, Candidate, bundled_url};

#[derive(Clone, Copy)]
enum Pane {
    Results,
    Options,
}

fn picker_layout(ui: &mut egui::Ui, mut show: impl FnMut(&mut egui::Ui, Pane, f32)) {
    let wide = ui.available_width() >= 560.0_f32;
    let body_height = (ui.ctx().content_rect().height() - 150.0_f32).clamp(100.0_f32, 408.0_f32);
    let list_height = if wide {
        (body_height - 60.0_f32).clamp(100.0_f32, 340.0_f32)
    } else {
        (body_height - 80.0_f32).clamp(120.0_f32, 260.0_f32)
    };
    if wide {
        let spacing = ui.spacing().item_spacing.x;
        let left_width = 288.0_f32.min(ui.available_width() - spacing - 250.0_f32);
        let right_width = ui.available_width() - left_width - spacing;
        ui.horizontal_top(|ui| {
            for (width, pane) in [(left_width, Pane::Results), (right_width, Pane::Options)] {
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0_f32),
                    egui::Layout::top_down_justified(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(width);
                        show(ui, pane, list_height);
                    },
                );
            }
        });
    } else {
        show(ui, Pane::Results, list_height);
        ui.separator();
        show(ui, Pane::Options, list_height);
    }
}

fn layer_results(
    ui: &mut egui::Ui,
    candidates: &[Candidate],
    selected: &str,
    height: f32,
) -> Option<Candidate> {
    let mut choice = None;
    egui::ScrollArea::vertical()
        .id_salt("layer-results")
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([true, false])
        .show(ui, |ui| {
            if candidates.is_empty() {
                ui.weak("No matching layers.");
            }
            for candidate in candidates.iter().take(100) {
                let label = format!(
                    "{} ({})",
                    candidate.name,
                    if bundled_url(&candidate.url).is_some() {
                        "bundled"
                    } else {
                        candidate.branch.as_deref().unwrap_or("choose branch")
                    }
                );
                if ui
                    .selectable_label(selected == candidate.name, label)
                    .clicked()
                {
                    choice = Some(candidate.clone());
                }
            }
        });
    choice
}

fn layer_description(ui: &mut egui::Ui, selected: &str, description: Option<&str>) {
    ui.strong("Layer Description");
    egui::ScrollArea::vertical()
        .id_salt(("layer-description", selected))
        .max_height(135.0_f32)
        .min_scrolled_height(135.0_f32)
        .auto_shrink([true, false])
        .show(ui, |ui| {
            if selected.is_empty() {
                ui.weak("Select a layer to view its description.");
            } else {
                ui.label(selected);
                ui.label(
                    description
                        .filter(|text| !text.trim().is_empty())
                        .unwrap_or("No description available."),
                );
            }
        });
}

impl Dialog {
    pub(super) fn show_picker(&mut self, ui: &mut egui::Ui, core: &Core) {
        picker_layout(ui, |ui, pane, height| match pane {
            Pane::Results => self.show_results(ui, core, height),
            Pane::Options => self.show_options(ui, core),
        });
    }

    fn show_results(&mut self, ui: &mut egui::Ui, core: &Core, height: f32) {
        let response = ui
            .add_enabled_ui(
                self.plan_job.is_none() && self.catalog_job.is_none(),
                |ui| {
                    form_text_edit(
                        ui,
                        egui::TextEdit::singleline(&mut self.query)
                            .desired_width(f32::INFINITY)
                            .hint_text("Search layers"),
                    )
                },
            )
            .inner;
        let refresh = ui
            .horizontal(|ui| {
                ui.strong("Layers");
                ui.add_enabled(
                    self.catalog_job.is_none(),
                    egui::Button::new("Refresh Layers"),
                )
                .clicked()
            })
            .inner;
        if refresh {
            self.clear_selection();
            self.error = None;
            self.catalog_job = Some(core.refresh_layer_catalog(self.token.clone()));
        }
        if let Some(catalog) = &self.catalog {
            let candidates = catalog.search(&self.query);
            if response.changed() {
                self.error = None;
                if !self.selected.is_empty()
                    && !candidates
                        .iter()
                        .take(100)
                        .any(|candidate| candidate.name == self.selected)
                {
                    self.clear_selection();
                }
            }
            let choice = ui
                .add_enabled_ui(
                    self.plan_job.is_none() && self.catalog_job.is_none(),
                    |ui| layer_results(ui, &candidates, &self.selected, height),
                )
                .inner;
            if let Some(candidate) = choice {
                self.clear_selection();
                self.selected = candidate.name.clone();
                self.branch.choose(&candidate, core);
            }
        }
    }

    fn show_options(&mut self, ui: &mut egui::Ui, core: &Core) {
        let Some(catalog) = self.catalog.clone() else {
            return;
        };
        ui.add_enabled_ui(
            self.plan_job.is_none() && self.catalog_job.is_none(),
            |ui| {
                let description = (!self.selected.is_empty())
                    .then(|| catalog.description(&self.selected))
                    .flatten();
                layer_description(ui, &self.selected, description);
                let bundled = self.branch.is_bundled();
                if bundled {
                    ui.label("Uses the revision bundled with Mosaic.");
                } else {
                    if self.branch.show(ui, core) {
                        self.token.cancel();
                        self.token = CancellationToken::default();
                        self.plan_job = None;
                    }
                    ui.label("Repository subdirectory (optional override)");
                    form_text_edit(
                        ui,
                        egui::TextEdit::singleline(&mut self.subdir)
                            .hint_text("Use . for repository root"),
                    );
                }
                ui.checkbox(&mut self.dependencies, "Add required dependencies");
                ui.radio_value(&mut self.whole, true, "Whole project");
                ui.radio_value(&mut self.whole, false, "Specific variants");
                if !self.whole
                    && let Some(project) = &core.state().project
                {
                    for variant in &project.variants {
                        let mut checked = self.variants.contains(variant);
                        if ui.checkbox(&mut checked, variant).changed() {
                            if checked {
                                self.variants.push(variant.clone());
                            } else {
                                self.variants.retain(|name| name != variant);
                            }
                        }
                    }
                }
                let valid = !self.selected.is_empty()
                    && self.branch.valid()
                    && (self.whole || !self.variants.is_empty())
                    && self.plan_job.is_none();
                if ui
                    .add_enabled(valid, egui::Button::new("Preview"))
                    .clicked()
                {
                    self.error = None;
                    let progress = self.start_progress();
                    self.plan_job = Some(
                        core.preview_layer(
                            catalog.clone(),
                            LayerRequest::Add {
                                name: self.selected.clone(),
                                branch: self.branch.override_branch(),
                                subdir: (!self.subdir.trim().is_empty())
                                    .then(|| self.subdir.trim().to_owned()),
                                variants: if self.whole {
                                    Vec::new()
                                } else {
                                    self.variants.clone()
                                },
                                dependencies: self.dependencies,
                            },
                            progress,
                            self.token.clone(),
                        ),
                    );
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::{frame, test_studio, text_position};

    #[test]
    fn clearing_selection_cancels_pending_preview() {
        let (_, receive) = std::sync::mpsc::channel();
        let mut dialog = Dialog {
            request: super::super::Request::AddExternal,
            expected: String::new(),
            query: "meta".into(),
            selected: "meta-first".into(),
            branch: Default::default(),
            subdir: "meta-custom".into(),
            dependencies: true,
            whole: true,
            variants: Vec::new(),
            catalog: None,
            catalog_job: None,
            progress: Default::default(),
            plan_job: Some(receive),
            plan: None,
            error: None,
            token: CancellationToken::default(),
            applying: false,
            cancelling: false,
            validation: None,
        };
        let previous_token = dialog.token.clone();
        dialog.clear_selection();
        assert!(previous_token.is_cancelled());
        assert!(!dialog.token.is_cancelled());
        assert!(dialog.selected.is_empty());
        assert!(dialog.subdir.is_empty());
        assert!(dialog.plan_job.is_none());
        assert!(dialog.plan.is_none());
        assert_eq!(dialog.query, "meta");
    }

    #[test]
    fn modal_shows_tall_list_and_keeps_selection_geometry_stable() {
        let catalog: super::super::Catalog = serde_json::from_value(serde_json::json!({
            "release": "stable",
            "items": (0..100).map(|index| serde_json::json!({
                "id": index,
                "name": format!("meta-layer-{index:02}"),
                "summary": "Summary",
                "description": "A long layer description. ".repeat(100),
                "vcs_url": "https://example.org/layer.git"
            })).collect::<Vec<_>>(),
            "branches": (0..100).map(|index| serde_json::json!({
                "id": index,
                "layer": index,
                "actual_branch": "stable"
            })).collect::<Vec<_>>(),
            "dependencies": []
        }))
        .unwrap();
        let ctx = egui::Context::default();
        let (mut studio, _directory) = test_studio(&ctx);
        let mut layers = super::super::Layers {
            dialog: Some(Dialog {
                request: super::super::Request::AddExternal,
                expected: String::new(),
                query: String::new(),
                selected: String::new(),
                branch: Default::default(),
                subdir: String::new(),
                dependencies: true,
                whole: true,
                variants: Vec::new(),
                catalog: Some(std::sync::Arc::new(catalog)),
                catalog_job: None,
                progress: Default::default(),
                plan_job: None,
                plan: None,
                error: None,
                token: CancellationToken::default(),
                applying: false,
                cancelling: false,
                validation: None,
            }),
        };
        let draw = |ctx: &egui::Context, layers: &mut super::super::Layers, core: &mut Core| {
            frame(ctx, vec![], |ctx| layers.show(ctx, core, false))
        };
        for _ in 0..3 {
            let _ = draw(&ctx, &mut layers, &mut studio.core);
        }
        let before = draw(&ctx, &mut layers, &mut studio.core);
        let description = text_position(&before, "Layer Description");
        let search = text_position(&before, "Search layers");
        let cancel = text_position(&before, "Cancel");
        assert!(description.x > search.x + 200.0_f32);
        assert!((description.y - search.y).abs() < 15.0_f32);

        fn visible_rows(output: &egui::FullOutput) -> usize {
            output
                .shapes
                .iter()
                .filter(|clipped| match &clipped.shape {
                    egui::Shape::Text(text)
                        if text.galley.job.text.starts_with("meta-layer-")
                            && text.galley.job.text.ends_with(" (stable)") =>
                    {
                        clipped
                            .clip_rect
                            .intersects(egui::Rect::from_min_size(text.pos, text.galley.size()))
                    }
                    _ => false,
                })
                .count()
        }
        assert!(
            visible_rows(&before) >= 16,
            "only {} rows visible",
            visible_rows(&before)
        );
        layers.dialog.as_mut().unwrap().selected = "meta-layer-00".into();
        let _ = draw(&ctx, &mut layers, &mut studio.core);
        let after = draw(&ctx, &mut layers, &mut studio.core);
        assert_eq!(description, text_position(&after, "Layer Description"));
        assert_eq!(search, text_position(&after, "Search layers"));
        assert_eq!(cancel, text_position(&after, "Cancel"));
        assert_eq!(visible_rows(&before), visible_rows(&after));
    }
}
