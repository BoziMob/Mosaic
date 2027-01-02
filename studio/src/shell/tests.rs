use super::*;
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
use std::time::{Duration, Instant};
use studio_core::{Profile, Template, ValidationResult};

pub(super) fn test_studio(ctx: &egui::Context) -> (Studio, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::with_store_path(dir.path().join("studio.sqlite3"), || {}).unwrap();
    let mut studio = Studio::with_core(ctx, image::RgbaImage::new(1, 1), core);
    finish_work(&mut studio);
    (studio, dir)
}

pub(super) fn finish_work(studio: &mut Studio) {
    drain_work(studio);
    let deadline = Instant::now() + Duration::from_secs(10);
    while matches!(studio.core.state().task, Some(TaskStatus::Running { .. })) {
        studio.core.drain();
        assert!(Instant::now() < deadline, "Studio validation timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(studio.core.state().error, None);
}

fn drain_work(studio: &mut Studio) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while studio.core.state().busy {
        studio.core.drain();
        assert!(Instant::now() < deadline, "Studio worker timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub(super) fn frame(
    ctx: &egui::Context,
    events: Vec<Event>,
    draw: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    frame_with_modifiers(ctx, events, Modifiers::NONE, draw)
}

fn frame_with_modifiers(
    ctx: &egui::Context,
    events: Vec<Event>,
    modifiers: Modifiers,
    mut draw: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(940.0, 660.0))),
            events,
            modifiers,
            ..Default::default()
        },
        |ctx| draw(ctx),
    )
}

pub(super) fn text_position(output: &egui::FullOutput, text: &str) -> Pos2 {
    find_text_position(output, text).unwrap_or_else(|| panic!("text not found: {text}"))
}

fn find_text_position(output: &egui::FullOutput, text: &str) -> Option<Pos2> {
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
}

fn icon_positions(output: &egui::FullOutput, ctx: &egui::Context, name: &str) -> Vec<Pos2> {
    let id = egui::Id::new(("lucide-texture", name));
    let Some(texture) = ctx.data_mut(|data| data.get_temp::<egui::TextureHandle>(id)) else {
        return Vec::new();
    };
    output
        .shapes
        .iter()
        .filter(|shape| shape.shape.texture_id() == texture.id())
        .map(|shape| shape.shape.visual_bounding_rect().center())
        .collect()
}

fn icon_position(output: &egui::FullOutput, ctx: &egui::Context, name: &str) -> Pos2 {
    icon_positions(output, ctx, name)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("Icon not found: {name}"))
}

fn explorer_more(output: &egui::FullOutput, ctx: &egui::Context) -> Pos2 {
    icon_positions(output, ctx, "ellipsis")
        .into_iter()
        .find(|pos| pos.x < 300.0)
        .expect("Explorer actions icon")
}

pub(super) fn click(
    ctx: &egui::Context,
    pos: Pos2,
    draw: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    pointer_click(ctx, pos, egui::PointerButton::Primary, draw)
}

fn pointer_click(
    ctx: &egui::Context,
    pos: Pos2,
    button: egui::PointerButton,
    mut draw: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    frame(ctx, vec![Event::PointerMoved(pos)], &mut draw);
    let _ = frame(
        ctx,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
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
            button,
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

#[cfg(unix)]
#[test]
fn details_host_terminal_sends_input_and_stops_the_shell() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let project = dir.path().join("demo");
    studio
        .core
        .create_project(project.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    frame(&ctx, vec![], &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    let host = text_position(&output, "Host Terminal");
    click(&ctx, host, &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    let start = text_position(&output, "Start Shell");
    click(&ctx, start, &mut draw);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let output = frame(&ctx, vec![], &mut draw);
        if output.platform_output.ime.is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "terminal screen did not gain focus"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let command = |command: &str, draw: &mut _| {
        frame(
            &ctx,
            vec![
                Event::Text(command.into()),
                key(Key::Enter, Modifiers::NONE),
            ],
            draw,
        );
    };
    command(
        "printf ready > terminal-test.txt; printf '\\033[32m\\121\\033[0m\\n'",
        &mut draw,
    );
    loop {
        let output = frame(&ctx, vec![], &mut draw);
        let green_q = output.shapes.iter().any(|shape| {
            if let egui::Shape::Text(text) = &shape.shape
                && text.galley.job.text == "Q"
            {
                let color = text.galley.job.sections[0].format.color;
                return color.g() > color.r() && color.g() > color.b();
            }
            false
        });
        if green_q {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "terminal did not render green output"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        std::fs::read_to_string(project.join("terminal-test.txt")).unwrap(),
        "ready"
    );

    command(
        "sh -c 'printf waiting > terminal-sleep.txt; exec sleep 30'",
        &mut draw,
    );
    while !project.join("terminal-sleep.txt").exists() {
        assert!(Instant::now() < deadline, "terminal did not start sleep");
        std::thread::sleep(Duration::from_millis(20));
    }
    let control = Modifiers {
        command: cfg!(target_os = "linux"),
        ..Modifiers::CTRL
    };
    let interrupt = if cfg!(target_os = "linux") {
        Event::Copy
    } else {
        key(Key::C, control)
    };
    frame_with_modifiers(&ctx, vec![interrupt], control, &mut draw);
    command(
        "sh -c 'cat > terminal-cat.txt; printf eof > terminal-eof.txt'",
        &mut draw,
    );
    while !project.join("terminal-cat.txt").exists() {
        assert!(Instant::now() < deadline, "Ctrl+C did not interrupt sleep");
        std::thread::sleep(Duration::from_millis(20));
    }
    frame(&ctx, vec![key(Key::D, control)], &mut draw);
    while !std::fs::read_to_string(project.join("terminal-eof.txt"))
        .is_ok_and(|content| content == "eof")
    {
        assert!(Instant::now() < deadline, "Ctrl+D did not signal EOF");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(studio.terminals.input_focused(&ctx));
    let close_details = shortcut(&studio, &ctx, Key::Escape, Modifiers::SHIFT);
    assert_eq!(close_details, Some(Command::ToggleDetails));
    studio.core.execute(close_details.unwrap());
    assert!(!studio.core.workspace_mut().unwrap().details_visible);
    assert!(studio.core.workspace_mut().unwrap().explorer_visible);
    studio.core.execute(Command::ToggleDetails);
    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, icon_position(&output, &ctx, "square"), &mut draw);
    loop {
        let output = frame(&ctx, vec![], &mut draw);
        if find_text_position(&output, "Stopped").is_some() {
            icon_position(&output, &ctx, "rotate-ccw");
            break;
        }
        assert!(Instant::now() < deadline, "terminal did not stop");
        std::thread::sleep(Duration::from_millis(20));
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
    let (mut studio, _dir) = test_studio(&ctx);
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
fn validating_an_open_project_reveals_details_and_uses_the_current_project() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);

    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    click(&ctx, text_position(&output, "Host Terminal"), |ctx| {
        studio.workspace(ctx)
    });
    studio.core.execute(Command::ToggleDetails);
    assert!(!studio.core.workspace_mut().unwrap().details_visible);

    let (output, _) = menu_frame(&studio, &ctx, vec![]);
    let mut chosen = None;
    let mut draw = |ctx: &egui::Context| chosen = studio.menu(ctx);
    click(&ctx, text_position(&output, "File"), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Validate Project…"), &mut draw);
    assert_eq!(chosen, Some(Command::ValidateProject));
    assert!(studio.build_command(chosen.unwrap()));
    assert!(studio.core.workspace_mut().unwrap().details_visible);
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    text_position(&output, "Project Validation");
    let output = frame(&ctx, vec![], |ctx| {
        studio.status(ctx);
    });
    text_position(&output, "Preparing project validation");

    studio.advance_build();
    let deadline = Instant::now() + Duration::from_secs(10);
    while studio.core.state().result.is_none() {
        studio.core.drain();
        assert!(Instant::now() < deadline, "validation did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        matches!(
            &studio.core.state().result,
            Some(ValidationResult::Valid { path, .. }) if *path == root.canonicalize().unwrap().join("mosaic-project.json")
        ),
        "unexpected result: {:?}",
        studio.core.state().result
    );
    assert!(studio.picker.is_none());
}

#[test]
fn validation_tab_can_validate_the_current_project() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("demo"), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let validate = text_position(&output, "Validate Project");
    let heading = text_position(&output, "Project Validation");
    assert!(validate.x > 800.0, "button should be at the right edge");
    assert!(
        (validate.y - heading.y).abs() < 8.0,
        "button should share the header row"
    );
    click(&ctx, validate, |ctx| studio.workspace(ctx));
    assert_eq!(
        studio.pending_command.take(),
        Some(Command::ValidateProject)
    );
    assert!(studio.build_command(Command::ValidateProject));
    studio.advance_build();
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    text_position(&output, "Validating project");
    click(&ctx, text_position(&output, "Validate Project"), |ctx| {
        studio.workspace(ctx)
    });
    assert_eq!(studio.pending_command.take(), None);
    finish_work(&mut studio);
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    text_position(&output, "Valid project");
}

#[test]
fn tools_menu_opens_devices_without_a_project() {
    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
    let (output, _) = menu_frame(&studio, &ctx, vec![]);
    let mut chosen = None;
    let mut draw = |ctx: &egui::Context| chosen = studio.menu(ctx);
    click(&ctx, text_position(&output, "Tools"), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Devices"), &mut draw);
    assert_eq!(chosen, Some(Command::Devices));
    assert_eq!(studio.core.execute(Command::Devices), Some(Effect::Devices));
    assert!(!studio.availability(Command::LaunchQemu).is_enabled());
}

#[test]
fn status_shows_progress_and_cancels_with_details_closed() {
    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
    let idle = frame(&ctx, vec![], |ctx| {
        studio.status(ctx);
    });
    assert!(find_text_position(&idle, "Cancel").is_none());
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
    let cancelled = frame(&ctx, vec![], |ctx| {
        studio.status(ctx);
    });
    assert!(find_text_position(&cancelled, "Cancel").is_none());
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
    let (mut studio, _dir) = test_studio(&ctx);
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
fn customized_shortcuts_drive_dispatch_and_labels() {
    use super::keybindings;

    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
    let primary = keybindings::capture(Key::F6, Modifiers::NONE).unwrap();
    let alternate = keybindings::capture(Key::F7, Modifiers::SHIFT).unwrap();
    let unassigned = keybindings::capture(Key::F8, Modifiers::NONE).unwrap();
    studio
        .core
        .set_shortcut_overrides(
            [
                (
                    Command::ValidateProject.id().into(),
                    vec![primary.clone(), alternate],
                ),
                (Command::NewProject.id().into(), vec![]),
                (Command::ToggleTheme.id().into(), vec![unassigned]),
            ]
            .into(),
        )
        .unwrap();
    finish_work(&mut studio);

    assert_eq!(shortcut(&studio, &ctx, Key::O, Modifiers::COMMAND), None);
    assert_eq!(shortcut(&studio, &ctx, Key::N, Modifiers::COMMAND), None);
    assert_eq!(
        shortcut(&studio, &ctx, Key::F6, Modifiers::NONE),
        Some(Command::ValidateProject)
    );
    assert_eq!(
        shortcut(&studio, &ctx, Key::F7, Modifiers::SHIFT),
        Some(Command::ValidateProject)
    );
    assert_eq!(
        shortcut(&studio, &ctx, Key::F8, Modifiers::NONE),
        Some(Command::ToggleTheme)
    );
    assert_eq!(
        studio.shortcut_label(&ctx, Command::ValidateProject),
        Some(keybindings::format(&ctx, &primary))
    );
    assert_eq!(studio.shortcut_label(&ctx, Command::NewProject), None);

    studio.about = true;
    assert_eq!(shortcut(&studio, &ctx, Key::F6, Modifiers::NONE), None);
}

#[test]
fn close_shortcut_targets_the_active_tab() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("demo"), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    workspace::open_tab(
        studio.core.workspace_mut().unwrap(),
        std::path::Path::new("mosaic-project.json"),
    );
    let command = shortcut(&studio, &ctx, Key::W, Modifiers::COMMAND).unwrap();
    assert_eq!(command, Command::CloseTab);
    assert!(studio.editor_command(command));
    assert!(
        studio
            .core
            .state()
            .project
            .as_ref()
            .unwrap()
            .workspace
            .tabs
            .is_empty()
    );
    assert_eq!(shortcut(&studio, &ctx, Key::W, Modifiers::COMMAND), None);
}

#[test]
fn shift_escape_closes_only_the_active_or_visible_pane() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let close_pane = |studio: &Studio| {
        let mut release = key(Key::Escape, Modifiers::SHIFT);
        if let Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        let mut command = None;
        frame(
            &ctx,
            vec![release, key(Key::Escape, Modifiers::SHIFT)],
            |ctx| command = studio.keyboard(ctx),
        );
        command
    };
    assert_eq!(close_pane(&studio), None);
    studio
        .core
        .create_project(dir.path().join("demo"), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    assert_eq!(shortcut(&studio, &ctx, Key::Escape, Modifiers::NONE), None);
    studio.about = true;
    assert_eq!(close_pane(&studio), None);
    studio.about = false;
    frame(&ctx, vec![], |ctx| {
        egui::Modal::new(egui::Id::new("project-file-operation")).show(ctx, |ui| {
            ui.label("Rename");
        });
    });
    assert_eq!(close_pane(&studio), None);
    let command = close_pane(&studio).unwrap();
    assert_eq!(command, Command::ToggleDetails);
    studio.core.execute(command);
    assert!(!studio.core.workspace_mut().unwrap().details_visible);
    assert_eq!(shortcut(&studio, &ctx, Key::Escape, Modifiers::SHIFT), None);
    assert!(studio.core.workspace_mut().unwrap().explorer_visible);
    let command = close_pane(&studio).unwrap();
    assert_eq!(command, Command::ToggleProjectExplorer);
    studio.core.execute(command);
    assert!(!studio.core.workspace_mut().unwrap().explorer_visible);
    assert_eq!(close_pane(&studio), None);

    studio.core.execute(Command::ToggleDetails);
    studio.core.execute(Command::ToggleProjectExplorer);
    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Project Settings"), draw);
    let command = close_pane(&studio).unwrap();
    assert_eq!(command, Command::ToggleProjectExplorer);
    studio.core.execute(command);
    let command = close_pane(&studio).unwrap();
    assert_eq!(command, Command::ToggleDetails);
    studio.core.execute(command);
    assert_eq!(close_pane(&studio), None);
}

#[test]
fn keyboard_palette_selects_only_available_commands() {
    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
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
        Some(Command::NewProject)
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
    let (mut studio, _dir) = test_studio(&ctx);
    studio.palette = Some(palette::Palette::default());
    let mut command = None;
    let mut draw = |ctx: &egui::Context| command = studio.palette(ctx);
    frame(&ctx, vec![], &mut draw);
    frame(&ctx, vec![], &mut draw);
    click(&ctx, egui::pos2(5.0, 650.0), &mut draw);
    assert_eq!(command, None);
    assert!(studio.palette.is_none());
}

#[test]
fn workspace_toolbar_menus_and_recent_switch_work_in_both_themes() {
    let dark = egui::Visuals {
        text_edit_bg_color: Some(Color32::from_gray(24)),
        ..egui::Visuals::dark()
    };
    for visuals in [egui::Visuals::light(), dark] {
        let ctx = egui::Context::default();
        ctx.set_visuals(visuals);
        let (mut studio, dir) = test_studio(&ctx);
        let recent = dir.path().join("recent");
        studio
            .core
            .create_project(recent.clone(), "Recent Demo".into(), Template::HelloWorld);
        finish_work(&mut studio);
        studio.core.execute(Command::CloseProject);
        finish_work(&mut studio);
        studio.core.create_project(
            dir.path().join("current"),
            "Current Demo".into(),
            Template::HelloWorld,
        );
        finish_work(&mut studio);
        studio.core.workspace_mut().unwrap().explorer_visible = false;
        let toolbar = egui::Id::new(("workspace", studio.core.state().session)).with("toolbar");
        let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
        let output = frame(&ctx, vec![], &mut draw);
        let panel = egui::containers::panel::PanelState::load(&ctx, toolbar).unwrap();
        assert!((36.0..=40.0).contains(&panel.rect.height()));

        let editor_position = text_position(&output, "Open Project Settings");
        let visuals = &ctx.style().visuals;
        let editor_fill = visuals.text_edit_bg_color();
        assert_ne!(editor_fill, visuals.panel_fill);
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Rect(rect)
                if rect.rect.contains(editor_position) && rect.fill == editor_fill)
        }));
        assert!(panel.rect.contains(text_position(&output, "Build Image")));
        let ellipsis = egui::pos2(panel.rect.right() - 24.0, panel.rect.center().y);
        click(&ctx, ellipsis, &mut draw);
        let output = frame(&ctx, vec![], &mut draw);
        let history = text_position(&output, Command::BuildHistory.title());
        click(&ctx, history, &mut draw);
        assert_eq!(studio.pending_command, Some(Command::BuildHistory));

        let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
        let output = frame(&ctx, vec![], &mut draw);
        let project = text_position(&output, "Current Demo");
        click(&ctx, project, &mut draw);
        let output = frame(&ctx, vec![], &mut draw);
        text_position(&output, "Open Project…");
        text_position(&output, "Close Project");
        let settings = text_position(&output, "Project Settings");
        assert!(settings.y > panel.rect.bottom());
        click(&ctx, settings, &mut draw);
        assert_eq!(
            studio.core.workspace_mut().unwrap().active_tab.as_deref(),
            Some(std::path::Path::new("mosaic-project.json")),
        );

        let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
        let output = frame(&ctx, vec![], &mut draw);
        let version_field = text_position(&output, "0.1.0");
        let (fill, border) = if ctx.style().visuals.dark_mode {
            (40, 116)
        } else {
            (248, 135)
        };
        let fill = Color32::from_gray(fill);
        assert_ne!(fill, editor_fill);
        let has_field = |output: &egui::FullOutput, stroke| {
            output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Rect(rect)
                    if rect.rect.contains(version_field) && rect.fill == fill && rect.stroke == stroke)
            })
        };
        assert!(has_field(
            &output,
            egui::Stroke::new(1.0_f32, Color32::from_gray(border))
        ));
        click(&ctx, version_field, &mut draw);
        let output = frame(&ctx, vec![], &mut draw);
        assert!(has_field(&output, ctx.style().visuals.selection.stroke));
        click(&ctx, project, &mut draw);
        let output = frame(&ctx, vec![], &mut draw);
        click(&ctx, text_position(&output, "Recent Demo"), &mut draw);
        finish_work(&mut studio);
        assert!(studio.core.state().project.is_none());
        studio.finish_project_switch();
        finish_work(&mut studio);
        assert_eq!(
            studio.core.state().project.as_ref().unwrap().root,
            recent.canonicalize().unwrap()
        );
    }
}

#[test]
fn project_workspace_restores_tabs_expansion_and_layout_controls() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let project = dir.path().join("demo");
    studio
        .core
        .create_project(project.clone(), "Demo".into(), Template::HelloWorld);
    finish_work(&mut studio);
    studio.core.execute(Command::CloseProject);
    finish_work(&mut studio);
    let project_file = project.join("mosaic-project.json");
    let manifest = std::fs::read_to_string(&project_file).unwrap();
    std::fs::write(
        &project_file,
        manifest.replace("\"qemu\"", "\"qemu\", \"raspberrypi4\""),
    )
    .unwrap();
    studio.core.open_recent(project_file.clone());
    finish_work(&mut studio);

    for label in [
        "Project Settings",
        "Bundles",
        "Hello Application",
        "Manifest",
    ] {
        let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
        let position = text_position(&output, label);
        click(&ctx, position, |ctx| studio.workspace(ctx));
    }
    let mut draw = |ctx: &egui::Context| {
        if let Some(command) = studio.status(ctx) {
            studio.core.execute(command);
        }
        studio.workspace(ctx);
    };
    let output = frame(&ctx, vec![], &mut draw);
    let details = text_position(&output, "Details");
    click(&ctx, details, &mut draw);

    let drag_start = Pos2::new(254.0, 250.0);
    let drag_end = Pos2::new(299.0, 250.0);
    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    let _ = frame(&ctx, vec![Event::PointerMoved(drag_start)], &mut draw);
    let _ = frame(
        &ctx,
        vec![Event::PointerButton {
            pos: drag_start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
        &mut draw,
    );
    let _ = frame(&ctx, vec![Event::PointerMoved(drag_end)], &mut draw);
    let _ = frame(
        &ctx,
        vec![Event::PointerButton {
            pos: drag_end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        &mut draw,
    );
    let before = studio
        .core
        .state()
        .project
        .as_ref()
        .unwrap()
        .workspace
        .clone();
    assert_eq!(before.tabs.len(), 2);
    assert!(
        before.explorer_width > 240.0,
        "Explorer should resize after dragging"
    );
    assert_eq!(
        before.active_tab.as_deref(),
        Some(std::path::Path::new("apps/hello-world/mosaic-app.json"))
    );
    assert_eq!(
        before.expanded,
        ["apps", "apps/hello-world"].map(std::path::PathBuf::from)
    );
    assert!(!before.details_visible);
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let configuration = text_position(&output, "Development (2 targets)");
    click(&ctx, configuration, |ctx| studio.workspace(ctx));
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let production = text_position(&output, "Production");
    click(&ctx, production, |ctx| studio.workspace(ctx));
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let raspberry_pi = text_position(&output, "raspberrypi4");
    click(&ctx, raspberry_pi, |ctx| studio.workspace(ctx));
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    text_position(&output, "Production (QEMU)");
    studio.core.execute(Command::CloseProject);
    finish_work(&mut studio);
    assert!(studio.core.state().project.is_none());

    studio.core.open_recent(project_file);
    finish_work(&mut studio);
    let restored = &studio.core.state().project.as_ref().unwrap().workspace;
    assert_eq!(restored.active_tab, before.active_tab);
    assert_eq!(restored.tabs, before.tabs);
    assert_eq!(restored.expanded, before.expanded);
    assert_eq!(restored.explorer_width, before.explorer_width);
    assert!(!restored.details_visible);
    assert_eq!(restored.profile, Profile::Prod);
    assert_eq!(restored.targets, ["qemu"]);
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    text_position(&output, "Production (QEMU)");
    text_position(&output, "Manifest");

    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    let explorer = Pos2::new(17.0, 63.0);
    click(&ctx, explorer, &mut draw);
    assert!(!studio.core.workspace_mut().unwrap().explorer_visible);
    click(&ctx, explorer, |ctx| studio.workspace(ctx));
    assert!(studio.core.workspace_mut().unwrap().explorer_visible);

    let (output, _) = menu_frame(&studio, &ctx, vec![]);
    let view = text_position(&output, "View");
    let mut chosen = None;
    let mut draw_menu = |ctx: &egui::Context| chosen = studio.menu(ctx);
    click(&ctx, view, &mut draw_menu);
    let output = frame(&ctx, vec![], &mut draw_menu);
    let toggle = text_position(&output, "Toggle Project Explorer");
    click(&ctx, toggle, &mut draw_menu);
    assert_eq!(chosen, Some(Command::ToggleProjectExplorer));
    studio.core.execute(chosen.unwrap());
    assert!(!studio.core.workspace_mut().unwrap().explorer_visible);

    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    let settings_tab = text_position(&output, "Project Settings");
    let settings_close = icon_positions(&output, &ctx, "x")
        .into_iter()
        .filter(|pos| pos.x > settings_tab.x && (pos.y - settings_tab.y).abs() < 2.0)
        .min_by(|a, b| a.x.total_cmp(&b.x))
        .expect("Settings close icon");
    click(&ctx, settings_tab, &mut draw);
    assert_eq!(
        studio.core.workspace_mut().unwrap().active_tab.as_deref(),
        Some(std::path::Path::new("mosaic-project.json"))
    );
    click(&ctx, settings_close, |ctx| studio.workspace(ctx));
    let workspace = studio.core.workspace_mut().unwrap();
    let manifest = std::path::Path::new("apps/hello-world/mosaic-app.json");
    assert_eq!(workspace.tabs, [manifest]);
    assert_eq!(workspace.active_tab.as_deref(), Some(manifest));

    let narrow_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(340.0, 360.0));
    let mut narrow_frame = || {
        ctx.run(
            RawInput {
                screen_rect: Some(narrow_rect),
                ..Default::default()
            },
            |ctx| studio.workspace(ctx),
        )
    };
    narrow_frame();
    let output = narrow_frame();
    assert!(narrow_rect.contains(text_position(&output, "Production (QEMU)")));
}

#[test]
fn explorer_switches_views_and_opens_a_source_tab() {
    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("demo"), "Demo".into(), Template::HelloWorld);
    finish_work(&mut studio);

    let wait_for = |studio: &mut Studio, label: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
            if let Some(position) = find_text_position(&output, label) {
                break position;
            }
            assert!(Instant::now() < deadline, "text not found: {label}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    for label in [
        "Bundles",
        "Hello Application",
        "Application (hello-application)",
        "src",
        "main.cpp",
    ] {
        let position = wait_for(&mut studio, label);
        if label == "main.cpp" {
            let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
            let icon = icon_position(&output, &ctx, "file-code");
            assert!(icon.x < position.x && (icon.y - position.y).abs() < 12.0);
        }
        click(&ctx, position, |ctx| studio.workspace(ctx));
    }
    let workspace = studio.core.workspace_mut().unwrap();
    assert_eq!(
        workspace.active_tab.as_deref(),
        Some(std::path::Path::new("apps/hello-world/app/src/main.cpp"))
    );

    for narrow in [false, true] {
        if narrow {
            let width = studio.core.workspace_mut().unwrap().explorer_width;
            let start = Pos2::new(34.0 + width, 250.0);
            let end = Pos2::new(90.0, 250.0);
            let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
            frame(&ctx, vec![Event::PointerMoved(start)], &mut draw);
            frame(
                &ctx,
                vec![Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                }],
                &mut draw,
            );
            frame(&ctx, vec![Event::PointerMoved(end)], &mut draw);
            frame(
                &ctx,
                vec![Event::PointerButton {
                    pos: end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
                &mut draw,
            );
            assert_eq!(studio.core.workspace_mut().unwrap().explorer_width, 80.0);
        }
        for (current, next, expected) in [
            (
                "Project",
                "User files",
                studio_core::ExplorerView::UserFiles,
            ),
            (
                "User files",
                "Full filesystem",
                studio_core::ExplorerView::FullFilesystem,
            ),
            (
                "Full filesystem",
                "Project",
                studio_core::ExplorerView::Project,
            ),
        ] {
            let selector = wait_for(&mut studio, if narrow { "View" } else { current });
            click(&ctx, selector, |ctx| studio.workspace(ctx));
            let option = wait_for(&mut studio, next);
            click(&ctx, option, |ctx| studio.workspace(ctx));
            assert_eq!(studio.core.workspace_mut().unwrap().explorer_view, expected);
            if narrow {
                assert_eq!(studio.core.workspace_mut().unwrap().explorer_width, 80.0);
            }
            match expected {
                studio_core::ExplorerView::UserFiles => {
                    wait_for(&mut studio, "mosaic-project.json");
                    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
                    assert!(find_text_position(&output, ".mosaic").is_none());
                }
                studio_core::ExplorerView::FullFilesystem => {
                    wait_for(&mut studio, ".mosaic");
                }
                studio_core::ExplorerView::Project => {
                    wait_for(&mut studio, "Manifest");
                }
            }
        }
    }
}

#[test]
fn explorer_deletes_project_finder_metadata() {
    use std::{fs, path::Path};

    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let metadata = Path::new("apps/.DS_Store");
    fs::create_dir_all(root.join("apps")).unwrap();
    fs::write(root.join(metadata), [0, 1, 2]).unwrap();

    let workspace = studio.core.workspace_mut().unwrap();
    workspace.explorer_view = studio_core::ExplorerView::UserFiles;
    workspace.expanded.push("apps".into());
    workspace::open_tab(workspace, metadata);
    studio.core.execute(Command::CloseProject);
    finish_work(&mut studio);
    studio.core.open_recent(root.join("mosaic-project.json"));
    finish_work(&mut studio);
    assert!(studio.core.workspace_mut().unwrap().tabs.is_empty());

    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, ".DS_Store").is_some()
    });
    let row = text_position(&output, ".DS_Store");
    click(&ctx, row, |ctx| draw_editor(&mut studio, ctx));
    assert!(studio.core.workspace_mut().unwrap().tabs.is_empty());
    let mut draw = |ctx: &egui::Context| draw_editor(&mut studio, ctx);
    let output = context_menu_at(&ctx, row, &mut draw);
    assert!(find_text_position(&output, "Open").is_none());
    click(&ctx, text_position(&output, "Delete File…"), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    text_position(&output, "Delete File?");
    click(&ctx, text_position(&output, "Delete"), &mut draw);
    finish_work(&mut studio);
    assert!(!root.join(metadata).exists());
}

#[test]
fn explorer_scrolls_long_file_rows_in_every_view() {
    use studio_core::ExplorerView;

    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::HelloWorld);
    finish_work(&mut studio);

    let source = root.join("apps/hello-world/app");
    let name = format!("a-{}.cpp", "long-file-name-".repeat(8));
    std::fs::write(source.join(&name), "").unwrap();
    for index in 0..48 {
        std::fs::write(source.join(format!("z{index}.cpp")), "").unwrap();
    }
    let workspace = studio.core.workspace_mut().unwrap();
    workspace.explorer_width = 80.0;
    workspace.details_visible = false;
    workspace.expanded = ["apps", "apps/hello-world", "apps/hello-world/app"]
        .map(std::path::PathBuf::from)
        .to_vec();

    let mut user_files_position = None;
    for view in [
        ExplorerView::UserFiles,
        ExplorerView::Project,
        ExplorerView::FullFilesystem,
    ] {
        studio.core.workspace_mut().unwrap().explorer_view = view;
        let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
        let pointer = Pos2::new(70.0, 250.0);
        let deadline = Instant::now() + Duration::from_secs(5);
        let before = loop {
            let output = frame(&ctx, vec![Event::PointerMoved(pointer)], &mut draw);
            if let Some(position) = find_text_position(&output, &name) {
                break position;
            }
            assert!(Instant::now() < deadline, "source file missing in {view:?}");
            std::thread::sleep(Duration::from_millis(1));
        };
        let mut scroll = vec![
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(-5.0, 0.0),
                modifiers: Modifiers::NONE,
            };
            48
        ];
        scroll.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -5.0),
            modifiers: Modifiers::NONE,
        });
        frame(&ctx, scroll, &mut draw);
        let after = text_position(&frame(&ctx, vec![], &mut draw), &name);
        assert!(
            before.x - after.x >= 200.0,
            "horizontal scrolling in {view:?}"
        );
        assert!(after.y < before.y, "vertical scrolling in {view:?}");
        assert_eq!(studio.core.workspace_mut().unwrap().explorer_width, 80.0);
        if view == ExplorerView::UserFiles {
            user_files_position = Some(after);
        }
    }

    studio.core.workspace_mut().unwrap().explorer_view = ExplorerView::UserFiles;
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    assert_eq!(find_text_position(&output, &name), user_files_position);
}

fn draw_editor(studio: &mut Studio, ctx: &egui::Context) {
    studio.editor.update(&mut studio.core);
    if let Some(command) = studio.keyboard(ctx) {
        assert!(studio.editor_command(command), "unexpected {command:?}");
    }
    studio.workspace(ctx);
    studio.editor_dialogs(ctx);
}

fn editor_frame_until(
    studio: &mut Studio,
    ctx: &egui::Context,
    condition: impl Fn(&Studio, &egui::FullOutput) -> bool,
) -> egui::FullOutput {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let output = frame(ctx, vec![], |ctx| draw_editor(studio, ctx));
        if condition(studio, &output) {
            return output;
        }
        if Instant::now() >= deadline {
            let texts: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(shape) => Some(shape.galley.job.text.as_str()),
                    _ => None,
                })
                .collect();
            panic!("editor did not reach expected state. Visible text: {texts:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn source_highlighting_updates_after_editing() {
    use std::path::Path;

    fn highlighted(
        output: &egui::FullOutput,
        source: &str,
        keyword: &str,
        plain: egui::Color32,
    ) -> bool {
        fn find(shape: &egui::Shape, source: &str, keyword: &str, plain: egui::Color32) -> bool {
            match shape {
                egui::Shape::Text(shape) if shape.galley.job.text == source => {
                    let job = &shape.galley.job;
                    job.sections.iter().any(|section| {
                        job.text[section.byte_range.clone()].contains(keyword)
                            && section.format.color != plain
                    })
                }
                egui::Shape::Vec(shapes) => shapes
                    .iter()
                    .any(|shape| find(shape, source, keyword, plain)),
                _ => false,
            }
        }
        output
            .shapes
            .iter()
            .any(|shape| find(&shape.shape, source, keyword, plain))
    }

    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let path = Path::new("source.rs");
    let original = "fn main() { let x = 1; }";
    let edited = "fn main() { return 42; }";
    std::fs::write(root.join(path), original).unwrap();
    workspace::open_tab(studio.core.workspace_mut().unwrap(), path);
    let plain = ctx.style().visuals.text_color();
    editor_frame_until(&mut studio, &ctx, |_, output| {
        highlighted(output, original, "let", plain)
    });

    let id = editor::source_id(studio.core.state().session, path);
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(
        &ctx,
        vec![key(Key::A, Modifiers::COMMAND), Event::Text(edited.into())],
        |ctx| {
            draw_editor(&mut studio, ctx);
        },
    );
    editor_frame_until(&mut studio, &ctx, |_, output| {
        highlighted(output, edited, "return", plain)
    });
    assert!(studio.editor.is_dirty(path));
}

#[test]
fn framework_files_open_in_read_only_editor_tabs() {
    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let name = "Cargo.toml";
    let framework_file = studio
        .core
        .state()
        .project
        .as_ref()
        .unwrap()
        .file_policy()
        .framework_root()
        .unwrap()
        .join(name);
    let original = std::fs::read_to_string(&framework_file).unwrap();
    let workspace = studio.core.workspace_mut().unwrap();
    workspace.explorer_view = studio_core::ExplorerView::FullFilesystem;
    workspace.framework_expanded.push(std::path::PathBuf::new());
    workspace.details_visible = false;

    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, name).is_some()
    });
    let row = text_position(&output, name);
    let mut draw = |ctx: &egui::Context| draw_editor(&mut studio, ctx);
    let output = context_menu_at(&ctx, row, &mut draw);
    for label in ["Rename…", "Delete File…", "New File…"] {
        assert!(find_text_position(&output, label).is_none());
    }
    let output = click(&ctx, text_position(&output, "Copy Path"), &mut draw);
    assert_copied_path(&output, &framework_file);
    let output = context_menu_at(&ctx, row, &mut draw);
    click(&ctx, text_position(&output, "Open"), draw);
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "Read only").is_some()
    });
    assert_eq!(
        studio.core.workspace_mut().unwrap().tabs.as_slice(),
        std::slice::from_ref(&framework_file)
    );
    let id = editor::source_id(studio.core.state().session, &framework_file);
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(
        &ctx,
        vec![key(Key::A, Modifiers::COMMAND), Event::Text("draft".into())],
        |ctx| {
            draw_editor(&mut studio, ctx);
        },
    );
    assert!(!studio.editor.is_dirty(&framework_file));
    assert!(!studio.availability(Command::SaveFile).is_enabled());
    assert_eq!(std::fs::read_to_string(&framework_file).unwrap(), original);

    studio.core.execute(Command::CloseProject);
    finish_work(&mut studio);
    studio.editor.update(&mut studio.core);
    studio.core.open_recent(root.join("mosaic-project.json"));
    finish_work(&mut studio);
    assert_eq!(
        studio.core.workspace_mut().unwrap().active_tab.as_deref(),
        Some(framework_file.as_path())
    );
    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "Read only").is_some()
    });
    text_position(&output, "Framework/Cargo.toml");
    frame(&ctx, vec![key(Key::W, Modifiers::COMMAND)], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    assert!(studio.core.workspace_mut().unwrap().tabs.is_empty());
    assert!(!studio.editor.close_pending());
}

#[test]
fn control_tab_cycles_editor_tabs_and_reveals_the_active_tab() {
    use std::{fs, path::PathBuf};

    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let tabs = ["first", "second", "third"].map(|name| {
        let stem = format!("{name}-").repeat(16);
        PathBuf::from(format!("{stem}.rs"))
    });
    for path in &tabs {
        fs::write(root.join(path), "source").unwrap();
    }
    let workspace = studio.core.workspace_mut().unwrap();
    workspace::open_tab(workspace, &tabs[0]);
    assert_eq!(shortcut(&studio, &ctx, Key::Tab, Modifiers::CTRL), None);
    let workspace = studio.core.workspace_mut().unwrap();
    workspace.tabs = tabs.to_vec();
    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "source").is_some()
    });
    let last_title = tabs[2].to_str().unwrap();
    assert!(find_text_position(&output, last_title).is_none());

    let id = editor::source_id(studio.core.state().session, &tabs[0]);
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(&ctx, vec![Event::Text("draft".into())], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    assert!(studio.editor.is_dirty(&tabs[0]));

    for (modifiers, expected) in [
        (Modifiers::CTRL.plus(Modifiers::SHIFT), &tabs[2]),
        (Modifiers::CTRL.plus(Modifiers::COMMAND), &tabs[0]),
        (Modifiers::CTRL, &tabs[1]),
        (Modifiers::NONE, &tabs[1]),
        (Modifiers::MAC_CMD.plus(Modifiers::COMMAND), &tabs[1]),
    ] {
        frame(&ctx, vec![key(Key::Tab, modifiers)], |ctx| {
            draw_editor(&mut studio, ctx)
        });
        assert_eq!(
            studio.core.workspace_mut().unwrap().active_tab.as_ref(),
            Some(expected)
        );
        if expected == &tabs[2] {
            editor_frame_until(&mut studio, &ctx, |_, output| {
                find_text_position(output, last_title)
                    .is_some_and(|pos| (262.0..940.0).contains(&pos.x))
            });
        }
    }
    assert!(studio.editor.is_dirty(&tabs[0]));
    assert_eq!(studio.core.workspace_mut().unwrap().tabs, tabs);
}

#[test]
fn source_context_menu_uses_editor_history_and_clipboard() {
    use egui::{OutputCommand, PointerButton, ViewportCommand, ViewportId};
    use std::{fs, path::Path};

    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let path = Path::new("source.rs");
    fs::write(root.join(path), "éclair").unwrap();
    workspace::open_tab(studio.core.workspace_mut().unwrap(), path);
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "éclair").is_some()
    });
    let menu = |studio: &mut Studio, label| {
        let session = studio.core.state().session;
        let path = studio
            .core
            .workspace_mut()
            .unwrap()
            .active_tab
            .as_deref()
            .unwrap();
        let position = ctx
            .read_response(editor::source_id(session, path))
            .expect("active source editor")
            .rect
            .center();
        let mut draw = |ctx: &egui::Context| draw_editor(studio, ctx);
        pointer_click(&ctx, position, PointerButton::Secondary, &mut draw);
        let output = frame(&ctx, vec![], &mut draw);
        click(&ctx, text_position(&output, label), draw)
    };

    menu(&mut studio, "Select All");
    let copy = menu(&mut studio, "Copy");
    assert!(
        copy.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestCopy)
    );
    let output = frame(&ctx, vec![Event::Copy], |ctx| draw_editor(&mut studio, ctx));
    assert!(
        output
            .platform_output
            .commands
            .contains(&OutputCommand::CopyText("éclair".into()))
    );

    let cut = menu(&mut studio, "Cut");
    assert!(
        cut.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestCut)
    );
    frame(&ctx, vec![Event::Cut], |ctx| draw_editor(&mut studio, ctx));
    assert!(studio.editor.is_dirty(path));
    menu(&mut studio, "Undo");
    assert!(!studio.editor.is_dirty(path));
    menu(&mut studio, "Redo");
    assert!(studio.editor.is_dirty(path));

    let paste = menu(&mut studio, "Paste");
    assert!(
        paste.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestPaste)
    );
    let output = frame(&ctx, vec![Event::Paste("replacement".into())], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    text_position(&output, "replacement");
    assert_eq!(fs::read_to_string(root.join(path)).unwrap(), "éclair");

    let read_only = Path::new("variants/locked.json");
    fs::create_dir_all(root.join("variants")).unwrap();
    fs::write(root.join(read_only), "\"éclair\"").unwrap();
    workspace::open_tab(studio.core.workspace_mut().unwrap(), read_only);
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "Read only").is_some()
    });
    menu(&mut studio, "Select All");
    let copy = menu(&mut studio, "Copy");
    assert!(
        copy.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestCopy)
    );
    let paste = menu(&mut studio, "Paste");
    assert!(
        !paste.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestPaste)
    );
    assert!(!studio.editor.is_dirty(read_only));
}

#[test]
fn hovering_the_unfocused_source_editor_keeps_its_background_without_an_outline() {
    use std::{fs, path::Path};

    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let path = Path::new("source.rs");
    fs::write(root.join(path), "source").unwrap();
    workspace::open_tab(studio.core.workspace_mut().unwrap(), path);

    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "source").is_some()
    });
    let position = text_position(&output, "source");
    let id = editor::source_id(studio.core.state().session, path);
    ctx.memory_mut(|memory| memory.surrender_focus(id));
    let output = frame(&ctx, vec![Event::PointerMoved(position)], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    let response = ctx.read_response(id).unwrap();
    assert!(response.hovered());
    assert!(!response.has_focus());

    let style = ctx.style();
    let fill = style.visuals.text_edit_bg_color();
    let editor_rect = response.rect.expand(style.interact(&response).expansion);
    let background = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.fill == fill && rect.rect == editor_rect => Some(rect),
            _ => None,
        })
        .expect("source editor background");
    assert!(background.stroke.is_empty());
}

#[test]
fn source_edits_guard_close_and_check_disk_before_saving() {
    use std::{fs, path::Path};
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let path = Path::new("source.rs");
    fs::write(root.join(path), "old").unwrap();
    workspace::open_tab(studio.core.workspace_mut().unwrap(), path);
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "old").is_some()
    });
    let id = editor::source_id(studio.core.state().session, path);
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(
        &ctx,
        vec![key(Key::A, Modifiers::COMMAND), Event::Text("draft".into())],
        |ctx| {
            draw_editor(&mut studio, ctx);
        },
    );
    assert!(studio.editor.is_dirty(path));
    assert_eq!(fs::read_to_string(root.join(path)).unwrap(), "old");

    assert!(studio.editor_command(Command::CloseTab));
    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "Unsaved Changes").is_some()
    });
    let keep = text_position(&output, "Keep Editing");
    click(&ctx, keep, |ctx| draw_editor(&mut studio, ctx));
    assert!(studio.editor.is_dirty(path));
    assert!(!studio.editor.close_pending());

    fs::write(root.join(path), "external").unwrap();
    frame(&ctx, vec![key(Key::S, Modifiers::COMMAND)], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "This file changed outside Studio.").is_some()
    });
    assert_eq!(fs::read_to_string(root.join(path)).unwrap(), "external");
    let overwrite = text_position(&output, "Overwrite Disk with Draft");
    click(&ctx, overwrite, |ctx| draw_editor(&mut studio, ctx));
    editor_frame_until(&mut studio, &ctx, |studio, _| !studio.editor.is_dirty(path));
    assert_eq!(fs::read_to_string(root.join(path)).unwrap(), "draft");

    assert!(studio.editor_command(Command::Undo));
    assert!(studio.editor.is_dirty(path));
    assert!(studio.editor_command(Command::Redo));
    assert!(!studio.editor.is_dirty(path));
    assert!(studio.editor_command(Command::CloseTab));
    assert!(studio.core.workspace_mut().unwrap().tabs.is_empty());
}

#[test]
fn project_replace_stages_unopened_files_and_keeps_unsaved_text() {
    use std::{fs, path::Path};
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let active = Path::new("open.rs");
    let unopened = Path::new("unopened.txt");
    fs::write(root.join(active), "old").unwrap();
    fs::write(root.join(unopened), "needle on disk").unwrap();
    fs::write(root.join("mosaic-app.json"), "protected needle").unwrap();
    fs::write(root.join(".mosaic/search-skip"), "internal needle").unwrap();
    workspace::open_tab(studio.core.workspace_mut().unwrap(), active);
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "old").is_some()
    });
    let id = editor::source_id(studio.core.state().session, active);
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(
        &ctx,
        vec![
            key(Key::A, Modifiers::COMMAND),
            Event::Text("needle in draft".into()),
        ],
        |ctx| {
            draw_editor(&mut studio, ctx);
        },
    );
    assert!(studio.editor_command(Command::FindInProject));
    frame(&ctx, vec![], |ctx| draw_editor(&mut studio, ctx));
    let output = frame(&ctx, vec![Event::Text("needle".into())], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    let replacement = text_position(&output, "Replace with text");
    click(&ctx, replacement, |ctx| draw_editor(&mut studio, ctx));
    let output = frame(&ctx, vec![Event::Text("changed".into())], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    let find = text_position(&output, "Find");
    click(&ctx, find, |ctx| draw_editor(&mut studio, ctx));
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "3 case-sensitive matches").is_some()
    });
    let output = frame(&ctx, vec![], |ctx| draw_editor(&mut studio, ctx));
    let stage = text_position(&output, "Stage Replacements in 2 Files");
    click(&ctx, stage, |ctx| draw_editor(&mut studio, ctx));
    editor_frame_until(&mut studio, &ctx, |studio, output| {
        studio.editor.is_dirty(unopened) && find_text_position(output, "changed in draft").is_some()
    });
    assert_eq!(fs::read_to_string(root.join(active)).unwrap(), "old");
    assert_eq!(
        fs::read_to_string(root.join(unopened)).unwrap(),
        "needle on disk"
    );
    assert_eq!(
        fs::read_to_string(root.join("mosaic-app.json")).unwrap(),
        "protected needle"
    );
    assert!(
        studio
            .core
            .workspace_mut()
            .unwrap()
            .tabs
            .iter()
            .any(|tab| tab == unopened)
    );
    studio.open_settings(None);
    assert!(studio.editor_command(Command::FindInProject));
    frame(&ctx, vec![], |ctx| draw_editor(&mut studio, ctx));
    let output = frame(&ctx, vec![Event::Text("changed".into())], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    click(&ctx, text_position(&output, "Find"), |ctx| {
        draw_editor(&mut studio, ctx)
    });
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "unopened.txt:1  changed on disk").is_some()
    });
    let output = frame(&ctx, vec![], |ctx| draw_editor(&mut studio, ctx));
    click(
        &ctx,
        text_position(&output, "unopened.txt:1  changed on disk"),
        |ctx| draw_editor(&mut studio, ctx),
    );
    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "changed on disk").is_some()
    });
    text_position(&output, "Settings");
    assert!(!studio.settings_active());
    assert_eq!(
        studio.core.workspace_mut().unwrap().active_tab.as_deref(),
        Some(unopened)
    );

    assert!(studio.editor_command(Command::CloseProject));
    assert!(studio.editor.close_pending());
    assert!(studio.core.state().project.is_some());
}

#[test]
fn settings_record_and_reassign_shortcuts() {
    fn draw(studio: &mut Studio, ctx: &egui::Context) {
        if studio.shortcut_recording() {
            assert_eq!(studio.keyboard(ctx), None);
            studio.shortcut_dialog(ctx);
        }
        studio.settings_page(ctx);
    }

    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
    studio.open_settings(None);
    let mut draw_frame = |ctx: &egui::Context| draw(&mut studio, ctx);
    frame(&ctx, vec![], &mut draw_frame);
    let output = frame(
        &ctx,
        vec![Event::Text("Toggle Theme".into())],
        &mut draw_frame,
    );
    text_position(&output, "Unassigned");
    let add = text_position(&output, "Add");
    let reset = text_position(&output, "Reset");
    assert!(text_position(&output, "Toggle Theme").x < add.x);
    assert!(add.x > 800.0 && add.x < reset.x);
    click(&ctx, add, &mut draw_frame);
    frame(&ctx, vec![], &mut draw_frame);
    let output = frame(&ctx, vec![key(Key::N, Modifiers::COMMAND)], &mut draw_frame);
    text_position(&output, "Already assigned to New Project");
    let output = frame(&ctx, vec![], &mut draw_frame);
    click(&ctx, text_position(&output, "Reassign"), &mut draw_frame);
    finish_work(&mut studio);

    let mut release = key(Key::N, Modifiers::COMMAND);
    if let Event::Key { pressed, .. } = &mut release {
        *pressed = false;
    }
    frame(&ctx, vec![release], |_| {});
    assert_eq!(
        shortcut(&studio, &ctx, Key::N, Modifiers::COMMAND),
        Some(Command::ToggleTheme)
    );
    assert_eq!(studio.shortcut_label(&ctx, Command::NewProject), None);

    let mut draw_frame = |ctx: &egui::Context| draw(&mut studio, ctx);
    let output = frame(&ctx, vec![], &mut draw_frame);
    click(&ctx, text_position(&output, "Remove"), &mut draw_frame);
    finish_work(&mut studio);
    assert_eq!(studio.shortcut_label(&ctx, Command::ToggleTheme), None);

    let mut draw_frame = |ctx: &egui::Context| draw(&mut studio, ctx);
    let output = frame(&ctx, vec![], &mut draw_frame);
    click(
        &ctx,
        text_position(&output, "Reset All Shortcuts"),
        &mut draw_frame,
    );
    frame(&ctx, vec![], &mut draw_frame);
    let output = frame(&ctx, vec![], &mut draw_frame);
    click(&ctx, text_position(&output, "Reset All"), &mut draw_frame);
    finish_work(&mut studio);
    assert!(studio.core.state().shortcut_overrides.is_empty());
    assert!(studio.shortcut_label(&ctx, Command::NewProject).is_some());
}

#[test]
fn settings_sections_search_and_close_work_without_a_project() {
    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
    studio.open_settings(None);
    let output = frame(&ctx, vec![], |ctx| studio.settings_page(ctx));
    text_position(&output, "Settings");
    text_position(&output, "Theme");
    assert!(find_text_position(&output, "Reset All Shortcuts").is_none());
    let output = frame(&ctx, vec![Event::Text("keyboard".into())], |ctx| {
        studio.settings_page(ctx)
    });
    text_position(&output, "Keyboard Shortcuts");
    text_position(&output, "Reset All Shortcuts");
    assert!(find_text_position(&output, "Theme").is_none());

    let output = click(&ctx, text_position(&output, "Build"), |ctx| {
        studio.settings_page(ctx)
    });
    text_position(&output, "Parallel jobs");
    assert!(find_text_position(&output, "Reset All Shortcuts").is_none());

    let output = click(&ctx, text_position(&output, "Keyboard Shortcuts"), |ctx| {
        studio.settings_page(ctx)
    });
    text_position(&output, "Reset All Shortcuts");
    assert!(find_text_position(&output, "Parallel jobs").is_none());
    let output = frame(&ctx, vec![key(Key::W, Modifiers::COMMAND)], |ctx| {
        let command = studio.keyboard(ctx).unwrap();
        assert_eq!(command, Command::CloseTab);
        assert!(studio.editor_command(command));
        studio.welcome(ctx);
    });
    text_position(&output, "Welcome to Mosaic Studio");
    assert!(studio.settings.is_none());
}

#[test]
fn settings_devices_is_searchable_without_opening_the_tools_dialog() {
    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
    studio.open_settings(None);
    frame(&ctx, vec![], |ctx| studio.settings_page(ctx));
    let output = frame(&ctx, vec![Event::Text("launch qemu".into())], |ctx| {
        studio.settings_page(ctx)
    });
    text_position(&output, "Refresh Discovery");
    text_position(&output, "Launch QEMU");
    text_position(&output, "Connection");
    assert!(!studio.availability(Command::LaunchQemu).is_enabled());
    assert!(!studio.devices.is_open());
    assert!(studio.settings_active());
}

#[test]
fn settings_devices_launch_keeps_settings_open_in_the_workspace() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("demo"), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    studio.core.workspace_mut().unwrap().targets = vec!["qemu".into()];
    assert!(studio.availability(Command::LaunchQemu).is_enabled());
    studio.open_settings(None);
    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Devices"), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Launch QEMU"), &mut draw);
    assert!(studio.settings_active());
    assert!(!studio.devices.is_open());
    assert_eq!(studio.core.state().qemu, studio_core::QemuState::Starting);
}

#[test]
fn narrow_settings_uses_a_section_dropdown() {
    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
    studio.open_settings(None);
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut pane = ui.available_rect_before_wrap();
            pane.set_width(340.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(pane), |ui| {
                studio.settings(ui);
            });
        });
    };
    let output = frame(&ctx, vec![], &mut draw);
    text_position(&output, "Theme");
    assert!(find_text_position(&output, "Keyboard Shortcuts").is_none());
    click(&ctx, text_position(&output, "Appearance"), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    let output = click(&ctx, text_position(&output, "Keyboard Shortcuts"), draw);
    text_position(&output, "Reset All Shortcuts");
    assert!(find_text_position(&output, "Theme").is_none());
}

#[test]
fn builder_picker_opens_build_server_settings() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("demo"), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    frame(&ctx, vec![], &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Local"), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    let add = text_position(&output, "+ Add remote builder");
    let hovered = frame(&ctx, vec![Event::PointerMoved(add)], &mut draw);
    assert_eq!(
        hovered.platform_output.cursor_icon,
        egui::CursorIcon::Default
    );
    let output = click(&ctx, add, &mut draw);
    text_position(&output, "Build Servers");
    text_position(&output, "Add Build Server");
    text_position(&output, "Yocto Mirrors");
    assert!(studio.settings_active());
    assert!(studio.core.state().build.server.is_none());
}

#[test]
fn settings_cycles_with_file_tabs_and_closing_it_keeps_the_file_open() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("demo"), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let path = std::path::Path::new("mosaic-project.json");
    workspace::open_tab(studio.core.workspace_mut().unwrap(), path);
    studio.open_settings(None);
    let output = frame(&ctx, vec![], |ctx| draw_editor(&mut studio, ctx));
    text_position(&output, "Project Settings");
    text_position(&output, "Appearance");
    assert!(!studio.availability(Command::SaveFile).is_enabled());
    frame(&ctx, vec![key(Key::Tab, Modifiers::CTRL)], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    assert!(!studio.settings_active());
    frame(
        &ctx,
        vec![key(Key::Tab, Modifiers::CTRL.plus(Modifiers::SHIFT))],
        |ctx| draw_editor(&mut studio, ctx),
    );
    assert!(studio.settings_active());
    frame(&ctx, vec![key(Key::W, Modifiers::COMMAND)], |ctx| {
        draw_editor(&mut studio, ctx)
    });
    assert!(studio.settings.is_none());
    let workspace = studio.core.workspace_mut().unwrap();
    assert_eq!(workspace.tabs, [path]);
    assert_eq!(workspace.active_tab.as_deref(), Some(path));
}

#[test]
fn welcome_cog_opens_settings_without_a_project() {
    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
    let mut draw = |ctx: &egui::Context| {
        if let Some(onboarding::WelcomeAction::Command(command)) = studio.welcome(ctx) {
            assert_eq!(studio.core.execute(command), Some(Effect::Settings));
            studio.open_settings(None);
        }
    };
    let welcome = frame(&ctx, vec![], &mut draw);
    let cog = icon_position(&welcome, &ctx, "settings");
    assert!(cog.x > text_position(&welcome, "Welcome to Mosaic Studio").x);
    let hovered = frame(&ctx, vec![Event::PointerMoved(cog)], &mut draw);
    let outline = hovered
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect)
                if rect.rect.contains(cog) && (26.0..=32.0).contains(&rect.rect.width()) =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .expect("hovered settings button outline");
    assert!(outline.center().distance(cog) <= 0.5);
    click(&ctx, cog, draw);
    assert!(studio.settings_active());
}

#[test]
fn welcome_and_about_show_release_branding_and_website() {
    let ctx = egui::Context::default();
    let (mut studio, _dir) = test_studio(&ctx);
    let version = format!("Version {VERSION}");
    let welcome = frame(&ctx, vec![], |ctx| {
        studio.welcome(ctx);
    });
    text_position(&welcome, "Welcome to Mosaic Studio");
    text_position(&welcome, &version);
    text_position(&welcome, "BoziMob Engineering");

    let about = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| studio.about_content(ui));
    };
    let rendered = frame(&ctx, vec![], about);
    text_position(&rendered, "Mosaic Studio");
    text_position(&rendered, &version);
    text_position(&rendered, "BoziMob Engineering");
    for output in [&welcome, &rendered] {
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| shape.shape.texture_id() == studio.logo.id()),
            "Mosaic logo is missing"
        );
    }
    let website = text_position(&rendered, "bozi.no");
    let clicked = click(&ctx, website, about);
    assert!(clicked.platform_output.commands.iter().any(|command| {
        matches!(command, egui::OutputCommand::OpenUrl(url) if url.url == "https://bozi.no")
    }));
}

#[test]
fn welcome_upgrades_older_projects_only_after_confirmation() {
    const PREVIOUS_RELEASE: &str = "0.2.0";
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let project = dir.path().join("demo");
    studio
        .core
        .create_project(project.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    studio.core.execute(Command::CloseProject);
    finish_work(&mut studio);

    let path = project.canonicalize().unwrap().join("mosaic-project.json");
    let mut document: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    document["mosaic_version"] = serde_json::json!(PREVIOUS_RELEASE);
    let pinned = serde_json::to_vec_pretty(&document).unwrap();
    std::fs::write(&path, &pinned).unwrap();

    let Some(Effect::PickProject { request }) = studio.core.execute(Command::OpenProject) else {
        panic!("expected project picker");
    };
    studio.core.project_picked(request, Some(path.clone()));
    finish_work(&mut studio);
    assert!(studio.core.state().project.is_none());
    let mut draw = |ctx: &egui::Context| {
        studio.welcome(ctx);
    };
    let output = frame(&ctx, vec![], &mut draw);
    let upgrade = text_position(&output, "Upgrade Project…");
    click(&ctx, upgrade, &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    text_position(
        &output,
        &format!(
            "Change the Mosaic version pin in mosaic-project.json from {PREVIOUS_RELEASE} to {VERSION} and open the project."
        ),
    );
    let cancel = text_position(&output, "Cancel");
    click(&ctx, cancel, &mut draw);
    assert_eq!(std::fs::read(&path).unwrap(), pinned);
    let output = frame(&ctx, vec![], &mut draw);
    assert!(find_text_position(&output, "Upgrade and Open").is_none());
    click(&ctx, upgrade, &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    let confirm = text_position(&output, "Upgrade and Open");
    click(&ctx, confirm, &mut draw);

    finish_work(&mut studio);
    let current: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(current["mosaic_version"], VERSION);
    assert_eq!(current["version"], document["version"]);
    assert_eq!(studio.core.state().project.as_ref().unwrap().name, "Demo");
    workspace::open_tab(
        studio.core.workspace_mut().unwrap(),
        std::path::Path::new("mosaic-project.json"),
    );
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    text_position(&output, "Project version");
    text_position(&output, document["version"].as_str().unwrap());
    text_position(&output, "Mosaic release");
    text_position(&output, VERSION);
}

#[test]
fn welcome_offers_to_locate_a_recent_project_after_it_moves() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let project = dir.path().join("demo");
    studio
        .core
        .create_project(project.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    studio.core.execute(Command::CloseProject);
    finish_work(&mut studio);

    // Studio still has the most recent SQLite snapshot when the project moves.
    let original = project.canonicalize().unwrap().join("mosaic-project.json");
    std::fs::rename(&project, dir.path().join("moved")).unwrap();
    let mut action = None;
    let mut draw = |ctx: &egui::Context| action = studio.welcome(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    assert!(find_text_position(&output, "Locate…").is_none());
    assert!(find_text_position(&output, "Open").is_none());
    let project_row = text_position(&output, "Demo");
    click(&ctx, project_row, &mut draw);
    let Some(onboarding::WelcomeAction::Open(path)) = action else {
        panic!("Recent project row did not produce an open action");
    };
    assert_eq!(path, original);
    studio.core.open_recent(path);
    drain_work(&mut studio);
    assert!(studio.core.state().error.is_some());
    assert!(!studio.core.state().recents[0].available);

    let mut action = None;
    let mut draw = |ctx: &egui::Context| action = studio.welcome(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    let locate = text_position(&output, "Locate…");
    let project_row = text_position(&output, "Demo");
    click(&ctx, project_row, &mut draw);
    assert!(action.is_none());
    click(&ctx, locate, |ctx| action = studio.welcome(ctx));
    assert!(matches!(
        action,
        Some(onboarding::WelcomeAction::Locate(path))
        if path == original
    ));
}

#[test]
fn save_failure_gives_user_an_explicit_way_to_quit() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let project = dir.path().join("demo");
    studio
        .core
        .create_project(project.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    std::fs::create_dir(project.join(".mosaic/workspace.json")).unwrap();

    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(940.0, 660.0))),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    let output = ctx.run(input, |ctx| studio.handle_close_request(ctx, false));
    assert!(matches!(studio.quit, shutdown::Quit::Saving));
    assert!(
        output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::CancelClose))
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    while studio.core.state().busy {
        studio.core.drain();
        assert!(Instant::now() < deadline, "Studio worker timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = frame(&ctx, vec![], |ctx| studio.handle_close_request(ctx, false));
    assert!(matches!(studio.quit, shutdown::Quit::Failed));
    assert!(studio.core.state().project.is_some());

    let _ = frame(&ctx, vec![], |ctx| studio.quit_recovery(ctx));
    let output = frame(&ctx, vec![], |ctx| studio.quit_recovery(ctx));
    let quit = text_position(&output, "Quit Without Saving");
    let output = click(&ctx, quit, |ctx| studio.quit_recovery(ctx));
    assert!(matches!(studio.quit, shutdown::Quit::Closing));
    assert!(
        output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::Close))
    );
}

#[test]
fn menu_quit_checks_for_unsaved_drafts() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);

    let path = std::path::Path::new("mosaic-project.json");
    super::workspace::open_tab(studio.core.workspace_mut().unwrap(), path);
    frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let original = std::fs::read_to_string(root.join(path)).unwrap();
    studio.forms.edit_for_test(path, format!("{original}\n"));
    assert!(studio.forms.is_dirty(path));

    let output = frame(&ctx, vec![], |ctx| studio.handle_close_request(ctx, true));
    assert!(studio.editor.close_pending());
    assert!(studio.forms.is_dirty(path));
    assert!(
        output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::CancelClose))
    );
}

#[test]
fn file_menu_icons_have_space_before_the_command_labels() {
    let ctx = egui::Context::default();
    let (studio, _dir) = test_studio(&ctx);
    let (output, _) = menu_frame(&studio, &ctx, vec![]);
    let file = text_position(&output, "File");
    let _ = click(&ctx, file, |ctx| {
        studio.menu(ctx);
    });
    let (output, _) = menu_frame(&studio, &ctx, vec![]);

    for label in [
        "New Project…",
        "Open Project…",
        "Close Project",
        "Validate Project…",
    ] {
        let text = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text.trim() == label => {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing command label {label}"));
        let mut icons = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                    Some(mesh.calc_bounds())
                }
                _ => None,
            })
            .filter(|icon| icon.y_range().intersects(text.y_range()));
        assert!(icons.clone().next().is_some(), "Missing icon for {label}");
        assert!(
            icons.all(|icon| icon.right() < text.left()),
            "Icon overlaps {label}"
        );
    }
}

#[test]
fn welcome_removes_one_recent_project_and_keeps_its_files() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let project = dir.path().join("demo");
    let name = "Controller Configuration for the Assembly Line ".repeat(5);
    studio
        .core
        .create_project(project.clone(), name.trim().into(), Template::Empty);
    finish_work(&mut studio);
    studio.core.execute(Command::CloseProject);
    finish_work(&mut studio);

    let mut action = None;
    let mut draw = |ctx: &egui::Context| action = studio.welcome(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    let remove = icon_position(&output, &ctx, "x");
    let name_bounds = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == name.trim() => {
                Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
            }
            _ => None,
        })
        .expect("recent project name");
    assert!(name_bounds.right() < remove.x);
    let hovered = frame(&ctx, vec![Event::PointerMoved(remove)], &mut draw);
    let mut backgrounds = hovered
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.rect.top() > 0.0 && rect.rect.contains(remove) => {
                Some(rect.rect)
            }
            _ => None,
        });
    let row = backgrounds.next().expect("recent project hover background");
    assert!(row.contains(name_bounds.center()));
    assert!((row.center().y - remove.y).abs() <= 1.0);
    assert!(
        backgrounds.next().is_none(),
        "remove has its own background"
    );
    let _ = click(&ctx, remove, &mut draw);
    let Some(onboarding::WelcomeAction::Remove(path)) = action else {
        panic!("Recent entry remove button did not produce a remove action");
    };
    assert_eq!(path, studio.core.state().recents[0].path);
    studio.core.remove_recent(path);
    finish_work(&mut studio);
    assert!(studio.core.state().recents.is_empty());
    assert!(project.join("mosaic-project.json").is_file());
}

#[test]
fn configuration_form_shares_draft_and_preserves_invalid_save() {
    use std::{fs, path::Path};
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("example");
    studio
        .core
        .create_project(root.clone(), "Example".into(), Template::HelloWorld);
    finish_work(&mut studio);
    let path = Path::new("apps/hello-world/mosaic-app.json");
    let original = fs::read_to_string(root.join(path)).unwrap();
    super::workspace::open_tab(studio.core.workspace_mut().unwrap(), path);
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    assert!(
        find_text_position(&output, "Hello World Bundle Manifest").is_some()
            || find_text_position(&output, "Hello Application Bundle Manifest").is_some()
    );
    assert!(!studio.forms.is_dirty(path));
    let mut json: serde_json::Value = serde_json::from_str(&original).unwrap();
    json["app"]["source_dir"] = "missing-directory".into();
    studio
        .forms
        .edit_for_test(path, serde_json::to_string_pretty(&json).unwrap());
    assert!(studio.editor_command(Command::SaveFile));
    drain_work(&mut studio);
    assert!(studio.core.state().error.is_some());
    assert_eq!(fs::read_to_string(root.join(path)).unwrap(), original);
    assert!(studio.forms.is_dirty(path));
    for _ in 0..3 {
        frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    }
    assert!(
        ctx.memory(|memory| memory.focused()).is_some(),
        "invalid source directory should receive focus"
    );
    assert!(studio.editor_command(Command::Undo));
    assert!(!studio.forms.is_dirty(path));
    assert!(studio.editor_command(Command::Redo));
    assert!(studio.forms.is_dirty(path));
}

#[test]
fn fresh_manifest_profiles_can_be_added_without_changing_on_open() {
    use super::forms::{ProfileInputs, profile_fields};
    use serde_json::json;

    let ctx = egui::Context::default();
    let mut value = json!({"schema_version": 2, "id": "fresh"});
    let original = value.clone();
    let mut inputs = ProfileInputs::default();
    {
        let mut draw = |ctx: &egui::Context| {
            egui::CentralPanel::default()
                .show(ctx, |ui| profile_fields(ui, &mut value, &mut inputs));
        };
        let output = frame(&ctx, vec![], &mut draw);
        click(&ctx, text_position(&output, "Profiles"), &mut draw);
        let output = frame(&ctx, vec![], &mut draw);
        click(&ctx, text_position(&output, "dev"), &mut draw);
    }
    assert_eq!(value, original);
    let mut draw = |ctx: &egui::Context| {
        egui::CentralPanel::default().show(ctx, |ui| profile_fields(ui, &mut value, &mut inputs));
    };
    let output = frame(&ctx, vec![], &mut draw);
    let label = text_position(&output, "Setting name");
    click(&ctx, label + egui::vec2(120.0, 0.0), &mut draw);
    frame(&ctx, vec![Event::Text("log_level".into())], &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Add setting"), &mut draw);
    assert_ne!(value, original);
    assert_eq!(value["profiles"]["dev"]["settings"]["log_level"], "");
    assert!(value["profiles"].get("prod").is_none());
}

#[test]
fn sbom_command_shows_components_from_a_published_image() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let command = Command::SoftwareBillOfMaterials;
    assert!(!studio.availability(command).is_enabled());
    let project = dir.path().join("example");
    studio
        .core
        .create_project(project.clone(), "Example".into(), Template::Empty);
    finish_work(&mut studio);
    let mut host = eframe::Frame::_new_kittest();
    studio.dispatch(command, &ctx, &host);
    let sbom_id = egui::Id::new("studio-sbom");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let output = frame(&ctx, vec![], |ctx| {
            eframe::App::update(&mut studio, ctx, &mut host)
        });
        if find_text_position(
            &output,
            "No image SBOM found. For a remote build, download the artifacts first.",
        )
        .is_some()
        {
            let popup = egui::AreaState::load(&ctx, sbom_id).unwrap().rect();
            assert!(
                popup.width() < 500.0,
                "SBOM empty state is too wide: {popup:?}"
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Studio did not show the empty SBOM state"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    studio.sbom = None;

    let directory = project.join("build/artifacts/base/qemu/dev");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("mosaic-image-dev-qemuarm64.rootfs.spdx.json"),
        r#"{
        "@graph": [
            {"type": "software_Sbom"},
            {"type": "software_Package", "name": "busybox", "software_packageVersion": "1.37"}
        ]
    }"#,
    )
    .unwrap();

    studio.dispatch(command, &ctx, &host);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let output = frame(&ctx, vec![], |ctx| {
            eframe::App::update(&mut studio, ctx, &mut host)
        });
        if find_text_position(&output, "busybox").is_some() {
            text_position(&output, "1.37");
            text_position(&output, "Export SPDX…");
            let popup = egui::AreaState::load(&ctx, sbom_id).unwrap().rect();
            assert!(popup.width() < 500.0, "SBOM report is too wide: {popup:?}");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Studio did not show the published SBOM"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(studio.core.state().build.active.is_none());

    let narrow = Rect::from_min_size(Pos2::ZERO, Vec2::new(340.0, 360.0));
    let mut render_narrow = || {
        ctx.run(
            RawInput {
                screen_rect: Some(narrow),
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut studio, ctx, &mut host),
        )
    };
    render_narrow();
    let output = render_narrow();
    let popup = egui::AreaState::load(&ctx, sbom_id).unwrap().rect();
    assert!(
        narrow.contains_rect(popup),
        "SBOM report exceeds the window: {popup:?}"
    );
    for label in ["busybox", "Export SPDX…", "Close"] {
        assert!(popup.contains(text_position(&output, label)));
    }
}

#[test]
fn external_layer_import_opens_the_managed_layer_picker() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio.core.create_project(
        dir.path().join("example"),
        "Example".into(),
        Template::Empty,
    );
    finish_work(&mut studio);
    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, explorer_more(&output, &ctx), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    click(
        &ctx,
        text_position(&output, "Import External Layer…"),
        &mut draw,
    );
    assert!(studio.managed.pending());
    assert!(!studio.core.state().busy);
    let mut draw = |ctx: &egui::Context| studio.managed.show(ctx, &mut studio.core, false, false);
    frame(&ctx, vec![], &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    text_position(&output, "Add Managed Layer");
    click(&ctx, text_position(&output, "Cancel"), &mut draw);
    assert!(!studio.managed.pending());
}

#[test]
fn explorer_imports_updates_and_undoes_a_git_bundle() {
    use std::{fs, path::Path, process::Command as ProcessCommand};

    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    let origin = dir.path().join("source");
    studio
        .core
        .create_project(origin.clone(), "Source".into(), Template::HelloWorld);
    finish_work(&mut studio);
    studio.core.execute(Command::CloseProject);
    finish_work(&mut studio);

    let git = |args: &[&str]| {
        let output = ProcessCommand::new("git")
            .current_dir(&origin)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "--quiet"]);
    git(&["config", "user.name", "Mosaic Test"]);
    git(&["config", "user.email", "mosaic-test@example.invalid"]);
    let upstream_file = "apps/hello-world/app/revision.txt";
    fs::write(origin.join(upstream_file), "first snapshot\n").unwrap();
    git(&["add", "apps/hello-world"]);
    git(&["commit", "--quiet", "--no-gpg-sign", "-m", "first snapshot"]);
    let first = git(&["rev-parse", "HEAD"]);
    fs::write(origin.join(upstream_file), "second snapshot\n").unwrap();
    git(&["add", upstream_file]);
    git(&[
        "commit",
        "--quiet",
        "--no-gpg-sign",
        "-m",
        "second snapshot",
    ]);
    let second = git(&["rev-parse", "HEAD"]);

    let root = dir.path().join("product");
    let source_file = Path::new("apps/hello-application/app/revision.txt");
    studio
        .core
        .create_project(root.clone(), "Product".into(), Template::Empty);
    finish_work(&mut studio);
    let workspace = |studio: &mut Studio, ctx: &egui::Context| {
        studio.editor.update(&mut studio.core);
        studio.workspace(ctx);
        let blocked = studio.configuration_edits_pending();
        studio.managed.show(ctx, &mut studio.core, false, blocked);
    };
    let mut draw = |ctx: &egui::Context| workspace(&mut studio, ctx);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, explorer_more(&output, &ctx), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Import from Git…"), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    text_position(&output, "Repository URL");
    text_position(&output, "Revision (branch, tag, or commit)");
    text_position(&output, "Bundle path (optional)");
    frame(
        &ctx,
        vec![Event::Text(origin.display().to_string())],
        &mut draw,
    );
    frame(&ctx, vec![key(Key::Tab, Modifiers::NONE)], &mut draw);
    frame(&ctx, vec![Event::Text(first.clone())], &mut draw);
    frame(&ctx, vec![key(Key::Tab, Modifiers::NONE)], &mut draw);
    let output = frame(
        &ctx,
        vec![Event::Text("apps/hello-world".into())],
        &mut draw,
    );
    click(&ctx, text_position(&output, "Import"), &mut draw);
    finish_work(&mut studio);
    let source = studio.core.state().project.as_ref().unwrap().bundles[0]
        .git_source
        .as_ref()
        .unwrap();
    assert_eq!(source.commit, first);
    workspace::open_tab(studio.core.workspace_mut().unwrap(), source_file);
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "first snapshot").is_some()
    });

    let mut draw = |ctx: &egui::Context| workspace(&mut studio, ctx);
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Bundles"), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    pointer_click(
        &ctx,
        text_position(&output, "Hello Application"),
        egui::PointerButton::Secondary,
        &mut draw,
    );
    let output = frame(&ctx, vec![], &mut draw);
    click(&ctx, text_position(&output, "Update from Git…"), &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    text_position(&output, "Update hello-application from Git");
    text_position(&output, "New revision (branch, tag, or commit)");
    let output = frame(&ctx, vec![Event::Text(second.clone())], &mut draw);
    click(&ctx, text_position(&output, "Update"), &mut draw);
    finish_work(&mut studio);
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "second snapshot").is_some()
    });
    assert_eq!(
        studio.core.state().project.as_ref().unwrap().bundles[0]
            .git_source
            .as_ref()
            .unwrap()
            .commit,
        second
    );

    let id = editor::source_id(studio.core.state().session, source_file);
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(
        &ctx,
        vec![key(Key::A, Modifiers::COMMAND), Event::Text("draft".into())],
        |ctx| draw_editor(&mut studio, ctx),
    );
    assert!(studio.editor.is_dirty(source_file));
    studio
        .core
        .change_configuration(studio_core::ConfigurationChange::Undo);
    finish_work(&mut studio);
    let output = frame(&ctx, vec![], |ctx| draw_editor(&mut studio, ctx));
    text_position(&output, "draft");
    assert_eq!(
        fs::read_to_string(root.join(source_file)).unwrap(),
        "first snapshot\n"
    );
    assert_eq!(
        studio.core.state().project.as_ref().unwrap().bundles[0]
            .git_source
            .as_ref()
            .unwrap()
            .commit,
        first
    );
}

#[test]
fn custom_layer_dialog_previews_the_directory_it_creates() {
    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("example");
    studio
        .core
        .create_project(root.clone(), "Example".into(), Template::Empty);
    finish_work(&mut studio);
    studio
        .managed
        .open(managed::Request::CreateLayer, &mut studio.core);

    let mut draw = |ctx: &egui::Context| studio.managed.show(ctx, &mut studio.core, false, false);
    frame(&ctx, vec![], &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    text_position(&output, "layers/meta-<name>");
    let output = frame(&ctx, vec![Event::Text("meta-board".into())], &mut draw);
    text_position(&output, "layers/meta-meta-board");

    let output = frame(
        &ctx,
        vec![
            key(Key::A, Modifiers::COMMAND),
            Event::Text(" board ".into()),
        ],
        &mut draw,
    );
    text_position(&output, "layers/meta-board");
    click(&ctx, text_position(&output, "Create"), draw);
    finish_work(&mut studio);
    assert!(root.join("layers/meta-board/conf/layer.conf").is_file());
    let project = studio.core.state().project.as_ref().unwrap();
    let project_json: serde_json::Value = serde_json::from_str(&project.project_text).unwrap();
    assert_eq!(
        project_json["layers"],
        serde_json::json!(["layers/meta-board"])
    );

    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let settings = text_position(&output, "Project Settings");
    let no_bundles = text_position(&output, "No bundles");
    let layer = text_position(&output, "meta-board");
    assert!(settings.y < no_bundles.y && no_bundles.y < layer.y);

    for label in ["meta-board", "conf", "layer.conf"] {
        let output = editor_frame_until(&mut studio, &ctx, |_, output| {
            find_text_position(output, label).is_some()
        });
        click(&ctx, text_position(&output, label), |ctx| {
            draw_editor(&mut studio, ctx);
        });
    }
    assert_eq!(
        studio.core.workspace_mut().unwrap().active_tab.as_deref(),
        Some(std::path::Path::new("layers/meta-board/conf/layer.conf"))
    );

    studio
        .core
        .change_configuration(studio_core::ConfigurationChange::CreateBundle {
            id: "example-app".into(),
            template: studio_core::BundleTemplate::Draft,
        });
    finish_work(&mut studio);
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let settings = text_position(&output, "Project Settings");
    let bundles = text_position(&output, "Bundles");
    let layer = text_position(&output, "meta-board");
    assert!(settings.y < bundles.y && bundles.y < layer.y);
}

#[test]
fn project_actions_stay_on_one_line_in_a_narrow_explorer() {
    fn rows(output: &egui::FullOutput, label: &str) -> Option<usize> {
        fn find(shape: &egui::Shape, label: &str) -> Option<usize> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == label => {
                    Some(text.galley.rows.len())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
    }

    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio.core.create_project(
        dir.path().join("example"),
        "Example".into(),
        Template::Empty,
    );
    finish_work(&mut studio);
    studio.core.workspace_mut().unwrap().explorer_width = 80.0;
    let explorer = egui::Id::new(("workspace", studio.core.state().session)).with("explorer");
    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    let output = frame(&ctx, vec![], &mut draw);
    let more = explorer_more(&output, &ctx);
    let panel = egui::containers::panel::PanelState::load(&ctx, explorer).unwrap();
    let divider = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::LineSegment {
                points: [left, right],
                ..
            } if left.y == right.y
                && panel.rect.contains(*left)
                && panel.rect.contains(*right)
                && right.x - left.x >= panel.rect.width() - 20.0
                && left.y > more.y =>
            {
                Some(left.y)
            }
            _ => None,
        })
        .expect("Explorer header divider");
    assert!((more.y - (panel.rect.top() + divider) / 2.0).abs() <= 1.0);
    click(&ctx, more, &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    for label in [
        "Refresh Explorer",
        "New Bundle…",
        "Generate Existing Manifest…",
        "Create Custom Layer…",
        "Add Custom Target…",
        "Import External Layer…",
        "Undo Managed Change",
        "Redo Managed Change",
        "Discard Managed History…",
    ] {
        assert_eq!(rows(&output, label), Some(1), "{label}");
    }
}

#[test]
fn build_preparation_aborts_on_invalid_draft() {
    use std::{fs, path::Path};

    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("example");
    studio
        .core
        .create_project(root.clone(), "Example".into(), Template::HelloWorld);
    finish_work(&mut studio);
    let path = Path::new("apps/hello-world/mosaic-app.json");
    let original = fs::read_to_string(root.join(path)).unwrap();
    super::workspace::open_tab(studio.core.workspace_mut().unwrap(), path);
    frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let mut manifest: serde_json::Value = serde_json::from_str(&original).unwrap();
    manifest["app"]["source_dir"] = "missing-directory".into();
    studio
        .forms
        .edit_for_test(path, serde_json::to_string_pretty(&manifest).unwrap());
    assert!(studio.build_command(Command::BuildImage));
    studio.advance_build();
    drain_work(&mut studio);
    studio.advance_build();
    assert!(!studio.build.locked());
    assert!(studio.core.state().build.active.is_none());
    assert!(studio.core.state().error.is_some());
    assert_eq!(fs::read_to_string(root.join(path)).unwrap(), original);
}

#[test]
fn build_history_and_artifacts_are_available_without_docker() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("empty"), "Empty".into(), Template::Empty);
    finish_work(&mut studio);
    assert!(studio.build_command(Command::BuildHistory));
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    assert!(find_text_position(&output, "No build history yet.").is_some());
    assert!(find_text_position(&output, "Clear Build Logs").is_some());
    assert!(!studio.availability(Command::ClearBuildLogs).is_enabled());
    assert!(studio.build_command(Command::BuildArtifacts));
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    assert!(find_text_position(&output, "Artifacts").is_some());
}

#[test]
fn primary_build_uses_new_project_colors_in_both_themes() {
    fn has_button(shape: &egui::Shape, position: Pos2) -> bool {
        match shape {
            egui::Shape::Rect(rect) => rect.rect.contains(position) && rect.fill == ORANGE,
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| has_button(shape, position)),
            _ => false,
        }
    }
    fn has_white_label(shape: &egui::Shape) -> bool {
        match shape {
            egui::Shape::Text(text) if text.galley.job.text == "Build Image" => text
                .galley
                .job
                .sections
                .iter()
                .all(|section| section.format.color == egui::Color32::WHITE),
            egui::Shape::Vec(shapes) => shapes.iter().any(has_white_label),
            _ => false,
        }
    }
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("empty"), "Empty".into(), Template::Empty);
    finish_work(&mut studio);
    for visuals in [egui::Visuals::light(), egui::Visuals::dark()] {
        ctx.set_visuals(visuals);
        let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
        let position = text_position(&output, "Build Image");
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| has_button(&shape.shape, position))
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| has_white_label(&shape.shape))
        );
    }
}

#[test]
fn details_minimize_button_collapses_and_restores_the_selected_tab() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("empty"), "Empty".into(), Template::Empty);
    finish_work(&mut studio);
    let draw = |studio: &mut Studio, ctx: &egui::Context| {
        if let Some(command) = studio.status(ctx) {
            studio.core.execute(command);
        }
        studio.workspace(ctx);
    };
    let output = frame(&ctx, vec![], |ctx| draw(&mut studio, ctx));
    click(&ctx, text_position(&output, "Host Terminal"), |ctx| {
        draw(&mut studio, ctx)
    });
    let output = frame(&ctx, vec![], |ctx| draw(&mut studio, ctx));
    text_position(&output, "Start Shell");
    let minimize = icon_position(&output, &ctx, "minus");
    let host = text_position(&output, "Host Terminal");
    assert!(minimize.x > 910.0);
    assert!((minimize.y - host.y).abs() < 2.0);
    let height = studio.core.workspace_mut().unwrap().details_height;

    click(&ctx, minimize, |ctx| draw(&mut studio, ctx));
    assert!(!studio.core.workspace_mut().unwrap().details_visible);
    let output = frame(&ctx, vec![], |ctx| draw(&mut studio, ctx));
    assert!(icon_positions(&output, &ctx, "minus").is_empty());
    assert!(find_text_position(&output, "Start Shell").is_none());

    click(&ctx, text_position(&output, "Details"), |ctx| {
        draw(&mut studio, ctx)
    });
    let workspace = studio.core.workspace_mut().unwrap();
    assert!(workspace.details_visible);
    assert_eq!(workspace.details_height, height);
    let output = frame(&ctx, vec![], |ctx| draw(&mut studio, ctx));
    text_position(&output, "Start Shell");
}

#[test]
fn details_panel_resizes_by_drag_and_restores_its_height() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("empty");
    studio
        .core
        .create_project(root.clone(), "Empty".into(), Template::Empty);
    finish_work(&mut studio);
    for _ in 0..3 {
        frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    }
    let height = studio
        .core
        .state()
        .project
        .as_ref()
        .unwrap()
        .workspace
        .details_height;
    let edge = Pos2::new(450.0, 660.0 - height);
    frame(&ctx, vec![Event::PointerMoved(edge)], |ctx| {
        studio.workspace(ctx)
    });
    frame(
        &ctx,
        vec![Event::PointerButton {
            pos: edge,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
        |ctx| studio.workspace(ctx),
    );
    let destination = edge - egui::vec2(0.0, 65.0);
    frame(&ctx, vec![Event::PointerMoved(destination)], |ctx| {
        studio.workspace(ctx)
    });
    frame(&ctx, vec![Event::PointerMoved(destination)], |ctx| {
        studio.workspace(ctx)
    });
    frame(
        &ctx,
        vec![Event::PointerButton {
            pos: destination,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        |ctx| studio.workspace(ctx),
    );
    let workspace = &studio.core.state().project.as_ref().unwrap().workspace;
    assert!(
        workspace.details_height > height + 45.0,
        "height {height} -> {}",
        workspace.details_height
    );
    workspace.save(&root).unwrap();
    let restored = studio_core::Workspace::load(&root).unwrap();
    assert_eq!(restored.details_height, workspace.details_height);
}

#[test]
fn details_tabs_have_balanced_vertical_spacing() {
    fn geometry(shape: &egui::Shape, text: &mut Option<Rect>, lines: &mut Vec<f32>) {
        match shape {
            egui::Shape::Text(shape) if shape.galley.job.text == "Validation" => {
                *text = Some(Rect::from_min_size(shape.pos, shape.galley.size()));
            }
            egui::Shape::LineSegment { points, .. }
                if (points[0].y - points[1].y).abs() < 0.1
                    && (points[0].x - points[1].x).abs() > 100.0 =>
            {
                lines.push(points[0].y);
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    geometry(shape, text, lines);
                }
            }
            _ => {}
        }
    }
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("empty"), "Empty".into(), Template::Empty);
    finish_work(&mut studio);
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let height = studio
        .core
        .state()
        .project
        .as_ref()
        .unwrap()
        .workspace
        .details_height;
    let top = 660.0 - height;
    let mut text = None;
    let mut lines = Vec::new();
    for shape in &output.shapes {
        geometry(&shape.shape, &mut text, &mut lines);
    }
    let text = text.expect("validation tab");
    let separator = lines
        .into_iter()
        .filter(|y| *y > text.bottom() && *y < text.bottom() + 25.0)
        .min_by(f32::total_cmp)
        .expect("tab separator");
    let above = text.top() - top;
    let below = separator - text.bottom();
    assert!((above - below).abs() <= 1.0, "above {above}, below {below}");
}

fn context_menu_at(
    ctx: &egui::Context,
    position: Pos2,
    mut draw: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    pointer_click(ctx, position, egui::PointerButton::Secondary, &mut draw);
    frame(ctx, vec![], draw)
}

fn assert_copied_path(output: &egui::FullOutput, expected: &std::path::Path) {
    assert!(
        output
            .platform_output
            .commands
            .contains(&egui::OutputCommand::CopyText(
                expected.to_string_lossy().into_owned()
            )),
        "expected {} in clipboard commands: {:?}",
        expected.display(),
        output.platform_output.commands,
    );
}

#[test]
fn explorer_background_context_menu_uses_the_current_view_actions() {
    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    studio
        .core
        .create_project(dir.path().join("demo"), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let explorer = egui::Id::new(("workspace", studio.core.state().session)).with("explorer");
    frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let panel = egui::containers::panel::PanelState::load(&ctx, explorer).unwrap();
    let background = panel.rect.center();
    let output = context_menu_at(&ctx, background, |ctx| studio.workspace(ctx));
    for label in [
        "Refresh Explorer",
        "New Bundle…",
        "Import External Layer…",
        "Undo Managed Change",
    ] {
        text_position(&output, label);
    }
    assert!(find_text_position(&output, "New File…").is_none());
    click(&ctx, text_position(&output, "New Bundle…"), |ctx| {
        studio.workspace(ctx)
    });
    assert!(studio.managed.pending());
    let mut draw = |ctx: &egui::Context| studio.managed.show(ctx, &mut studio.core, false, false);
    frame(&ctx, vec![], &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    text_position(&output, "New Bundle");
    click(&ctx, text_position(&output, "Cancel"), &mut draw);

    for view in [
        studio_core::ExplorerView::UserFiles,
        studio_core::ExplorerView::FullFilesystem,
    ] {
        studio.core.workspace_mut().unwrap().explorer_view = view;
        let output = context_menu_at(&ctx, background, |ctx| studio.workspace(ctx));
        for label in ["Refresh Explorer", "New File…", "New Folder…"] {
            text_position(&output, label);
        }
        assert!(find_text_position(&output, "New Bundle…").is_none());
        click(&ctx, text_position(&output, "New File…"), |ctx| {
            studio.workspace(ctx)
        });
        let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
        text_position(&output, "New File");
        click(&ctx, text_position(&output, "Cancel"), |ctx| {
            studio.workspace(ctx)
        });
    }
}

#[test]
fn explorer_file_context_menu_targets_the_clicked_file() {
    use std::{fs, path::Path};

    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let root = studio.core.state().project.as_ref().unwrap().root.clone();
    let active = Path::new("active.rs");
    let target = Path::new("src/clicked.rs");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join(active), "fn active() {}\n").unwrap();
    fs::write(root.join(target), "fn clicked() {}\n").unwrap();
    let workspace = studio.core.workspace_mut().unwrap();
    workspace.explorer_view = studio_core::ExplorerView::UserFiles;
    workspace.expanded.push("src".into());
    workspace::open_tab(workspace, active);
    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "clicked.rs").is_some()
    });
    let row = text_position(&output, "clicked.rs");
    for (label, expected) in [
        ("Copy Relative Path", target.to_owned()),
        ("Copy Path", root.join(target)),
    ] {
        let mut draw = |ctx: &egui::Context| draw_editor(&mut studio, ctx);
        let output = context_menu_at(&ctx, row, &mut draw);
        assert!(find_text_position(&output, "New File…").is_none());
        let output = click(&ctx, text_position(&output, label), draw);
        assert_copied_path(&output, &expected);
        assert_eq!(
            studio.core.workspace_mut().unwrap().active_tab.as_deref(),
            Some(active)
        );
    }
    let mut draw = |ctx: &egui::Context| draw_editor(&mut studio, ctx);
    let output = context_menu_at(&ctx, row, &mut draw);
    click(&ctx, text_position(&output, "Open"), draw);
    assert_eq!(
        studio.core.workspace_mut().unwrap().active_tab.as_deref(),
        Some(target)
    );
}

#[test]
fn document_tab_context_menu_targets_the_clicked_dirty_tab() {
    use std::{fs, path::Path};

    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::Empty);
    finish_work(&mut studio);
    let root = studio.core.state().project.as_ref().unwrap().root.clone();
    let target = Path::new("src/target.rs");
    let active = Path::new("active.rs");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join(active), "fn active() {}\n").unwrap();
    fs::write(root.join(target), "fn original() {}\n").unwrap();
    workspace::open_tab(studio.core.workspace_mut().unwrap(), target);
    editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "fn original() {}").is_some()
    });
    let id = editor::source_id(studio.core.state().session, target);
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(
        &ctx,
        vec![key(Key::A, Modifiers::COMMAND), Event::Text("draft".into())],
        |ctx| draw_editor(&mut studio, ctx),
    );
    assert!(studio.editor.is_dirty(target));
    workspace::open_tab(studio.core.workspace_mut().unwrap(), active);
    let output = frame(&ctx, vec![], |ctx| draw_editor(&mut studio, ctx));
    let tab = text_position(&output, "src/target.rs *");
    for (label, expected) in [
        ("Copy Relative Path", target.to_owned()),
        ("Copy Path", root.join(target)),
    ] {
        let mut draw = |ctx: &egui::Context| draw_editor(&mut studio, ctx);
        let output = context_menu_at(&ctx, tab, &mut draw);
        let output = click(&ctx, text_position(&output, label), draw);
        assert_copied_path(&output, &expected);
        assert_eq!(
            studio.core.workspace_mut().unwrap().active_tab.as_deref(),
            Some(active)
        );
        assert!(studio.editor.is_dirty(target));
    }
    let mut draw = |ctx: &egui::Context| draw_editor(&mut studio, ctx);
    let output = context_menu_at(&ctx, tab, &mut draw);
    click(&ctx, text_position(&output, "Close"), draw);
    let output = editor_frame_until(&mut studio, &ctx, |_, output| {
        find_text_position(output, "Unsaved Changes").is_some()
    });
    text_position(&output, "Closing src/target.rs discards its draft.");
    let workspace = studio.core.workspace_mut().unwrap();
    assert_eq!(workspace.active_tab.as_deref(), Some(active));
    assert_eq!(workspace.tabs, [target, active]);
    click(&ctx, text_position(&output, "Discard Changes"), |ctx| {
        draw_editor(&mut studio, ctx)
    });
    let workspace = studio.core.workspace_mut().unwrap();
    assert_eq!(workspace.active_tab.as_deref(), Some(active));
    assert_eq!(workspace.tabs, [active]);
    assert_eq!(
        fs::read_to_string(root.join(target)).unwrap(),
        "fn original() {}\n"
    );
}

#[test]
fn explorer_service_context_menu_combines_file_and_managed_actions() {
    use std::{fs, path::Path};
    use studio_core::{ConfigurationChange, ServiceTemplate};

    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let (mut studio, dir) = test_studio(&ctx);
    let root = dir.path().join("demo");
    studio
        .core
        .create_project(root.clone(), "Demo".into(), Template::HelloWorld);
    finish_work(&mut studio);
    let unit = "[Unit]\nDescription=Test\n[Service]\nExecStart=/usr/bin/sample\n";
    let unit_path = root.join("sample.service");
    fs::write(&unit_path, unit).unwrap();
    studio
        .core
        .change_configuration(ConfigurationChange::AddService {
            bundle: "hello-application".into(),
            id: "sample".into(),
            unit: unit_path,
            template: ServiceTemplate::Rust,
        });
    finish_work(&mut studio);
    studio.core.workspace_mut().unwrap().expanded.extend([
        Path::new("apps").to_owned(),
        Path::new("apps/hello-world").to_owned(),
    ]);
    let output = frame(&ctx, vec![], |ctx| studio.workspace(ctx));
    let service = text_position(&output, "Service (sample)");
    let mut draw = |ctx: &egui::Context| studio.workspace(ctx);
    let output = context_menu_at(&ctx, service, &mut draw);
    for label in [
        "New File…",
        "New Folder…",
        "Rename Service…",
        "Remove Service…",
    ] {
        text_position(&output, label);
    }
    assert!(find_text_position(&output, "New Bundle…").is_none());
    click(&ctx, text_position(&output, "Rename Service…"), draw);
    assert!(studio.managed.pending());
    let mut draw = |ctx: &egui::Context| studio.managed.show(ctx, &mut studio.core, false, false);
    frame(&ctx, vec![], &mut draw);
    let output = frame(&ctx, vec![], &mut draw);
    text_position(&output, "Rename Service (hello-application / sample)");
}

#[test]
fn image_analysis_opens_retained_report_and_exports_measurements() {
    let ctx = egui::Context::default();
    let (mut studio, dir) = test_studio(&ctx);
    let command = Command::ImageAnalysis;
    assert!(!studio.availability(command).is_enabled());
    let project = dir.path().join("example");
    studio
        .core
        .create_project(project.clone(), "Example".into(), Template::Empty);
    finish_work(&mut studio);
    let reports = project.join("build/artifacts/reports/123");
    std::fs::create_dir_all(&reports).unwrap();
    let fixture = r#"{"publication":"123","build":"Studio #3","target":"qemu","profile":"prod","image":"example","images":{"ext4":4096},"warnings":[],"packages":{"busybox":{"architecture":"arm","version":"1.37","installed_bytes":2048,"recipe":"busybox"}}}"#;
    std::fs::write(reports.join("qemu.json"), fixture).unwrap();
    let mut host = eframe::Frame::_new_kittest();
    studio.dispatch(command, &ctx, &host);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let output = frame(&ctx, vec![], |ctx| {
            eframe::App::update(&mut studio, ctx, &mut host)
        });
        if find_text_position(&output, "busybox").is_some() {
            text_position(&output, "2.00 KiB");
            text_position(&output, "Export Analysis…");
            text_position(&output, "ext4 uncompressed  4.00 KiB");
            break;
        }
        assert!(Instant::now() < deadline, "Image report did not appear");
        std::thread::sleep(Duration::from_millis(1));
    }
    let path = dir.path().join("report.json");
    let report = std::sync::Arc::new(
        serde_json::from_str::<studio_core::analysis::Report>(fixture).unwrap(),
    );
    let job = studio
        .core
        .export_analysis(report.clone(), Some(report), path.clone())
        .unwrap();
    loop {
        if let Some(result) = job.poll() {
            result.unwrap();
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(
        json["report"]["packages"]["busybox"]["installed_bytes"],
        2048
    );
    assert_eq!(json["comparison"]["image_delta_bytes"]["ext4"], 0);
}
