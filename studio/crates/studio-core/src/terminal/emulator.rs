use super::{BUFFER_LIMIT, Size};
use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::Dimensions,
    index::{Column, Line},
    term::{Config, Osc52, TermMode, cell::Flags, color::Colors},
    vte::ansi::{self, NamedColor, Processor, Rgb},
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

const HISTORY_ROWS: usize = 2_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Color {
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    /// Resolve an indexed color using the standard xterm palette.
    pub fn indexed_rgb(index: u8) -> (u8, u8, u8) {
        const ANSI: [(u8, u8, u8); 16] = [
            (0, 0, 0),
            (205, 0, 0),
            (0, 205, 0),
            (205, 205, 0),
            (0, 0, 238),
            (205, 0, 205),
            (0, 205, 205),
            (229, 229, 229),
            (127, 127, 127),
            (255, 0, 0),
            (0, 255, 0),
            (255, 255, 0),
            (92, 92, 255),
            (255, 0, 255),
            (0, 255, 255),
            (255, 255, 255),
        ];
        const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];
        match index {
            0..=15 => ANSI[usize::from(index)],
            16..=231 => {
                let index = usize::from(index - 16);
                (CUBE[index / 36], CUBE[index / 6 % 6], CUBE[index % 6])
            }
            _ => {
                let gray = 8 + (index - 232) * 10;
                (gray, gray, gray)
            }
        }
    }
}

pub struct Cell {
    pub text: String,
    pub foreground: Color,
    pub background: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
    pub dim: bool,
    pub hidden: bool,
    pub strikethrough: bool,
    pub wide: bool,
    pub spacer: bool,
}

pub struct Row {
    pub cells: Vec<Cell>,
    pub wrapped: bool,
}

pub struct Screen {
    pub rows: Vec<Row>,
    pub cursor: Option<Cursor>,
    pub cursor_color: Color,
    /// Number of available rows above the live screen.
    pub scrollback: usize,
    /// Actual requested distance from the live screen, clamped to scrollback.
    pub offset: usize,
    pub alternate_screen: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
}

pub struct Cursor {
    pub row: usize,
    pub column: usize,
    pub shape: CursorShape,
}

pub(super) struct Emulator {
    term: Term<Responses>,
    parser: Processor,
    responses: Responses,
}

impl Emulator {
    pub(super) fn new(size: Size) -> Self {
        let config = Config {
            scrolling_history: HISTORY_ROWS,
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        let responses = Responses::default();
        Self {
            term: Term::new(config, &size, responses.clone()),
            parser: Processor::new(),
            responses,
        }
    }

    pub(super) fn advance(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    pub(super) fn resize(&mut self, size: Size) {
        self.term.resize(size);
    }

    pub(super) fn flush_sync(&mut self, exiting: bool) -> bool {
        if self
            .parser
            .sync_timeout()
            .sync_timeout()
            .is_some_and(|deadline| exiting || deadline <= Instant::now())
        {
            self.parser.stop_sync(&mut self.term);
            true
        } else {
            false
        }
    }

    pub(super) fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    pub(super) fn append_responses(&self, size: Size, output: &mut Vec<u8>) {
        for event in self.responses.0.lock().unwrap().drain(..) {
            let message = match event {
                Event::PtyWrite(message) => message,
                Event::TextAreaSizeRequest(format) => format(WindowSize {
                    num_lines: size.rows,
                    num_cols: size.columns,
                    cell_width: 0,
                    cell_height: 0,
                }),
                Event::ColorRequest(index, format) => {
                    format(query_color(self.term.colors(), index))
                }
                _ => continue,
            };
            if output.len() + message.len() <= BUFFER_LIMIT {
                output.extend(message.into_bytes());
            }
        }
    }

    pub(super) fn screen(&self, offset: usize) -> Screen {
        let grid = self.term.grid();
        let colors = self.term.colors();
        let scrollback = grid.history_size();
        let offset = offset.min(scrollback);
        let cursor = self.term.renderable_content().cursor;
        let cursor_row = cursor.point.line.0 + offset as i32;
        let cursor = if (0..grid.screen_lines() as i32).contains(&cursor_row) {
            let shape = match cursor.shape {
                ansi::CursorShape::Block | ansi::CursorShape::HollowBlock => {
                    Some(CursorShape::Block)
                }
                ansi::CursorShape::Underline => Some(CursorShape::Underline),
                ansi::CursorShape::Beam => Some(CursorShape::Beam),
                ansi::CursorShape::Hidden => None,
            };
            shape.map(|shape| Cursor {
                row: cursor_row as usize,
                column: cursor.point.column.0,
                shape,
            })
        } else {
            None
        };

        let rows = (0..grid.screen_lines() as i32)
            .map(|row| {
                let row = &grid[Line(row - offset as i32)];
                let cells = (0..grid.columns())
                    .map(|i| {
                        let cell = &row[Column(i)];
                        let spacer = cell
                            .flags
                            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
                        let mut text = String::new();
                        if !spacer
                            && (cell.c != ' ' && cell.c != '\t' || cell.zerowidth().is_some())
                        {
                            text.push(cell.c);
                            text.extend(cell.zerowidth().into_iter().flatten());
                        }
                        Cell {
                            text,
                            foreground: color(colors, cell.fg),
                            background: color(colors, cell.bg),
                            bold: cell.flags.contains(Flags::BOLD),
                            italic: cell.flags.contains(Flags::ITALIC),
                            underline: cell.flags.intersects(Flags::ALL_UNDERLINES),
                            inverse: cell.flags.contains(Flags::INVERSE),
                            dim: cell.flags.contains(Flags::DIM),
                            hidden: cell.flags.contains(Flags::HIDDEN),
                            strikethrough: cell.flags.contains(Flags::STRIKEOUT),
                            wide: cell.flags.contains(Flags::WIDE_CHAR),
                            spacer,
                        }
                    })
                    .collect();
                Row {
                    cells,
                    wrapped: row[grid.last_column()].flags.contains(Flags::WRAPLINE),
                }
            })
            .collect();

        Screen {
            rows,
            cursor,
            cursor_color: color(colors, ansi::Color::Named(NamedColor::Cursor)),
            scrollback,
            offset,
            alternate_screen: self.mode().contains(TermMode::ALT_SCREEN),
        }
    }
}

#[derive(Clone, Default)]
struct Responses(Arc<Mutex<Vec<Event>>>);

impl EventListener for Responses {
    fn send_event(&self, event: Event) {
        if matches!(
            event,
            Event::PtyWrite(_) | Event::TextAreaSizeRequest(_) | Event::ColorRequest(_, _)
        ) {
            self.0.lock().unwrap().push(event);
        }
    }
}

fn color(colors: &Colors, color: ansi::Color) -> Color {
    match color {
        ansi::Color::Spec(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
        ansi::Color::Indexed(index) => colors[usize::from(index)]
            .map_or(Color::Indexed(index), |rgb| Color::Rgb(rgb.r, rgb.g, rgb.b)),
        ansi::Color::Named(named) => {
            let index = named as usize;
            if let Some(rgb) = colors[index] {
                Color::Rgb(rgb.r, rgb.g, rgb.b)
            } else if let Ok(index) = u8::try_from(index) {
                Color::Indexed(index)
            } else {
                Color::Default
            }
        }
    }
}

fn query_color(colors: &Colors, index: usize) -> Rgb {
    colors[index].unwrap_or_else(|| {
        let (r, g, b) = match u8::try_from(index) {
            Ok(index) => Color::indexed_rgb(index),
            Err(_) if index == NamedColor::Background as usize => (0, 0, 0),
            Err(_) => (229, 229, 229),
        };
        Rgb { r, g, b }
    })
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.columns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        rows: 3,
        columns: 8,
    };

    #[test]
    fn renders_split_sgr_utf8_and_prompt_redraws() {
        let mut terminal = Emulator::new(SIZE);
        terminal.advance(b"stale\r\x1b[K\x1b[01;");
        terminal.advance(b"32m\xe7\x95");
        terminal.advance(b"\x8c\x1b[36m$\x1b[00m\x1b[?2004h");
        let screen = terminal.screen(0);
        let cells = &screen.rows[0].cells;
        assert_eq!(cells[0].text, "界");
        assert_eq!(cells[0].foreground, Color::Indexed(2));
        assert!(cells[0].bold && cells[0].wide);
        assert!(cells[1].spacer);
        assert_eq!(cells[2].text, "$");
        assert_eq!(cells[2].foreground, Color::Indexed(6));
        assert!(cells[3].text.is_empty());
        assert_eq!(screen.cursor.unwrap().column, 3);
        assert!(terminal.mode().contains(TermMode::BRACKETED_PASTE));
    }

    #[test]
    fn keeps_bounded_primary_history_and_a_separate_alternate_screen() {
        let mut terminal = Emulator::new(SIZE);
        for _ in 0..HISTORY_ROWS + 10 {
            terminal.advance(b"old\r\n");
        }
        terminal.advance(b"primary");
        let history = terminal.screen(usize::MAX);
        assert_eq!(history.scrollback, HISTORY_ROWS);
        assert_eq!(history.offset, HISTORY_ROWS);
        assert_eq!(history.rows[0].cells[0].text, "o");

        terminal.advance(b"\x1b[?1049h\x1b[H\x1b[?25l\x1b[38;2;12;34;56mA");
        let alternate = terminal.screen(usize::MAX);
        assert!(alternate.alternate_screen);
        assert_eq!(alternate.offset, 0);
        assert_eq!(alternate.scrollback, 0);
        assert!(alternate.cursor.is_none());
        assert_eq!(alternate.rows[0].cells[0].text, "A");
        assert_eq!(
            alternate.rows[0].cells[0].foreground,
            Color::Rgb(12, 34, 56)
        );

        terminal.advance(b"\x1b[?1049l");
        let primary = terminal.screen(0);
        assert!(!primary.alternate_screen);
        assert_eq!(primary.scrollback, HISTORY_ROWS);
        assert_eq!(primary.rows[2].cells[0].text, "p");
    }

    #[test]
    fn responds_to_program_queries_and_updates_the_palette() {
        let mut terminal = Emulator::new(SIZE);
        terminal.advance(b"\x1b]4;2;#123456\x07\x1b[32mx\x1b[6n\x1b[18t");
        let mut responses = Vec::new();
        terminal.append_responses(SIZE, &mut responses);
        assert_eq!(responses, b"\x1b[1;2R\x1b[8;3;8t");
        assert_eq!(
            terminal.screen(0).rows[0].cells[0].foreground,
            Color::Rgb(0x12, 0x34, 0x56)
        );
    }
}
