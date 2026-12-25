use super::command_row;
use eframe::egui::{self, Vec2};
use studio_core::{Availability, Command};

#[derive(Default)]
pub(super) struct Palette {
    query: String,
    selected: usize,
    focused: bool,
}

impl Palette {
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        availability: impl Fn(Command) -> Availability,
        shortcut_label: impl Fn(Command) -> Option<String>,
    ) -> (bool, Option<Command>) {
        let mut close = false;
        let mut command = None;
        let modal = egui::Modal::new(egui::Id::new("command-palette"))
            .frame(
                egui::Frame::popup(&ctx.style())
                    .inner_margin(8)
                    .stroke(egui::Stroke::NONE),
            )
            .show(ctx, |ui| {
                ui.set_width(320.0_f32.min(ctx.content_rect().width() - 24.0).max(120.0));
                ui.spacing_mut().button_padding = egui::vec2(7.0, 2.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(egui::RichText::new("Command Palette").size(15.0).strong());
                let search_id = egui::Id::new("command-palette-search");
                let search_focused = ctx.memory(|memory| memory.has_focus(search_id));
                let (up, down, enter) = ctx.input_mut(|i| {
                    (
                        search_focused && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                        search_focused
                            && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                        search_focused && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                    )
                });
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .id(search_id)
                        .hint_text("Search commands")
                        .desired_width(f32::INFINITY),
                );
                if !self.focused {
                    response.request_focus();
                    self.focused = true;
                }
                if response.changed() {
                    self.selected = 0;
                }
                let query = self.query.trim().to_lowercase();
                let commands: Vec<_> = Command::ALL
                    .into_iter()
                    .filter(|c| {
                        *c != Command::CommandPalette && c.title().to_lowercase().contains(&query)
                    })
                    .collect();
                self.selected = self.selected.min(commands.len().saturating_sub(1));
                if !commands.is_empty() {
                    if up {
                        self.selected = (self.selected + commands.len() - 1) % commands.len();
                    }
                    if down {
                        self.selected = (self.selected + 1) % commands.len();
                    }
                    if enter {
                        let candidate = commands[self.selected];
                        if availability(candidate).is_enabled() {
                            command = Some(candidate);
                            close = true;
                        }
                    }
                }
                ui.add_space(2.0);
                egui::ScrollArea::vertical()
                    .max_height(220.0_f32.min(ctx.content_rect().height() * 0.5))
                    .show(ui, |ui| {
                        if commands.is_empty() {
                            ui.weak("No matching commands");
                        }
                        for (index, candidate) in commands.iter().copied().enumerate() {
                            let availability = availability(candidate);
                            let label = egui::RichText::new(candidate.title()).size(12.0);
                            let selected = index == self.selected;
                            let fill = if ui.visuals().dark_mode {
                                egui::Color32::from_gray(65)
                            } else {
                                egui::Color32::from_gray(215)
                            };
                            let shortcut = shortcut_label(candidate).unwrap_or_default();
                            let width = ui.available_width();
                            let response =
                                command_row(ui, candidate, availability, label, |button| {
                                    button
                                        .fill(fill)
                                        .stroke(egui::Stroke::NONE)
                                        .selected(selected)
                                        .frame_when_inactive(selected)
                                        .shortcut_text(egui::RichText::new(shortcut).size(11.0))
                                        .min_size(Vec2::new(width, 22.0))
                                });
                            if index == self.selected && (up || down) {
                                response.scroll_to_me(Some(egui::Align::Center));
                            }
                            if response.clicked() {
                                command = Some(candidate);
                                close = true;
                            }
                        }
                    });
            });
        close |= modal.should_close();
        (close, command)
    }
}
