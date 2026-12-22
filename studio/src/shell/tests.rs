use super::*;
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};

fn frame(
    ctx: &egui::Context,
    events: Vec<Event>,
    mut draw: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(940.0, 660.0))),
            events,
            ..Default::default()
        },
        |ctx| draw(ctx),
    )
}

fn text_position(output: &egui::FullOutput, text: &str) -> Pos2 {
    fn find(shape: &egui::Shape, text: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(shape) if shape.galley.job.text.trim() == text => {
                Some(shape.pos + shape.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, text)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|shape| find(&shape.shape, text))
        .unwrap_or_else(|| panic!("text not found: {text}"))
}

fn click(ctx: &egui::Context, pos: Pos2, mut draw: impl FnMut(&egui::Context)) -> egui::FullOutput {
    frame(ctx, vec![Event::PointerMoved(pos)], &mut draw);
    let _ = frame(
        ctx,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        &mut draw,
    );
    frame(
        ctx,
        vec![Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        draw,
    )
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn menu_frame(
    studio: &Studio,
    ctx: &egui::Context,
    events: Vec<Event>,
) -> (egui::FullOutput, Option<Command>) {
    let mut command = None;
    let output = frame(ctx, events, |ctx| command = studio.menu(ctx));
    (output, command)
}

#[test]
fn file_menu_uses_shared_availability() {
    let ctx = egui::Context::default();
    let mut studio = Studio::new(&ctx, image::RgbaImage::new(1, 1)).unwrap();
    let (output, _) = menu_frame(&studio, &ctx, vec![]);
    let file = text_position(&output, "File");
    let mut chosen = None;
    let mut draw = |ctx: &egui::Context| chosen = studio.menu(ctx);
    click(&ctx, file, &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    let validate = text_position(&output, "Validate Project…");
    click(&ctx, validate, &mut draw);
    assert_eq!(chosen, Some(Command::ValidateProject));

    studio.core.execute(Command::ValidateProject);
    let (output, _) = menu_frame(&studio, &ctx, vec![]);
    let file = text_position(&output, "File");
    let mut chosen = None;
    let mut draw = |ctx: &egui::Context| chosen = studio.menu(ctx);
    click(&ctx, file, &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    let validate = text_position(&output, "Validate Project…");
    click(&ctx, validate, &mut draw);
    assert_eq!(chosen, None);
    assert!(
        !studio
            .core
            .availability(Command::ValidateProject)
            .is_enabled()
    );
}

#[test]
fn status_shows_progress_and_cancels_with_details_closed() {
    let ctx = egui::Context::default();
    let mut studio = Studio::new(&ctx, image::RgbaImage::new(1, 1)).unwrap();
    let Some(Effect::PickProject { request }) = studio.core.execute(Command::ValidateProject)
    else {
        panic!("expected picker");
    };
    studio
        .core
        .project_picked(request, Some("missing/mosaic-project.json".into()));
    assert!(!studio.core.state().details_visible);
    let mut chosen = None;
    let mut draw = |ctx: &egui::Context| chosen = studio.status(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    let _progress = text_position(&output, "Validating project");
    let cancel = text_position(&output, "Cancel");
    click(&ctx, cancel, &mut draw);
    assert_eq!(chosen, Some(Command::Cancel));
    studio.core.execute(chosen.unwrap());
    assert_eq!(
        studio.core.state().result,
        Some(ValidationResult::Cancelled)
    );
}

fn shortcut(
    studio: &Studio,
    ctx: &egui::Context,
    key_code: Key,
    modifiers: Modifiers,
) -> Option<Command> {
    let mut command = None;
    frame(ctx, vec![key(key_code, modifiers)], |ctx| {
        command = studio.keyboard(ctx)
    });
    command
}

#[test]
fn shortcut_and_modal_respect_availability() {
    let ctx = egui::Context::default();
    let mut studio = Studio::new(&ctx, image::RgbaImage::new(1, 1)).unwrap();
    assert_eq!(
        shortcut(&studio, &ctx, Key::O, Modifiers::COMMAND),
        Some(Command::ValidateProject)
    );
    studio.core.execute(Command::ValidateProject);
    assert_eq!(shortcut(&studio, &ctx, Key::O, Modifiers::COMMAND), None);
    studio.core.execute(Command::Cancel);
    studio.about = true;
    assert_eq!(shortcut(&studio, &ctx, Key::O, Modifiers::COMMAND), None);
}

#[test]
fn keyboard_palette_selects_only_available_commands() {
    let ctx = egui::Context::default();
    let mut studio = Studio::new(&ctx, image::RgbaImage::new(1, 1)).unwrap();
    assert_eq!(
        shortcut(
            &studio,
            &ctx,
            Key::P,
            Modifiers {
                shift: true,
                ..Modifiers::COMMAND
            }
        ),
        Some(Command::CommandPalette)
    );
    assert_eq!(
        studio.core.execute(Command::CommandPalette),
        Some(Effect::CommandPalette)
    );
    studio.palette = Some(palette::Palette::default());
    let palette_frame = |studio: &mut Studio, events| {
        let mut command = None;
        frame(&ctx, events, |ctx| command = studio.palette(ctx));
        command
    };
    palette_frame(&mut studio, vec![]);
    palette_frame(&mut studio, vec![]);
    palette_frame(&mut studio, vec![key(Key::ArrowDown, Modifiers::NONE)]);
    palette_frame(&mut studio, vec![key(Key::ArrowUp, Modifiers::NONE)]);
    assert_eq!(
        palette_frame(&mut studio, vec![key(Key::Enter, Modifiers::NONE)]),
        Some(Command::ValidateProject)
    );

    studio.palette = Some(palette::Palette::default());
    palette_frame(&mut studio, vec![]);
    palette_frame(&mut studio, vec![]);
    palette_frame(&mut studio, vec![Event::Text("Toggle Theme".into())]);
    assert_eq!(
        palette_frame(&mut studio, vec![key(Key::Enter, Modifiers::NONE)]),
        Some(Command::ToggleTheme)
    );

    let Some(Effect::PickProject { request }) = studio.core.execute(Command::ValidateProject)
    else {
        panic!("expected picker");
    };
    studio
        .core
        .project_picked(request, Some("missing/mosaic-project.json".into()));
    studio.palette = Some(palette::Palette::default());
    palette_frame(&mut studio, vec![]);
    palette_frame(&mut studio, vec![Event::Text("Validate Project".into())]);
    assert_eq!(
        palette_frame(&mut studio, vec![key(Key::Enter, Modifiers::NONE)]),
        None
    );
    assert!(studio.palette.is_some());
    palette_frame(&mut studio, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(studio.palette.is_none());
    assert_eq!(shortcut(&studio, &ctx, Key::O, Modifiers::COMMAND), None);
}

#[test]
fn clicking_outside_palette_dismisses_without_a_command() {
    let ctx = egui::Context::default();
    let mut studio = Studio::new(&ctx, image::RgbaImage::new(1, 1)).unwrap();
    studio.palette = Some(palette::Palette::default());
    let mut command = None;
    let mut draw = |ctx: &egui::Context| command = studio.palette(ctx);
    frame(&ctx, vec![], &mut draw);
    frame(&ctx, vec![], &mut draw);
    click(&ctx, egui::pos2(5.0, 650.0), &mut draw);
    assert_eq!(command, None);
    assert!(studio.palette.is_none());
}
