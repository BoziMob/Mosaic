use eframe::egui;
use std::path::Path;

pub(super) fn review_dialog(
    ctx: &egui::Context,
    image: &Path,
    size: u64,
    card: &str,
) -> Option<bool> {
    let response = egui::Modal::new(egui::Id::new("review-flash-sd-card")).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 36.0).clamp(200.0, 520.0));
        ui.heading("Erase and Flash SD Card?");
        ui.colored_label(
            ui.visuals().error_fg_color,
            "All data on the selected drive will be erased.",
        );
        ui.strong("Disk image");
        ui.label(image.display().to_string());
        ui.weak(format!("{size} bytes after decompression"));
        ui.strong("Removable drive");
        ui.label(card);
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back").clicked() {
                Some(false)
            } else if ui.button("Erase and Flash").clicked() {
                Some(true)
            } else {
                None
            }
        })
        .inner
    });
    response
        .inner
        .or_else(|| response.should_close().then_some(false))
}

pub(in crate::shell) fn stop_dialog(
    ctx: &egui::Context,
    quitting: bool,
    flashing: bool,
) -> Option<bool> {
    let response = egui::Modal::new(egui::Id::new("stop-flash-sd-card")).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 36.0).clamp(200.0, 440.0));
        ui.heading(if quitting {
            "Quit Mosaic Studio?"
        } else {
            "Cancel SD Card Flash?"
        });
        if flashing {
            ui.label("Stopping the flash can leave the SD card partially written and unbootable.");
        } else {
            ui.label("The SD card operation has finished. Review its result in Devices.");
        }
        ui.add_space(8.0);
        let stay = if flashing {
            "Continue Flashing"
        } else {
            "Keep Studio Open"
        };
        let stop = match (quitting, flashing) {
            (true, true) => "Stop Flashing and Quit",
            (true, false) => "Quit Studio",
            _ => "Stop Flashing",
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button(stay).clicked() {
                Some(false)
            } else if ui.button(stop).clicked() {
                Some(true)
            } else {
                None
            }
        })
        .inner
    });
    response
        .inner
        .or_else(|| response.should_close().then_some(false))
}
