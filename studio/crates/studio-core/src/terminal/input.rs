use alacritty_terminal::term::TermMode;

pub enum Input {
    Bytes(Vec<u8>),
    Paste(String),
    Key(Key, Modifiers),
}

#[derive(Clone, Copy, Debug)]
pub enum Key {
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    Function(u8),
    Character(char),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Input {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Bytes(bytes) => bytes.len(),
            Self::Paste(text) => text.len(),
            Self::Key(..) => 0,
        }
    }

    pub(super) fn encode(self, mode: TermMode) -> Vec<u8> {
        match self {
            Self::Bytes(bytes) => bytes,
            Self::Key(key, modifiers) => encode_key(key, modifiers, mode),
            Self::Paste(text) => {
                let text = text.replace("\r\n", "\n");
                if mode.contains(TermMode::BRACKETED_PASTE) {
                    // Keep pasted text from ending its own bracketed-paste region.
                    let text = text.replace(['\x1b', '\x03', '\r'], "");
                    format!("\x1b[200~{text}\x1b[201~").into_bytes()
                } else {
                    text.replace('\n', "\r").into_bytes()
                }
            }
        }
    }
}

fn encode_key(key: Key, modifiers: Modifiers, mode: TermMode) -> Vec<u8> {
    let modifier_bits =
        u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.ctrl);
    let (key, modifier_bits) = match key {
        Key::Function(number @ 13..=63) => {
            // xterm numbers extended keys in banks of 12 with implied modifiers.
            let bank = usize::from((number - 1) / 12);
            let bits = [0, 1, 4, 5, 2, 3][bank];
            (Key::Function((number - 1) % 12 + 1), modifier_bits | bits)
        }
        _ => (key, modifier_bits),
    };
    let multiplier = 1 + modifier_bits;
    let cursor = |code: char, application: bool| {
        if multiplier > 1 {
            format!("\x1b[1;{multiplier}{code}")
        } else if application {
            format!("\x1bO{code}")
        } else {
            format!("\x1b[{code}")
        }
        .into_bytes()
    };
    let numbered = |code: u8| {
        if multiplier > 1 {
            format!("\x1b[{code};{multiplier}~")
        } else {
            format!("\x1b[{code}~")
        }
        .into_bytes()
    };

    let application = mode.contains(TermMode::APP_CURSOR);
    let bytes = match key {
        Key::Up => return cursor('A', application),
        Key::Down => return cursor('B', application),
        Key::Right => return cursor('C', application),
        Key::Left => return cursor('D', application),
        Key::Home => return cursor('H', application),
        Key::End => return cursor('F', application),
        Key::Insert => return numbered(2),
        Key::Delete => return numbered(3),
        Key::PageUp => return numbered(5),
        Key::PageDown => return numbered(6),
        Key::Function(number @ 1..=4) => return cursor(char::from(b'P' + number - 1), true),
        Key::Function(number @ 5..=12) => {
            return numbered([15, 17, 18, 19, 20, 21, 23, 24][usize::from(number - 5)]);
        }
        Key::Function(_) => return Vec::new(),
        Key::Enter if mode.contains(TermMode::LINE_FEED_NEW_LINE) => b"\r\n".to_vec(),
        Key::Enter => vec![b'\r'],
        Key::Tab if modifiers.shift => b"\x1b[Z".to_vec(),
        Key::Tab => vec![b'\t'],
        Key::Backspace => vec![if modifiers.ctrl { 8 } else { 127 }],
        Key::Escape => vec![27],
        Key::Character(character) if modifiers.ctrl => match control_byte(character) {
            Some(byte) => vec![byte],
            None => return Vec::new(),
        },
        Key::Character(character) => character.encode_utf8(&mut [0; 4]).as_bytes().to_vec(),
    };
    if modifiers.alt {
        let mut escaped = vec![27];
        escaped.extend(bytes);
        escaped
    } else {
        bytes
    }
}

fn control_byte(character: char) -> Option<u8> {
    match character.to_ascii_uppercase() {
        character @ 'A'..='Z' => Some(character as u8 - b'A' + 1),
        ' ' | '@' | '2' => Some(0),
        '[' | '3' => Some(27),
        '\\' | '4' => Some(28),
        ']' | '5' => Some(29),
        '^' | '6' => Some(30),
        '_' | '-' | '/' | '7' => Some(31),
        '?' | '8' => Some(127),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_follow_terminal_modes_and_conventional_control_codes() {
        let plain = Modifiers::default();
        assert_eq!(Input::Key(Key::Up, plain).encode(TermMode::NONE), b"\x1b[A");
        assert_eq!(
            Input::Key(Key::Up, plain).encode(TermMode::APP_CURSOR),
            b"\x1bOA"
        );

        let ctrl = Modifiers {
            ctrl: true,
            ..plain
        };
        assert_eq!(
            Input::Key(Key::Left, ctrl).encode(TermMode::APP_CURSOR),
            b"\x1b[1;5D"
        );
        assert_eq!(
            Input::Key(Key::Character('c'), ctrl).encode(TermMode::NONE),
            b"\x03"
        );
        assert_eq!(
            Input::Key(Key::Character('d'), ctrl).encode(TermMode::NONE),
            b"\x04"
        );
        assert_eq!(
            Input::Key(Key::Character('界'), plain).encode(TermMode::NONE),
            "界".as_bytes()
        );
        assert_eq!(
            Input::Key(Key::Function(13), plain).encode(TermMode::NONE),
            b"\x1b[1;2P"
        );
        assert_eq!(
            Input::Key(Key::Function(35), plain).encode(TermMode::NONE),
            b"\x1b[23;5~"
        );
    }

    #[test]
    fn paste_preserves_newlines_and_cannot_close_its_own_brackets() {
        let text = "first\r\nsecond".to_owned();
        assert_eq!(
            Input::Paste(text.clone()).encode(TermMode::NONE),
            b"first\rsecond"
        );
        assert_eq!(
            Input::Paste(text + "\x1b[201~").encode(TermMode::BRACKETED_PASTE),
            b"\x1b[200~first\nsecond[201~\x1b[201~",
        );
    }
}
