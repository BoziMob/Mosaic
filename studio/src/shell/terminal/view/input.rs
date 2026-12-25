use eframe::egui::{self, Event, ImeEvent, Key as GuiKey};
use studio_core::terminal::{Input, Key, Modifiers};

pub(super) enum Action {
    Copy,
    RequestPaste,
    Send(Input),
}

pub(super) fn scroll_page(ui: &egui::Ui, page: isize) -> isize {
    ui.input_mut(|input| {
        let mut delta = 0;
        input.events.retain(|event| {
            if let Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
                && *modifiers == egui::Modifiers::SHIFT
            {
                match key {
                    GuiKey::PageUp => delta += page,
                    GuiKey::PageDown => delta -= page,
                    _ => return true,
                }
                return false;
            }
            true
        });
        delta
    })
}

pub(super) fn actions(ui: &egui::Ui, running: bool) -> Vec<Action> {
    ui.input_mut(|input| {
        let mut actions = Vec::new();
        let modifiers = input.modifiers;
        let mut alt_text = false;
        input.events.retain(|event| {
            let suppress_alt_text = std::mem::take(&mut alt_text);
            let action = match event {
                // egui-winit translates Ctrl+C to Copy on Linux, before widgets see it.
                Event::Copy
                    if running && modifiers.ctrl && !modifiers.mac_cmd && !modifiers.shift =>
                {
                    Action::Send(control('c'))
                }
                Event::Copy => Action::Copy,
                Event::Cut
                    if running && modifiers.ctrl && !modifiers.mac_cmd && !modifiers.shift =>
                {
                    Action::Send(control('x'))
                }
                Event::Paste(text) if running => Action::Send(Input::Paste(text.clone())),
                Event::Text(_) if suppress_alt_text => return false,
                Event::Text(text) | Event::Ime(ImeEvent::Commit(text)) if running => {
                    Action::Send(Input::Bytes(text.as_bytes().to_vec()))
                }
                Event::Key {
                    key: GuiKey::C,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.mac_cmd || (modifiers.ctrl && modifiers.shift) => Action::Copy,
                Event::Key {
                    key: GuiKey::V,
                    pressed: true,
                    modifiers,
                    ..
                } if running && (modifiers.mac_cmd || (modifiers.ctrl && modifiers.shift)) => {
                    Action::RequestPaste
                }
                Event::Key {
                    key: GuiKey::Insert,
                    pressed: true,
                    modifiers,
                    ..
                } if running && *modifiers == egui::Modifiers::SHIFT => Action::RequestPaste,
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if running && !modifiers.mac_cmd => {
                    let Some(key) = terminal_key(*key, *modifiers) else {
                        return true;
                    };
                    alt_text = !modifiers.ctrl && modifiers.alt && matches!(key, Key::Character(_));
                    Action::Send(Input::Key(
                        key,
                        Modifiers {
                            ctrl: modifiers.ctrl,
                            alt: modifiers.alt,
                            shift: modifiers.shift,
                        },
                    ))
                }
                _ => return true,
            };
            actions.push(action);
            false
        });
        actions
    })
}

fn control(character: char) -> Input {
    Input::Key(
        Key::Character(character),
        Modifiers {
            ctrl: true,
            ..Default::default()
        },
    )
}

fn terminal_key(key: GuiKey, modifiers: egui::Modifiers) -> Option<Key> {
    Some(match key {
        GuiKey::Enter => Key::Enter,
        GuiKey::Tab => Key::Tab,
        GuiKey::Backspace => Key::Backspace,
        GuiKey::Escape => Key::Escape,
        GuiKey::ArrowUp => Key::Up,
        GuiKey::ArrowDown => Key::Down,
        GuiKey::ArrowLeft => Key::Left,
        GuiKey::ArrowRight => Key::Right,
        GuiKey::Home => Key::Home,
        GuiKey::End => Key::End,
        GuiKey::Insert => Key::Insert,
        GuiKey::Delete => Key::Delete,
        GuiKey::PageUp => Key::PageUp,
        GuiKey::PageDown => Key::PageDown,
        key if (GuiKey::F1..=GuiKey::F35).contains(&key) => {
            Key::Function(key.name().strip_prefix('F')?.parse().ok()?)
        }
        _ if modifiers.ctrl || (modifiers.alt && !cfg!(target_os = "macos")) => {
            let character = match key {
                GuiKey::Space => ' ',
                GuiKey::Minus => '-',
                GuiKey::Num0 => '0',
                GuiKey::Num1 => '1',
                GuiKey::Num2 => '2',
                GuiKey::Num3 => '3',
                GuiKey::Num4 => '4',
                GuiKey::Num5 => '5',
                GuiKey::Num6 => '6',
                GuiKey::Num7 => '7',
                GuiKey::Num8 => '8',
                GuiKey::Num9 => '9',
                _ => {
                    let name = key.symbol_or_name();
                    if name.len() != 1 {
                        return None;
                    }
                    let ascii = name.as_bytes()[0] as char;
                    if modifiers.shift {
                        ascii
                    } else {
                        ascii.to_ascii_lowercase()
                    }
                }
            };
            Key::Character(character)
        }
        _ => return None,
    })
}
