mod grid;
mod input;

use eframe::egui::{self, Id, PointerButton, Rect, Sense, Vec2};
use studio_core::terminal::{Session, Size, Status};

use grid::{Grid, Point, Selection};

#[derive(Default)]
pub(in crate::shell) struct View {
    selection: Option<Selection>,
    scroll: usize,
    scrollback: usize,
    wheel_rows: f32,
    size: Option<Size>,
    focus_on_start: bool,
}

impl View {
    pub(in crate::shell) fn focus_on_start(&mut self) {
        self.focus_on_start = true;
    }

    pub(super) fn id(id: &str) -> Id {
        Id::new(("terminal-screen", id))
    }

    pub(super) fn available_size(ui: &egui::Ui) -> Size {
        Grid::new(ui, ui.available_rect_before_wrap()).size
    }

    pub(in crate::shell) fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        session: &Session,
    ) -> Option<Result<(), String>> {
        let running = matches!(session.status(), Status::Running);
        let (_, rect) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
        let grid = Grid::new(ui, rect);
        if running && self.size != Some(grid.size) {
            self.size = Some(grid.size);
            self.selection = None;
            session.resize(grid.size);
        }

        let screen_id = Self::id(id);
        let response = ui
            .interact(rect, screen_id, Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Text);
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Terminal"));

        if (running && std::mem::take(&mut self.focus_on_start))
            || response.clicked_by(PointerButton::Primary)
            || response.drag_started_by(PointerButton::Primary)
        {
            response.request_focus();
        }

        if response.has_focus() && running {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    screen_id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
        }

        let mut screen = session.screen(self.scroll);
        let mut desired_scroll = self.scroll;
        if desired_scroll > 0 {
            desired_scroll =
                desired_scroll.saturating_add(screen.scrollback.saturating_sub(self.scrollback));
        }
        self.scrollback = screen.scrollback;
        let wheel = if response.hovered() {
            ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y))
        } else {
            0.0
        };
        self.wheel_rows += wheel / grid.cell_size.y;
        let delta = self.wheel_rows as isize;
        self.wheel_rows -= delta as f32;
        if response.has_focus() && !screen.alternate_screen {
            let page = (grid.size.rows as isize - 1).max(1);
            let page_delta = input::scroll_page(ui, page);
            desired_scroll = desired_scroll.saturating_add_signed(page_delta);
        }
        desired_scroll = desired_scroll
            .saturating_add_signed(delta)
            .min(screen.scrollback);
        if screen.alternate_screen {
            desired_scroll = 0;
        }
        if desired_scroll != screen.offset {
            screen = session.screen(desired_scroll);
        }
        if self.scroll != screen.offset || (screen.offset > 0 && desired_scroll != self.scroll) {
            self.selection = None;
        }
        self.scroll = screen.offset;

        if response.clicked_by(PointerButton::Primary) {
            self.selection = None;
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = ui.input(|state| state.pointer.press_origin())
        {
            let anchor = grid.point(&screen, origin);
            self.selection = Some(Selection {
                anchor,
                end: anchor,
            });
        }
        if (response.dragged_by(PointerButton::Primary)
            || response.drag_stopped_by(PointerButton::Primary))
            && let Some(selection) = &mut self.selection
            && let Some(pos) = response.interact_pointer_pos()
        {
            selection.end = grid.point(&screen, pos);
        }

        let selected = self.selection.filter(|s| s.anchor != s.end);
        response.context_menu(|ui| {
            if ui
                .add_enabled(selected.is_some(), egui::Button::new("Copy"))
                .clicked()
            {
                if let Some(selection) = selected {
                    ui.ctx().copy_text(selection.text(&screen));
                }
                ui.close();
            }
            if ui
                .add_enabled(running, egui::Button::new("Paste"))
                .clicked()
            {
                response.request_focus();
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ui.close();
            }
        });

        let mut send_result = None;
        if response.has_focus() && !response.context_menu_opened() {
            for action in input::actions(ui, running) {
                match action {
                    input::Action::Copy => {
                        if let Some(selection) = selected {
                            ui.ctx().copy_text(selection.text(&screen));
                        }
                    }
                    input::Action::RequestPaste => {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                    input::Action::Send(input) => {
                        self.selection = None;
                        if self.scroll > 0 {
                            self.scroll = 0;
                            screen = session.screen(0);
                        }
                        let result = session.send(input).map_err(|error| error.to_string());
                        let failed = result.is_err();
                        send_result = Some(result);
                        if failed {
                            break;
                        }
                    }
                }
            }
        }

        if let Some(cursor) = screen.cursor.as_ref()
            && screen.offset == 0
            && running
            && response.has_focus()
        {
            let cell = grid.cell_rect(Point::new(cursor.row, cursor.column));
            let cursor_rect = Rect::from_min_size(cell.min, egui::vec2(1.0, cell.height()));
            ui.output_mut(|out| out.ime = Some(egui::output::IMEOutput { rect, cursor_rect }));
        }

        grid.paint(ui, &screen, self.selection, running, response.has_focus());
        send_result
    }
}
