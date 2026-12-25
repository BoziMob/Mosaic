use super::super::{Studio, keybindings};
use eframe::egui;
use keybindings::Target;
use std::collections::BTreeMap;
use studio_core::{Core, Shortcut};

#[derive(Default)]
pub(super) struct Editor {
    dialog: Option<Dialog>,
    error: Option<String>,
}

enum Dialog {
    Bind {
        target: Target,
        index: Option<usize>,
        candidate: Option<Shortcut>,
        error: Option<String>,
        recording: bool,
    },
    ResetAll,
}

impl Editor {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        core: &mut Core,
        query: &str,
        writable: bool,
    ) -> bool {
        let overrides = &core.state().shortcut_overrides;
        let rows: Vec<_> = Target::all()
            .filter_map(|target| {
                let bindings = keybindings::bindings(overrides, target);
                let labels = bindings
                    .iter()
                    .map(|binding| keybindings::format(ui.ctx(), binding))
                    .collect::<Vec<_>>()
                    .join(" ");
                let keywords = format!(
                    "keyboard shortcuts keybindings key bindings assignments edit {} {labels}",
                    target.title()
                )
                .to_lowercase();
                query
                    .split_whitespace()
                    .all(|word| keywords.contains(word))
                    .then_some((target, bindings))
            })
            .collect();
        if rows.is_empty() {
            return false;
        }
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                if ui
                    .add_enabled(writable, egui::Button::new("Reset All Shortcuts"))
                    .clicked()
                {
                    self.dialog = Some(Dialog::ResetAll);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new("Keyboard Shortcuts").heading())
                            .wrap(),
                    );
                });
            },
        );
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.separator();
        let mut reset = None;
        let mut remove = None;
        for (target, bindings) in rows {
            ui.push_id(target.id(), |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let conflicts = overrides.contains_key(target.id()) && {
                            let mut defaults = overrides.clone();
                            defaults.remove(target.id());
                            keybindings::bindings(&defaults, target)
                                .iter()
                                .any(|binding| conflict(&defaults, target, None, binding).is_some())
                        };
                        if ui
                            .add_enabled(
                                writable && overrides.contains_key(target.id()) && !conflicts,
                                egui::Button::new("Reset"),
                            )
                            .on_disabled_hover_text(if conflicts {
                                "A default shortcut is assigned elsewhere"
                            } else {
                                "Uses the default shortcuts"
                            })
                            .clicked()
                        {
                            reset = Some(target);
                        }
                        if ui.add_enabled(writable, egui::Button::new("Add")).clicked() {
                            self.dialog = Some(Dialog::Bind {
                                target,
                                index: None,
                                candidate: None,
                                error: None,
                                recording: true,
                            });
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(target.title()).strong())
                                    .wrap(),
                            );
                        });
                    },
                );
                if bindings.is_empty() {
                    ui.weak("Unassigned");
                }
                for (index, binding) in bindings.iter().enumerate() {
                    ui.push_id(index, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.monospace(keybindings::format(ui.ctx(), binding));
                            if ui
                                .add_enabled(writable, egui::Button::new("Edit"))
                                .clicked()
                            {
                                self.dialog = Some(Dialog::Bind {
                                    target,
                                    index: Some(index),
                                    candidate: Some(binding.clone()),
                                    error: None,
                                    recording: true,
                                });
                            }
                            if ui
                                .add_enabled(writable, egui::Button::new("Remove"))
                                .clicked()
                            {
                                remove = Some((target, index));
                            }
                        });
                    });
                }
            });
            ui.separator();
        }
        if let Some(target) = reset {
            let mut updated = overrides.clone();
            updated.remove(target.id());
            self.save(core, updated);
        } else if let Some((target, index)) = remove {
            let mut updated = overrides.clone();
            let mut bindings = keybindings::bindings(&updated, target);
            bindings.remove(index);
            updated.insert(target.id().to_owned(), bindings);
            self.save(core, updated);
        }
        ui.add_space(10.0);
        true
    }

    fn save(&mut self, core: &mut Core, overrides: BTreeMap<String, Vec<Shortcut>>) -> bool {
        match core.set_shortcut_overrides(overrides) {
            Ok(()) => {
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    fn dialog(&mut self, ctx: &egui::Context, core: &mut Core) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut close = false;
        match &mut dialog {
            Dialog::ResetAll => {
                let modal = egui::Modal::new(egui::Id::new("reset-shortcuts")).show(ctx, |ui| {
                    ui.heading("Reset All Shortcuts");
                    ui.label("Restore the default keyboard shortcuts?");
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                        if ui
                            .add_enabled(!core.state().busy, egui::Button::new("Reset All"))
                            .clicked()
                        {
                            close = self.save(core, BTreeMap::new());
                        }
                    });
                });
                close |= modal.should_close();
            }
            Dialog::Bind {
                target,
                index,
                candidate,
                error,
                recording,
            } => {
                // Consume captured input before the underlying Settings search field sees it.
                let mut focus_save = false;
                let key = recording
                    .then(|| {
                        ctx.input_mut(|input| {
                            let mut key = None;
                            input.events.retain(|event| match event {
                                egui::Event::Key {
                                    key: pressed,
                                    pressed: true,
                                    repeat: false,
                                    modifiers,
                                    ..
                                } => {
                                    key.get_or_insert((*pressed, *modifiers));
                                    false
                                }
                                egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) => {
                                    *error = Some("Clipboard shortcuts are reserved.".into());
                                    false
                                }
                                egui::Event::Key { .. } | egui::Event::Text(_) => false,
                                _ => true,
                            });
                            key
                        })
                    })
                    .flatten();
                if let Some((key, modifiers)) = key {
                    if key == egui::Key::Tab {
                        ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                    }
                    if key == egui::Key::Escape && modifiers == egui::Modifiers::NONE {
                        close = true;
                    } else {
                        match keybindings::capture(key, modifiers) {
                            Ok(binding) => {
                                *candidate = Some(binding);
                                *error = None;
                                *recording = false;
                                focus_save = true;
                            }
                            Err(message) => *error = Some(message.to_owned()),
                        }
                    }
                }
                let overrides = &core.state().shortcut_overrides;
                let owner = candidate
                    .as_ref()
                    .and_then(|binding| conflict(overrides, *target, *index, binding));
                let mut save = false;
                let modal = egui::Modal::new(egui::Id::new("record-shortcut")).show(ctx, |ui| {
                    ui.heading("Assign Keyboard Shortcut");
                    ui.label(target.title());
                    if *recording {
                        ui.label("Press the key combination to assign. Escape cancels.");
                    } else {
                        ui.label("Review the shortcut before saving.");
                    }
                    if let Some(binding) = candidate.as_ref() {
                        ui.monospace(keybindings::format(ctx, binding));
                    } else {
                        ui.weak("Waiting for a key combination");
                    }
                    if let Some(owner) = owner {
                        ui.label(format!("Already assigned to {}", owner.title()));
                        ui.label("Reassigning removes it from the current command.");
                    }
                    if let Some(message) = error.as_ref() {
                        ui.colored_label(ui.visuals().error_fg_color, message);
                    }
                    if let Some(message) = &self.error {
                        ui.colored_label(ui.visuals().error_fg_color, message);
                    }
                    if !*recording && ui.button("Record Again").clicked() {
                        *recording = true;
                        *error = None;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                        let save_button = ui.add_enabled(
                            !*recording
                                && candidate.is_some()
                                && error.is_none()
                                && !core.state().busy,
                            egui::Button::new(if owner.is_some() { "Reassign" } else { "Save" }),
                        );
                        if focus_save {
                            save_button.request_focus();
                        }
                        save = save_button.clicked();
                    });
                });
                close |= modal.should_close();
                if save && let Some(binding) = candidate.clone() {
                    let mut updated = overrides.clone();
                    for other in Target::all() {
                        let mut bindings = keybindings::bindings(&updated, other);
                        let original = bindings.clone();
                        if other == *target
                            && let Some(index) = *index
                            && index < bindings.len()
                        {
                            bindings.remove(index);
                        }
                        bindings.retain(|existing| !keybindings::same_binding(existing, &binding));
                        if other == *target {
                            let position = index.unwrap_or(bindings.len()).min(bindings.len());
                            bindings.insert(position, binding.clone());
                        }
                        if bindings != original {
                            updated.insert(other.id().to_owned(), bindings);
                        }
                    }
                    close = self.save(core, updated);
                }
            }
        }
        if !close {
            self.dialog = Some(dialog);
        }
    }
}

fn conflict(
    overrides: &BTreeMap<String, Vec<Shortcut>>,
    target: Target,
    index: Option<usize>,
    binding: &Shortcut,
) -> Option<Target> {
    Target::all().find(|other| {
        keybindings::bindings(overrides, *other)
            .iter()
            .enumerate()
            .any(|(position, existing)| {
                !(*other == target && Some(position) == index)
                    && keybindings::same_binding(existing, binding)
            })
    })
}

impl Studio {
    pub(in super::super) fn shortcut_recording(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.shortcuts.dialog.is_some())
    }

    pub(in super::super) fn shortcut_dialog(&mut self, ctx: &egui::Context) {
        if let Some(settings) = &mut self.settings {
            settings.shortcuts.dialog(ctx, &mut self.core);
        }
    }
}
