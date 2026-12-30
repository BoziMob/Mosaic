//! Layer search, descriptions, and selection options.
use super::{Core, Dialog, LayerRequest};
use crate::shell::forms::form_text_edit;
use eframe::egui;
use studio_core::{CancellationToken, Candidate};

impl Dialog {
    pub(super) fn show_picker(&mut self, ui: &mut egui::Ui, core: &Core) {
        if ui
            .add_enabled(
                self.catalog_job.is_none(),
                egui::Button::new("Refresh Layers"),
            )
            .clicked()
        {
            self.clear_selection();
            self.error = None;
            self.catalog_job = Some(core.refresh_layer_catalog(self.token.clone()));
        }
        if let Some(catalog) = self.catalog.clone() {
            ui.add_enabled_ui(
                self.plan_job.is_none() && self.catalog_job.is_none(),
                |ui| {
                    let response = form_text_edit(
                        ui,
                        egui::TextEdit::singleline(&mut self.query).hint_text("Search layers"),
                    );
                    if response.changed() {
                        self.error = None;
                    }
                    let candidates = catalog.search(&self.query);
                    if response.changed()
                        && !self.selected.is_empty()
                        && !candidates
                            .iter()
                            .take(100)
                            .any(|candidate| candidate.name == self.selected)
                    {
                        self.clear_selection();
                    }
                    let description = (!self.selected.is_empty())
                        .then(|| catalog.description(&self.selected))
                        .flatten();
                    if let Some(candidate) = candidate_picker(
                        ui,
                        &candidates,
                        &self.selected,
                        description,
                        response.rect.width(),
                    ) {
                        self.clear_selection();
                        self.selected = candidate.name.clone();
                        self.branch.choose(&candidate, core);
                    }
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
                                self.token.clone(),
                            ),
                        );
                    }
                },
            );
        }
    }
}

fn candidate_picker(
    ui: &mut egui::Ui,
    candidates: &[Candidate],
    selected: &str,
    description: Option<&str>,
    search_width: f32,
) -> Option<Candidate> {
    let mut choice = None;
    let wide = ui.available_width() >= 520.0_f32;
    let pane_height = if wide { 220.0_f32 } else { 140.0_f32 };
    let list = |ui: &mut egui::Ui, choice: &mut Option<Candidate>| {
        ui.strong("Layers");
        egui::ScrollArea::vertical()
            .id_salt("layer-results")
            .max_height(pane_height)
            .min_scrolled_height(pane_height)
            .auto_shrink([true, false])
            .show(ui, |ui| {
                if candidates.is_empty() {
                    ui.weak("No matching layers.");
                }
                for candidate in candidates.iter().take(100) {
                    let label = format!(
                        "{} ({})",
                        candidate.name,
                        candidate.branch.as_deref().unwrap_or("choose branch")
                    );
                    if ui
                        .selectable_label(selected == candidate.name, label)
                        .clicked()
                    {
                        *choice = Some(candidate.clone());
                    }
                }
            });
    };
    let details = |ui: &mut egui::Ui| {
        ui.strong("Layer Description");
        egui::ScrollArea::vertical()
            .id_salt(("layer-description", selected))
            .max_height(pane_height)
            .min_scrolled_height(pane_height)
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
    };
    if wide {
        let spacing = ui.spacing().item_spacing.x;
        let list_width =
            search_width.min((ui.available_width() - spacing - 200.0_f32).max(0.0_f32));
        let details_width = ui.available_width() - list_width - spacing;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(list_width, 0.0_f32),
                egui::Layout::top_down_justified(egui::Align::LEFT),
                |ui| {
                    ui.set_width(list_width);
                    list(ui, &mut choice);
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(details_width, 0.0_f32),
                egui::Layout::top_down_justified(egui::Align::LEFT),
                |ui| {
                    ui.set_width(details_width);
                    details(ui);
                },
            );
        });
    } else {
        list(ui, &mut choice);
        ui.separator();
        details(ui);
    }
    choice
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::{click, frame, text_position};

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
            plan_job: Some(receive),
            plan: None,
            error: None,
            token: CancellationToken::default(),
            applying: false,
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

    fn candidate(name: &str) -> Candidate {
        Candidate {
            name: name.into(),
            summary: "Summary".into(),
            url: "https://example.org/layer.git".into(),
            branch: Some("stable".into()),
            subdir: ".".into(),
        }
    }

    #[test]
    fn wide_picker_matches_search_width_without_shifting_for_long_labels() {
        fn text_left(output: &egui::FullOutput, text: &str) -> f32 {
            fn find(shape: &egui::Shape, text: &str) -> Option<f32> {
                match shape {
                    egui::Shape::Text(shape) if shape.galley.job.text == text => Some(shape.pos.x),
                    egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, text)),
                    _ => None,
                }
            }
            output
                .shapes
                .iter()
                .find_map(|shape| find(&shape.shape, text))
                .expect("text geometry")
        }

        let ctx = egui::Context::default();
        let mut description_positions = Vec::new();
        for name in [
            "meta-short",
            "meta-a-very-long-layer-name-with-many-components-to-test-width",
        ] {
            let candidates = [candidate(name)];
            let mut query = String::new();
            let mut search_rect = egui::Rect::NOTHING;
            let mut draw = |ctx: &egui::Context| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.allocate_ui(egui::vec2(860.0_f32, 300.0_f32), |ui| {
                        search_rect = form_text_edit(
                            ui,
                            egui::TextEdit::singleline(&mut query).hint_text("Search layers"),
                        )
                        .rect;
                        candidate_picker(ui, &candidates, "", None, search_rect.width());
                    });
                });
            };
            let output = frame(&ctx, vec![], &mut draw);
            let description_left = text_left(&output, "Layer Description");
            let spacing = ctx.style().spacing.item_spacing.x;
            assert!((description_left - spacing - search_rect.right()).abs() <= 1.0_f32);
            description_positions.push(description_left);
        }
        assert!((description_positions[0] - description_positions[1]).abs() <= 1.0_f32);
    }

    #[test]
    fn picker_shows_details_for_selection_and_supports_narrow_layouts() {
        for width in [700.0_f32, 400.0_f32] {
            let ctx = egui::Context::default();
            let candidates = [candidate("meta-first"), candidate("meta-second")];
            let mut selected = String::new();
            let mut draw = |ctx: &egui::Context| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.allocate_ui(egui::vec2(width, 300.0_f32), |ui| {
                        let description = (!selected.is_empty()).then_some("Selected description");
                        if let Some(choice) =
                            candidate_picker(ui, &candidates, &selected, description, 288.0_f32)
                        {
                            selected = choice.name;
                        }
                    });
                });
            };
            let output = frame(&ctx, vec![], &mut draw);
            let first = text_position(&output, "meta-first (stable)");
            let placeholder = text_position(&output, "Select a layer to view its description.");
            if width > 520.0_f32 {
                assert!(placeholder.x > first.x);
            } else {
                assert!(placeholder.y > first.y);
                assert!(placeholder.x < first.x + 100.0_f32);
            }
            let _ = click(&ctx, first, &mut draw);
            let output = frame(&ctx, vec![], &mut draw);
            text_position(&output, "Selected description");
            assert_eq!(selected, "meta-first");
        }
    }

    #[test]
    fn picker_handles_empty_results_and_missing_descriptions() {
        let ctx = egui::Context::default();
        let mut draw = |ctx: &egui::Context| {
            egui::CentralPanel::default().show(ctx, |ui| {
                candidate_picker(ui, &[], "meta-missing", None, 288.0_f32);
            });
        };
        let output = frame(&ctx, vec![], &mut draw);
        text_position(&output, "No matching layers.");
        text_position(&output, "No description available.");
    }

    #[test]
    fn picker_height_is_stable_for_short_lists_and_long_descriptions() {
        let long_description = "A detailed description of the selected layer. ".repeat(100);
        let candidates = [candidate("meta-first")];
        for width in [400.0_f32, 860.0_f32] {
            let ctx = egui::Context::default();
            let mut positions = Vec::new();
            for selected in ["", "meta-first"] {
                let mut following = egui::Rect::NOTHING;
                let mut start = 0.0_f32;
                frame(&ctx, vec![], |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.allocate_ui(egui::vec2(width, 0.0_f32), |ui| {
                            start = ui.next_widget_position().y;
                            candidate_picker(
                                ui,
                                &candidates,
                                selected,
                                Some(&long_description),
                                288.0_f32,
                            );
                            following = ui.label("Following control").rect;
                        });
                    });
                });
                let minimum_height = if width >= 520.0_f32 {
                    220.0_f32
                } else {
                    280.0_f32
                };
                assert!(following.top() - start >= minimum_height);
                positions.push(following);
            }
            assert_eq!(positions[0], positions[1]);
        }
    }
}
