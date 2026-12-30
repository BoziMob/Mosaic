//! Dialogs for reversible bundle and hardware operations.

use super::forms::DialogForm;
use eframe::egui;
use std::path::PathBuf;
use studio_core::{
    BundleTemplate, ConfigurationChange, Core, GitBundleImport, GitBundleSource, ServiceTemplate,
    custom_layer_path,
};

#[derive(Clone)]
pub(super) enum Request {
    AddExternal,
    UpdateExternal(String),
    RemoveExternal(String, usize),
    RestoreExternal,
    ValidateExternal,
    CreateBundle,
    ImportGit,
    UpdateGit(String, GitBundleSource),
    Adopt,
    AddService(String),
    RenameBundle(String),
    RemoveBundle(String),
    RenameService(String, String),
    RemoveService(String, String),
    Generate(String),
    CreateLayer,
    AddTarget,
    Undo,
    Redo,
    DiscardHistory,
}

impl Request {
    pub(super) fn is_git(&self) -> bool {
        matches!(self, Self::ImportGit | Self::UpdateGit(..))
    }
}

#[derive(Default)]
pub(super) struct Managed {
    dialog: Option<Dialog>,
    layers: super::layers::Layers,
    blocked: bool,
}

struct Dialog {
    request: Request,
    name: String,
    extra: String,
    bundle_path: String,
    template: usize,
    form: DialogForm,
}

impl Managed {
    pub(super) fn open(&mut self, request: Request, core: &mut Core) {
        if matches!(
            request,
            Request::AddExternal
                | Request::UpdateExternal(_)
                | Request::RemoveExternal(..)
                | Request::RestoreExternal
                | Request::ValidateExternal
        ) {
            self.layers.open(request, core);
            return;
        }
        if matches!(request, Request::Undo | Request::Redo) {
            core.change_configuration(if matches!(request, Request::Undo) {
                ConfigurationChange::Undo
            } else {
                ConfigurationChange::Redo
            });
            return;
        }
        self.dialog = Some(Dialog {
            request,
            name: String::new(),
            extra: String::new(),
            bundle_path: String::new(),
            template: 0,
            form: DialogForm::default(),
        });
    }

    pub(super) fn block_dirty(&mut self) {
        self.blocked = true;
    }

    pub(super) fn pending(&self) -> bool {
        self.dialog.is_some() || self.layers.pending() || self.blocked
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        core: &mut Core,
        dirty: bool,
        git_blocked: bool,
    ) {
        self.layers.show(ctx, core, dirty);
        if self.blocked {
            let modal = egui::Modal::new(egui::Id::new("managed-dirty-draft")).show(ctx, |ui| {
                ui.label(
                    "Save or discard the project draft before changing managed configuration.",
                );
                ui.button("Close").clicked()
            });
            if modal.inner || modal.should_close() {
                self.blocked = false;
            }
        }
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::new("managed-operation")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 40.0).clamp(200.0, 300.0));
            let mut valid_layer_name = true;
            let (title, action) = match &dialog.request {
                Request::AddExternal | Request::UpdateExternal(_) | Request::RemoveExternal(..) | Request::RestoreExternal | Request::ValidateExternal => unreachable!("layer dialog"),
                Request::Undo | Request::Redo => {
                    unreachable!("history actions do not open dialogs")
                }
                Request::DiscardHistory => {
                    ui.heading("Discard Managed History?");
                    ui.label("Recovery copies in this history will be permanently deleted.");
                    ("Discard History", "Discard Permanently")
                }
                Request::CreateBundle => {
                    ui.heading("New Bundle");
                    field(&mut dialog.form, ui, "Bundle ID", &mut dialog.name);
                    choices(
                        ui,
                        &mut dialog.template,
                        &["Empty draft", "Qt Widgets", "Qt Quick"],
                    );
                    ("New Bundle", "Create")
                }
                Request::ImportGit => {
                    ui.heading("Import from Git");
                    field(&mut dialog.form, ui, "Repository URL", &mut dialog.name);
                    field(&mut dialog.form, ui, "Revision (branch, tag, or commit)", &mut dialog.extra);
                    field(&mut dialog.form, ui, "Bundle path (optional)", &mut dialog.bundle_path);
                    ("Import from Git", "Import")
                }
                Request::UpdateGit(bundle, source) => {
                    ui.heading(format!("Update {bundle} from Git"));
                    ui.label("Repository URL");
                    ui.monospace(&source.url);
                    ui.label("Bundle path");
                    ui.monospace(&source.path);
                    ui.label(format!("Current revision ({})", source.revision));
                    ui.monospace(&source.commit);
                    field(&mut dialog.form, ui, "New revision (branch, tag, or commit)", &mut dialog.extra);
                    ("Update from Git", "Update")
                }
                Request::Adopt => {
                    ui.heading("Generate Manifest");
                    ui.label("Use an existing directory under apps.");
                    field(&mut dialog.form, ui, "Bundle folder", &mut dialog.name);
                    let label = ui.label("Optional metadata overrides (JSON object)");
                    dialog.form.text_edit(ui, egui::TextEdit::multiline(&mut dialog.extra).desired_width(f32::INFINITY))
                        .labelled_by(label.id);
                    ("Generate Manifest", "Generate")
                }
                Request::AddService(bundle) => {
                    ui.heading(format!("Add Service ({bundle})"));
                    field(&mut dialog.form, ui, "Service ID", &mut dialog.name);
                    choices(
                        ui,
                        &mut dialog.template,
                        &["Rust", "C++", "Qt Core", "Python"],
                    );
                    field(&mut dialog.form, ui, "Existing systemd unit file", &mut dialog.extra);
                    ("Add Service", "Add")
                }
                Request::RenameBundle(id) => {
                    ui.heading(format!("Rename Bundle ({id})"));
                    field(&mut dialog.form, ui, "New bundle ID", &mut dialog.name);
                    ("Rename", "Rename")
                }
                Request::RemoveBundle(id) => {
                    ui.heading("Remove Bundle?");
                    ui.label(format!(
                        "Remove {id} and its owned files? This can be undone."
                    ));
                    ("Remove", "Remove")
                }
                Request::RenameService(bundle, id) => {
                    ui.heading(format!("Rename Service ({bundle} / {id})"));
                    field(&mut dialog.form, ui, "New service ID", &mut dialog.name);
                    ("Rename", "Rename")
                }
                Request::RemoveService(bundle, id) => {
                    ui.heading("Remove Service?");
                    ui.label(format!(
                        "Remove {id} from {bundle}? Referenced services cannot be removed."
                    ));
                    ("Remove", "Remove")
                }
                Request::Generate(bundle) => {
                    ui.heading("Regenerate Manifest");
                    ui.label(format!("Update {bundle} from available source evidence?"));
                    ("Regenerate", "Regenerate")
                }
                Request::CreateLayer => {
                    ui.heading("Create Custom Layer");
                    let label = ui.label("Layer name");
                    dialog.form.text_edit(
                        ui,
                        egui::TextEdit::singleline(&mut dialog.name)
                            .desired_width(f32::INFINITY)
                            .id(egui::Id::new("custom-layer-name")),
                    )
                    .labelled_by(label.id);
                    ui.label("Layer directory");
                    let name = dialog.name.trim();
                    match custom_layer_path(name) {
                        Ok(path) => {
                            ui.monospace(path);
                        }
                        Err(_) if name.is_empty() => {
                            ui.monospace("layers/meta-<name>");
                        }
                        Err(_) => {
                            valid_layer_name = false;
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                "Use lowercase letters, digits, hyphens, or underscores. Start with a letter or digit.",
                            );
                        }
                    }
                    ("Create", "Create")
                }
                Request::AddTarget => {
                    ui.heading("Add Custom Target");
                    let layers = core
                        .state()
                        .project
                        .as_ref()
                        .and_then(|p| {
                            serde_json::from_str::<serde_json::Value>(&p.project_text).ok()
                        })
                        .and_then(|v| v.get("layers").and_then(|v| v.as_array()).cloned())
                        .unwrap_or_default();
                    let selected = if dialog.template < layers.len() {
                        layers[dialog.template].as_str().unwrap_or("")
                    } else {
                        ""
                    };
                    egui::ComboBox::from_id_salt("target-layer")
                        .icon(super::icons::combo_icon)
                        .width(ui.available_width())
                        .truncate()
                        .selected_text(if selected.is_empty() {
                            "Choose layer"
                        } else {
                            selected
                        })
                        .show_ui(ui, |ui| {
                            for (index, layer) in layers.iter().enumerate() {
                                if let Some(layer) = layer.as_str() {
                                    ui.selectable_value(&mut dialog.template, index, layer);
                                }
                            }
                        });
                    field(&mut dialog.form, ui, "Target name", &mut dialog.name);
                    field(&mut dialog.form, ui, "Yocto machine", &mut dialog.extra);
                    ("Add Target", "Add")
                }
            };
            let needs_name = matches!(
                dialog.request,
                Request::CreateBundle
                    | Request::ImportGit
                    | Request::Adopt
                    | Request::AddService(_)
                    | Request::RenameBundle(_)
                    | Request::RenameService(..)
                    | Request::CreateLayer
                    | Request::AddTarget
            );
            let git = dialog.request.is_git();
            let needs_extra = git || matches!(dialog.request, Request::AddService(_) | Request::AddTarget);
            let valid = (!needs_name || !dialog.name.trim().is_empty())
                && (!needs_extra || !dialog.extra.trim().is_empty())
                && valid_layer_name
                && !core.state().busy
                && (!git || (core.can_import_git_bundle() && !git_blocked));
            let _ = title;
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let cancel = ui.button("Cancel").clicked();
                let mut apply = ui.add_enabled(valid, egui::Button::new(action));
                if git && git_blocked {
                    apply = apply.on_disabled_hover_text(
                        "Save or discard drafts and finish other workspace operations first",
                    );
                }
                (cancel, apply.clicked())
            })
            .inner
        });
        if modal.inner.1 {
            let dialog = self.dialog.take().expect("open dialog");
            if dialog.request.is_git() {
                core.import_git_bundle(dialog.git_request());
            } else if let Some(change) = dialog.change(core) {
                core.change_configuration(change);
            }
        } else if modal.inner.0 || modal.should_close() {
            self.dialog = None;
        }
    }
}

impl Dialog {
    fn git_request(self) -> GitBundleImport {
        let revision = self.extra.trim().to_owned();
        match self.request {
            Request::ImportGit => {
                let path = self.bundle_path;
                GitBundleImport {
                    url: self.name,
                    revision,
                    path: (!path.is_empty()).then_some(path),
                    update: None,
                }
            }
            Request::UpdateGit(id, source) => GitBundleImport {
                url: source.url,
                revision,
                path: None,
                update: Some(id),
            },
            _ => unreachable!("Git bundle dialog"),
        }
    }

    fn change(self, core: &Core) -> Option<ConfigurationChange> {
        let name = self.name.trim().to_owned();
        let extra = self.extra.trim().to_owned();
        Some(match self.request {
            Request::ImportGit | Request::UpdateGit(..) => unreachable!("Git bundle dialog"),
            Request::AddExternal
            | Request::UpdateExternal(_)
            | Request::RemoveExternal(..)
            | Request::RestoreExternal
            | Request::ValidateExternal => return None,
            Request::DiscardHistory => ConfigurationChange::DiscardHistory,
            Request::Undo => ConfigurationChange::Undo,
            Request::Redo => ConfigurationChange::Redo,
            Request::CreateBundle => ConfigurationChange::CreateBundle {
                id: name,
                template: match self.template {
                    1 => BundleTemplate::Widgets,
                    2 => BundleTemplate::Quick,
                    _ => BundleTemplate::Draft,
                },
            },
            Request::Adopt => ConfigurationChange::Adopt {
                folder: name,
                metadata: (!extra.is_empty()).then_some(extra),
            },
            Request::AddService(bundle) => ConfigurationChange::AddService {
                bundle,
                id: name,
                unit: PathBuf::from(extra),
                template: match self.template {
                    1 => ServiceTemplate::Cpp,
                    2 => ServiceTemplate::QtCore,
                    3 => ServiceTemplate::Python,
                    _ => ServiceTemplate::Rust,
                },
            },
            Request::RenameBundle(old) => ConfigurationChange::RenameBundle { old, new: name },
            Request::RemoveBundle(id) => ConfigurationChange::RemoveBundle { id },
            Request::RenameService(bundle, old) => ConfigurationChange::RenameService {
                bundle,
                old,
                new: name,
            },
            Request::RemoveService(bundle, id) => ConfigurationChange::RemoveService { bundle, id },
            Request::Generate(bundle) => ConfigurationChange::Generate { bundle },
            Request::CreateLayer => ConfigurationChange::CreateLayer { name },
            Request::AddTarget => {
                let project = core.state().project.as_ref()?;
                let json: serde_json::Value = serde_json::from_str(&project.project_text).ok()?;
                let layer = json["layers"]
                    .as_array()?
                    .get(self.template)?
                    .as_str()?
                    .to_owned();
                ConfigurationChange::AddTarget {
                    layer,
                    name,
                    machine: extra,
                }
            }
        })
    }
}

fn field(form: &mut DialogForm, ui: &mut egui::Ui, label: &str, value: &mut String) {
    let label = ui.label(label);
    form.text_edit(
        ui,
        egui::TextEdit::singleline(value).desired_width(f32::INFINITY),
    )
    .labelled_by(label.id);
}

fn choices(ui: &mut egui::Ui, selected: &mut usize, options: &[&str]) {
    egui::ComboBox::from_id_salt("template")
        .icon(super::icons::combo_icon)
        .width(ui.available_width())
        .selected_text(options[*selected])
        .show_ui(ui, |ui| {
            for (index, option) in options.iter().enumerate() {
                ui.selectable_value(selected, index, *option);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::{frame, test_studio};

    #[test]
    fn compact_managed_forms_fill_the_dialog_width() {
        for request in [Request::CreateLayer, Request::Adopt] {
            let ctx = egui::Context::default();
            let (mut studio, _dir) = test_studio(&ctx);
            let mut managed = Managed::default();
            let has_metadata = matches!(request, Request::Adopt);
            managed.open(request, &mut studio.core);
            let mut draw = |ctx: &egui::Context| managed.show(ctx, &mut studio.core, false, false);
            frame(&ctx, vec![], &mut draw);
            frame(&ctx, vec![], &mut draw);
            frame(&ctx, vec![], &mut draw);
            frame(&ctx, vec![], &mut draw);
            let dialog = ctx
                .memory(|memory| memory.area_rect(egui::Id::new("managed-operation")))
                .unwrap();
            let focused = ctx.memory(|memory| memory.focused()).unwrap();
            let input = ctx.read_response(focused).unwrap().rect;
            assert!(dialog.width() <= 330.0, "{dialog:?}");
            assert!(
                dialog.right() - input.right() <= 20.0,
                "{dialog:?} {input:?}"
            );

            if has_metadata {
                frame(
                    &ctx,
                    vec![egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    &mut draw,
                );
                let focused = ctx.memory(|memory| memory.focused()).unwrap();
                let input = ctx.read_response(focused).unwrap().rect;
                assert!(
                    dialog.right() - input.right() <= 20.0,
                    "{dialog:?} {input:?}"
                );
            }
        }
    }

    #[test]
    fn managed_dialogs_focus_the_first_text_input_once() {
        for request in [
            Request::CreateBundle,
            Request::Adopt,
            Request::AddService("bundle".into()),
            Request::RenameBundle("bundle".into()),
            Request::RenameService("bundle".into(), "service".into()),
            Request::CreateLayer,
            Request::AddTarget,
        ] {
            let ctx = egui::Context::default();
            let (mut studio, _dir) = test_studio(&ctx);
            let mut managed = Managed::default();
            let add_target = matches!(request, Request::AddTarget);
            managed.open(request, &mut studio.core);

            let mut draw = |ctx: &egui::Context| managed.show(ctx, &mut studio.core, false, false);
            frame(&ctx, vec![], &mut draw);
            frame(&ctx, vec![egui::Event::Text("board".into())], &mut draw);

            if add_target {
                let first = ctx.memory(|memory| memory.focused()).unwrap();
                frame(
                    &ctx,
                    vec![egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    &mut draw,
                );
                assert_ne!(ctx.memory(|memory| memory.focused()), Some(first));
                frame(&ctx, vec![egui::Event::Text("my-machine".into())], draw);
            }

            let dialog = managed.dialog.unwrap();
            assert_eq!(dialog.name, "board");
            assert_eq!(dialog.extra, if add_target { "my-machine" } else { "" });
        }
    }
}
