use std::{
    fs,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use studio_core::{Command, Core, Effect, ValidationResult};

fn select(core: &mut Core, path: PathBuf) {
    let Some(Effect::PickProject { request }) = core.execute(Command::ValidateProject) else {
        panic!("expected project picker");
    };
    core.project_picked(request, Some(path));
}

fn wait_for_result(core: &mut Core, wake: &mpsc::Receiver<()>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while core.state().task.is_some() {
        core.drain();
        if core.state().task.is_none() {
            break;
        }
        wake.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("worker should wake the host");
    }
}

fn wait_for_startup(core: &mut Core, wake: &mpsc::Receiver<()>) {
    wake.recv_timeout(Duration::from_secs(10)).unwrap();
    core.drain();
    assert!(!core.state().busy);
}

#[test]
fn validates_without_modifying_project_and_reports_errors() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    mosaic_project::create(&root, Some("Example"), mosaic_project::Template::Empty).unwrap();
    let path = root.join("mosaic-project.json");
    let original = fs::read(&path).unwrap();
    let store = temp.path().join("preferences.sqlite");
    let (send, wake) = mpsc::channel();
    let mut core = Core::with_store_path(store, move || {
        let _ = send.send(());
    })
    .unwrap();
    wait_for_startup(&mut core, &wake);
    select(&mut core, path.clone());
    wait_for_result(&mut core, &wake);
    assert_eq!(
        core.state().result,
        Some(ValidationResult::Valid {
            path: path.clone(),
            name: "Example".into(),
        })
    );
    assert_eq!(fs::read(&path).unwrap(), original);

    fs::write(&path, b"invalid json").unwrap();
    select(&mut core, path.clone());
    wait_for_result(&mut core, &wake);
    assert!(
        matches!(&core.state().result, Some(ValidationResult::Failed { path: failed, error }) if *failed == path && !error.is_empty())
    );
    core.shutdown();
}

#[test]
fn cancellation_and_session_replacement_ignore_late_events() {
    let temp = tempfile::tempdir().unwrap();
    let store = temp.path().join("preferences.sqlite");
    let (send, wake) = mpsc::channel();
    let mut core = Core::with_store_path(store, move || {
        let _ = send.send(());
    })
    .unwrap();
    wait_for_startup(&mut core, &wake);
    select(&mut core, "missing/mosaic-project.json".into());
    core.execute(Command::Cancel);
    assert_eq!(core.state().result, Some(ValidationResult::Cancelled));
    core.replace_session();
    core.drain();
    assert!(core.state().result.is_none());
    assert!(core.state().task.is_none());
    core.shutdown();
    core.shutdown();
}

#[test]
fn latest_request_succeeds_after_rapid_cancel_and_session_replacement() {
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    mosaic_project::create(&root, Some("Latest"), mosaic_project::Template::Empty).unwrap();
    let store = temp.path().join("preferences.sqlite");
    let (wake_send, wake) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let gate = Mutex::new(gate);
    let block_next = std::sync::Arc::new(AtomicBool::new(false));
    let wake_guard = block_next.clone();
    let mut core = Core::with_store_path(store, move || {
        // Decide whether to block before waking the test thread.
        let should_block = wake_guard.swap(false, Ordering::AcqRel);
        let _ = wake_send.send(());
        if should_block {
            gate.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
        }
    })
    .unwrap();
    wait_for_startup(&mut core, &wake);
    block_next.store(true, Ordering::Release);
    select(&mut core, "old/mosaic-project.json".into());
    wake.recv_timeout(Duration::from_secs(10)).unwrap();
    core.execute(Command::Cancel);
    select(&mut core, "intermediate/mosaic-project.json".into());
    core.replace_session();
    let path = root.join("mosaic-project.json");
    select(&mut core, path.clone());
    release.send(()).unwrap();
    wait_for_result(&mut core, &wake);
    assert_eq!(
        core.state().result,
        Some(ValidationResult::Valid {
            path,
            name: "Latest".into(),
        })
    );
    core.shutdown();
}
