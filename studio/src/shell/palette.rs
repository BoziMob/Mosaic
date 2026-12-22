use super::{paint_icon, shortcut_label};
use eframe::egui::{self, Vec2};
use studio_core::{Command, Core};

#[derive(Default)]
pub(super) struct Palette {
    query: String,
    selected: usize,
    focused: bool,
}

impl Palette {
    pub(super) fn show(&mut self, ctx: &egui::Context, core: &Core) -> (bool, Option<Command>) {
        let mut close = false;
        let mut command = None;
        egui::Modal::new(egui::Id::new("command-palette")).show(ctx, |ui| {
            ui.set_width(360.0_f32.min(ctx.content_rect().width() - 32.0).max(120.0));
            ui.heading("Command Palette");
            let search_id = egui::Id::new("command-palette-search");
            let search_focused = ctx.memory(|memory| memory.has_focus(search_id));
            let (up, down, enter, escape) = ctx.input_mut(|i| {
                (
                    search_focused && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                    search_focused && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                    search_focused && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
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
                    if core.availability(candidate).is_enabled() {
                        command = Some(candidate);
                        close = true;
                    }
                }
            }
            close |= escape;
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    if commands.is_empty() {
                        ui.weak("No matching commands");
                    }
                    for (index, candidate) in commands.iter().copied().enumerate() {
                        let availability = core.availability(candidate);
                        let mut label = format!("    {}", candidate.title());
                        if let Some(shortcut) = shortcut_label(ui.ctx(), candidate) {
                            label.push_str(&format!("    {shortcut}"));
                        }
                        let response = ui.add_enabled(
                            availability.is_enabled(),
                            egui::Button::new(label)
                                .selected(index == self.selected)
                                .min_size(Vec2::new(ui.available_width(), 24.0)),
                        );
                        let center =
                            egui::pos2(response.rect.left() + 11.0, response.rect.center().y);
                        paint_icon(
                            ui,
                            egui::Rect::from_center_size(center, Vec2::splat(15.0)),
                            candidate,
                            ui.visuals().text_color(),
                        );
                        if index == self.selected && (up || down) {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                        let response = match availability {
                            studio_core::Availability::Disabled(reason) => {
                                response.on_disabled_hover_text(reason)
                            }
                            _ => response,
                        };
                        if response.clicked() {
                            command = Some(candidate);
                            close = true;
                        }
                    }
                });
            ui.weak("Use arrow keys to select and Enter to run.");
        });
        (close, command)
    }
}
