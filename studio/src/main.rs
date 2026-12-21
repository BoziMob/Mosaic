use eframe::egui;

fn main() -> eframe::Result {
    eframe::run_simple_native(
        "Mosaic Studio",
        eframe::NativeOptions::default(),
        |ctx, _| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.centered_and_justified(|ui| ui.heading("Hello, world!"));
            });
        },
    )
}
