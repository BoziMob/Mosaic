use super::{Picker, Repaint};
use eframe::egui;
use std::{
    sync::Arc,
    task::{Context, Poll, Waker},
};
use studio_core::{
    ArtifactJob, Command, Core,
    analysis::{Comparison, Report},
};

mod table;
use table::Table;

#[derive(Default)]
pub(super) struct Viewer {
    session: u64,
    loading: Option<ArtifactJob<Vec<Arc<Report>>>>,
    reports: Vec<Arc<Report>>,
    selected: usize,
    baseline: Option<usize>,
    comparison: Option<Comparison>,
    table: Table,
    picker: Option<Picker>,
    exporting: Option<ArtifactJob<()>>,
    message: Option<String>,
}

fn label(report: &Report) -> String {
    let variant = report
        .variant
        .as_ref()
        .map(|v| format!("variant {v}"))
        .unwrap_or_else(|| "base".into());
    let build = report.build.as_deref().unwrap_or("CLI");
    format!(
        "{} ({variant}, {})  {build} / {}",
        report.target, report.profile, report.publication
    )
}

fn bytes(value: u64) -> String {
    match value {
        0..1024 => format!("{value} B"),
        1024..1048576 => format!("{:.2} KiB", value as f64 / 1024.0),
        _ => format!("{:.2} MiB", value as f64 / 1048576.0),
    }
}

impl Viewer {
    pub(super) fn open(core: &Core) -> Option<Self> {
        core.state().project.as_ref()?;
        let mut viewer = Self {
            session: core.state().session,
            ..Default::default()
        };
        match core.image_reports() {
            Ok(job) => viewer.loading = Some(job),
            Err(error) => viewer.message = Some(error),
        }
        Some(viewer)
    }

    fn select(&mut self) {
        let report = &self.reports[self.selected];
        let old = self.baseline.map(|i| self.reports[i].as_ref());
        self.comparison = old.map(|old| Comparison::between(old, report));
        self.table = Table::new(report, old, self.comparison.as_ref());
        self.message = None;
    }

    fn poll(&mut self, ctx: &egui::Context, core: &Core) {
        if let Some(result) = self.loading.as_ref().and_then(ArtifactJob::poll) {
            self.loading = None;
            match result {
                Ok(reports) if reports.is_empty() => {
                    self.message = Some(
                        "No image reports. Build an image or download remote artifacts first."
                            .into(),
                    )
                }
                Ok(reports) => {
                    self.reports = reports;
                    self.select();
                }
                Err(error) => self.message = Some(error),
            }
        }
        if let Some(future) = &mut self.picker {
            let waker = Waker::from(Arc::new(Repaint(ctx.clone())));
            if let Poll::Ready(file) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
                self.picker = None;
                if let Some(file) = file {
                    self.message = None;
                    match core.export_analysis(
                        self.reports[self.selected].clone(),
                        self.baseline.map(|i| self.reports[i].clone()),
                        file.path().to_owned(),
                    ) {
                        Ok(job) => self.exporting = Some(job),
                        Err(error) => self.message = Some(error),
                    }
                }
            }
        }
        if let Some(result) = self.exporting.as_ref().and_then(ArtifactJob::poll) {
            self.exporting = None;
            self.message = Some(
                result
                    .err()
                    .unwrap_or_else(|| "Image analysis exported".into()),
            );
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, frame: &eframe::Frame, core: &Core) -> bool {
        if core.state().session != self.session || core.state().shutting_down() {
            return true;
        }
        self.poll(ctx, core);
        let busy = self.picker.is_some() || self.exporting.is_some();
        let modal = egui::Modal::new("studio-image-analysis".into()).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.0).clamp(240.0, 900.0));
            ui.heading(Command::ImageAnalysis.title());
            if self.loading.is_some() || busy {
                ui.spinner();
            }
            if let Some(message) = &self.message {
                ui.label(message);
            }
            if !self.reports.is_empty() {
                egui::ScrollArea::vertical()
                    .id_salt("report-content")
                    .max_height((ctx.content_rect().height() - 130.0).max(100.0))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            self.selectors(ui);
                            egui::ScrollArea::vertical()
                                .id_salt("image-summary")
                                .max_height(ctx.content_rect().height() * 0.22)
                                .show(ui, |ui| self.summary(ui));
                            ui.separator();
                            self.table.show(ui);
                            if ui.button("Export Analysis…").clicked() {
                                let dialog = rfd::AsyncFileDialog::new()
                                    .set_parent(frame)
                                    .set_title("Export Image Analysis")
                                    .add_filter("JSON", &["json"])
                                    .set_file_name("image-analysis.json");
                                self.picker = Some(Box::pin(dialog.save_file()));
                                ctx.request_repaint();
                            }
                        });
                    });
            }
            ui.add_enabled(!busy, egui::Button::new("Close")).clicked()
        });
        modal.inner || (!busy && modal.should_close())
    }

    fn selectors(&mut self, ui: &mut egui::Ui) {
        let previous = (self.selected, self.baseline);
        egui::ComboBox::from_label("Report")
            .width((ui.available_width() - 85.0).max(100.0))
            .truncate()
            .selected_text(label(&self.reports[self.selected]))
            .show_ui(ui, |ui| {
                for (i, r) in self.reports.iter().enumerate() {
                    ui.selectable_value(&mut self.selected, i, label(r));
                }
            });
        if self.baseline == Some(self.selected) {
            self.baseline = None;
        }
        egui::ComboBox::from_label("Baseline")
            .width((ui.available_width() - 85.0).max(100.0))
            .truncate()
            .selected_text(
                self.baseline
                    .map(|i| label(&self.reports[i]))
                    .unwrap_or_else(|| "None".into()),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.baseline, None, "None");
                for (i, r) in self.reports.iter().enumerate() {
                    if i != self.selected {
                        ui.selectable_value(&mut self.baseline, Some(i), label(r));
                    }
                }
            });
        if previous != (self.selected, self.baseline) {
            self.select();
        }
    }

    fn summary(&self, ui: &mut egui::Ui) {
        for (title, index) in [("Report", Some(self.selected)), ("Baseline", self.baseline)] {
            let Some(index) = index else { continue };
            let report = &self.reports[index];
            let count = report
                .packages
                .as_ref()
                .map(|p| format!("{} packages", p.len()))
                .unwrap_or_else(|| "Package count unavailable".into());
            ui.strong(format!(
                "{title}  {} ({count})",
                report.image.as_deref().unwrap_or("Unknown image")
            ));
            ui.horizontal_wrapped(|ui| {
                for (format, size) in &report.images {
                    let kind = match format.as_str() {
                        "ext4" | "wic" | "cpio" => "uncompressed",
                        _ => "compressed",
                    };
                    let delta = self
                        .comparison
                        .as_ref()
                        .filter(|_| index == self.selected)
                        .and_then(|diff| diff.image_delta_bytes.get(format))
                        .map(|n| format!(" ({n:+} B)"))
                        .unwrap_or_default();
                    ui.label(format!("{format} {kind}  {}{delta}", bytes(*size)))
                        .on_hover_text(format!("{size} bytes"));
                }
            });
            for warning in &report.warnings {
                ui.colored_label(ui.visuals().warn_fg_color, warning);
            }
        }
        if let Some(diff) = &self.comparison {
            if diff.image_delta_bytes.is_empty() {
                ui.label("No common image format to compare");
            }
            if diff.packages.is_none() {
                ui.label("Package comparison requires both manifests");
            }
        }
    }
}

#[test]
fn binary_size_units() {
    assert_eq!(bytes(0), "0 B");
    assert_eq!(bytes(1023), "1023 B");
    assert_eq!(bytes(1536), "1.50 KiB");
    assert_eq!(bytes(1048576), "1.00 MiB");
}
