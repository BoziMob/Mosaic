use studio_core::Command::{self, *};

pub(super) enum Entry {
    Item(Command, Option<&'static str>),
    Separator,
}

use Entry::Separator;

const fn item(command: Command) -> Entry {
    Entry::Item(command, None)
}

const fn labeled(command: Command, label: &'static str) -> Entry {
    Entry::Item(command, Some(label))
}

pub(super) const MENUS: &[(&str, &[Entry])] = &[
    (
        "File",
        &[
            labeled(NewProject, "New Project…"),
            labeled(OpenProject, "Open Project…"),
            labeled(CloseProject, "Close Project"),
            labeled(CloseTab, "Close Tab"),
            labeled(SaveFile, "Save File"),
            labeled(ValidateProject, "Validate Project…"),
        ],
    ),
    ("Edit", &[item(Undo), item(Redo), item(FindInProject)]),
    (
        "View",
        &[
            item(CommandPalette),
            item(NextTab),
            item(PreviousTab),
            item(ToggleTheme),
            item(ToggleProjectExplorer),
            item(ToggleDetails),
            item(Settings),
        ],
    ),
    (
        "Build",
        &[
            item(BuildImage),
            Separator,
            item(BuildSdk),
            item(BuildImageAndSdk),
            item(ValidateProject),
            Separator,
            item(CleanSelected),
            item(CleanProject),
            item(RebuildProject),
            item(BuildHistory),
            item(BuildArtifacts),
            item(ClearBuildLogs),
            Separator,
            item(CancelBuild),
            item(ForceStopBuild),
        ],
    ),
    (
        "Tools",
        &[
            item(Devices),
            item(ImageAnalysis),
            item(SoftwareBillOfMaterials),
        ],
    ),
    ("Help", &[item(Documentation), item(About)]),
];

#[cfg(target_os = "macos")]
pub(super) mod macos;
