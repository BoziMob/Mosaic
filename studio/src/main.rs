mod fonts;
mod shell;

use eframe::egui;

fn main() -> eframe::Result {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--version")
    {
        println!("{} {}", env!("CARGO_PKG_NAME"), shell::VERSION);
        return Ok(());
    }

    let image = shell::logo_image();
    let rgba = image.to_rgba8();
    let icon = egui::IconData {
        rgba: rgba.clone().into_raw(),
        width: image.width(),
        height: image.height(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([940.0, 660.0])
            .with_min_inner_size([340.0, 360.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "Mosaic Studio",
        options,
        Box::new(|cc| {
            fonts::install(&cc.egui_ctx);
            Ok(Box::new(shell::Studio::new(&cc.egui_ctx, rgba)?))
        }),
    )
}
