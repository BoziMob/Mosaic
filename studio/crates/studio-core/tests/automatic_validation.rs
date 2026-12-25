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

#[test]
fn automatic_validation_reports_external_changes_during_open() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    mosaic_project::create(&root, Some("Example"), Template::Empty).unwrap();
    let path = root.canonicalize().unwrap().join("mosaic-project.json");
    let (send, wake) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let gate = Mutex::new(gate);
    let block_next = Arc::new(AtomicBool::new(false));
    let worker_block = block_next.clone();
    let mut core = Core::with_store_path(temp.path().join("preferences.sqlite"), move || {
        let block = worker_block.swap(false, Ordering::AcqRel);
        let _ = send.send(());
        if block {
            gate.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
        }
    })
    .unwrap();
    settle(&mut core, &wake);
    // Wait for the open workflow before allowing the validation worker to proceed.
    while wake.try_recv().is_ok() {}
    core.open_recent(path.clone());
    wake.recv_timeout(Duration::from_secs(10)).unwrap();
    block_next.store(true, Ordering::Release);
    core.drain();
    assert!(core.state().project.is_some());
    wake.recv_timeout(Duration::from_secs(10)).unwrap();
    fs::write(&path, b"invalid json").unwrap();
    release.send(()).unwrap();
    settle(&mut core, &wake);
    assert!(matches!(
        &core.state().result,
        Some(ValidationResult::Failed { path: failed, error }) if *failed == path && !error.is_empty()
    ));
    assert_eq!(fs::read(&path).unwrap(), b"invalid json");
    core.shutdown();
}
