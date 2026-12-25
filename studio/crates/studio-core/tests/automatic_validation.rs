use std::{
    fs,
    sync::mpsc,
    time::{Duration, Instant},
};
use studio_core::{Command, Core, Effect, Template, ValidationResult, Workspace};

fn settle(core: &mut Core, wake: &mpsc::Receiver<()>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        core.drain();
        if !core.state().busy && core.state().task.is_none() {
            return;
        }
        wake.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("worker should wake the host");
    }
}

#[test]
fn opening_and_reopening_validate_without_changing_workspace_or_project() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    mosaic_project::create(&root, Some("Example"), Template::HelloWorld).unwrap();
    let path = root.canonicalize().unwrap().join("mosaic-project.json");
    let original = fs::read(&path).unwrap();
    Workspace {
        details_visible: false,
        explorer_width: 320.0,
        ..Default::default()
    }
    .save(&root)
    .unwrap();

    let (send, wake) = mpsc::channel();
    let mut core = Core::with_store_path(temp.path().join("preferences.sqlite"), move || {
        let _ = send.send(());
    })
    .unwrap();
    settle(&mut core, &wake);

    let Some(Effect::PickProject { request }) = core.execute(Command::OpenProject) else {
        panic!("expected project picker");
    };
    core.project_picked(request, Some(path.clone()));
    settle(&mut core, &wake);
    assert_eq!(
        core.state().result,
        Some(ValidationResult::Valid {
            path: path.clone(),
            name: "Example".into(),
        })
    );
    let workspace = &core.state().project.as_ref().unwrap().workspace;
    assert!(!workspace.details_visible);
    assert_eq!(workspace.explorer_width, 320.0);
    assert_eq!(fs::read(&path).unwrap(), original);

    core.execute(Command::CloseProject);
    settle(&mut core, &wake);
    core.open_recent(path.clone());
    settle(&mut core, &wake);
    assert_eq!(
        core.state().result,
        Some(ValidationResult::Valid {
            path,
            name: "Example".into(),
        })
    );
    core.shutdown();
}
