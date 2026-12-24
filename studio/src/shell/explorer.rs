use super::{managed::Request, workspace::open_tab};
use eframe::egui::{self, RichText};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError},
};
use studio_core::{
    BundleSource, Core, EntryKind, ExplorerEntry, ExplorerView, FileChange, ProjectSession,
    Workspace,
};

#[derive(Clone, PartialEq, Eq, Hash)]
struct Directory {
    path: PathBuf,
    framework: bool,
}

type Entries = Result<Vec<ExplorerEntry>, String>;

#[derive(Default)]
pub(super) struct Explorer {
    session: Option<egui::Id>,
    directories: HashMap<Directory, Entries>,
    pending: Option<(Directory, Receiver<Entries>)>,
    prompt: Option<Prompt>,
    preview: Option<Preview>,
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
    ) -> Option<FileChange> {
        if self.session != Some(session) {
            *self = Self {
                session: Some(session),
                ..Self::default()
            };
        }
        if let Some((directory, pending)) = &self.pending
            && let Some(entries) = receive(pending)
        {
            self.directories.insert(directory.clone(), entries);
            self.pending = None;
        }

        let busy = core.state().busy;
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
                    egui::Button::new("…").min_size(egui::vec2(18.0, 0.0)),
                );
                more.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        more.enabled(),
                        "More Explorer actions",
                    )
                });
                egui::Popup::menu(&more).show(|ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    if compact {
                        if ui
                            .add_enabled(refresh_enabled, egui::Button::new("Refresh Explorer"))
                            .clicked()
                        {
                            self.directories.clear();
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
                });
                more.on_hover_text("More Explorer actions");
                if !compact {
                    let refresh = ui.add_enabled(
                        refresh_enabled,
                        egui::Button::new("↻").min_size(egui::vec2(18.0, 0.0)),
                    );
                    refresh.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            refresh.enabled(),
                            "Refresh Explorer",
                        )
                    });
                    if refresh.on_hover_text("Refresh Explorer").clicked() {
                        self.directories.clear();
                    }
                }

                let name = view_name(view);
                let selector = egui::ComboBox::from_id_salt(session.with("explorer-view"))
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
        ui.separator();
        let mut tree = Tree {
            project,
            workspace,
            directories: &self.directories,
            prompt: &mut self.prompt,
            directory_request: None,
            preview_request: None,
            busy,
            configuration_blocked,
            request: &mut self.request,
        };
        ui.push_id(tree.workspace.explorer_view, |ui| {
            tree_scroll(session).show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                tree.show(ui);
            });
        });
        if let Some(directory) = tree.directory_request
            && self.pending.is_none()
            && !busy
        {
            let pending = core.read_directory(directory.path.clone(), directory.framework);
            self.pending = Some((directory, pending));
        }
        if let Some(path) = tree.preview_request {
            let pending = core.read_framework_preview(path.clone());
            self.preview = Some(Preview {
                path,
                pending,
                text: None,
            });
        }
        if let Some(preview) = &mut self.preview
            && preview.show(ui.ctx())
        {
            self.preview = None;
        }
        let prompt = self.prompt.as_mut()?;
        let (close, change) = prompt.show(ui.ctx(), busy);
        if close {
            self.prompt = None;
        }
        if change.is_some() {
            self.directories.clear();
            self.pending = None;
        }
        change
    }
    fn project_actions(&mut self, ui: &mut egui::Ui, core: &Core) {
        for (label, request, enabled) in [
            ("New Bundle…", Request::CreateBundle, true),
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
        ui.add_enabled(false, egui::Button::new("Import External Layer…"))
            .on_disabled_hover_text(
                "External layer import is unavailable. Create a local layer instead.",
            );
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
    prompt: &'a mut Option<Prompt>,
    directory_request: Option<Directory>,
    preview_request: Option<PathBuf>,
    busy: bool,
    configuration_blocked: bool,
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
            if self.project.bundles.is_empty() {
                ui.weak("No bundles");
                return;
            }
            self.branch(
                ui,
                "Bundles",
                Path::new("apps"),
                false,
                false,
                |tree, ui| {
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
                        let response =
                            tree.branch(ui, &label, directory, false, false, |tree, ui| {
                                tree.file(ui, &bundle.manifest, "Manifest", false);
                                if let Some(application) = &bundle.application {
                                    tree.source(ui, "Application", application);
                                }
                                for service in &bundle.services {
                                    let response = tree.source(ui, "Service", service);
                                    tree.managed_menu(
                                        &response,
                                        &[
                                            (
                                                "Rename Service…",
                                                Request::RenameService(
                                                    bundle.id.clone(),
                                                    service.name.clone(),
                                                ),
                                            ),
                                            (
                                                "Remove Service…",
                                                Request::RemoveService(
                                                    bundle.id.clone(),
                                                    service.name.clone(),
                                                ),
                                            ),
                                        ],
                                    );
                                }
                            });
                        tree.managed_menu(
                            &response,
                            &[
                                ("Add Service…", Request::AddService(bundle.id.clone())),
                                ("Regenerate Manifest…", Request::Generate(bundle.id.clone())),
                                ("Rename Bundle…", Request::RenameBundle(bundle.id.clone())),
                                ("Remove Bundle…", Request::RemoveBundle(bundle.id.clone())),
                            ],
                        );
                    }
                },
            );
        } else {
            self.children(ui, Path::new(""), false);
            if self.workspace.explorer_view == ExplorerView::FullFilesystem {
                ui.separator();
                if let Some(framework) = self.project.file_policy().framework_root() {
                    self.branch(
                        ui,
                        "Framework (read-only)",
                        Path::new(""),
                        true,
                        false,
                        |tree, ui| {
                            tree.children(ui, Path::new(""), true);
                        },
                    )
                    .on_hover_text(framework.display().to_string());
                } else {
                    ui.weak("Framework installation unavailable");
                }
            }
        }
    }

    fn source(&mut self, ui: &mut egui::Ui, kind: &str, source: &BundleSource) -> egui::Response {
        let label = format!("{kind} ({})", source.name);
        self.branch(ui, &label, &source.directory, false, true, |tree, ui| {
            for unit in &source.units {
                if !unit.starts_with(&source.directory) {
                    tree.file(ui, unit, &file_name(unit), false);
                }
            }
            tree.children(ui, &source.directory, false);
        })
    }

    fn managed_menu(&mut self, response: &egui::Response, actions: &[(&str, Request)]) {
        response.context_menu(|ui| {
            ui.add_enabled_ui(!self.busy && !self.configuration_blocked, |ui| {
                for (label, request) in actions {
                    if ui.button(*label).clicked() {
                        *self.request = Some(request.clone());
                        ui.close();
                    }
                }
            });
        });
    }

    fn branch(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        path: &Path,
        framework: bool,
        ordinary: bool,
        body: impl FnOnce(&mut Self, &mut egui::Ui),
    ) -> egui::Response {
        let expanded = if framework {
            &self.workspace.framework_expanded
        } else {
            &self.workspace.expanded
        };
        let open = expanded.iter().any(|expanded| expanded == path);
        let header = egui::CollapsingHeader::new(label)
            .id_salt((path, framework, label))
            .default_open(open)
            .show(ui, |ui| body(self, ui));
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
        if ordinary && !framework {
            self.context_menu(&response, path, true);
        }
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
                    let view = self.workspace.explorer_view;
                    if (internal && view != ExplorerView::FullFilesystem)
                        || (view == ExplorerView::Project
                            && self.project.manifest_text.contains_key(&child))
                    {
                        continue;
                    }
                    empty = false;
                    let name = entry.name.to_string_lossy();
                    match entry.kind {
                        EntryKind::Directory => {
                            self.branch(ui, &name, &child, framework, !internal, |tree, ui| {
                                tree.children(ui, &child, framework);
                            });
                        }
                        EntryKind::File if !internal => self.file(ui, &child, &name, framework),
                        _ => {
                            ui.add(egui::Label::new(RichText::new(name).weak()))
                                .on_hover_text("Read-only path");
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
        let selected = !framework && self.workspace.active_tab.as_deref() == Some(path);
        let response = ui.add_enabled(!self.busy, egui::Button::selectable(selected, label));
        if response.clicked() {
            if framework {
                self.preview_request = Some(path.to_path_buf());
            } else {
                open_tab(self.workspace, path);
            }
        }
        if !framework {
            self.context_menu(&response, path, false);
        }
    }

    fn context_menu(&mut self, response: &egui::Response, path: &Path, directory: bool) {
        let files = self.project.file_policy();
        let create = directory && files.can_create_in(path);
        let change = files.can_move(path, &self.workspace.tabs);
        if create || change {
            response.context_menu(|ui| {
                ui.add_enabled_ui(!self.busy, |ui| {
                    if create {
                        creation_menu(ui, path, self.prompt);
                    }
                    if ui
                        .add_enabled(change, egui::Button::new("Rename…"))
                        .clicked()
                    {
                        *self.prompt = Some(Prompt::Rename {
                            path: path.to_owned(),
                            name: file_name(path),
                        });
                        ui.close();
                    }
                    let delete = if directory {
                        "Delete Empty Folder…"
                    } else {
                        "Delete File…"
                    };
                    if ui.add_enabled(change, egui::Button::new(delete)).clicked() {
                        *self.prompt = Some(Prompt::Delete {
                            path: path.to_owned(),
                            directory,
                        });
                        ui.close();
                    }
                });
            });
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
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
            *prompt = Some(Prompt::Create {
                parent: path.to_owned(),
                name: String::new(),
                directory,
            });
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

struct Preview {
    path: PathBuf,
    pending: Receiver<Result<String, String>>,
    text: Option<Result<String, String>>,
}

impl Preview {
    fn show(&mut self, ctx: &egui::Context) -> bool {
        if self.text.is_none() {
            self.text = receive(&self.pending);
        }
        let modal = egui::Modal::new(egui::Id::new("framework-preview")).show(ctx, |ui| {
            ui.set_width(500.0_f32.min(ctx.content_rect().width() * 0.8));
            ui.heading(file_name(&self.path));
            ui.weak(format!("Framework (read-only) ({})", self.path.display()));
            egui::ScrollArea::both()
                .max_height(ctx.content_rect().height() * 0.6)
                .show(ui, |ui| match &self.text {
                    Some(Ok(text)) => {
                        ui.add(egui::Label::new(RichText::new(text).monospace()).selectable(true));
                    }
                    Some(Err(error)) => {
                        ui.label(error);
                    }
                    None => {
                        ui.spinner();
                    }
                });
            ui.button("Close").clicked()
        });
        modal.inner || modal.should_close()
    }
}

enum Prompt {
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
    fn show(&mut self, ctx: &egui::Context, busy: bool) -> (bool, Option<FileChange>) {
        let modal = egui::Modal::new(egui::Id::new("project-file-operation")).show(ctx, |ui| {
            ui.set_min_width(260.0_f32);
            let (action, change) = match self {
                Self::Create {
                    parent,
                    name,
                    directory,
                } => {
                    ui.heading(if *directory { "New Folder" } else { "New File" });
                    ui.text_edit_singleline(name);
                    let change = valid_name(name).then(|| {
                        if *directory {
                            FileChange::NewDirectory(parent.join(name))
                        } else {
                            FileChange::NewFile(parent.join(name))
                        }
                    });
                    ("Create", change)
                }
                Self::Rename { path, name } => {
                    ui.heading("Rename");
                    ui.label(path.display().to_string());
                    ui.text_edit_singleline(name);
                    let change = (valid_name(name)
                        && path.file_name().is_none_or(|file| file != name.as_str()))
                    .then(|| FileChange::Rename {
                        path: path.clone(),
                        to: path.with_file_name(name),
                    });
                    ("Rename", change)
                }
                Self::Delete { path, directory } => {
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
