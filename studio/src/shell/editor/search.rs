use super::{Editor, FileResult, JobResult, open_tab};
use eframe::egui;
use std::sync::Arc;
use studio_core::Core;
use studio_editor::{Replacement, SearchResults};

#[derive(Default)]
pub(super) struct Search {
    query: String,
    replacement: String,
    results: Option<Arc<SearchResults>>,
    focused: bool,
    pub(super) error: Option<String>,
}

impl Search {
    pub(super) fn complete(&mut self, result: FileResult<SearchResults>) {
        match result {
            Ok(results) => self.results = Some(Arc::new(results)),
            Err(error) => self.error = Some(error),
        }
    }
}

impl Editor {
    pub(super) fn search_dialog(&mut self, ctx: &egui::Context, core: &mut Core) -> bool {
        let Some(search) = &mut self.search else {
            return false;
        };
        let ready = self.job.is_none() && !core.state().busy;
        let mut run = false;
        let mut replace = false;
        let mut close = false;
        let mut jump = None;
        let modal = egui::Modal::new(egui::Id::new("project-search")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 36.0).clamp(220.0, 580.0));
            ui.heading("Find in Project");
            ui.add_enabled_ui(ready, |ui| {
                let query = ui.add(
                    egui::TextEdit::singleline(&mut search.query)
                        .hint_text("Find text")
                        .desired_width(f32::INFINITY),
                );
                if !search.focused {
                    query.request_focus();
                    search.focused = true;
                }
                if query.changed() {
                    search.results = None;
                    search.error = None;
                }
                let pressed_enter =
                    query.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                ui.add(
                    egui::TextEdit::singleline(&mut search.replacement)
                        .hint_text("Replace with text")
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal_wrapped(|ui| {
                    run = ui
                        .add_enabled(!search.query.is_empty(), egui::Button::new("Find"))
                        .clicked()
                        || (pressed_enter && !search.query.is_empty());
                    let editable = search
                        .results
                        .as_ref()
                        .map_or(0, |result| result.editable_files());
                    replace = ui
                        .add_enabled(
                            editable > 0 && search.query != search.replacement,
                            egui::Button::new(format!("Stage Replacements in {editable} Files")),
                        )
                        .clicked();
                    close = ui.button("Close").clicked();
                });
            });
            if !ready {
                ui.spinner();
            }
            if let Some(error) = &search.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if let Some(results) = &search.results {
                ui.label(format!("{} case-sensitive matches", results.matches));
                if results.matches > results.rows.len() {
                    ui.weak(format!("Showing {} matches", results.rows.len()));
                }
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.35)
                    .show(ui, |ui| {
                        for result in &results.rows {
                            let label = format!(
                                "{}:{}  {}",
                                result.path.display(),
                                result.line,
                                result.preview
                            );
                            if ui
                                .add_enabled(
                                    ready,
                                    egui::Button::selectable(false, label).truncate(),
                                )
                                .clicked()
                            {
                                jump = Some((result.path.clone(), result.line, result.column));
                            }
                        }
                    });
            }
        });
        if let Some((path, _, _)) = &jump
            && let Some(workspace) = core.workspace_mut()
        {
            open_tab(workspace, path);
            self.jump = jump;
            self.search = None;
            return true;
        }
        if close || (ready && modal.should_close()) {
            self.search = None;
        } else if run {
            search.error = None;
            let query = search.query.clone();
            let drafts = self
                .sources
                .iter()
                .filter(|(path, _)| path.is_relative())
                .map(|(path, source)| (path.clone(), Arc::from(source.document.text())))
                .collect();
            self.job = Some(core.run_file_task(move |files| {
                Ok(JobResult::Searched(
                    studio_editor::search(&files, query, drafts)
                        .map_err(|error| format!("{error:#}")),
                ))
            }));
        } else if replace && let Some(results) = search.results.clone() {
            search.error = None;
            let replacement = search.replacement.clone();
            self.writing = true;
            self.job = Some(core.run_file_task(move |_| {
                Ok(JobResult::Replaced(
                    results
                        .replacements(&replacement)
                        .map_err(|error| format!("{error:#}")),
                ))
            }));
        }
        false
    }

    pub(super) fn stage_replacements(&mut self, core: &mut Core, replacements: Vec<Replacement>) {
        let Some(workspace) = core.workspace_mut() else {
            self.error = Some("Could not stage replacements while the workspace was busy".into());
            return;
        };
        if replacements
            .iter()
            .any(|replacement| match self.sources.get(&replacement.path) {
                Some(source) => {
                    !source.writable || source.document.text() != replacement.before.as_ref()
                }
                None => replacement.original.is_none(),
            })
        {
            self.error =
                Some("An open draft changed since the search. Run the search again.".into());
            return;
        }
        let active = workspace.active_tab.clone();
        for replacement in replacements {
            let source = self
                .sources
                .entry(replacement.path.clone())
                .or_insert_with(|| {
                    super::Source::new(replacement.original.expect("search disk snapshot"), true)
                });
            source.document.edit(|text| *text = replacement.text);
            open_tab(workspace, &replacement.path);
        }
        if active.is_some() {
            workspace.active_tab = active;
        }
        self.search = None;
    }
}
