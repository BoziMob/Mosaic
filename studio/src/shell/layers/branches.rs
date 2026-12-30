//! Upstream branch selection with cancellable, generation-guarded lookup.
use eframe::egui;
use std::sync::mpsc::Receiver;
use studio_core::{CancellationToken, Core, bundled_url};

#[derive(Default)]
pub(super) struct BranchPicker {
    selected: String,
    mapped: Option<String>,
    url: String,
    choices: Vec<String>,
    error: Option<String>,
    generation: u64,
    token: CancellationToken,
    job: Option<BranchJob>,
}
struct BranchJob {
    generation: u64,
    receive: Receiver<Result<Vec<String>, String>>,
}

impl BranchPicker {
    pub(super) fn pending(&self) -> bool {
        self.job.is_some()
    }
    pub(super) fn choose(&mut self, candidate: &studio_core::Candidate, core: &Core) {
        self.mapped = candidate.branch.clone();
        self.selected = self.mapped.clone().unwrap_or_default();
        self.url = candidate.url.clone();
        self.choices.clear();
        if !self.is_bundled() {
            self.load(core);
        }
    }
    pub(super) fn is_bundled(&self) -> bool {
        bundled_url(&self.url).is_some()
    }
    fn load(&mut self, core: &Core) {
        self.cancel();
        self.generation += 1;
        self.token = CancellationToken::default();
        self.error = None;
        self.job = Some(BranchJob {
            generation: self.generation,
            receive: core.layer_branches(self.url.clone(), self.token.clone()),
        });
    }
    pub(super) fn cancel(&self) {
        self.token.cancel();
    }
    pub(super) fn poll(&mut self) {
        if let Some(job) = &self.job
            && let Ok(result) = job.receive.try_recv()
        {
            let generation = job.generation;
            self.job = None;
            self.accept(generation, result);
        }
    }
    fn accept(&mut self, generation: u64, result: Result<Vec<String>, String>) {
        if generation != self.generation || self.token.is_cancelled() {
            return;
        }
        match result {
            Ok(branches) => self.choices = branches,
            Err(error) => self.error = Some(error),
        }
    }
    pub(super) fn valid(&self) -> bool {
        self.is_bundled()
            || (self.job.is_none()
                && self.error.is_none()
                && !self.selected.is_empty()
                && self.choices.contains(&self.selected))
    }
    pub(super) fn override_branch(&self) -> Option<String> {
        (!self.is_bundled() && self.mapped.as_deref() != Some(self.selected.as_str()))
            .then(|| self.selected.clone())
    }
    pub(super) fn show(&mut self, ui: &mut egui::Ui, core: &Core) -> bool {
        self.show_with(ui, |picker| picker.load(core))
    }

    fn show_with(&mut self, ui: &mut egui::Ui, refresh: impl FnOnce(&mut Self)) -> bool {
        let previous = self.selected.clone();
        let label = ui.label("Branch");
        egui::ComboBox::from_id_salt("managed-layer-branch")
            .icon(super::super::icons::combo_icon)
            .truncate()
            .selected_text(
                if self.selected.is_empty() || (self.job.is_none() && !self.valid()) {
                    "Choose branch"
                } else {
                    &self.selected
                },
            )
            .show_ui(ui, |ui| {
                for branch in &self.choices {
                    ui.selectable_value(&mut self.selected, branch.clone(), branch);
                }
            })
            .response
            .labelled_by(label.id);
        ui.horizontal(|ui| {
            ui.set_min_width(ui.available_width());
            if ui
                .add_enabled(
                    !self.url.is_empty() && self.job.is_none(),
                    egui::Button::new("Refresh Branches"),
                )
                .clicked()
            {
                refresh(self);
            }
            if self.job.is_some() {
                ui.spinner().on_hover_text("Loading upstream branches…");
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        previous != self.selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::{frame, test_studio};

    #[test]
    fn branch_status_keeps_following_controls_in_place() {
        fn geometry(
            ctx: &egui::Context,
            picker: &mut BranchPicker,
            width: f32,
        ) -> (egui::Rect, egui::Rect) {
            let mut rects = (egui::Rect::NOTHING, egui::Rect::NOTHING);
            frame(ctx, vec![], |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.allocate_ui(egui::vec2(width, 0.0_f32), |ui| {
                        rects.0 = ui
                            .vertical(|ui| {
                                picker.show_with(ui, |_| panic!("unexpected refresh"));
                            })
                            .response
                            .rect;
                        rects.1 = ui.label("Repository subdirectory").rect;
                    });
                });
            });
            rects
        }

        for width in [200.0_f32, 700.0_f32] {
            let ctx = egui::Context::default();
            let mut picker = BranchPicker::default();
            let initial = geometry(&ctx, &mut picker, width);
            let (send, receive) = std::sync::mpsc::channel();
            picker.url = "https://example.org/layer.git".into();
            picker.selected = "stable".into();
            picker.job = Some(BranchJob {
                generation: 0,
                receive,
            });
            let loading = geometry(&ctx, &mut picker, width);
            send.send(Ok(vec!["stable".into()])).unwrap();
            picker.poll();
            let loaded = geometry(&ctx, &mut picker, width);
            picker.error = Some("Remote unavailable".into());
            let failed = geometry(&ctx, &mut picker, width);
            assert_eq!(initial, loading);
            assert_eq!(initial, loaded);
            assert!(failed.1.top() > initial.1.top());
        }
    }

    #[test]
    fn bundled_candidate_is_ready_without_loading_branches() {
        let ctx = egui::Context::default();
        let (studio, _directory) = test_studio(&ctx);
        let mut picker = BranchPicker::default();
        picker.choose(
            &studio_core::Candidate {
                name: "meta-networking".into(),
                summary: String::new(),
                url: "https://github.com/openembedded/meta-openembedded.git".into(),
                branch: Some("wrynose".into()),
                subdir: "meta-networking".into(),
            },
            &studio.core,
        );
        assert!(picker.is_bundled());
        assert!(picker.valid());
        assert!(!picker.pending());
        assert_eq!(picker.override_branch(), None);
    }

    #[test]
    fn branch_mapping_survives_failures_and_stale_results() {
        let mut picker = BranchPicker {
            selected: "wrynose".into(),
            mapped: Some("wrynose".into()),
            generation: 2,
            ..Default::default()
        };
        picker.accept(1, Ok(vec!["obsolete".into()]));
        assert!(picker.choices.is_empty());
        picker.accept(2, Err("Remote unavailable".into()));
        assert_eq!(picker.selected, "wrynose");
        assert!(!picker.valid());
        picker.error = None;
        picker.accept(2, Ok(vec!["wrynose".into(), "vendor/stable".into()]));
        assert!(picker.valid());
        assert_eq!(picker.override_branch(), None);
        picker.selected = "vendor/stable".into();
        assert_eq!(picker.override_branch().as_deref(), Some("vendor/stable"));
        picker.cancel();
        picker.accept(2, Ok(vec!["obsolete".into()]));
        assert!(picker.choices.contains(&"wrynose".to_owned()));
        let mut unmapped = BranchPicker::default();
        unmapped.accept(0, Ok(vec!["main".into()]));
        assert!(!unmapped.valid());
        unmapped.selected = "main".into();
        assert!(unmapped.valid());
        assert_eq!(unmapped.override_branch().as_deref(), Some("main"));
    }
}
