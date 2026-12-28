use super::{
    Studio,
    workspace::{close_tab, open_tab},
};
use eframe::egui::{self, Color32, RichText};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use studio_core::{Availability, Command, Core, GitBundleSource};
use studio_editor::{DiskVersion, Document, Replacement, SaveOutcome, SearchResults, Token};

mod highlight;
mod search;

type FileResult<T> = Result<T, String>;

const CHECK_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Editor {
    root: Option<PathBuf>,
    sources: BTreeMap<PathBuf, Source>,
    configuration_revision: Option<u64>,
    git_snapshots: BTreeMap<PathBuf, GitBundleSource>,
    job: Option<std::sync::mpsc::Receiver<FileResult<JobResult>>>,
    highlight: highlight::Highlight,
    loading: Option<PathBuf>,
    writing: bool,
    load_error: Option<(PathBuf, String)>,
    error: Option<String>,
    next_check: Option<Instant>,
    focus: bool,
    pub(super) reveal_active_tab: bool,
    jump: Option<(PathBuf, usize, usize)>,
    search: Option<search::Search>,
    close: Option<CloseTarget>,
}

struct Source {
    document: Document,
    writable: bool,
    conflict: Option<DiskVersion>,
    check_error: Option<String>,
}

impl Source {
    fn new(saved: DiskVersion, writable: bool) -> Self {
        Self {
            document: Document::new(saved),
            writable,
            conflict: None,
            check_error: None,
        }
    }
}

enum JobResult {
    Loaded(PathBuf, FileResult<(DiskVersion, bool)>),
    Checked(PathBuf, FileResult<DiskVersion>),
    Saved(PathBuf, Arc<str>, FileResult<SaveOutcome>),
    Searched(FileResult<SearchResults>),
    Replaced(FileResult<Vec<Replacement>>),
}

pub(super) enum CloseTarget {
    Tab(PathBuf),
    Project,
    SwitchProject(PathBuf),
    Window,
}

impl Editor {
    pub(super) fn update(&mut self, core: &mut Core) {
        let root = core.state().project.as_ref().map(|project| &project.root);
        if root != self.root.as_ref() {
            self.highlight.clear();
            *self = Self {
                highlight: std::mem::take(&mut self.highlight),
                root: root.cloned(),
                ..Self::default()
            };
        }
        self.refresh_git_snapshots(core);
        let state = core.state();
        let active = state
            .project
            .as_ref()
            .and_then(|project| project.workspace.active_tab.as_deref())
            .and_then(|path| {
                self.sources
                    .get(path)
                    .map(|source| (state.session, path, source.document.text()))
            });
        self.highlight.update(active);
        let Some(job) = &self.job else { return };
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("Editor worker stopped".into()),
        };
        self.job = None;
        self.loading = None;
        self.writing = false;
        match result {
            Ok(JobResult::Loaded(path, result)) => match result {
                Ok((disk, writable)) => {
                    if core
                        .state()
                        .project
                        .as_ref()
                        .is_some_and(|project| project.workspace.tabs.contains(&path))
                    {
                        self.sources.insert(path, Source::new(disk, writable));
                        self.next_check = None;
                    }
                }
                Err(error) => {
                    if self.sources.contains_key(&path) {
                        self.error = Some(format!("Reloading {} failed. {error}", path.display()));
                    } else {
                        self.load_error = Some((path, error));
                    }
                }
            },
            Ok(JobResult::Checked(path, result)) => {
                if let Some(source) = self.sources.get_mut(&path) {
                    match result {
                        Ok(disk) => {
                            source.conflict = (disk != *source.document.saved()).then_some(disk);
                            source.check_error = None;
                        }
                        Err(error) => {
                            source.conflict = None;
                            source.check_error = Some(error);
                        }
                    }
                }
            }
            Ok(JobResult::Saved(path, text, result)) => {
                if let Some(source) = self.sources.get_mut(&path) {
                    match result {
                        Ok(SaveOutcome::Saved) => {
                            source.document.mark_saved(DiskVersion::Text(text));
                            source.conflict = None;
                            source.check_error = None;
                        }
                        Ok(SaveOutcome::Changed(disk)) => source.conflict = Some(disk),
                        Err(error) => {
                            self.error = Some(format!("Saving {} failed. {error}", path.display()))
                        }
                    }
                }
            }
            Ok(JobResult::Searched(result)) => {
                if let Some(search) = &mut self.search {
                    search.complete(result);
                }
            }
            Ok(JobResult::Replaced(result)) => match result {
                Ok(replacements) => self.stage_replacements(core, replacements),
                Err(error) => {
                    if let Some(search) = &mut self.search {
                        search.error = Some(error);
                    }
                }
            },
            Err(error) => self.error = Some(error),
        }
    }

    fn refresh_git_snapshots(&mut self, core: &Core) {
        let state = core.state();
        if self.configuration_revision == Some(state.configuration_revision) {
            return;
        }
        self.configuration_revision = Some(state.configuration_revision);
        let snapshots: BTreeMap<_, _> = state
            .project
            .iter()
            .flat_map(|project| &project.bundles)
            .filter_map(|bundle| {
                Some((
                    bundle.manifest.parent()?.to_owned(),
                    bundle.git_source.clone()?,
                ))
            })
            .collect();
        let changed = |path: &Path| {
            self.git_snapshots
                .keys()
                .chain(snapshots.keys())
                .any(|bundle| {
                    path.starts_with(bundle)
                        && self.git_snapshots.get(bundle) != snapshots.get(bundle)
                })
        };
        self.sources
            .retain(|path, source| !changed(path) || source.document.is_dirty());
        self.load_error.take_if(|(path, _)| changed(path));
        // Discard any read queued against the previous snapshot before opening the new one.
        if self.loading.take_if(|path| changed(path)).is_some() {
            self.job = None;
        }
        self.git_snapshots = snapshots;
    }

    pub(super) fn is_dirty(&self, path: &Path) -> bool {
        self.sources
            .get(path)
            .is_some_and(|source| source.document.is_dirty())
    }

    pub(super) fn dirty_count(&self) -> usize {
        self.sources
            .values()
            .filter(|source| source.document.is_dirty())
            .count()
    }

    pub(super) fn dirty_path(&self) -> Result<Option<PathBuf>, String> {
        if self.job.is_some() {
            return Err("Editor operation in progress".into());
        }
        let Some((path, source)) = self
            .sources
            .iter()
            .find(|(_, source)| source.document.is_dirty())
        else {
            return Ok(None);
        };
        if !source.writable || source.conflict.is_some() || source.check_error.is_some() {
            return Err(format!(
                "Review the disk change in {} before building",
                path.display()
            ));
        }
        Ok(Some(path.clone()))
    }

    pub(super) fn writing(&self) -> bool {
        self.writing
    }

    pub(super) fn working(&self) -> bool {
        self.job.is_some()
    }

    pub(super) fn close_pending(&self) -> bool {
        self.close.is_some()
    }

    pub(super) fn request_close_dirty(&mut self, target: CloseTarget) {
        if !self.writing && self.close.is_none() {
            self.close = Some(target);
        }
    }

    pub(super) fn request_close(&mut self, target: CloseTarget) -> bool {
        if self.writing || self.close_pending() {
            return false;
        }
        let dirty = match &target {
            CloseTarget::Tab(path) => self.is_dirty(path),
            CloseTarget::Project | CloseTarget::SwitchProject(_) | CloseTarget::Window => {
                self.dirty_count() > 0
            }
        };
        if dirty {
            self.close = Some(target);
        }
        !dirty
    }

    pub(super) fn forget(&mut self, path: &Path) {
        self.sources.remove(path);
        self.highlight.clear();
        if self
            .load_error
            .as_ref()
            .is_some_and(|(failed, _)| failed == path)
        {
            self.load_error = None;
        }
    }

    pub(super) fn text_focused(&self, ctx: &egui::Context, core: &Core) -> bool {
        let state = core.state();
        state
            .project
            .as_ref()
            .and_then(|project| project.workspace.active_tab.as_deref())
            .is_some_and(|path| {
                ctx.memory(|memory| memory.has_focus(source_id(state.session, path)))
            })
    }

    pub(super) fn search_open(&self) -> bool {
        self.search.is_some()
    }

    pub(super) fn focus_source(&mut self) {
        self.focus = true;
    }

    pub(super) fn availability(&self, command: Command, core: &Core) -> Availability {
        let availability = core.availability(command);
        if !availability.is_enabled() {
            return availability;
        }
        let active = core
            .state()
            .project
            .as_ref()
            .and_then(|project| project.workspace.active_tab.as_deref());
        let source = active.and_then(|path| self.sources.get(path));
        match command {
            Command::SaveFile
            | Command::Undo
            | Command::Redo
            | Command::CloseTab
            | Command::FindInProject
                if core.state().busy =>
            {
                Availability::Disabled("Workspace operation in progress")
            }
            Command::Undo | Command::Redo
                if active == self.loading.as_deref() && active.is_some() =>
            {
                Availability::Disabled("File is reloading")
            }
            Command::SaveFile if self.job.is_some() => {
                Availability::Disabled("Editor operation in progress")
            }
            Command::SaveFile
                if !source.is_some_and(|source| {
                    source.writable && source.document.is_dirty() && source.conflict.is_none()
                }) =>
            {
                Availability::Disabled(
                    "No unsaved changes to save, or an external change needs review",
                )
            }
            Command::Undo if !source.is_some_and(|source| source.document.can_undo()) => {
                Availability::Disabled("Nothing to undo in the active source tab")
            }
            Command::Redo if !source.is_some_and(|source| source.document.can_redo()) => {
                Availability::Disabled("Nothing to redo in the active source tab")
            }
            Command::CloseTab if active.is_none() => Availability::Disabled("No open tab"),
            Command::CloseTab | Command::CloseProject if self.writing => {
                Availability::Disabled("Editor operation in progress")
            }
            _ => availability,
        }
    }

    pub(super) fn load(&mut self, core: &Core, path: PathBuf) {
        self.load_error = None;
        self.loading = Some(path.clone());
        self.job = Some(core.run_file_task(move |files| {
            let framework = path.is_absolute();
            let resolved = if framework {
                files.framework_read_path(&path)
            } else {
                files.read_path(&path)
            };
            let result = resolved
                .and_then(|absolute| DiskVersion::read(&absolute))
                .map(|disk| (disk, !framework && files.edit_path(&path).is_ok()))
                .map_err(|error| format!("{error:#}"))
                .and_then(|(disk, writable)| {
                    if matches!(disk, DiskVersion::Missing) {
                        Err("File no longer exists".into())
                    } else {
                        Ok((disk, writable))
                    }
                });
            Ok(JobResult::Loaded(path, result))
        }));
    }

    pub(super) fn save(&mut self, core: &Core, path: PathBuf, overwrite: bool) {
        let Some(source) = self.sources.get(&path) else {
            return;
        };
        if !source.writable || self.job.is_some() {
            return;
        }
        let expected = if overwrite {
            let Some(conflict) = &source.conflict else {
                return;
            };
            conflict.clone()
        } else {
            source.document.saved().clone()
        };
        let text: Arc<str> = source.document.text().into();
        self.error = None;
        self.writing = true;
        self.job = Some(core.run_file_task(move |files| {
            let result = studio_editor::save(|| files.edit_path(&path), &expected, &text)
                .map_err(|error| format!("{error:#}"));
            Ok(JobResult::Saved(path, text, result))
        }));
    }

    pub(super) fn show_source(&mut self, ui: &mut egui::Ui, core: &Core, path: &Path) {
        if !self.sources.contains_key(path)
            && let Some((failed, error)) = &self.load_error
            && failed == path
        {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Opening {} failed. {error}", path.display()),
            );
            if ui
                .add_enabled(self.job.is_none(), egui::Button::new("Retry"))
                .clicked()
            {
                self.load(core, path.to_owned());
            }
            return;
        }
        let Some(source) = self.sources.get_mut(path) else {
            if self.job.is_none() {
                self.load(core, path.to_owned());
            }
            ui.spinner();
            return;
        };
        let session = core.state().session;
        let id = source_id(session, path);
        let mut reload = false;
        let mut overwrite = false;
        if !source.writable {
            ui.label("Read only");
        } else if self.writing && self.search.is_none() {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label("Saving…");
            });
        } else if source.document.is_dirty() {
            ui.label("Unsaved");
        }
        if let Some(conflict) = &source.conflict {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                match conflict {
                    DiskVersion::Missing => "This file was removed outside Studio.",
                    DiskVersion::Text(_) => "This file changed outside Studio.",
                },
            );
            ui.horizontal_wrapped(|ui| {
                if matches!(conflict, DiskVersion::Text(_)) {
                    let label = if source.document.is_dirty() {
                        "Reload and Discard Draft"
                    } else {
                        "Reload from Disk"
                    };
                    reload = ui
                        .add_enabled(self.job.is_none(), egui::Button::new(label))
                        .clicked();
                }
                if source.document.is_dirty() {
                    let label = if matches!(conflict, DiskVersion::Missing) {
                        "Recreate File with Draft"
                    } else {
                        "Overwrite Disk with Draft"
                    };
                    overwrite = ui
                        .add_enabled(self.job.is_none(), egui::Button::new(label))
                        .clicked();
                }
            });
        }
        if let Some(error) = &source.check_error {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("Could not check the disk version. {error}"),
            );
        }
        let jump = self.jump.take_if(|(file, _, _)| file == path);
        let read_only = !source.writable
            || core.state().busy
            || core.state().shutting_down()
            || self.search.is_some()
            || self.close.is_some()
            || self.loading.as_deref() == Some(path);
        let text_color = ui.visuals().text_color();
        let dark = ui.visuals().dark_mode;
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let line_height = ui.text_style_height(&egui::TextStyle::Monospace);
        let desired_rows = (ui.available_height() / line_height).max(4.0) as usize;
        let highlight = &self.highlight;
        let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _: f32| {
            let text = text.as_str();
            let mut layout = egui::text::LayoutJob::default();
            if let Some(spans) = highlight.spans(session, path, text) {
                for (range, token) in spans {
                    layout.append(
                        &text[range.clone()],
                        0.0,
                        egui::TextFormat::simple(
                            font.clone(),
                            token_color(*token, text_color, dark),
                        ),
                    );
                }
            } else {
                layout.append(
                    text,
                    0.0,
                    egui::TextFormat::simple(font.clone(), text_color),
                );
            }
            ui.fonts_mut(|fonts| fonts.layout_job(layout))
        };
        let mut history_action = None;
        let can_undo = source.document.can_undo();
        let can_redo = source.document.can_redo();
        egui::ScrollArea::both()
            .id_salt(id.with("scroll"))
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                // egui also uses the selection stroke color for selected text.
                ui.visuals_mut().selection.stroke.width = 0.0;
                ui.visuals_mut().widgets.hovered.bg_stroke = egui::Stroke::NONE;
                source.document.edit(|text| {
                    // Keep the widget's built-in history empty. Editor commands
                    // also need to undo replacements made outside the widget.
                    let previous_selection =
                        egui::TextEdit::load_state(ui.ctx(), id).and_then(|mut state| {
                            let selection = state.cursor.char_range();
                            state.clear_undoer();
                            state.store(ui.ctx(), id);
                            selection
                        });
                    let mut read_only_text;
                    let buffer: &mut dyn egui::TextBuffer = if read_only {
                        read_only_text = text.as_str();
                        &mut read_only_text
                    } else {
                        text
                    };
                    let mut output = egui::TextEdit::multiline(buffer)
                        .id(id)
                        .font(egui::TextStyle::Monospace)
                        .code_editor()
                        .layouter(&mut layouter)
                        .desired_rows(desired_rows)
                        .desired_width(f32::INFINITY)
                        .show(ui);
                    if output.response.hovered()
                        && ui.input(|input| {
                            input.pointer.button_pressed(egui::PointerButton::Secondary)
                        })
                    {
                        // TextEdit handles any pointer press as a caret move.
                        // Keep the selection until the context click can inspect it.
                        output.state.cursor.set_char_range(previous_selection);
                        output.state.clone().store(ui.ctx(), id);
                    }
                    if let Some((_, line, column)) = jump {
                        let preceding_chars = text
                            .split_inclusive('\n')
                            .take(line - 1)
                            .map(|line| line.chars().count())
                            .sum::<usize>();
                        let cursor = egui::text::CCursor::new(preceding_chars + column);
                        output
                            .state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                        output.state.clone().store(ui.ctx(), id);
                        let cursor_rect = output
                            .galley
                            .pos_from_cursor(cursor)
                            .translate(output.galley_pos.to_vec2());
                        ui.scroll_to_rect(cursor_rect, Some(egui::Align::Center));
                        output.response.request_focus();
                    }
                    if std::mem::take(&mut self.focus) {
                        output.response.request_focus();
                    }
                    history_action = source_context_menu(output, read_only, can_undo, can_redo);
                });
            });
        match history_action {
            Some(Command::Undo) => source.document.undo(),
            Some(Command::Redo) => source.document.redo(),
            _ => {}
        }
        if !core.state().shutting_down()
            && self
                .highlight
                .schedule(ui.ctx(), session, path, source.document.text())
        {
            ui.ctx().request_repaint();
        }
        if reload {
            self.load(core, path.to_owned());
        } else if overwrite {
            self.save(core, path.to_owned(), true);
        } else if source.writable && !core.state().shutting_down() && self.search.is_none() {
            self.check_disk(ui.ctx(), core, path);
        }
    }

    fn check_disk(&mut self, ctx: &egui::Context, core: &Core, path: &Path) {
        let now = Instant::now();
        let next = self.next_check.get_or_insert(now + CHECK_INTERVAL);
        if *next <= now && self.job.is_none() {
            *next = now + CHECK_INTERVAL;
            let path = path.to_owned();
            self.job = Some(core.run_file_task(move |files| {
                let result = files
                    .edit_path(&path)
                    .and_then(|absolute| DiskVersion::read(&absolute))
                    .map_err(|error| format!("{error:#}"));
                Ok(JobResult::Checked(path, result))
            }));
        }
        ctx.request_repaint_after(
            next.saturating_duration_since(now)
                .max(Duration::from_millis(40)),
        );
    }
}

fn source_context_menu(
    mut output: egui::text_edit::TextEditOutput,
    read_only: bool,
    can_undo: bool,
    can_redo: bool,
) -> Option<Command> {
    use egui::{ViewportCommand, text::CCursorRange};

    let response = &output.response;
    let mut selection = output.state.cursor.range(&output.galley);
    let mut selection_changed = false;
    if response.secondary_clicked()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let clicked = CCursorRange::one(output.galley.cursor_from_pos(pointer - output.galley_pos));
        if !selection.is_some_and(|range| range.contains(clicked)) {
            selection = Some(clicked);
            output.state.cursor.set_char_range(selection);
            selection_changed = true;
        }
        response.request_focus();
    }
    let has_selection = selection.is_some_and(|range| !range.is_empty());
    let mut history = None;
    response.context_menu(|ui| {
        for (command, available) in [(Command::Undo, can_undo), (Command::Redo, can_redo)] {
            if ui
                .add_enabled(!read_only && available, egui::Button::new(command.title()))
                .clicked()
            {
                history = Some(command);
                response.request_focus();
                ui.close();
            }
        }
        ui.separator();
        for (label, command, enabled) in [
            (
                "Cut",
                ViewportCommand::RequestCut,
                !read_only && has_selection,
            ),
            ("Copy", ViewportCommand::RequestCopy, has_selection),
            ("Paste", ViewportCommand::RequestPaste, !read_only),
        ] {
            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                response.request_focus();
                ui.ctx().send_viewport_cmd(command);
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Select All").clicked() {
            output
                .state
                .cursor
                .set_char_range(Some(CCursorRange::select_all(&output.galley)));
            selection_changed = true;
            response.request_focus();
            ui.close();
        }
    });
    if selection_changed {
        output.state.store(&response.ctx, response.id);
    }
    history
}

impl Studio {
    pub(super) fn editor_command(&mut self, command: Command) -> bool {
        if command == Command::CloseTab && self.settings_active() {
            self.settings = None;
            self.editor.reveal_active_tab = true;
            return true;
        }
        if matches!(command, Command::NextTab | Command::PreviousTab) {
            let settings_active = self.settings_active();
            if let Some(workspace) = self.core.workspace_mut() {
                let file_count = workspace.tabs.len();
                let count = file_count + usize::from(self.settings.is_some());
                if count > 1 {
                    let current = if settings_active {
                        Some(file_count)
                    } else {
                        workspace
                            .tabs
                            .iter()
                            .position(|path| Some(path) == workspace.active_tab.as_ref())
                    };
                    let next = if command == Command::PreviousTab {
                        current.map_or(count - 1, |index| (index + count - 1) % count)
                    } else {
                        current.map_or(0, |index| (index + 1) % count)
                    };
                    if let Some(settings) = &mut self.settings {
                        settings.active = next == file_count;
                    }
                    if let Some(path) = workspace.tabs.get(next) {
                        workspace.active_tab = Some(path.clone());
                    }
                    self.editor.reveal_active_tab = true;
                }
            }
            return true;
        }
        if command == Command::FindInProject {
            self.editor
                .search
                .get_or_insert_with(search::Search::default);
            return true;
        }
        let active = self
            .core
            .state()
            .project
            .as_ref()
            .and_then(|project| project.workspace.active_tab.clone());
        if let Some(path) = active.as_ref().filter(|path| self.is_form(path)) {
            match command {
                Command::SaveFile => {
                    if let Some(project) = self.core.state().project.as_ref()
                        && let Some(change) = self.forms.change(project, path)
                    {
                        self.core.change_configuration(change);
                    }
                    return true;
                }
                Command::Undo | Command::Redo => {
                    self.forms.history(path, command == Command::Undo);
                    return true;
                }
                Command::CloseTab if self.forms.is_dirty(path) => {
                    self.editor
                        .request_close_dirty(CloseTarget::Tab(path.clone()));
                    return true;
                }
                _ => {}
            }
        }
        if command == Command::CloseProject && self.forms.dirty_count() > 0 {
            self.editor.request_close_dirty(CloseTarget::Project);
            return true;
        }
        match command {
            Command::SaveFile | Command::Undo | Command::Redo | Command::CloseTab => {
                if let Some(path) = active {
                    match command {
                        Command::SaveFile => self.editor.save(&self.core, path, false),
                        Command::Undo | Command::Redo => {
                            if let Some(source) = self.editor.sources.get_mut(&path) {
                                if command == Command::Undo {
                                    source.document.undo();
                                } else {
                                    source.document.redo();
                                }
                                self.editor.focus = true;
                            }
                        }
                        Command::CloseTab => {
                            if self.editor.request_close(CloseTarget::Tab(path.clone())) {
                                self.discard_tab(&path);
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                true
            }
            Command::CloseProject => !self.editor.request_close(CloseTarget::Project),
            _ => false,
        }
    }

    fn discard_tab(&mut self, path: &Path) {
        if let Some(workspace) = self.core.workspace_mut() {
            self.editor.forget(path);
            self.forms.forget(path);
            close_tab(workspace, path);
        }
    }

    pub(super) fn editor_dialogs(&mut self, ctx: &egui::Context) {
        if self.editor.search_dialog(ctx, &mut self.core) {
            if let Some(settings) = &mut self.settings {
                settings.active = false;
            }
            self.editor.reveal_active_tab = true;
        }
        let Some(target) = &self.editor.close else {
            return;
        };
        let mut discard = false;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::new("unsaved-changes")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 36.0).clamp(200.0, 420.0));
            ui.heading("Unsaved Changes");
            match target {
                CloseTarget::Tab(path) => {
                    ui.label(format!("Closing {} discards its draft.", path.display()))
                }
                CloseTarget::Project | CloseTarget::SwitchProject(_) | CloseTarget::Window => {
                    let count = self.editor.dirty_count() + self.forms.dirty_count();
                    ui.label(format!(
                        "Closing discards unsaved changes in {count} open file(s)."
                    ))
                }
            };
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                cancel = ui.button("Keep Editing").clicked();
                discard = ui.button("Discard Changes").clicked();
            });
        });
        if discard {
            match self.editor.close.take().expect("close target") {
                CloseTarget::Tab(path) => self.discard_tab(&path),
                CloseTarget::Project => {
                    self.core.execute(Command::CloseProject);
                }
                CloseTarget::SwitchProject(path) => self.close_for_project_switch(path),
                CloseTarget::Window => self.start_shutdown(ctx),
            }
        } else if cancel || response.should_close() {
            self.editor.close = None;
            self.editor.focus_source();
        }
    }
}

pub(super) fn editor_notice(ui: &mut egui::Ui, editor: &mut Editor) {
    if let Some(error) = &editor.error {
        let dismiss = ui
            .horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().error_fg_color, RichText::new(error));
                ui.button("Dismiss").clicked()
            })
            .inner;
        if dismiss {
            editor.error = None;
        }
    }
}

pub(super) fn source_id(session: u64, path: &Path) -> egui::Id {
    egui::Id::new(("source", session, path))
}

fn token_color(token: Token, default: Color32, dark: bool) -> Color32 {
    let rgb = match (token, dark) {
        (Token::Plain, _) => return default,
        (Token::Comment, true) => (152, 162, 172),
        (Token::Comment, false) => (91, 99, 107),
        (Token::String, true) => (175, 208, 144),
        (Token::String, false) => (51, 111, 45),
        (Token::Number, true) => (238, 190, 133),
        (Token::Number, false) => (144, 75, 24),
        (Token::Keyword, true) => (153, 190, 250),
        (Token::Keyword, false) => (29, 81, 153),
        (Token::Function, true) => (224, 197, 139),
        (Token::Function, false) => (117, 76, 19),
        (Token::Type, true) => (126, 207, 205),
        (Token::Type, false) => (26, 105, 105),
        (Token::Variable, true) => (205, 178, 237),
        (Token::Variable, false) => (105, 66, 147),
    };
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}
