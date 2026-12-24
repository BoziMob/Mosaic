use eframe::egui::{self, Color32};
use studio_core::{Availability, Command};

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

pub(super) fn paint_icon(ui: &egui::Ui, rect: egui::Rect, command: Command, color: Color32) {
    let point = |x: f32, y: f32| {
        egui::pos2(
            rect.left() + x * rect.width(),
            rect.top() + y * rect.height(),
        )
    };
    let stroke = egui::Stroke::new(1.5_f32, color);
    let line = |points: &[(f32, f32)]| {
        ui.painter().add(egui::Shape::line(
            points.iter().map(|&(x, y)| point(x, y)).collect(),
            stroke,
        ));
    };
    match command {
        Command::BuildImage
        | Command::BuildSdk
        | Command::BuildImageAndSdk
        | Command::CleanSelected
        | Command::CleanProject
        | Command::RebuildProject
        | Command::CancelBuild
        | Command::ForceStopBuild => {
            line(&[(0.18, 0.78), (0.68, 0.28)]);
            line(&[
                (0.48, 0.15),
                (0.85, 0.52),
                (0.72, 0.65),
                (0.35, 0.28),
                (0.48, 0.15),
            ]);
        }
        Command::BuildHistory | Command::BuildArtifacts | Command::ClearBuildLogs => {
            line(&[(0.2, 0.2), (0.8, 0.2), (0.8, 0.8), (0.2, 0.8), (0.2, 0.2)]);
            line(&[(0.35, 0.4), (0.65, 0.4)]);
            line(&[(0.35, 0.6), (0.65, 0.6)]);
        }
        Command::Devices => {
            line(&[
                (0.12, 0.2),
                (0.88, 0.2),
                (0.88, 0.65),
                (0.12, 0.65),
                (0.12, 0.2),
            ]);
            line(&[(0.5, 0.65), (0.5, 0.83)]);
            line(&[(0.32, 0.83), (0.68, 0.83)]);
        }
        Command::LaunchQemu => {
            line(&[(0.3, 0.18), (0.82, 0.5), (0.3, 0.82), (0.3, 0.18)]);
        }
        Command::ValidateProject => {
            line(&[
                (0.2, 0.1),
                (0.65, 0.1),
                (0.85, 0.3),
                (0.85, 0.9),
                (0.2, 0.9),
                (0.2, 0.1),
            ]);
            line(&[(0.34, 0.56), (0.48, 0.7), (0.72, 0.42)]);
        }
        Command::NewProject | Command::NewExample => {
            line(&[(0.5, 0.2), (0.5, 0.8)]);
            line(&[(0.2, 0.5), (0.8, 0.5)]);
        }
        Command::OpenProject => {
            line(&[
                (0.12, 0.78),
                (0.12, 0.25),
                (0.42, 0.25),
                (0.55, 0.38),
                (0.88, 0.38),
                (0.88, 0.78),
                (0.12, 0.78),
            ]);
        }
        Command::CloseProject | Command::CloseTab | Command::Cancel => {
            line(&[(0.25, 0.25), (0.75, 0.75)]);
            line(&[(0.75, 0.25), (0.25, 0.75)]);
        }
        Command::SaveFile => {
            line(&[
                (0.18, 0.15),
                (0.65, 0.15),
                (0.84, 0.34),
                (0.84, 0.86),
                (0.18, 0.86),
                (0.18, 0.15),
            ]);
            line(&[(0.34, 0.15), (0.34, 0.42), (0.62, 0.42), (0.62, 0.15)]);
            line(&[(0.34, 0.86), (0.34, 0.62), (0.68, 0.62), (0.68, 0.86)]);
        }
        Command::Undo | Command::Redo => {
            let x = |x: f32| if command == Command::Undo { x } else { 1.0 - x };
            line(&[(x(0.36), 0.18), (x(0.13), 0.4), (x(0.36), 0.62)]);
            line(&[
                (x(0.16), 0.4),
                (x(0.64), 0.4),
                (x(0.84), 0.53),
                (x(0.84), 0.78),
            ]);
        }
        Command::FindInProject => {
            ui.painter()
                .circle_stroke(point(0.43, 0.43), rect.width() * 0.27, stroke);
            line(&[(0.63, 0.63), (0.84, 0.84)]);
        }
        Command::ToggleTheme => {
            ui.painter()
                .circle_stroke(point(0.5, 0.5), rect.width() * 0.35, stroke);
            line(&[(0.5, 0.15), (0.5, 0.85)]);
            line(&[(0.5, 0.2), (0.3, 0.3), (0.2, 0.5), (0.3, 0.7), (0.5, 0.8)]);
        }
        Command::NextTab | Command::PreviousTab => {
            let (start, end) = if command == Command::NextTab {
                (0.18, 0.82)
            } else {
                (0.82, 0.18)
            };
            line(&[(start, 0.5), (end, 0.5)]);
            line(&[(0.5, 0.2), (end, 0.5), (0.5, 0.8)]);
        }
        Command::ToggleDetails | Command::ToggleProjectExplorer => {
            line(&[(0.1, 0.2), (0.9, 0.2), (0.9, 0.8), (0.1, 0.8), (0.1, 0.2)]);
            if command == Command::ToggleDetails {
                line(&[(0.1, 0.58), (0.9, 0.58)]);
            } else {
                line(&[(0.39, 0.2), (0.39, 0.8)]);
            }
        }
        Command::Settings => {
            for (height, thumb) in [(0.25, 0.35), (0.5, 0.65), (0.75, 0.4)] {
                line(&[(0.15, height), (0.85, height)]);
                line(&[(thumb, height - 0.09), (thumb, height + 0.09)]);
            }
        }
        Command::Documentation => {
            line(&[
                (0.5, 0.28),
                (0.12, 0.18),
                (0.12, 0.72),
                (0.5, 0.82),
                (0.88, 0.72),
                (0.88, 0.18),
                (0.5, 0.28),
                (0.5, 0.82),
            ]);
        }
        Command::ResetPreferences | Command::ClearRecents => {
            line(&[
                (0.25, 0.4),
                (0.75, 0.4),
                (0.7, 0.83),
                (0.3, 0.83),
                (0.25, 0.4),
            ]);
            line(&[(0.2, 0.3), (0.8, 0.3)]);
        }
        Command::About => {
            ui.painter()
                .circle_stroke(point(0.5, 0.5), rect.width() * 0.38, stroke);
            line(&[(0.5, 0.43), (0.5, 0.7)]);
            ui.painter().circle_filled(point(0.5, 0.29), 1.0, color);
        }
        Command::CommandPalette => {
            line(&[
                (0.15, 0.25),
                (0.85, 0.25),
                (0.85, 0.75),
                (0.15, 0.75),
                (0.15, 0.25),
            ]);
            line(&[(0.3, 0.43), (0.45, 0.5), (0.3, 0.57)]);
            line(&[(0.52, 0.6), (0.7, 0.6)]);
        }
    }
}
