use eframe::egui::{
    self, Color32, FontId, Pos2, Rect, Stroke, Vec2,
    text::{LayoutJob, TextFormat},
};
use studio_core::terminal::{Cell, Color, CursorShape, Screen, Size};

const INSET: f32 = 5.0;
const SCROLLBAR_WIDTH: f32 = 4.0;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Point {
    row: usize,
    column: usize,
}

impl Point {
    pub(super) fn new(row: usize, column: usize) -> Self {
        Self { row, column }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Selection {
    pub(super) anchor: Point,
    pub(super) end: Point,
}

impl Selection {
    fn bounds(self) -> (Point, Point) {
        (self.anchor.min(self.end), self.anchor.max(self.end))
    }

    fn contains(self, point: Point) -> bool {
        let (start, end) = self.bounds();
        start <= point && point < end
    }

    pub(super) fn text(self, screen: &Screen) -> String {
        let (start, end) = self.bounds();
        let mut text = String::new();
        for (index, row) in screen
            .rows
            .iter()
            .enumerate()
            .take(end.row.saturating_add(1))
            .skip(start.row)
        {
            let from = if index == start.row { start.column } else { 0 };
            let to = if index == end.row {
                end.column.min(row.cells.len())
            } else {
                row.cells.len()
            };
            let mut line = String::new();
            for cell in row.cells.iter().take(to).skip(from) {
                if !cell.spacer {
                    if cell.text.is_empty() || cell.hidden {
                        line.push(' ');
                    } else {
                        line.push_str(&cell.text);
                    }
                }
            }
            if index < end.row && !row.wrapped {
                text.push_str(line.trim_end_matches(' '));
                text.push('\n');
            } else {
                text.push_str(&line);
            }
        }
        text
    }
}

pub(super) struct Grid {
    rect: Rect,
    origin: Pos2,
    font: FontId,
    pub(super) cell_size: Vec2,
    pub(super) size: Size,
}

impl Grid {
    pub(super) fn new(ui: &egui::Ui, rect: Rect) -> Self {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let cell_size = ui.fonts_mut(|fonts| {
            egui::vec2(
                fonts.glyph_width(&font, 'M').max(1.0),
                fonts.row_height(&font).max(1.0),
            )
        });
        let available = rect.size() - egui::vec2(INSET * 2.0 + SCROLLBAR_WIDTH, INSET * 2.0);
        let size = Size {
            rows: ((available.y / cell_size.y) as u16).max(1),
            columns: ((available.x / cell_size.x) as u16).max(2),
        };
        Self {
            rect,
            origin: rect.min + Vec2::splat(INSET),
            font,
            cell_size,
            size,
        }
    }

    pub(super) fn cell_rect(&self, point: Point) -> Rect {
        let offset = egui::vec2(point.column as f32, point.row as f32) * self.cell_size;
        Rect::from_min_size(self.origin + offset, self.cell_size)
    }

    pub(super) fn point(&self, screen: &Screen, pos: Pos2) -> Point {
        let offset = (pos - self.origin) / self.cell_size;
        let row = (offset.y as usize).min(screen.rows.len().saturating_sub(1));
        let mut column = (offset.x.round() as usize).min(usize::from(self.size.columns));
        if let Some(cells) = screen.rows.get(row).map(|row| &row.cells)
            && cells.get(column).is_some_and(|cell| cell.spacer)
        {
            column = if offset.x < column as f32 {
                column.saturating_sub(1)
            } else {
                column + 1
            };
        }
        Point::new(row, column)
    }

    pub(super) fn paint(
        &self,
        ui: &egui::Ui,
        screen: &Screen,
        selection: Option<Selection>,
        running: bool,
        focused: bool,
    ) {
        let palette = Palette::new(ui.visuals());
        let painter = ui.painter().with_clip_rect(self.rect);
        painter.rect_filled(self.rect, 0.0, palette.background);
        let cursor = screen
            .cursor
            .as_ref()
            .filter(|_| running && screen.offset == 0);
        let cursor_point = cursor.map(|cursor| Point::new(cursor.row, cursor.column));
        let cursor_color = palette.resolve(screen.cursor_color, palette.foreground, false);
        let mut glyphs = Vec::with_capacity(usize::from(self.size.columns));
        for (row_index, row) in screen
            .rows
            .iter()
            .take(usize::from(self.size.rows))
            .enumerate()
        {
            for (column, cell) in row
                .cells
                .iter()
                .take(usize::from(self.size.columns))
                .enumerate()
            {
                let point = Point::new(row_index, column);
                let selected = selection.is_some_and(|selection| selection.contains(point));
                let block_cursor = cursor_point == Some(point)
                    && focused
                    && cursor.is_some_and(|cursor| matches!(cursor.shape, CursorShape::Block));
                let (mut foreground, mut background) = palette.cell_colors(cell);
                if selected {
                    background = background.lerp_to_gamma(palette.selection, 0.65);
                }
                if block_cursor {
                    (foreground, background) = (palette.background, cursor_color);
                }
                let rect = self.cell_rect(point);
                if background != palette.background {
                    painter.rect_filled(rect, 0.0, background);
                }
                if cell.spacer || cell.hidden {
                    continue;
                }
                let text_rect = if cell.wide {
                    rect.with_max_x(rect.max.x + self.cell_size.x)
                } else {
                    rect
                };
                glyphs.push((text_rect, cell, foreground));
            }
            for (rect, cell, foreground) in glyphs.drain(..) {
                self.paint_cell(&painter, rect, cell, foreground);
            }
        }
        if let Some((cursor, point)) = cursor.zip(cursor_point) {
            let rect = self.cell_rect(point);
            if !focused {
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(1.0_f32, cursor_color),
                    egui::StrokeKind::Inside,
                );
            } else {
                let mark = match cursor.shape {
                    CursorShape::Block => None,
                    CursorShape::Underline => Some(rect.with_min_y(rect.max.y - 2.0)),
                    CursorShape::Beam => Some(rect.with_max_x(rect.min.x + 2.0)),
                };
                if let Some(mark) = mark {
                    painter.rect_filled(mark, 0.0, cursor_color);
                }
            }
        }
        if screen.scrollback > 0 {
            let rows = screen.rows.len() as f32;
            let total = rows + screen.scrollback as f32;
            let height = self.rect.height();
            let thumb_height = (height * rows / total).max(14.0).min(height);
            let remaining = screen.scrollback.saturating_sub(screen.offset) as f32;
            let top =
                self.rect.min.y + (height - thumb_height) * remaining / screen.scrollback as f32;
            let origin = egui::pos2(self.rect.max.x - SCROLLBAR_WIDTH, top);
            let thumb = Rect::from_min_size(origin, egui::vec2(SCROLLBAR_WIDTH, thumb_height));
            painter.rect_filled(thumb, 2.0, ui.visuals().widgets.inactive.fg_stroke.color);
        }
    }

    fn paint_cell(&self, painter: &egui::Painter, rect: Rect, cell: &Cell, color: Color32) {
        if !cell.text.is_empty() {
            let format = TextFormat {
                font_id: self.font.clone(),
                color,
                italics: cell.italic,
                ..Default::default()
            };
            let job = LayoutJob::single_section(cell.text.clone(), format);
            let galley = painter.layout_job(job);
            let painter = painter.with_clip_rect(rect);
            if cell.bold {
                painter.galley(rect.min + egui::vec2(0.45, 0.0), galley.clone(), color);
            }
            painter.galley(rect.min, galley, color);
        }
        let stroke = Stroke::new(1.0_f32, color);
        if cell.underline {
            painter.hline(rect.x_range(), rect.max.y - 1.0, stroke);
        }
        if cell.strikethrough {
            painter.hline(rect.x_range(), rect.center().y, stroke);
        }
    }
}

struct Palette {
    foreground: Color32,
    background: Color32,
    selection: Color32,
    dark: bool,
}

impl Palette {
    fn new(visuals: &egui::Visuals) -> Self {
        Self {
            foreground: visuals.text_color(),
            background: visuals.extreme_bg_color,
            selection: visuals.selection.bg_fill,
            dark: visuals.dark_mode,
        }
    }

    fn resolve(&self, color: Color, default: Color32, foreground: bool) -> Color32 {
        const DARK_ANSI: [u32; 16] = [
            0x232323, 0xe46c6a, 0x79bb77, 0xd8b566, 0x779ee2, 0xc28bd1, 0x66b9c4, 0xd5d5d5,
            0x787878, 0xff908c, 0x9ddb92, 0xf3d785, 0xa2bcff, 0xe1aae8, 0x8adce5, 0xffffff,
        ];
        const LIGHT_ANSI: [u32; 16] = [
            0x1d1d1d, 0xb92936, 0x2f701f, 0x795900, 0x2355ad, 0x843a9d, 0x08717f, 0x555555,
            0x696969, 0xd82639, 0x34851d, 0x906b08, 0x315fca, 0xa03db4, 0x007c8e, 0x474747,
        ];
        match color {
            Color::Default => default,
            Color::Indexed(index) if index < 16 => {
                let palette = if foreground && !self.dark {
                    LIGHT_ANSI
                } else {
                    DARK_ANSI
                };
                let color = palette[usize::from(index)];
                Color32::from_rgb((color >> 16) as u8, (color >> 8) as u8, color as u8)
            }
            Color::Indexed(index) => {
                let (r, g, b) = Color::indexed_rgb(index);
                Color32::from_rgb(r, g, b)
            }
            Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        }
    }

    fn cell_colors(&self, cell: &Cell) -> (Color32, Color32) {
        let foreground = if cell.inverse {
            cell.background
        } else {
            cell.foreground
        };
        let background = if cell.inverse {
            cell.foreground
        } else {
            cell.background
        };
        let default_foreground = if cell.inverse {
            self.background
        } else {
            self.foreground
        };
        let default_background = if cell.inverse {
            self.foreground
        } else {
            self.background
        };
        let mut foreground = self.resolve(foreground, default_foreground, true);
        let background = self.resolve(background, default_background, false);
        if cell.dim {
            foreground = foreground.lerp_to_gamma(background, 0.45);
        }
        (foreground, background)
    }
}
