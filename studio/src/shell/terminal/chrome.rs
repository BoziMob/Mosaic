use super::super::{
    ORANGE,
    icons::{self, Icon},
};
use eframe::egui;
use studio_core::terminal::Status;

pub(super) enum Action {
    Start,
    Stop,
}

pub(super) fn header(
    ui: &mut egui::Ui,
    status: Option<&Status>,
    can_start: bool,
) -> Option<Action> {
    let Some(status) = status else {
        return start_button(ui, can_start).then_some(Action::Start);
    };
    let (label, color) = match status {
        Status::Starting => ("Starting", ui.visuals().weak_text_color()),
        Status::Running => ("Running", ui.visuals().text_color()),
        Status::Stopping => ("Stopping", ui.visuals().weak_text_color()),
        Status::Stopped => ("Stopped", ui.visuals().weak_text_color()),
        Status::Exited(_) => ("Exited", ui.visuals().weak_text_color()),
        Status::Failed(_) => ("Failed", ui.visuals().error_fg_color),
    };
    let mut action = None;
    ui.horizontal(|ui| {
        ui.colored_label(color, label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let active = status.active();
            let (icon, name, enabled) = if active {
                (
                    Icon::Square,
                    "Stop Shell",
                    !matches!(status, Status::Stopping),
                )
            } else {
                (Icon::RotateCcw, "Restart Shell", can_start)
            };
            let response = ui
                .add_enabled_ui(enabled, |ui| {
                    icons::icon_button(ui, icon, egui::vec2(26.0, 0.0))
                })
                .inner;
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
            let response = if !active && !can_start {
                response
                    .on_disabled_hover_text("Stop the build before starting the builder terminal.")
            } else {
                response.on_hover_text(name)
            };
            if response.clicked() {
                action = Some(if active { Action::Stop } else { Action::Start });
            }
        });
    });
    match status {
        Status::Exited(exit) => {
            ui.label(format!("Shell exited with {exit}"));
        }
        Status::Failed(error) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        _ => {}
    }
    action
}

fn start_button(ui: &mut egui::Ui, enabled: bool) -> bool {
    let slot = egui::Id::new("start-shell-icon");
    let mut label = egui::RichText::new("Start Shell");
    if enabled {
        label = label.strong().color(egui::Color32::WHITE);
    }
    let button = egui::Button::new((egui::Atom::custom(slot, egui::vec2(14.0, 14.0)), label));
    let button = if enabled {
        button.fill(ORANGE).stroke(egui::Stroke::NONE)
    } else {
        button
    };
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            let row = button.atom_ui(ui);
            if let Some(rect) = row.rect(slot) {
                let color = if enabled {
                    egui::Color32::WHITE
                } else {
                    ui.style().interact(&row.response).text_color()
                };
                icons::paint(ui, rect, Icon::Play, color);
            }
            if enabled && (row.response.hovered() || row.response.has_focus()) {
                ui.painter().rect_stroke(
                    row.response.rect.shrink(1.0),
                    ui.style().interact(&row.response).corner_radius,
                    egui::Stroke::new(1.0_f32, egui::Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
            }
            row.response
        })
        .inner;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, "Start Shell")
    });
    let response = if enabled {
        response
    } else {
        response.on_disabled_hover_text("Stop the build before starting the builder terminal.")
    };
    response.clicked()
}

pub(super) fn empty(ui: &mut egui::Ui) {
    let size = ui.available_size().max(egui::Vec2::ZERO);
    let (_, rect) = ui.allocate_space(size);
    let visuals = ui.visuals();
    ui.painter().rect_filled(rect, 0, visuals.extreme_bg_color);
    ui.painter().rect_stroke(
        rect,
        0,
        visuals.widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
}
