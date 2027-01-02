use eframe::egui::{self, Color32};
use studio_core::{Availability, Command};

// Lucide icons are white on transparent backgrounds so egui can tint them
// consistently for each widget state and theme.
macro_rules! icons {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum Icon { $($variant),+ }

        impl Icon {
            fn source(self) -> (&'static str, &'static [u8]) {
                match self {
                    $(Self::$variant => ($name, include_bytes!(concat!(
                        "../../assets/lucide/", $name, ".png"
                    )))),+
                }
            }
        }
    };
}

icons! {
    Hammer => "hammer",
    History => "history",
    FolderArchive => "folder-archive",
    Trash => "trash-2",
    Monitor => "monitor",
    Play => "play",
    FileCheck => "file-check",
    File => "file",
    FileCode => "file-code",
    FileJson => "file-braces",
    FileText => "file-text",
    FileImage => "file-image",
    Folder => "folder",
    Plus => "plus",
    FolderOpen => "folder-open",
    X => "x",
    Save => "save",
    Undo => "undo-2",
    Redo => "redo-2",
    Search => "search",
    SunMoon => "sun-moon",
    ArrowRight => "arrow-right",
    ArrowLeft => "arrow-left",
    PanelBottom => "panel-bottom",
    PanelLeft => "panel-left",
    Settings => "settings",
    BookOpen => "book-open",
    RotateCcw => "rotate-ccw",
    BrushCleaning => "brush-cleaning",
    Square => "square",
    OctagonX => "octagon-x",
    Package => "package",
    Boxes => "boxes",
    Info => "info",
    Terminal => "square-terminal",
    Ellipsis => "ellipsis",
    Target => "target",
    ChevronDown => "chevron-down",
    ChevronRight => "chevron-right",
    Minus => "minus",
    RefreshCw => "refresh-cw",
}

impl From<Command> for Icon {
    fn from(command: Command) -> Self {
        match command {
            Command::BuildImage => Self::Hammer,
            Command::BuildSdk => Self::Package,
            Command::ImageAnalysis | Command::BuildImageAndSdk => Self::Boxes,
            Command::CleanSelected | Command::CleanProject => Self::BrushCleaning,
            Command::RebuildProject => Self::RotateCcw,
            Command::CancelBuild => Self::Square,
            Command::ForceStopBuild => Self::OctagonX,
            Command::BuildHistory => Self::History,
            Command::BuildArtifacts => Self::FolderArchive,
            Command::SoftwareBillOfMaterials => Self::FileJson,
            Command::ClearBuildLogs | Command::ClearRecents | Command::ResetPreferences => {
                Self::Trash
            }
            Command::Devices => Self::Monitor,
            Command::LaunchQemu => Self::Play,
            Command::ValidateProject => Self::FileCheck,
            Command::NewProject | Command::NewExample => Self::Plus,
            Command::OpenProject => Self::FolderOpen,
            Command::CloseProject | Command::CloseTab | Command::Cancel => Self::X,
            Command::SaveFile => Self::Save,
            Command::Undo => Self::Undo,
            Command::Redo => Self::Redo,
            Command::FindInProject => Self::Search,
            Command::ToggleTheme => Self::SunMoon,
            Command::NextTab => Self::ArrowRight,
            Command::PreviousTab => Self::ArrowLeft,
            Command::ToggleDetails => Self::PanelBottom,
            Command::ToggleProjectExplorer => Self::PanelLeft,
            Command::Settings => Self::Settings,
            Command::Documentation => Self::BookOpen,
            Command::About => Self::Info,
            Command::CommandPalette => Self::Terminal,
        }
    }
}

pub(super) fn file_icon(path: &std::path::Path) -> Icon {
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    match extension.to_ascii_lowercase().as_str() {
        "json" | "jsonc" => Icon::FileJson,
        "rs" | "c" | "h" | "cpp" | "hpp" | "cc" | "py" | "sh" | "js" | "ts" | "qml" | "bb"
        | "bbappend" | "bbclass" | "inc" | "cmake" => Icon::FileCode,
        "txt" | "md" | "rst" | "yaml" | "yml" | "toml" | "conf" | "service" => Icon::FileText,
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" => Icon::FileImage,
        _ => Icon::File,
    }
}

fn texture(ui: &egui::Ui, icon: Icon) -> egui::TextureHandle {
    let (name, bytes) = icon.source();
    let id = egui::Id::new(("lucide-texture", name));
    let cached = ui
        .ctx()
        .data_mut(|data| data.get_temp::<egui::TextureHandle>(id));
    cached.unwrap_or_else(|| {
        let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .expect("embedded Lucide PNG must be valid")
            .to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let texture = ui.ctx().load_texture(
            name,
            egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
            egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
        );
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, texture.clone()));
        texture
    })
}

pub(super) fn image(ui: &egui::Ui, icon: Icon, color: Color32) -> egui::Image<'static> {
    egui::Image::new((texture(ui, icon).id(), egui::Vec2::splat(15.0))).tint(color)
}

pub(super) fn paint(ui: &egui::Ui, rect: egui::Rect, icon: Icon, color: Color32) {
    let texture = texture(ui, icon);
    ui.painter().image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        color,
    );
}

pub(super) fn paint_icon(ui: &egui::Ui, rect: egui::Rect, command: Command, color: Color32) {
    paint(ui, rect, command.into(), color);
}

pub(super) fn icon_button(ui: &mut egui::Ui, icon: Icon, size: egui::Vec2) -> egui::Response {
    let icon_size = egui::Vec2::splat(14.0);
    let response = ui.add(
        egui::Button::new(egui::Atom::custom(egui::Id::new("icon-button"), icon_size))
            .min_size(size)
            .frame_when_inactive(false),
    );
    paint(
        ui,
        egui::Rect::from_center_size(response.rect.center(), icon_size),
        icon,
        ui.style().interact(&response).text_color(),
    );
    response
}

pub(super) fn command_row<'a>(
    ui: &mut egui::Ui,
    command: Command,
    availability: Availability,
    label: impl Into<egui::WidgetText>,
    style: impl FnOnce(egui::Button<'a>) -> egui::Button<'a>,
) -> egui::Response {
    let slot = egui::Id::new("command-icon");
    let button = style(egui::Button::new((
        egui::Atom::custom(slot, egui::Vec2::splat(15.0)),
        label.into(),
    )));
    let response = ui.add_enabled(availability.is_enabled(), |ui: &mut egui::Ui| {
        let row = button.atom_ui(ui);
        if let Some(rect) = row.rect(slot) {
            let color = ui.style().interact(&row.response).text_color();
            paint_icon(ui, rect, command, color);
        }
        row.response
    });
    match availability {
        Availability::Enabled => response,
        Availability::Disabled(reason) => response.on_disabled_hover_text(reason),
    }
}

pub(super) fn combo_icon(
    ui: &egui::Ui,
    rect: egui::Rect,
    visuals: &egui::style::WidgetVisuals,
    _: bool,
) {
    let size = egui::Vec2::splat(12.0);
    paint(
        ui,
        egui::Rect::from_center_size(rect.center(), size),
        Icon::ChevronDown,
        visuals.text_color(),
    );
}

pub(super) const LICENSE: &str = include_str!("../../assets/lucide/LICENSE");

pub(super) fn disclosure(ui: &mut egui::Ui, openness: f32, response: &egui::Response) {
    let icon = if openness >= 0.5 {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    paint(
        ui,
        egui::Rect::from_center_size(response.rect.center(), egui::Vec2::splat(14.0)),
        icon,
        ui.style().interact(response).text_color(),
    );
}

pub(super) fn collapsing(
    ui: &mut egui::Ui,
    label: impl Into<egui::WidgetText>,
    body: impl FnOnce(&mut egui::Ui),
) {
    egui::CollapsingHeader::new(label)
        .icon(disclosure)
        .show(ui, body);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn maps_file_extensions() {
        for (path, icon) in [
            ("src/main.CPP", Icon::FileCode),
            ("recipe.bbappend", Icon::FileCode),
            ("daemon.service", Icon::FileText),
            ("project.json", Icon::FileJson),
            ("README.md", Icon::FileText),
            ("logo.PNG", Icon::FileImage),
            ("Makefile", Icon::File),
        ] {
            assert_eq!(file_icon(Path::new(path)), icon);
        }
    }
}
