//! Specialized configuration forms and their shared raw JSON drafts.

use super::{Picker, Repaint};
use eframe::egui;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
    sync::Arc,
    task::{Context, Poll, Waker},
};
use studio_core::{ConfigurationChange, ProjectSession};

const PROJECT: &str = "mosaic-project.json";

#[derive(Default)]
pub(super) struct Forms {
    pub(super) layer_request: Option<super::managed::Request>,
    session: Option<u64>,
    drafts: BTreeMap<PathBuf, Draft>,
    navigation: Option<PathBuf>,
    picker: Option<(PathBuf, String, PathBuf, Picker)>,
}

struct Draft {
    base: String,
    text: String,
    undo: Vec<String>,
    redo: Vec<String>,
    raw: bool,
    profiles: ProfileInputs,
    saving: Option<String>,
    error: Option<String>,
    focus: Option<String>,
}

impl Draft {
    fn new(text: &str) -> Self {
        Self {
            base: text.into(),
            text: text.into(),
            undo: Vec::new(),
            redo: Vec::new(),
            raw: false,
            profiles: ProfileInputs::default(),
            saving: None,
            error: None,
            focus: None,
        }
    }

    fn edit(&mut self, text: String) {
        if self.text != text {
            self.undo.push(std::mem::replace(&mut self.text, text));
            self.redo.clear();
            self.saving = None;
            self.error = None;
        }
    }

    fn undo(&mut self) {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.text, previous));
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.text, next));
        }
    }

    fn dirty(&self) -> bool {
        self.text != self.base
    }
}

impl Forms {
    pub(super) fn sync(
        &mut self,
        project: &ProjectSession,
        session: u64,
        busy: bool,
        error: Option<&str>,
    ) {
        if self.session != Some(session) {
            self.session = Some(session);
            self.drafts.clear();
            self.picker = None;
        }
        self.drafts.retain(|path, draft| {
            if !busy && draft.saving.is_some() {
                if let Some(error) = error {
                    draft.saving = None;
                    draft.error = Some(error.into());
                    draft.focus = validation_field(error);
                } else if let Some(disk) = if path == Path::new(PROJECT) {
                    Some(&project.project_text)
                } else {
                    project.manifest_text.get(path)
                } {
                    draft.base = disk.clone();
                    draft.text = disk.clone();
                    draft.saving = None;
                }
            }
            let disk = if path == Path::new(PROJECT) {
                Some(&project.project_text)
            } else {
                project.manifest_text.get(path)
            };
            match disk {
                Some(disk) if disk == &draft.base => true,
                Some(disk) if draft.saving.as_ref() == Some(&draft.text) => {
                    draft.base = disk.clone();
                    draft.text = disk.clone();
                    draft.saving = None;
                    true
                }
                Some(disk) if draft.text == *disk => {
                    draft.base = disk.clone();
                    true
                }
                Some(disk) if !draft.dirty() => {
                    *draft = Draft::new(disk);
                    true
                }
                Some(disk) => {
                    // A successful save may normalize whitespace and omit default fields
                    let same = serde_json::from_str::<Value>(&draft.text).ok()
                        == serde_json::from_str::<Value>(disk).ok();
                    if same {
                        draft.base = disk.clone();
                        draft.text = disk.clone();
                    }
                    true
                }
                None => false,
            }
        });
    }

    pub(super) fn poll_picker(&mut self, ctx: &egui::Context) {
        let Some((path, pointer, base, picker)) = &mut self.picker else {
            return;
        };
        let waker = Waker::from(Arc::new(Repaint(ctx.clone())));
        if let Poll::Ready(selection) = picker.as_mut().poll(&mut Context::from_waker(&waker)) {
            if let Some(folder) = selection
                && let Some(draft) = self.drafts.get_mut(path)
            {
                match relative_directory(base, folder.path()) {
                    Some(relative) => {
                        if let Ok(mut value) = serde_json::from_str::<Value>(&draft.text)
                            && let Some(field) = value.pointer_mut(pointer)
                        {
                            *field = json!(relative);
                            if let Ok(text) = serde_json::to_string_pretty(&value) {
                                draft.edit(format!("{text}\n"));
                            }
                        }
                    }
                    None => draft.error = Some("Select a directory inside this bundle.".into()),
                }
            }
            self.picker = None;
        }
    }

    pub(super) fn take_navigation(&mut self) -> Option<PathBuf> {
        self.navigation.take()
    }

    pub(super) fn is_dirty(&self, path: &Path) -> bool {
        self.drafts.get(path).is_some_and(Draft::dirty)
    }

    pub(super) fn dirty_count(&self) -> usize {
        self.drafts.values().filter(|draft| draft.dirty()).count()
    }

    pub(super) fn dirty_path(&self) -> Option<PathBuf> {
        self.drafts
            .iter()
            .find(|(_, draft)| draft.dirty())
            .map(|(path, _)| path.clone())
    }

    pub(super) fn forget(&mut self, path: &Path) {
        self.drafts.remove(path);
    }

    pub(super) fn available(&self, path: &Path, undo: bool) -> bool {
        self.drafts.get(path).is_some_and(|draft| {
            if undo {
                !draft.undo.is_empty()
            } else {
                !draft.redo.is_empty()
            }
        })
    }

    pub(super) fn history(&mut self, path: &Path, undo: bool) {
        if let Some(draft) = self.drafts.get_mut(path) {
            if undo {
                draft.undo();
            } else {
                draft.redo();
            }
        }
    }

    pub(super) fn change(
        &mut self,
        project: &ProjectSession,
        path: &Path,
    ) -> Option<ConfigurationChange> {
        let draft = self.drafts.get_mut(path)?;
        if !draft.dirty() {
            return None;
        }
        draft.saving = Some(draft.text.clone());
        if path == Path::new(PROJECT) {
            Some(ConfigurationChange::SaveProject {
                expected: draft.base.clone(),
                json: draft.text.clone(),
            })
        } else {
            let bundle = project
                .bundles
                .iter()
                .find(|bundle| bundle.manifest == path)?;
            Some(ConfigurationChange::SaveManifest {
                bundle: bundle.id.clone(),
                expected: draft.base.clone(),
                json: draft.text.clone(),
            })
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        project: &ProjectSession,
        path: &Path,
        advanced: bool,
    ) {
        let project_form = path == Path::new(PROJECT);
        let Some(disk) = (if project_form {
            Some(&project.project_text)
        } else {
            project.manifest_text.get(path)
        }) else {
            return;
        };
        let draft = self
            .drafts
            .entry(path.to_owned())
            .or_insert_with(|| Draft::new(disk));
        if project_form {
            ui.heading("Project Settings");
        } else if let Some(bundle) = project
            .bundles
            .iter()
            .find(|bundle| bundle.manifest == path)
        {
            ui.heading(format!("{} Bundle Manifest", bundle.name));
        } else {
            ui.heading("Bundle Manifest");
        }
        if let Some(error) = &draft.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
            ui.weak("Correct the indicated field and save again.");
        }
        if advanced {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut draft.raw, false, "Form");
                ui.selectable_value(&mut draft.raw, true, "Raw JSON");
            });
        }
        ui.separator();
        if draft.raw && advanced {
            let mut text = draft.text.clone();
            if ui
                .add(
                    egui::TextEdit::multiline(&mut text)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(24),
                )
                .changed()
            {
                draft.edit(text);
            }
            if let Err(error) = serde_json::from_str::<Value>(&draft.text) {
                ui.colored_label(ui.visuals().error_fg_color, error.to_string());
            }
        } else {
            match serde_json::from_str::<Value>(&draft.text) {
                Ok(mut value) if value.is_object() => {
                    let previous = value.clone();
                    let mut directory = None;
                    if project_form {
                        project_fields(ui, &mut value, &mut draft.focus);
                    } else {
                        manifest_fields(
                            ui,
                            &mut value,
                            &mut draft.profiles,
                            project,
                            &mut self.navigation,
                            &mut directory,
                            &mut draft.focus,
                        );
                    }
                    if value != previous
                        && let Ok(text) = serde_json::to_string_pretty(&value)
                    {
                        draft.edit(format!("{text}\n"));
                    }
                    if let Some(pointer) = directory {
                        let base = project
                            .root
                            .join(path)
                            .parent()
                            .expect("manifest directory")
                            .to_owned();
                        let picker = rfd::AsyncFileDialog::new()
                            .set_title("Select Source Directory")
                            .set_directory(&base)
                            .pick_folder();
                        self.picker = Some((path.to_owned(), pointer, base, Box::pin(picker)));
                    }
                }
                _ => {
                    ui.label("Correct the JSON in advanced mode to use this form.");
                }
            }
        }
        if project_form {
            self.layer_request = super::layers::table(ui, project, draft.dirty());
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!draft.undo.is_empty(), egui::Button::new("Undo"))
                .clicked()
            {
                draft.undo();
            }
            if ui
                .add_enabled(!draft.redo.is_empty(), egui::Button::new("Redo"))
                .clicked()
            {
                draft.redo();
            }
            if draft.dirty() {
                ui.weak("Unsaved changes");
            }
        });
    }
}

fn label(key: &str) -> &'static str {
    match key {
        "id" => "ID",
        "name" => "Name",
        "version" => "Version",
        "organization" => "Organization",
        "description" => "Description",
        "author" => "Author",
        "license" => "License",
        "license_file" => "License file",
        "enabled" => "Enabled",
        "include_in_prod" => "Include in production",
        "source_dir" => "Source directory",
        "ui_toolkit" => "UI toolkit",
        "executable" => "Executable",
        "arguments" => "Arguments",
        "build_dependencies" => "Build dependencies",
        "runtime_dependencies" => "Runtime dependencies",
        "unit" => "Systemd units",
        "start" => "Start",
        "qt" => "Qt Core",
        "notifications" => "Notifications",
        "build_system" => "Build system",
        "bundle" => "Bundle",
        "service" => "Service",
        "settings" => "Settings",
        _ => "Value",
    }
}

fn project_fields(ui: &mut egui::Ui, value: &mut Value, focus: &mut Option<String>) {
    focused_field(ui, value, "name", label("name"), true, "name", focus);
    focused_field(
        ui,
        value,
        "version",
        "Project version",
        true,
        "version",
        focus,
    );
    ui.horizontal(|ui| {
        ui.label("Mosaic release");
        ui.label(
            value
                .get("mosaic_version")
                .and_then(Value::as_str)
                .unwrap_or("Unavailable"),
        );
    });
    for key in ["organization", "description", "author", "license"] {
        focused_field(ui, value, key, label(key), true, key, focus);
    }
    for key in ["targets", "layers", "bundles"] {
        super::icons::collapsing(
            ui,
            match key {
                "targets" => "Targets",
                "layers" => "Custom layers",
                _ => "Included bundles",
            },
            |ui| {
                if key == "bundles" {
                    let mut all = value.get(key).is_none_or(Value::is_null);
                    if ui.checkbox(&mut all, "All enabled bundles").changed() {
                        value[key] = if all { Value::Null } else { json!([]) };
                    }
                    if all {
                        return;
                    }
                }
                list_field(ui, value, key);
            },
        );
    }
}

fn manifest_fields(
    ui: &mut egui::Ui,
    value: &mut Value,
    profiles: &mut ProfileInputs,
    project: &ProjectSession,
    navigation: &mut Option<PathBuf>,
    directory: &mut Option<String>,
    focus: &mut Option<String>,
) {
    for field in ["enabled", "include_in_prod"] {
        bool_field(ui, value, field);
    }
    ui.separator();
    if let Some(id) = value.get("id").and_then(Value::as_str) {
        ui.label(format!("Bundle ID ({id})"));
        ui.weak("Use Rename Bundle to change the ID and update references.");
    }
    for field in ["name", "version", "license", "license_file"] {
        focused_field(ui, value, field, label(field), false, field, focus);
    }
    if value.get("app").is_some_and(Value::is_object) {
        egui::CollapsingHeader::new("Application")
            .icon(super::icons::disclosure)
            .open(
                focus
                    .as_deref()
                    .is_some_and(|field| field.starts_with("app."))
                    .then_some(true),
            )
            .show(ui, |ui| {
                if object_fields(ui, &mut value["app"], None, focus) {
                    *directory = Some("/app/source_dir".into());
                }
            });
    }
    if let Some(services) = value.get_mut("services").and_then(Value::as_array_mut) {
        for (index, service) in services.iter_mut().enumerate() {
            let name = service
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("Service")
                .to_owned();
            if service.is_object() {
                ui.push_id(index, |ui| {
                    let prefix = format!("services[{index}].");
                    egui::CollapsingHeader::new(format!("Service ({name})"))
                        .icon(super::icons::disclosure)
                        .open(
                            focus
                                .as_deref()
                                .is_some_and(|field| field.starts_with(&prefix))
                                .then_some(true),
                        )
                        .show(ui, |ui| {
                            if object_fields(ui, service, Some(index), focus) {
                                *directory = Some(format!("/services/{index}/source_dir"));
                            }
                        });
                });
            } else {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    "Invalid service. Correct it in raw JSON.",
                );
            }
        }
    }
    {
        super::icons::collapsing(ui, "Shared services", |ui| {
            let mut refs = value
                .get("service_refs")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let before = refs.clone();
            let mut remove = None;
            for (index, reference) in refs.iter_mut().enumerate() {
                if !reference.is_object() {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        "Invalid reference. Correct it in raw JSON.",
                    );
                    continue;
                }
                ui.push_id(index, |ui| {
                    string_field(ui, reference, "bundle", label("bundle"), false);
                    string_field(ui, reference, "service", label("service"), false);
                    if let Some(bundle) = reference.get("bundle").and_then(Value::as_str)
                        && let Some(owner) = project.bundles.iter().find(|owner| owner.id == bundle)
                        && ui.button("Open owning manifest").clicked()
                    {
                        *navigation = Some(owner.manifest.clone());
                    }
                    if ui.button("Remove reference").clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                refs.remove(index);
            }
            if ui.button("Add reference").clicked() {
                refs.push(json!({"bundle":"", "service":""}));
            }
            if refs != before {
                value["schema_version"] = json!(2);
                value["service_refs"] = Value::Array(refs);
            }
        });
    }
    profile_fields(ui, value, profiles);
}

#[derive(Default)]
pub(super) struct ProfileInputs {
    keys: BTreeMap<String, String>,
    editing: Option<(String, String, String)>,
}

// Profiles are optional in the manifest. Only create them when a setting is added.
pub(super) fn profile_fields(ui: &mut egui::Ui, value: &mut Value, inputs: &mut ProfileInputs) {
    super::icons::collapsing(ui, "Profiles", |ui| {
        for profile in ["dev", "prod"] {
            ui.push_id(profile, |ui| {
                super::icons::collapsing(ui, profile, |ui| {
                    let mut settings = value
                        .get("profiles")
                        .and_then(|profiles| profiles.get(profile))
                        .and_then(|profile| profile.get("settings"))
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    let before = settings.clone();
                    let mut remove = None;
                    let mut begin_edit = None;
                    for (name, setting) in &settings {
                        ui.push_id(name, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(name);
                                ui.label(setting.to_string());
                                if ui.small_button("Edit").clicked() {
                                    begin_edit = Some((
                                        profile.to_owned(),
                                        name.clone(),
                                        setting.to_string(),
                                    ));
                                }
                                if ui.small_button("Remove").clicked() {
                                    remove = Some(name.clone());
                                }
                            });
                        });
                    }
                    if let Some(edit) = begin_edit {
                        inputs.editing = Some(edit);
                    }
                    if let Some(name) = remove {
                        settings.remove(&name);
                        if inputs
                            .editing
                            .as_ref()
                            .is_some_and(|(p, k, _)| p == profile && k == &name)
                        {
                            inputs.editing = None;
                        }
                    }
                    if let Some((editing_profile, name, text)) = &mut inputs.editing
                        && editing_profile == profile
                    {
                        ui.label(format!("JSON value for {name}"));
                        ui.add(
                            egui::TextEdit::multiline(text)
                                .code_editor()
                                .desired_rows(3),
                        );
                        let parsed = serde_json::from_str::<Value>(text);
                        if let Err(error) = &parsed {
                            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                        }
                        let mut close = false;
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(parsed.is_ok(), egui::Button::new("Apply value"))
                                .clicked()
                            {
                                if let Ok(value) = parsed {
                                    settings.insert(name.clone(), value);
                                }
                                close = true;
                            }
                            if ui.button("Cancel value edit").clicked() {
                                close = true;
                            }
                        });
                        if close {
                            inputs.editing = None;
                        }
                    }
                    let key = inputs.keys.entry(profile.into()).or_default();
                    ui.horizontal(|ui| {
                        ui.label("Setting name");
                        form_text_edit(ui, egui::TextEdit::singleline(key));
                        if ui
                            .add_enabled(
                                !key.trim().is_empty() && !settings.contains_key(key.as_str()),
                                egui::Button::new("Add setting"),
                            )
                            .clicked()
                        {
                            settings.insert(std::mem::take(key), json!(""));
                        }
                    });
                    if settings != before {
                        if value.get("profiles").is_none() {
                            value["profiles"] = json!({});
                        }
                        if let Some(profiles) = value["profiles"].as_object_mut() {
                            let entry = profiles.entry(profile).or_insert_with(|| json!({}));
                            if let Some(entry) = entry.as_object_mut() {
                                entry.insert("settings".into(), Value::Object(settings));
                            }
                        }
                    }
                });
            });
        }
    });
}

fn object_fields(
    ui: &mut egui::Ui,
    object: &mut Value,
    service_index: Option<usize>,
    focus: &mut Option<String>,
) -> bool {
    let service = service_index.is_some();
    if !object.is_object() {
        return false;
    }
    let mut pick_directory = false;
    for field in ["source_dir", "executable"] {
        if object.get(field).is_some() {
            let prefix = service_index
                .map_or_else(|| "app".to_owned(), |index| format!("services[{index}]"));
            focused_field(
                ui,
                object,
                field,
                label(field),
                false,
                &format!("{prefix}.{field}"),
                focus,
            );
            if field == "source_dir" && ui.button("Choose Source Directory…").clicked() {
                pick_directory = true;
            }
        }
    }
    if service && let Some(id) = object.get("id").and_then(Value::as_str) {
        ui.label(format!("Service ID ({id})"));
        ui.weak("Use Rename Service to change the ID and update references.");
    }
    for (field, options) in [
        ("ui_toolkit", &["widgets", "quick"][..]),
        ("build_system", &["cmake", "cargo", "python"][..]),
        ("start", &["boot"][..]),
    ] {
        if let Some(current) = object.get(field).and_then(Value::as_str) {
            let mut selected = current.to_owned();
            egui::ComboBox::from_id_salt(field)
                .icon(super::icons::combo_icon)
                .selected_text(&selected)
                .show_ui(ui, |ui| {
                    for option in options {
                        ui.selectable_value(&mut selected, (*option).into(), *option);
                    }
                });
            object[field] = json!(selected);
        }
    }
    for field in ["qt", "notifications"] {
        if service {
            bool_field(ui, object, field);
        }
    }
    for field in ["arguments", "build_dependencies", "runtime_dependencies"] {
        if !service || field != "arguments" {
            super::icons::collapsing(ui, label(field), |ui| list_field(ui, object, field));
        }
    }
    if object.get("unit").is_some() {
        ui.label(label("unit"));
        if object["unit"].is_string() {
            string_field(ui, object, "unit", label("unit"), false);
        } else {
            list_field(ui, object, "unit");
        }
    }
    pick_directory
}

fn relative_directory(base: &Path, selected: &Path) -> Option<String> {
    let relative = selected.strip_prefix(base).ok()?;
    if relative.as_os_str().is_empty() {
        return Some(".".into());
    }
    relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
        .then(|| relative.to_str().map(str::to_owned))
        .flatten()
}

fn validation_field(error: &str) -> Option<String> {
    if error.contains("source_dir") {
        if let Some(start) = error.find("services[")
            && let Some(end) = error[start..].find(']')
        {
            return Some(format!("{}.source_dir", &error[start..=start + end]));
        }
        return Some("app.source_dir".into());
    }
    [
        "name",
        "version",
        "organization",
        "description",
        "author",
        "license",
    ]
    .into_iter()
    .find(|field| error.contains(field))
    .map(str::to_owned)
}

fn focused_field(
    ui: &mut egui::Ui,
    object: &mut Value,
    key: &str,
    caption: &str,
    optional: bool,
    field: &str,
    focus: &mut Option<String>,
) {
    let response = string_field(ui, object, key, caption, optional);
    if focus.as_deref() == Some(field) {
        response.request_focus();
        response.scroll_to_me(Some(egui::Align::Center));
        *focus = None;
    }
}

fn string_field(
    ui: &mut egui::Ui,
    object: &mut Value,
    key: &str,
    caption: &str,
    optional: bool,
) -> egui::Response {
    let mut text = object
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    ui.horizontal(|ui| {
        ui.label(caption);
        let response = form_text_edit(ui, egui::TextEdit::singleline(&mut text));
        if response.changed() {
            object[key] = if optional && text.is_empty() {
                Value::Null
            } else {
                json!(text)
            };
        }
        response
    })
    .inner
}

pub(super) fn form_text_edit(ui: &mut egui::Ui, edit: egui::TextEdit<'_>) -> egui::Response {
    let style = ui.style().clone();
    let (fill, border) = if style.visuals.dark_mode {
        (40, 116)
    } else {
        (248, 135)
    };
    let stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_gray(border));
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_stroke = stroke;
    widgets.hovered.bg_stroke = stroke;
    widgets.active.bg_stroke = stroke;
    let response = ui.add(edit.background_color(egui::Color32::from_gray(fill)));
    ui.set_style(style);
    response
}

#[derive(Default)]
pub(super) struct DialogForm {
    initial_focus_set: bool,
}

impl DialogForm {
    pub(super) fn text_edit(
        &mut self,
        ui: &mut egui::Ui,
        edit: egui::TextEdit<'_>,
    ) -> egui::Response {
        let response = form_text_edit(ui, edit);
        // Egui disables an area's contents during its initial sizing pass.
        if !self.initial_focus_set
            && (response.enabled() || ui.is_sizing_pass())
            && response.sense.is_focusable()
        {
            response.request_focus();
            self.initial_focus_set = true;
        }
        response
    }
}

fn bool_field(ui: &mut egui::Ui, object: &mut Value, key: &str) {
    let mut checked = object.get(key).and_then(Value::as_bool).unwrap_or(false);
    if ui.checkbox(&mut checked, label(key)).changed() {
        object[key] = json!(checked);
    }
}

fn list_field(ui: &mut egui::Ui, object: &mut Value, key: &str) {
    let mut items = object
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let before = items.clone();
    let mut remove = None;
    for (index, item) in items.iter_mut().enumerate() {
        let mut text = item.as_str().unwrap_or_default().to_owned();
        ui.push_id(index, |ui| {
            ui.horizontal(|ui| {
                if form_text_edit(ui, egui::TextEdit::singleline(&mut text)).changed() {
                    *item = json!(text);
                }
                if ui.small_button("Remove").clicked() {
                    remove = Some(index);
                }
            })
        });
    }
    if let Some(index) = remove {
        items.remove(index);
    }
    if ui.button("Add item").clicked() {
        items.push(json!(""));
    }
    if items != before {
        object[key] = Value::Array(items);
    }
}

#[cfg(test)]
impl Forms {
    pub(super) fn edit_for_test(&mut self, path: &Path, text: String) {
        self.drafts.get_mut(path).expect("open form").edit(text);
    }
}

#[cfg(test)]
mod directory_tests {
    use super::*;

    #[test]
    fn validation_errors_identify_fields() {
        assert_eq!(
            validation_field("manifest.app.source_dir: missing"),
            Some("app.source_dir".into())
        );
        assert_eq!(
            validation_field("manifest.services[2].source_dir: missing"),
            Some("services[2].source_dir".into())
        );
        assert_eq!(
            validation_field("invalid project version"),
            Some("version".into())
        );
        assert_eq!(
            validation_field("name must not be empty"),
            Some("name".into())
        );
    }

    #[test]
    fn source_directory_must_be_inside_the_bundle() {
        let base = Path::new("/project/apps/demo");
        assert_eq!(relative_directory(base, base), Some(".".into()));
        assert_eq!(
            relative_directory(base, &base.join("services/worker")),
            Some("services/worker".into())
        );
        assert_eq!(
            relative_directory(base, Path::new("/project/apps/other")),
            None
        );
        assert_eq!(relative_directory(base, &base.join("../other")), None);
    }
}
