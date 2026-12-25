use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use std::collections::BTreeMap;
use studio_core::{Command, Shortcut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Command(Command),
    CloseActivePane,
}

impl Target {
    pub(super) fn all() -> impl Iterator<Item = Self> {
        Command::ALL
            .into_iter()
            .map(Self::Command)
            .chain([Self::CloseActivePane])
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Command(command) => command.id(),
            Self::CloseActivePane => "close_active_pane",
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Command(command) => command.title(),
            Self::CloseActivePane => "Close Active Pane",
        }
    }

    fn defaults(self) -> &'static [(Modifiers, Key)] {
        match self {
            Self::Command(Command::NewProject) => &[(Modifiers::COMMAND, Key::N)],
            Self::Command(Command::CloseTab) => &[(Modifiers::COMMAND, Key::W)],
            Self::Command(Command::NextTab) => &[(Modifiers::CTRL, Key::Tab)],
            Self::Command(Command::PreviousTab) => &[(CTRL_SHIFT, Key::Tab)],
            Self::Command(Command::CommandPalette) => &[(COMMAND_SHIFT, Key::P)],
            Self::Command(Command::ValidateProject) => &[(Modifiers::COMMAND, Key::O)],
            Self::Command(Command::SaveFile) => &[(Modifiers::COMMAND, Key::S)],
            Self::Command(Command::Undo) => &[(Modifiers::COMMAND, Key::Z)],
            Self::Command(Command::Redo) => {
                &[(COMMAND_SHIFT, Key::Z), (Modifiers::COMMAND, Key::Y)]
            }
            Self::Command(Command::FindInProject) => &[(COMMAND_SHIFT, Key::F)],
            Self::CloseActivePane => &[(Modifiers::SHIFT, Key::Escape)],
            _ => &[],
        }
    }
}

const CTRL_SHIFT: Modifiers = Modifiers::CTRL.plus(Modifiers::SHIFT);
const COMMAND_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

pub(super) fn bindings(
    overrides: &BTreeMap<String, Vec<Shortcut>>,
    target: Target,
) -> Vec<Shortcut> {
    overrides.get(target.id()).cloned().unwrap_or_else(|| {
        target
            .defaults()
            .iter()
            .map(|&(modifiers, key)| stored(key, modifiers))
            .collect()
    })
}

fn stored(key: Key, modifiers: Modifiers) -> Shortcut {
    Shortcut {
        key: key.name().into(),
        ctrl: modifiers.ctrl,
        alt: modifiers.alt,
        shift: modifiers.shift,
        mac_cmd: modifiers.mac_cmd,
        command: modifiers.command,
    }
}

fn modifiers(binding: &Shortcut) -> Modifiers {
    Modifiers {
        ctrl: binding.ctrl,
        alt: binding.alt,
        shift: binding.shift,
        mac_cmd: binding.mac_cmd,
        command: binding.command,
    }
}

fn physical(modifiers: Modifiers) -> Modifiers {
    Modifiers {
        ctrl: modifiers.ctrl || (!cfg!(target_os = "macos") && modifiers.command),
        mac_cmd: modifiers.mac_cmd || (cfg!(target_os = "macos") && modifiers.command),
        command: false,
        ..modifiers
    }
}

pub(super) fn format(ctx: &egui::Context, binding: &Shortcut) -> String {
    Key::from_name(&binding.key).map_or_else(
        || binding.key.clone(),
        |key| ctx.format_shortcut(&KeyboardShortcut::new(modifiers(binding), key)),
    )
}

fn pressed_modifiers(mut modifiers: Modifiers) -> Modifiers {
    // Treat command-only events as portable and use explicit Ctrl/Cmd flags when present.
    if modifiers.ctrl || modifiers.mac_cmd {
        modifiers.command = false;
    }
    physical(modifiers)
}

pub(super) fn capture(key: Key, modifiers: Modifiers) -> Result<Shortcut, &'static str> {
    let actual = pressed_modifiers(modifiers);
    if !(actual.ctrl
        || actual.alt
        || actual.mac_cmd
        || (Key::F1..=Key::F35).contains(&key)
        || (actual.shift && key == Key::Escape))
    {
        return Err("Press a function key or a key with Ctrl, Alt, or Command.");
    }
    if matches!(key, Key::Copy | Key::Cut | Key::Paste)
        || ((if cfg!(target_os = "macos") {
            actual.mac_cmd
        } else {
            actual.ctrl
        }) && matches!(key, Key::C | Key::X | Key::V))
    {
        return Err("This shortcut is reserved for the clipboard.");
    }
    if key == Key::Tab && (!actual.ctrl || actual.alt || actual.mac_cmd) {
        return Err("Use Ctrl+Tab or Ctrl+Shift+Tab to bind Tab.");
    }
    let mut binding = stored(key, actual);
    // Preserve the platform's primary modifier across installations.
    if cfg!(target_os = "macos") && actual.mac_cmd {
        binding.command = true;
        binding.mac_cmd = false;
    } else if !cfg!(target_os = "macos") && actual.ctrl {
        binding.command = true;
        binding.ctrl = false;
    }
    Ok(binding)
}

pub(super) fn same_binding(first: &Shortcut, second: &Shortcut) -> bool {
    Key::from_name(&first.key).is_some_and(|key| Some(key) == Key::from_name(&second.key))
        && physical(modifiers(first)) == physical(modifiers(second))
}

pub(super) fn matches(
    overrides: &BTreeMap<String, Vec<Shortcut>>,
    target: Target,
    key: Key,
    actual: Modifiers,
) -> bool {
    let actual = pressed_modifiers(actual);
    if let Some(bindings) = overrides.get(target.id()) {
        bindings.iter().any(|binding| {
            Key::from_name(&binding.key) == Some(key) && physical(modifiers(binding)) == actual
        })
    } else {
        target
            .defaults()
            .iter()
            .any(|&(modifiers, default_key)| default_key == key && physical(modifiers) == actual)
    }
}
