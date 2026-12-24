use eframe::egui::{Context, FontData, FontDefinitions, FontFamily, FontId};
use std::{fs, path::PathBuf};

const SYSTEM_UI: &str = "system-ui";
const MEDIUM_UI: &str = "medium-ui";

pub(crate) fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let regular = if cfg!(target_os = "macos") {
        Some((PathBuf::from("/System/Library/Fonts/SFNS.ttf"), 0))
    } else {
        fontconfig_match("sans-serif:scalable=true")
    };
    if let Some(font) = regular.and_then(load_font) {
        fonts.font_data.insert(SYSTEM_UI.into(), font.into());
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, SYSTEM_UI.into());
    }
    let medium = if cfg!(target_os = "macos") {
        // Helvetica Neue Medium is a static face in the system collection.
        Some((PathBuf::from("/System/Library/Fonts/HelveticaNeue.ttc"), 10))
    } else {
        fontconfig_match("sans-serif:scalable=true:weight=medium")
    };
    if let Some(font) = medium.and_then(load_font) {
        let mut fallback = fonts.families[&FontFamily::Proportional].clone();
        fallback.insert(0, MEDIUM_UI.into());
        fonts.font_data.insert(MEDIUM_UI.into(), font.into());
        fonts
            .families
            .insert(FontFamily::Name(MEDIUM_UI.into()), fallback);
    }
    ctx.set_fonts(fonts);
}

pub(crate) fn medium_ui(ctx: &Context, size: f32) -> FontId {
    let family = FontFamily::Name(MEDIUM_UI.into());
    if ctx.fonts(|fonts| fonts.definitions().families.contains_key(&family)) {
        FontId::new(size, family)
    } else {
        FontId::proportional(size)
    }
}

fn load_font((path, index): (PathBuf, u32)) -> Option<FontData> {
    let bytes = fs::read(path).ok()?;
    // egui panics on invalid font data. Keep its defaults if parsing fails.
    ab_glyph::FontRef::try_from_slice_and_index(&bytes, index).ok()?;
    let mut font = FontData::from_owned(bytes);
    font.index = index;
    Some(font)
}

fn fontconfig_match(pattern: &str) -> Option<(PathBuf, u32)> {
    if cfg!(target_os = "linux") {
        let output = std::process::Command::new("fc-match")
            .args(["--format", "%{index}\n%{file}", pattern])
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
            assert_eq!(
                medium_ui(ctx, 13.0).family,
                FontFamily::Name(MEDIUM_UI.into())
            );
        });
    }
}
