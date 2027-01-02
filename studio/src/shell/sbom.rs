use super::{Picker, Repaint, limit_popup_width};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::Arc,
    task::{Context, Poll, Waker},
};
use studio_core::{ArtifactJob, Command, Core, Profile, sbom::Sbom};

enum Destination {
    Open,
    Export,
}

pub(super) struct Viewer {
    session: u64,
    variant: Option<String>,
    profile: Profile,
    targets: Vec<String>,
    target: Option<String>,
    picker: Option<(Destination, Picker)>,
    loading: Option<ArtifactJob<Option<Sbom>>>,
    exporting: Option<ArtifactJob<()>>,
    report: Option<Arc<Sbom>>,
    query: String,
    error: Option<String>,
    exported: bool,
}

impl Viewer {
    pub(super) fn open(core: &Core) -> Option<Self> {
        let project = core.state().project.as_ref()?;
        let variant = project.workspace.variant.clone();
        let targets = project.targets_for_variant(variant.as_deref()).to_vec();
        let target = project
            .workspace
            .targets
            .first()
            .or_else(|| targets.first())
            .cloned();
        let mut viewer = Self {
            session: core.state().session,
            variant,
            profile: project.workspace.profile,
            targets,
            target,
            picker: None,
            loading: None,
            exporting: None,
            report: None,
            query: String::new(),
            error: None,
            exported: false,
        };
        viewer.load_image(core);
        Some(viewer)
    }

    fn load_image(&mut self, core: &Core) {
        if let Some(target) = &self.target {
            self.load(core.load_image_sbom(target));
        }
    }

    fn load(&mut self, job: Result<ArtifactJob<Option<Sbom>>, String>) {
        self.report = None;
        self.query.clear();
        self.error = None;
        self.exported = false;
        self.loading = job
            .inspect_err(|error| self.error = Some(error.clone()))
            .ok();
    }

    fn poll(&mut self, ctx: &egui::Context, core: &Core) {
        if let Some((_, future)) = &mut self.picker {
            let waker = Waker::from(Arc::new(Repaint(ctx.clone())));
            if let Poll::Ready(file) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
                let (destination, _) = self.picker.take().expect("active SPDX picker");
                if let Some(file) = file {
                    let path = file.path().to_owned();
                    match destination {
                        Destination::Open => self.load(core.open_sbom(path)),
                        Destination::Export => self.start_export(core, path),
                    }
                }
            }
        }
        if let Some(result) = self.loading.as_ref().and_then(ArtifactJob::poll) {
            self.loading = None;
            match result {
                Ok(report) => self.report = report.map(Arc::new),
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = self.exporting.as_ref().and_then(ArtifactJob::poll) {
            self.exporting = None;
            match result {
                Ok(()) => self.exported = true,
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn start_export(&mut self, core: &Core, path: PathBuf) {
        let Some(report) = &self.report else { return };
        self.error = None;
        self.exported = false;
        self.exporting = core
            .export_sbom(report.clone(), path)
            .inspect_err(|error| self.error = Some(error.clone()))
            .ok();
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, frame: &eframe::Frame, core: &Core) -> bool {
        if core.state().session != self.session || core.state().shutting_down() {
            return true;
        }
        self.poll(ctx, core);
        let modal = egui::Modal::new(egui::Id::new("studio-sbom")).show(ctx, |ui| {
            limit_popup_width(ui, 460.0);
            ui.heading(Command::SoftwareBillOfMaterials.title());
            let busy = self.picker.is_some() || self.exporting.is_some();
            ui.add_enabled_ui(!busy, |ui| {
                self.build_source(ui, core);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open SPDX File…").clicked() {
                        let dialog = rfd::AsyncFileDialog::new()
                            .set_parent(frame)
                            .set_title("Open SPDX File")
                            .add_filter("SPDX JSON", &["json"]);
                        self.picker = Some((Destination::Open, Box::pin(dialog.pick_file())));
                        ctx.request_repaint();
                    }
                    if let Some(report) = &self.report
                        && ui.button("Export SPDX…").clicked()
                    {
                        let name = report
                            .path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("mosaic.spdx.json");
                        let dialog = rfd::AsyncFileDialog::new()
                            .set_parent(frame)
                            .set_title("Export SPDX")
                            .add_filter("SPDX JSON", &["json"])
                            .set_file_name(name);
                        self.picker = Some((Destination::Export, Box::pin(dialog.save_file())));
                        ctx.request_repaint();
                    }
                });
            });
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if self.loading.is_some() || self.exporting.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if self.exporting.is_some() {
                        "Exporting SPDX"
                    } else {
                        "Reading SPDX"
                    });
                });
            } else if self.exported {
                ui.label("SPDX file exported");
            }
            if let Some(report) = &self.report {
                show_report(ui, report, &mut self.query);
            } else if self.loading.is_none() && self.error.is_none() {
                ui.label("No image SBOM found. For a remote build, download the artifacts first.");
            }
            ui.add_enabled(!busy, egui::Button::new("Close")).clicked()
        });
        modal.inner || (self.picker.is_none() && self.exporting.is_none() && modal.should_close())
    }

    fn build_source(&mut self, ui: &mut egui::Ui, core: &Core) {
        let scope = self.variant.as_deref().unwrap_or("Base project");
        let profile = match self.profile {
            Profile::Dev => "dev",
            Profile::Prod => "prod",
        };
        let load = ui
            .horizontal_wrapped(|ui| {
                ui.label(format!("Image build ({scope}, {profile})"));
                let previous = self.target.clone();
                egui::ComboBox::from_id_salt("sbom-target")
                    .selected_text(self.target.as_deref().unwrap_or("No targets"))
                    .show_ui(ui, |ui| {
                        for target in &self.targets {
                            ui.selectable_value(&mut self.target, Some(target.clone()), target);
                        }
                    });
                let refresh = ui
                    .add_enabled(self.target.is_some(), egui::Button::new("Load Image SBOM"))
                    .clicked();
                refresh || previous != self.target
            })
            .inner;
        if load {
            self.load_image(core);
        }
    }
}

fn show_report(ui: &mut egui::Ui, report: &Sbom, query: &mut String) {
    let width = ui.min_rect().width().max(380.0).min(ui.available_width());
    ui.set_width(width);
    ui.separator();
    let source = report.path.display().to_string();
    ui.add(egui::Label::new(&source).truncate())
        .on_hover_text(source);
    ui.add(egui::TextEdit::singleline(query).hint_text("Filter components"));
    let query = query.trim().to_lowercase();
    let rows: Vec<_> = report
        .components
        .iter()
        .filter(|component| {
            query.is_empty()
                || [
                    Some(component.name.as_str()),
                    component.version.as_deref(),
                    component.purpose.as_deref(),
                ]
                .into_iter()
                .flatten()
                .any(|value| value.to_lowercase().contains(&query))
        })
        .collect();
    if rows.is_empty() {
        ui.label(if report.components.is_empty() {
            "This SBOM contains no software packages"
        } else {
            "No matching components"
        });
        return;
    }
    ui.weak(format!(
        "{} of {} components",
        rows.len(),
        report.components.len()
    ));
    component_row(ui, ["Name", "Version", "Purpose"], true);
    let height = ui.text_style_height(&egui::TextStyle::Body);
    let max_height = (ui.ctx().content_rect().height() * 0.42).clamp(80.0, 320.0);
    egui::ScrollArea::vertical()
        .max_height(max_height)
        .show_rows(ui, height, rows.len(), |ui, range| {
            for row in &rows[range] {
                component_row(
                    ui,
                    [
                        &row.name,
                        row.version.as_deref().unwrap_or(""),
                        row.purpose.as_deref().unwrap_or(""),
                    ],
                    false,
                );
            }
        });
}

fn component_row(ui: &mut egui::Ui, cells: [&str; 3], heading: bool) {
    ui.horizontal(|ui| {
        let height = ui.text_style_height(&egui::TextStyle::Body);
        let width = ui.available_width() - 3.0 * ui.spacing().item_spacing.x;
        for (cell, portion) in cells.into_iter().zip([0.5, 0.25, 0.25]) {
            let text = egui::RichText::new(cell);
            let text = if heading { text.strong() } else { text };
            ui.add_sized([width * portion, height], egui::Label::new(text).truncate())
                .on_hover_text(cell);
        }
    });
}
