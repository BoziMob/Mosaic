//! Local build controls and diagnostics.

use super::Studio;
use eframe::egui::{self, RichText};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use studio_core::{BuildAction, BuildStatus, Command};

pub(super) fn action(command: Command) -> Option<BuildAction> {
    BuildAction::from_command(command)
}

#[derive(Default)]
pub(super) struct BuildUi {
    confirm: Option<Command>,
    confirm_close: bool,
    closing_project: bool,
    preparing: Option<Command>,
    waiting_count: Option<usize>,
    error: Option<String>,
    pub(super) panel: BuildPanel,
    active_seen: bool,
    previous_record: Option<i64>,
    session: Option<u64>,
    notice: Option<(i64, BuildStatus)>,
}

impl BuildUi {
    pub(super) fn locked(&self) -> bool {
        self.preparing.is_some() || self.closing_project
    }

    pub(super) fn preparing_validation(&self) -> bool {
        self.preparing == Some(Command::ValidateProject)
    }

    pub(super) fn cancel_preparation(&mut self) {
        self.preparing = None;
        self.waiting_count = None;
    }
}

impl Studio {
    pub(super) fn build_command(&mut self, command: Command) -> bool {
        if command == Command::ValidateProject && self.core.state().project.is_some() {
            self.terminals.show_validation();
            self.show_details();
            self.prepare_build(command);
            return true;
        }
        if command == Command::CloseProject
            && (self.build.locked() || self.core.build_close_confirmation())
        {
            self.build.confirm_close = true;
            return true;
        }
        if matches!(command, Command::BuildHistory | Command::BuildArtifacts) {
            self.build.panel.tab = if command == Command::BuildHistory {
                BuildTab::History
            } else {
                BuildTab::Artifacts
            };
            self.terminals.show_build();
            self.show_details();
            return true;
        }
        if command == Command::ClearBuildLogs {
            self.build.confirm = Some(command);
            return true;
        }
        let Some(kind) = action(command) else {
            return false;
        };
        self.select_build_details();
        if matches!(
            kind,
            BuildAction::CleanSelected | BuildAction::CleanProject | BuildAction::Rebuild
        ) {
            self.build.confirm = Some(command);
        } else {
            self.prepare_build(command);
        }
        true
    }

    fn prepare_build(&mut self, command: Command) {
        self.build.error = None;
        self.build.preparing = Some(command);
        self.build.waiting_count = None;
    }

    /// Save drafts one at a time. A failed or conflicting save aborts dispatch.
    pub(super) fn advance_build(&mut self) {
        if self.build.closing_project {
            if !self.core.state().busy && !self.editor.writing() {
                self.build.closing_project = false;
                if !self.editor_command(Command::CloseProject) {
                    self.core.execute(Command::CloseProject);
                }
            }
            return;
        }
        let Some(command) = self.build.preparing else {
            return;
        };
        if self.core.state().busy || self.editor.working() {
            return;
        }
        let Some(project) = self.core.state().project.as_ref() else {
            self.build.cancel_preparation();
            return;
        };
        self.forms.sync(
            project,
            self.core.state().session,
            false,
            self.core.state().error.as_deref(),
        );
        let count = self.forms.dirty_count() + self.editor.dirty_count();
        if let Some(previous) = self.build.waiting_count.take()
            && count >= previous
        {
            self.build.error =
                Some("A draft could not be saved. Review the file and try again.".into());
            self.build.cancel_preparation();
            return;
        }
        if let Some(path) = self.forms.dirty_path() {
            let change = self.forms.change(project, &path);
            if let Some(change) = change {
                self.build.waiting_count = Some(count);
                self.core.change_configuration(change);
            } else {
                self.build.error = Some("A configuration draft could not be saved.".into());
                self.build.cancel_preparation();
            }
            return;
        }
        match self.editor.dirty_path() {
            Ok(Some(path)) => {
                self.build.waiting_count = Some(count);
                self.editor.save(&self.core, path, false);
            }
            Err(error) if count > 0 => {
                self.build.error = Some(error);
                self.build.cancel_preparation();
            }
            _ if count == 0 => {
                self.build.cancel_preparation();
                self.build.previous_record = self
                    .core
                    .state()
                    .build
                    .history
                    .first()
                    .map(|record| record.id);
                self.core.execute(command);
                self.build.active_seen = self.core.state().build.active.is_some();
            }
            _ => {}
        }
    }

    pub(super) fn build_dialogs(&mut self, ctx: &egui::Context) {
        if self.build.confirm_close {
            let mut stop = false;
            let mut cancel = false;
            let response =
                egui::Modal::new(egui::Id::new("close-project-during-build")).show(ctx, |ui| {
                    ui.heading("Stop Build and Close Project?");
                    ui.label("Closing the project stops its local build.");
                    ui.horizontal(|ui| {
                        cancel = ui.button("Keep Project Open").clicked();
                        stop = ui.button("Stop and Close").clicked();
                    });
                });
            if stop {
                self.build.confirm_close = false;
                self.build.cancel_preparation();
                self.core.execute(Command::CancelBuild);
                self.build.closing_project = true;
            } else if cancel || response.should_close() {
                self.build.confirm_close = false;
            }
        }
        if let Some(command) = self.build.confirm {
            let mut accept = false;
            let mut cancel = false;
            let response = egui::Modal::new(egui::Id::new("confirm-build-action")).show(ctx, |ui| {
                ui.heading(command.title());
                ui.label(match command {
                    Command::CleanSelected => "Remove the selected target build workspace data? Shared caches and exported artifacts are retained.",
                    Command::CleanProject => "Clean the project build workspace? Shared caches and exported artifacts are retained.",
                    Command::ClearBuildLogs => "Permanently delete this project's retained build logs? Build history and artifacts are kept.",
                    _ => "Clean and rebuild the project image? This may take considerable time.",
                });
                if let Some(preview) = action(command).and_then(|kind| self.core.preview_build_command(kind)) {
                    ui.label(RichText::new(preview).monospace().small());
                }
                ui.horizontal(|ui| {
                    cancel = ui.button("Cancel").clicked();
                    accept = ui.button(command.title()).clicked();
                });
            });
            if accept {
                self.build.confirm = None;
                if command == Command::ClearBuildLogs {
                    self.core.execute(command);
                } else {
                    self.prepare_build(command);
                }
            } else if cancel || response.should_close() {
                self.build.confirm = None;
            }
        }
        if self.build.error.is_some() {
            let mut close = false;
            egui::Modal::new(egui::Id::new("build-preparation-error")).show(ctx, |ui| {
                ui.heading("Could Not Prepare Build");
                ui.label(self.build.error.as_deref().unwrap_or_default());
                close = ui.button("Close").clicked();
            });
            if close {
                self.build.error = None;
            }
        }
    }

    pub(super) fn build_notice(&mut self, ctx: &egui::Context) {
        let state = self.core.state();
        if self.build.session != Some(state.session) {
            self.build.session = Some(state.session);
            self.build.active_seen = false;
            self.build.notice = None;
        }
        if state.build.active.is_some() {
            self.build.active_seen = true;
        } else if std::mem::take(&mut self.build.active_seen)
            && let Some(record) = state.build.history.first()
            && Some(record.id) != self.build.previous_record
        {
            self.build.notice = Some((record.id, record.status));
        }
        let Some((id, status)) = self.build.notice else {
            return;
        };
        egui::TopBottomPanel::top("build-notification").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Build {id}: {status:?}"));
                if ui.button("View build").clicked() {
                    self.core.open_build_log(id);
                    self.build.panel.tab = BuildTab::History;
                    self.terminals.show_build();
                    self.show_details();
                }
                if ui.button("Dismiss").clicked() {
                    self.build.notice = None;
                }
            });
        });
    }

    pub(super) fn show_details(&mut self) {
        if self
            .core
            .state()
            .project
            .as_ref()
            .is_some_and(|project| !project.workspace.details_visible)
        {
            self.core.execute(Command::ToggleDetails);
        }
    }

    pub(super) fn select_build_details(&mut self) {
        self.build.panel.tab = BuildTab::Output;
        self.terminals.show_build();
        self.show_details();
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum BuildTab {
    #[default]
    Problems,
    Output,
    Raw,
    History,
    Artifacts,
}

#[derive(Default)]
pub(super) struct BuildPanel {
    tab: BuildTab,
    query: String,
    page: usize,
    cache_key: Option<(Option<i64>, u64, String)>,
    refreshed: Option<Instant>,
    pages: Vec<String>,
}

pub(super) enum BuildPanelAction {
    OpenLog(i64),
    ClearLogs,
}

impl BuildPanel {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        core: &studio_core::Core,
        operations_available: bool,
    ) -> Option<BuildPanelAction> {
        let clear = ui
            .horizontal_wrapped(|ui| {
                for (tab, label) in [
                    (BuildTab::Problems, "Problems"),
                    (BuildTab::Output, "Build output"),
                    (BuildTab::Raw, "Raw logs"),
                    (BuildTab::History, "History"),
                    (BuildTab::Artifacts, "Artifacts"),
                ] {
                    ui.selectable_value(&mut self.tab, tab, label);
                }
                let command = Command::ClearBuildLogs;
                ui.add_enabled(
                    operations_available && core.availability(command).is_enabled(),
                    egui::Button::new(command.title()),
                )
                .clicked()
            })
            .inner;
        let mut action = clear.then_some(BuildPanelAction::ClearLogs);
        ui.separator();
        let build = &core.state().build;
        match self.tab {
            BuildTab::Problems => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if build.diagnostics.is_empty() {
                        ui.weak("No problems reported.");
                    }
                    for diagnostic in &build.diagnostics {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            format!("{}: {}", diagnostic.origin, diagnostic.message),
                        );
                        if let Some(explanation) = &diagnostic.explanation {
                            ui.label(explanation);
                        }
                    }
                });
            }
            BuildTab::Output => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some(active) = &build.active {
                        ui.label(&active.phase);
                        if let Some(percent) = active.percent {
                            ui.add(
                                egui::ProgressBar::new(f32::from(percent) / 100.0)
                                    .show_percentage(),
                            );
                        }
                        ui.label(RichText::new(&active.command).monospace());
                    } else if let Some(record) = build.history.first() {
                        ui.label(format!("Build {}: {:?}", record.id, record.status));
                        ui.label(RichText::new(&record.command).monospace());
                        if record.status == BuildStatus::Failed {
                            if let Some(diagnostic) = build.diagnostics.first() {
                                ui.colored_label(ui.visuals().error_fg_color, &diagnostic.message);
                                if let Some(explanation) = &diagnostic.explanation {
                                    ui.label(explanation);
                                }
                            } else if record.has_log {
                                ui.weak("See Raw logs for the failure details.");
                            }
                        }
                    } else {
                        ui.weak("No builds yet.");
                    }
                    if let Some(error) = &core.state().error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                });
            }
            BuildTab::Raw => self.raw(ui, build.selected_log, build.log_revision, &build.log),
            BuildTab::History | BuildTab::Artifacts => {
                let mut reveal = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if build.history.is_empty() {
                        ui.weak("No build history yet.");
                    }
                    for record in &build.history {
                        if self.tab == BuildTab::Artifacts && record.artifacts.is_empty() {
                            continue;
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("Build {}: {:?}", record.id, record.status));
                            ui.label(format!(
                                "{:?}  {}  {}",
                                record.action,
                                record.profile,
                                record.targets.join(", ")
                            ));
                            if self.tab == BuildTab::History
                                && ui
                                    .add_enabled(
                                        operations_available && record.has_log,
                                        egui::Button::new("Open log"),
                                    )
                                    .on_disabled_hover_text("Log unavailable")
                                    .clicked()
                            {
                                action = Some(BuildPanelAction::OpenLog(record.id));
                            }
                        });
                        if self.tab == BuildTab::History {
                            ui.weak(format!(
                                "Product {}  Mosaic {}  Revision {}  Variant {}",
                                record.project_version,
                                record.mosaic_version,
                                record.revision.as_deref().unwrap_or("unavailable"),
                                record.variant.as_deref().unwrap_or("default")
                            ));
                            ui.label(RichText::new(&record.command).monospace().small());
                        } else {
                            for path in &record.artifacts {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(path.display().to_string());
                                    if ui.button("Reveal").clicked() {
                                        reveal = Some(path.clone());
                                    }
                                });
                            }
                        }
                        ui.separator();
                    }
                });
                if matches!(action, Some(BuildPanelAction::OpenLog(_))) {
                    self.tab = BuildTab::Raw;
                    self.page = 0;
                }
                if let Some(path) = reveal {
                    reveal_path(&path);
                }
            }
        }
        action
    }

    fn raw(&mut self, ui: &mut egui::Ui, id: Option<i64>, revision: u64, log: &str) {
        if ui
            .add(egui::TextEdit::singleline(&mut self.query).hint_text("Find in raw logs"))
            .changed()
        {
            self.page = 0;
        }
        let key = (id, revision, self.query.clone());
        let same_search = self
            .cache_key
            .as_ref()
            .is_some_and(|(old_id, _, query)| *old_id == id && query == &self.query);
        let interval = Duration::from_millis(500);
        let delay = self
            .refreshed
            .map(|time| interval.saturating_sub(time.elapsed()))
            .unwrap_or_default();
        let changed = self.cache_key.as_ref() != Some(&key);
        if changed && same_search && !log.is_empty() && !delay.is_zero() {
            ui.ctx().request_repaint_after(delay);
        } else if changed {
            let follow = same_search && self.page + 1 >= self.pages.len();
            self.pages.clear();
            let mut page = String::new();
            let mut count = 0;
            let query = self.query.to_lowercase();
            for line in log
                .lines()
                .filter(|line| query.is_empty() || line.to_lowercase().contains(&query))
            {
                if count == 300 {
                    self.pages.push(std::mem::take(&mut page));
                    count = 0;
                }
                page.push_str(line);
                page.push('\n');
                count += 1;
            }
            if !page.is_empty() {
                self.pages.push(page);
            }
            if follow {
                self.page = self.pages.len().saturating_sub(1);
            } else if !same_search {
                self.page = 0;
            }
            self.cache_key = Some(key);
            self.refreshed = Some(Instant::now());
        }
        self.page = self.page.min(self.pages.len().saturating_sub(1));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                self.page -= 1;
            }
            ui.label(format!(
                "Page {} of {}",
                if self.pages.is_empty() {
                    0
                } else {
                    self.page + 1
                },
                self.pages.len()
            ));
            if ui
                .add_enabled(self.page + 1 < self.pages.len(), egui::Button::new("Next"))
                .clicked()
            {
                self.page += 1;
            }
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(page) = self.pages.get(self.page) {
                ui.add(egui::Label::new(RichText::new(page).monospace()).selectable(true));
            } else {
                ui.weak("No matching log lines.");
            }
        });
    }
}

fn reveal_path(path: &Path) {
    let target = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(target).spawn();
}
