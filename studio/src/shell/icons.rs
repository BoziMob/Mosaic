use eframe::egui::{self, Color32};
use studio_core::Command;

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
        Command::Cancel => {
            line(&[(0.25, 0.25), (0.75, 0.75)]);
            line(&[(0.75, 0.25), (0.25, 0.75)]);
        }
        Command::ToggleTheme => {
            ui.painter()
                .circle_stroke(point(0.5, 0.5), rect.width() * 0.35, stroke);
            line(&[(0.5, 0.15), (0.5, 0.85)]);
            line(&[(0.5, 0.2), (0.3, 0.3), (0.2, 0.5), (0.3, 0.7), (0.5, 0.8)]);
        }
        Command::ToggleDetails => {
            line(&[(0.1, 0.2), (0.9, 0.2), (0.9, 0.8), (0.1, 0.8), (0.1, 0.2)]);
            line(&[(0.65, 0.2), (0.65, 0.8)]);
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
