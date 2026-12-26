//! Upstream branch selection with cancellable, generation-guarded lookup.
use eframe::egui;
use std::sync::mpsc::Receiver;
use studio_core::{CancellationToken, Core};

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
        self.load(core);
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
        self.job.is_none()
            && self.error.is_none()
            && !self.selected.is_empty()
            && self.choices.contains(&self.selected)
    }
    pub(super) fn override_branch(&self) -> Option<String> {
        (self.mapped.as_deref() != Some(self.selected.as_str())).then(|| self.selected.clone())
    }
    pub(super) fn show(&mut self, ui: &mut egui::Ui, core: &Core) -> bool {
        let previous = self.selected.clone();
        let label = ui.label("Branch");
        egui::ComboBox::from_id_salt("managed-layer-branch")
            .icon(super::super::icons::combo_icon)
            .selected_text(if self.selected.is_empty() {
                "Choose branch"
            } else {
                &self.selected
            })
            .show_ui(ui, |ui| {
                for branch in &self.choices {
                    ui.selectable_value(&mut self.selected, branch.clone(), branch);
                }
            })
            .response
            .labelled_by(label.id);
        if self.job.is_some() {
            ui.spinner();
            ui.weak("Loading upstream branches…");
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if !self.url.is_empty() && self.job.is_none() {
            if self.error.is_none() && !self.valid() {
                ui.weak("Choose an available upstream branch.");
            }
            if ui.button("Refresh Branches").clicked() {
                self.load(core);
            }
        }
        previous != self.selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
