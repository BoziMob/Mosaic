use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};
use std::{fs, path::PathBuf};

const SYSTEM_UI: &str = "system-ui";

pub(crate) fn install(ctx: &Context) {
    let Some((path, index)) = system_ui_font() else {
        return;
    };
    let Ok(bytes) = fs::read(path) else {
        return;
    };
    // egui panics on invalid font data. Keep its defaults if parsing fails.
    if ab_glyph::FontRef::try_from_slice_and_index(&bytes, index).is_err() {
        return;
    }
    let mut font = FontData::from_owned(bytes);
    font.index = index;

    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(SYSTEM_UI.into(), font.into());
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, SYSTEM_UI.into());
    ctx.set_fonts(fonts);
}

fn system_ui_font() -> Option<(PathBuf, u32)> {
    if cfg!(target_os = "macos") {
        // SF Pro is supplied by macOS and loaded at runtime.
        Some((PathBuf::from("/System/Library/Fonts/SFNS.ttf"), 0))
    } else if cfg!(target_os = "linux") {
        let output = std::process::Command::new("fc-match")
            .args(["--format", "%{index}\n%{file}", "sans-serif:scalable=true"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let matched = std::str::from_utf8(&output.stdout).ok()?;
        let (index, path) = matched.split_once('\n')?;
        // Fontconfig stores the collection face in the low 16 bits.
        Some((PathBuf::from(path), index.parse::<u32>().ok()? & 0xffff))
    } else {
        None
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use eframe::egui::{self, FontId};

    #[test]
    fn sf_pro_is_the_primary_interface_font() {
        let ctx = Context::default();
        install(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts_mut(|fonts| {
                let defaults = FontDefinitions::default();
                let families = &fonts.definitions().families;
                let proportional = &families[&FontFamily::Proportional];
                assert_eq!(proportional[0], SYSTEM_UI);
                assert_eq!(
                    proportional[1..],
                    defaults.families[&FontFamily::Proportional]
                );
                assert_eq!(
                    families[&FontFamily::Monospace],
                    defaults.families[&FontFamily::Monospace]
                );
                assert!(fonts.glyph_width(&FontId::proportional(14.0), 'M') > 0.0);
            });
        });
    }
}
