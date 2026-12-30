use super::{
    forms::DialogForm,
    icons::{self, Icon},
    managed::Request,
    workspace::{copy_path_actions, open_tab},
};
use eframe::egui::{self, RichText};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};
use studio_core::{
    BundleSource, Core, EntryKind, ExplorerEntry, ExplorerView, FileChange, GitStatus,
    ProjectSession, Workspace, is_finder_metadata,
};

#[derive(Clone, PartialEq, Eq, Hash)]
struct Directory {
    path: PathBuf,
    framework: bool,
}

type Entries = Result<Vec<ExplorerEntry>, String>;
type Statuses = Result<HashMap<PathBuf, GitStatus>, String>;

const STATUS_REFRESH: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Explorer {
    session: Option<egui::Id>,
    configuration_revision: u64,
    directories: HashMap<Directory, Entries>,
    pending: Option<(Directory, Receiver<Entries>)>,
    pending_status: Option<Receiver<Statuses>>,
    status_requested: Option<Instant>,
    statuses: HashMap<PathBuf, GitStatus>,
    prompt: Option<Prompt>,
    request: Option<Request>,
}

impl Explorer {
    pub(super) fn take_request(&mut self) -> Option<Request> {
        self.request.take()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        core: &Core,
        project: &ProjectSession,
        session: egui::Id,
        workspace: &mut Workspace,
        configuration_blocked: bool,
    ) -> (Option<FileChange>, bool) {
        if self.session != Some(session) {
            *self = Self {
                session: Some(session),
                ..Self::default()
            };
        }
        if self.configuration_revision != core.state().configuration_revision {
            self.configuration_revision = core.state().configuration_revision;
            self.directories.clear();
            self.pending = None;
            self.pending_status = None;
            self.status_requested = None;
        }
        if let Some((directory, pending)) = &self.pending
            && let Some(entries) = receive(pending)
        {
            self.directories.insert(directory.clone(), entries);
            self.pending = None;
        }
        if let Some(pending) = &self.pending_status
            && let Some(statuses) = receive(pending)
        {
            self.statuses = statuses.unwrap_or_default();
            self.pending_status = None;
        }
        let now = Instant::now();
        if self.pending_status.is_none()
            && self
                .status_requested
                .is_none_or(|last| now.duration_since(last) >= STATUS_REFRESH)
        {
            self.pending_status = Some(core.git_status());
            self.status_requested = Some(now);
        }
        ui.ctx().request_repaint_after(STATUS_REFRESH);

        let busy = core.state().busy;
        let separator_spacing = 6.0;
        let panel_top = f32::from(egui::Frame::side_top_panel(ui.style()).inner_margin.top);
        // Match the gap between the toolbar and the center of the divider.
        ui.add_space(ui.spacing().item_spacing.y + separator_spacing / 2.0 - panel_top);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding.x = 2.0;
                ui.spacing_mut().icon_spacing = 0.0;
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                let view = workspace.explorer_view;
                let project_view = view == ExplorerView::Project;
                let can_create = project.file_policy().can_create_in(Path::new(""));
                let compact = ui.available_width() < 124.0;
                let refresh_enabled = self.pending.is_none() && !busy;
                let more = ui.add_enabled(
                    compact || project_view || can_create,
                    |ui: &mut egui::Ui| {
                        icons::icon_button(ui, Icon::Ellipsis, egui::vec2(18.0, 0.0))
                    },
                );
                more.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        more.enabled(),
                        "More Explorer actions",
                    )
                });
                egui::Popup::menu(&more).show(|ui| {
                    self.root_actions(ui, core, project, view, configuration_blocked, compact);
                });
                more.on_hover_text("More Explorer actions");
                if !compact {
                    let refresh = ui.add_enabled(refresh_enabled, |ui: &mut egui::Ui| {
                        icons::icon_button(ui, Icon::RefreshCw, egui::vec2(18.0, 0.0))
                    });
                    refresh.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            refresh.enabled(),
                            "Refresh Explorer",
                        )
                    });
                    if refresh.on_hover_text("Refresh Explorer").clicked() {
                        self.refresh();
                    }
                }

                let name = view_name(view);
                let selector = egui::ComboBox::from_id_salt(session.with("explorer-view"))
                    .icon(icons::combo_icon)
                    .selected_text(if compact { "View" } else { name })
                    .width(ui.available_width())
                    .truncate()
                    .show_ui(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        for view in [
                            ExplorerView::Project,
                            ExplorerView::UserFiles,
                            ExplorerView::FullFilesystem,
                        ] {
                            if ui
                                .selectable_value(
                                    &mut workspace.explorer_view,
                                    view,
                                    view_name(view),
                                )
                                .clicked()
                            {
                                ui.close();
                            }
                        }
                    })
                    .response;
                selector.widget_info(|| {
                    let mut info = egui::WidgetInfo::labeled(
                        egui::WidgetType::ComboBox,
                        selector.enabled(),
                        "Explorer view",
                    );
                    info.current_text_value = Some(name.to_owned());
                    info
                });
                selector.on_hover_text(format!("Explorer view: {name}"));
            },
        );
        ui.add(egui::Separator::default().spacing(separator_spacing));
        let mut tree = Tree {
            project,
            workspace,
            directories: &self.directories,
            statuses: &self.statuses,
            prompt: &mut self.prompt,
            directory_request: None,
            file_opened: false,
            busy,
            configuration_blocked,
            git_available: core.can_import_git_bundle(),
            request: &mut self.request,
        };
        let view = tree.workspace.explorer_view;
        let background = ui
            .push_id(view, |ui| {
                tree_scroll(session)
                    .show_viewport(ui, |ui, viewport| {
                        let background = ui.interact(
                            viewport.translate(ui.max_rect().min.to_vec2()),
                            ui.id().with("background"),
                            egui::Sense::click(),
                        );
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        tree.show(ui);
                        background
                    })
                    .inner
            })
            .inner;
        if let Some(directory) = tree.directory_request
            && self.pending.is_none()
            && !busy
        {
            let pending = core.read_directory(directory.path.clone(), directory.framework);
            self.pending = Some((directory, pending));
        }
        let file_opened = tree.file_opened;
        background.context_menu(|ui| {
            self.root_actions(ui, core, project, view, configuration_blocked, true);
        });
        let Some(prompt) = self.prompt.as_mut() else {
            return (None, file_opened);
        };
        let (close, change) = prompt.show(ui.ctx(), busy);
        if close {
            self.prompt = None;
        }
        if change.is_some() {
            self.directories.clear();
            self.pending = None;
            self.status_requested = None;
        }
        (change, file_opened)
    }

    fn refresh(&mut self) {
        self.directories.clear();
        self.status_requested = None;
    }

    fn root_actions(
        &mut self,
        ui: &mut egui::Ui,
        core: &Core,
        project: &ProjectSession,
        view: ExplorerView,
        configuration_blocked: bool,
        show_refresh: bool,
    ) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        let busy = core.state().busy;
        let project_view = view == ExplorerView::Project;
        let can_create = project.file_policy().can_create_in(Path::new(""));
        if show_refresh {
            if ui
                .add_enabled(
                    self.pending.is_none() && !busy,
                    egui::Button::new("Refresh Explorer"),
                )
                .clicked()
            {
                self.refresh();
                ui.close();
            }
            if project_view || can_create {
                ui.separator();
            }
        }
        if project_view {
            ui.add_enabled_ui(!busy && !configuration_blocked, |ui| {
                self.project_actions(ui, core);
            });
        } else if can_create {
            ui.add_enabled_ui(!busy, |ui| {
                creation_menu(ui, Path::new(""), &mut self.prompt);
            });
        }
    }

    fn project_actions(&mut self, ui: &mut egui::Ui, core: &Core) {
        for (label, request, enabled) in [
            ("Import External Layer…", Request::AddExternal, true),
            ("New Bundle…", Request::CreateBundle, true),
            (
                "Import from Git…",
                Request::ImportGit,
                core.can_import_git_bundle(),
            ),
            ("Generate Existing Manifest…", Request::Adopt, true),
            ("Create Custom Layer…", Request::CreateLayer, true),
            ("Add Custom Target…", Request::AddTarget, true),
            (
                "Undo Managed Change",
                Request::Undo,
                core.can_undo_configuration(),
            ),
            (
                "Redo Managed Change",
                Request::Redo,
                core.can_redo_configuration(),
            ),
            (
                "Discard Managed History…",
                Request::DiscardHistory,
                core.can_discard_configuration_history(),
            ),
        ] {
            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                self.request = Some(request);
                ui.close();
            }
        }
    }
}

fn tree_scroll(session: egui::Id) -> egui::ScrollArea {
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .id_salt(session.with("file-tree"))
}

struct Tree<'a> {
    project: &'a ProjectSession,
    workspace: &'a mut Workspace,
    directories: &'a HashMap<Directory, Entries>,
    statuses: &'a HashMap<PathBuf, GitStatus>,
    prompt: &'a mut Option<Prompt>,
    directory_request: Option<Directory>,
    file_opened: bool,
    busy: bool,
    configuration_blocked: bool,
    git_available: bool,
    request: &'a mut Option<Request>,
}

impl Tree<'_> {
    fn show(&mut self, ui: &mut egui::Ui) {
        if self.workspace.explorer_view == ExplorerView::Project {
            self.file(
                ui,
                Path::new("mosaic-project.json"),
                "Project Settings",
                false,
            );
            self.show_bundles(ui);
            for layer in &self.project.layers {
                let path = Path::new(layer);
                if !self.project.file_policy().is_internal(path) {
                    let response = self.branch(ui, &file_name(path), path, false, |tree, ui| {
                        tree.children(ui, path, false);
                    });
                    self.row_menu(&response, path, false, EntryKind::Directory, &[]);
                    response.on_hover_text(layer);
                }
            }
        } else {
            self.children(ui, Path::new(""), false);
            if self.workspace.explorer_view == ExplorerView::FullFilesystem {
                ui.separator();
                if let Some(framework) = self.project.file_policy().framework_root() {
                    let path = Path::new("");
                    let response =
                        self.branch(ui, "Framework (read-only)", path, true, |tree, ui| {
                            tree.children(ui, path, true);
                        });
                    self.row_menu(&response, path, true, EntryKind::Directory, &[]);
                    response.on_hover_text(framework.display().to_string());
                } else {
                    ui.weak("Framework installation unavailable");
                }
            }
        }
    }

    fn show_bundles(&mut self, ui: &mut egui::Ui) {
        if self.project.bundles.is_empty() {
            ui.weak("No bundles");
            return;
        }
        let path = Path::new("apps");
        let response = self.branch(ui, "Bundles", path, false, |tree, ui| {
            for bundle in &tree.project.bundles {
                let excluded = !bundle.selected
                    || (tree.workspace.profile == studio_core::Profile::Prod
                        && !bundle.include_in_prod);
                let label = if excluded {
                    format!("{} (excluded)", bundle.name)
                } else {
                    bundle.name.clone()
                };
                let directory = bundle.manifest.parent().expect("bundle has a directory");
                let response = tree.branch(ui, &label, directory, false, |tree, ui| {
                    tree.file(ui, &bundle.manifest, "Manifest", false);
                    if let Some(application) = &bundle.application {
                        tree.source(ui, "Application", application, &[]);
                    }
                    for service in &bundle.services {
                        tree.source(
                            ui,
                            "Service",
                            service,
                            &[
                                (
                                    "Rename Service…",
                                    Request::RenameService(bundle.id.clone(), service.name.clone()),
                                ),
                                (
                                    "Remove Service…",
                                    Request::RemoveService(bundle.id.clone(), service.name.clone()),
                                ),
                            ],
                        );
                    }
                });
                let mut actions = Vec::with_capacity(5);
                if let Some(source) = &bundle.git_source {
                    actions.push((
                        "Update from Git…",
                        Request::UpdateGit(bundle.id.clone(), source.clone()),
                    ));
                }
                actions.extend([
                    ("Add Service…", Request::AddService(bundle.id.clone())),
                    ("Regenerate Manifest…", Request::Generate(bundle.id.clone())),
                    ("Rename Bundle…", Request::RenameBundle(bundle.id.clone())),
                    ("Remove Bundle…", Request::RemoveBundle(bundle.id.clone())),
                ]);
                tree.row_menu(&response, directory, false, EntryKind::Other, &actions);
            }
        });
        self.row_menu(&response, path, false, EntryKind::Other, &[]);
    }

    fn source(
        &mut self,
        ui: &mut egui::Ui,
        kind: &str,
        source: &BundleSource,
        actions: &[(&str, Request)],
    ) {
        let label = format!("{kind} ({})", source.name);
        let response = self.branch(ui, &label, &source.directory, false, |tree, ui| {
            for unit in &source.units {
                if !unit.starts_with(&source.directory) {
                    tree.file(ui, unit, &file_name(unit), false);
                }
            }
            tree.children(ui, &source.directory, false);
        });
        self.row_menu(
            &response,
            &source.directory,
            false,
            EntryKind::Directory,
            actions,
        );
    }

    fn row_style(
        &self,
        ui: &egui::Ui,
        path: &Path,
        framework: bool,
        label: &str,
    ) -> (Option<GitStatus>, Option<egui::Color32>, RichText) {
        let text = RichText::new(label);
        if !framework && let Some(&status) = self.statuses.get(path) {
            let color = status_color(ui.visuals().dark_mode, status);
            (Some(status), Some(color), text.color(color))
        } else {
            (None, None, text)
        }
    }

    fn branch(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        path: &Path,
        framework: bool,
        body: impl FnOnce(&mut Self, &mut egui::Ui),
    ) -> egui::Response {
        let expanded = if framework {
            &self.workspace.framework_expanded
        } else {
            &self.workspace.expanded
        };
        let open = expanded.iter().any(|expanded| expanded == path);
        let (status, color, label_text) = self.row_style(ui, path, framework, label);
        let indent = ui.spacing().indent;
        ui.spacing_mut().indent = indent + 17.0;
        let header = egui::CollapsingHeader::new(label_text)
            .icon(move |ui, openness, response| {
                let center = response.rect.center();
                let arrow = response.rect.translate(egui::vec2(-9.0, 0.0));
                icons::disclosure(ui, openness, &response.clone().with_new_rect(arrow));
                let folder = if openness >= 0.5 {
                    Icon::FolderOpen
                } else {
                    Icon::Folder
                };
                icons::paint(
                    ui,
                    egui::Rect::from_center_size(
                        center + egui::vec2(8.0, 0.0),
                        egui::Vec2::splat(15.0),
                    ),
                    folder,
                    color.unwrap_or_else(|| folder_color(ui)),
                );
            })
            .id_salt((path, framework, label))
            .default_open(open)
            .show_unindented(ui, |ui| {
                ui.spacing_mut().indent = indent;
                ui.indent(("branch-content", path, framework, label), |ui| {
                    body(self, ui)
                });
            });
        ui.spacing_mut().indent = indent;
        let response = header.header_response;
        if response.changed()
            && let Some(state) =
                egui::collapsing_header::CollapsingState::load(ui.ctx(), response.id)
        {
            let expanded = if framework {
                &mut self.workspace.framework_expanded
            } else {
                &mut self.workspace.expanded
            };
            if state.is_open() && !open {
                expanded.push(path.to_owned());
            } else if !state.is_open() {
                expanded.retain(|expanded| expanded != path);
            }
        }
        show_status(&response, status, true);
        response
    }

    fn children(&mut self, ui: &mut egui::Ui, path: &Path, framework: bool) {
        let directory = Directory {
            path: path.to_owned(),
            framework,
        };
        match self.directories.get(&directory) {
            Some(Ok(entries)) => {
                let mut empty = true;
                for entry in entries {
                    let child = path.join(&entry.name);
                    let internal = !framework && self.project.file_policy().is_internal(&child);
                    let finder_metadata =
                        entry.kind == EntryKind::File && is_finder_metadata(&child);
                    let view = self.workspace.explorer_view;
                    if (finder_metadata && (framework || internal))
                        || (internal && view != ExplorerView::FullFilesystem)
                        || (view == ExplorerView::Project
                            && self.project.manifest_text.contains_key(&child))
                    {
                        continue;
                    }
                    empty = false;
                    let name = entry.name.to_string_lossy();
                    match entry.kind {
                        EntryKind::Directory => {
                            let response = self.branch(ui, &name, &child, framework, |tree, ui| {
                                tree.children(ui, &child, framework);
                            });
                            self.row_menu(&response, &child, framework, entry.kind, &[]);
                        }
                        EntryKind::File if !internal && !finder_metadata => {
                            self.file(ui, &child, &name, framework);
                        }
                        _ => {
                            let label = if finder_metadata {
                                RichText::new(name)
                            } else {
                                RichText::new(name).weak()
                            };
                            let response =
                                ui.add(egui::Label::new(label).sense(egui::Sense::click()));
                            self.row_menu(&response, &child, framework, entry.kind, &[]);
                            if !finder_metadata {
                                response.on_hover_text("Read-only path");
                            }
                        }
                    }
                }
                if empty {
                    ui.weak("Empty folder");
                }
            }
            Some(Err(error)) => {
                ui.weak(error);
            }
            None => {
                self.directory_request.get_or_insert(directory);
                ui.spinner();
            }
        }
    }

    fn file(&mut self, ui: &mut egui::Ui, path: &Path, label: &str, framework: bool) {
        let framework_path;
        let tab = if framework {
            let Some(root) = self.project.file_policy().framework_root() else {
                return;
            };
            framework_path = root.join(path);
            framework_path.as_path()
        } else {
            path
        };
        let selected = self.workspace.active_tab.as_deref() == Some(tab);
        let (status, color, text) = self.row_style(ui, path, framework, label);
        let icon_color = color.unwrap_or_else(|| ui.visuals().weak_text_color());
        let image = icons::image(ui, icons::file_icon(path), icon_color);
        let response = ui.add_enabled(
            !self.busy,
            egui::Button::selectable(selected, (image, text)),
        );
        if response.clicked() {
            open_tab(self.workspace, tab);
            self.file_opened = true;
        }
        self.row_menu(&response, path, framework, EntryKind::File, &[]);
        show_status(&response, status, false);
    }

    fn row_menu(
        &mut self,
        response: &egui::Response,
        path: &Path,
        framework: bool,
        kind: EntryKind,
        managed_actions: &[(&str, Request)],
    ) {
        response.context_menu(|ui| {
            let files = self.project.file_policy();
            let root = if framework {
                let Some(root) = files.framework_root() else {
                    return;
                };
                root
            } else {
                files.root()
            };
            let directory = kind == EntryKind::Directory;
            let finder_metadata = kind == EntryKind::File && is_finder_metadata(path);
            let ordinary = !framework && kind != EntryKind::Other && !files.is_internal(path);
            let can_open = kind == EntryKind::File && !finder_metadata && (framework || ordinary);
            let create = ordinary && directory && files.can_create_in(path);
            let can_rename = ordinary && files.can_move(path, &self.workspace.tabs);
            let can_delete = can_rename
                || (ordinary
                    && finder_metadata
                    && files.can_delete_file(path, &self.workspace.tabs));
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            if can_open {
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Open"))
                    .clicked()
                {
                    if framework {
                        open_tab(self.workspace, &root.join(path));
                    } else {
                        open_tab(self.workspace, path);
                    }
                    self.file_opened = true;
                    ui.close();
                }
                ui.separator();
            }
            copy_path_actions(ui, root, path);
            if create || can_rename || can_delete {
                ui.separator();
                ui.add_enabled_ui(!self.busy, |ui| {
                    if create {
                        creation_menu(ui, path, self.prompt);
                    }
                    if ui
                        .add_enabled(can_rename, egui::Button::new("Rename…"))
                        .clicked()
                    {
                        *self.prompt = Some(Prompt::new(FileOperation::Rename {
                            path: path.to_owned(),
                            name: file_name(path),
                        }));
                        ui.close();
                    }
                    let delete = if directory {
                        "Delete Empty Folder…"
                    } else {
                        "Delete File…"
                    };
                    if ui
                        .add_enabled(can_delete, egui::Button::new(delete))
                        .clicked()
                    {
                        *self.prompt = Some(Prompt::new(FileOperation::Delete {
                            path: path.to_owned(),
                            directory,
                        }));
                        ui.close();
                    }
                });
            }
            if !managed_actions.is_empty() {
                ui.separator();
                ui.add_enabled_ui(!self.busy && !self.configuration_blocked, |ui| {
                    for (label, request) in managed_actions {
                        if ui
                            .add_enabled(
                                !request.is_git() || self.git_available,
                                egui::Button::new(*label),
                            )
                            .clicked()
                        {
                            *self.request = Some(request.clone());
                            ui.close();
                        }
                    }
                });
            }
        });
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn folder_color(ui: &egui::Ui) -> egui::Color32 {
    if ui.visuals().dark_mode {
        egui::Color32::from_rgb(150, 170, 196)
    } else {
        egui::Color32::from_rgb(78, 101, 129)
    }
}

fn status_color(dark_mode: bool, status: GitStatus) -> egui::Color32 {
    let (dark, light) = match status {
        GitStatus::Modified => ((229, 183, 105), (133, 82, 0)),
        GitStatus::Added | GitStatus::Untracked => ((142, 204, 149), (39, 111, 58)),
        GitStatus::Deleted => ((240, 139, 137), (166, 55, 55)),
        GitStatus::Renamed => ((139, 187, 241), (42, 91, 153)),
        GitStatus::Conflicted => ((255, 132, 146), (174, 37, 62)),
    };
    let (r, g, b) = if dark_mode { dark } else { light };
    egui::Color32::from_rgb(r, g, b)
}

fn show_status(response: &egui::Response, status: Option<GitStatus>, directory: bool) {
    let Some(status) = status else { return };
    response.clone().on_hover_ui(|ui| {
        let change = match status {
            GitStatus::Modified => "modified",
            GitStatus::Added => "added",
            GitStatus::Deleted => "deleted",
            GitStatus::Renamed => "renamed",
            GitStatus::Untracked => "untracked",
            GitStatus::Conflicted => "conflicted",
        };
        ui.label(if directory {
            format!("Contains {change} files")
        } else {
            format!("Git status ({change})")
        });
    });
}

fn view_name(view: ExplorerView) -> &'static str {
    match view {
        ExplorerView::Project => "Project",
        ExplorerView::UserFiles => "User files",
        ExplorerView::FullFilesystem => "Full filesystem",
    }
}

fn creation_menu(ui: &mut egui::Ui, path: &Path, prompt: &mut Option<Prompt>) {
    for (directory, label) in [(false, "New File…"), (true, "New Folder…")] {
        if ui.button(label).clicked() {
            *prompt = Some(Prompt::new(FileOperation::Create {
                parent: path.to_owned(),
                name: String::new(),
                directory,
            }));
            ui.close();
        }
    }
}

fn receive<T>(pending: &Receiver<Result<T, String>>) -> Option<Result<T, String>> {
    match pending.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err("The file worker stopped".into())),
    }
}

struct Prompt {
    operation: FileOperation,
    form: DialogForm,
}

enum FileOperation {
    Create {
        parent: PathBuf,
        name: String,
        directory: bool,
    },
    Rename {
        path: PathBuf,
        name: String,
    },
    Delete {
        path: PathBuf,
        directory: bool,
    },
}

impl Prompt {
    fn new(operation: FileOperation) -> Self {
        Self {
            operation,
            form: DialogForm::default(),
        }
    }

    fn show(&mut self, ctx: &egui::Context, busy: bool) -> (bool, Option<FileChange>) {
        let modal = egui::Modal::new(egui::Id::new("project-file-operation")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 36.0).clamp(200.0, 300.0));
            let (action, change) = match &mut self.operation {
                FileOperation::Create {
                    parent,
                    name,
                    directory,
                } => {
                    let title = ui.heading(if *directory { "New Folder" } else { "New File" });
                    self.form
                        .text_edit(
                            ui,
                            egui::TextEdit::singleline(name).desired_width(f32::INFINITY),
                        )
                        .labelled_by(title.id);
                    let change = valid_name(name).then(|| {
                        if *directory {
                            FileChange::NewDirectory(parent.join(name))
                        } else {
                            FileChange::NewFile(parent.join(name))
                        }
                    });
                    ("Create", change)
                }
                FileOperation::Rename { path, name } => {
                    let title = ui.heading("Rename");
                    ui.label(path.display().to_string());
                    self.form
                        .text_edit(
                            ui,
                            egui::TextEdit::singleline(name).desired_width(f32::INFINITY),
                        )
                        .labelled_by(title.id);
                    let change = (valid_name(name)
                        && path.file_name().is_none_or(|file| file != name.as_str()))
                    .then(|| FileChange::Rename {
                        path: path.clone(),
                        to: path.with_file_name(name),
                    });
                    ("Rename", change)
                }
                FileOperation::Delete { path, directory } => {
                    ui.heading(if *directory {
                        "Delete Empty Folder?"
                    } else {
                        "Delete File?"
                    });
                    ui.label(path.display().to_string());
                    ("Delete", Some(FileChange::Delete(path.clone())))
                }
            };
            ui.horizontal(|ui| {
                let cancel = ui.button("Cancel").clicked();
                let ok = ui
                    .add_enabled(change.is_some() && !busy, egui::Button::new(action))
                    .clicked();
                (ok || cancel, if ok { change } else { None })
            })
            .inner
        });
        (modal.inner.0 || modal.should_close(), modal.inner.1)
    }
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_file_and_folder_accept_immediate_typing() {
        for directory in [false, true] {
            let ctx = egui::Context::default();
            let mut prompt = Prompt::new(FileOperation::Create {
                parent: PathBuf::new(),
                name: String::new(),
                directory,
            });
            let mut draw = |ctx: &egui::Context| {
                prompt.show(ctx, false);
            };
            super::super::tests::frame(&ctx, vec![], &mut draw);
            super::super::tests::frame(&ctx, vec![egui::Event::Text("board".into())], draw);
            assert!(
                matches!(prompt.operation, FileOperation::Create { name, .. } if name == "board")
            );
        }
    }

    #[test]
    fn git_colors_are_readable_in_both_themes() {
        fn luminance(color: egui::Color32) -> f32 {
            let [r, g, b, _] = egui::Rgba::from(color).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        }
        for dark in [false, true] {
            let background = if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            };
            let background = luminance(background.panel_fill);
            for status in [
                GitStatus::Modified,
                GitStatus::Added,
                GitStatus::Untracked,
                GitStatus::Deleted,
                GitStatus::Renamed,
                GitStatus::Conflicted,
            ] {
                let foreground = luminance(status_color(dark, status));
                let contrast =
                    (background.max(foreground) + 0.05) / (background.min(foreground) + 0.05);
                assert!(
                    contrast >= 4.5,
                    "{status:?} in dark mode {dark}: {contrast}"
                );
            }
        }
    }

    #[test]
    fn short_file_names_keep_the_scrollbar_at_the_panel_edge() {
        let ctx = egui::Context::default();
        for pass in 0..4 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(250.0, 160.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::left("explorer")
                        .exact_width(200.0)
                        .show(ctx, |ui| {
                            let right = ui.available_rect_before_wrap().right();
                            let scroll = tree_scroll(egui::Id::new("test")).show(ui, |ui| {
                                for _ in 0..40 {
                                    ui.label("a");
                                }
                            });
                            if pass == 3 {
                                let bar = ctx
                                    .read_response(scroll.id.with(1_usize))
                                    .expect("vertical scrollbar");
                                assert!(
                                    (right - bar.rect.right()).abs() < 5.0,
                                    "panel {right}, scrollbar {:?}",
                                    bar.rect
                                );
                            }
                        });
                },
            );
        }
    }
}
