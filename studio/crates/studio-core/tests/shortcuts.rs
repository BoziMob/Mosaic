use std::{
    collections::BTreeMap,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use studio_core::{Command, Core, Shortcut};

fn settle(core: &mut Core, wake: &mpsc::Receiver<()>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        core.drain();
        if !core.state().busy {
            break;
        }
        wake.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("worker should wake the host");
    }
}

fn open_core(path: &Path) -> (Core, mpsc::Receiver<()>) {
    let (send, wake) = mpsc::channel();
    let mut core = Core::with_store_path(path.to_owned(), move || {
        let _ = send.send(());
    })
    .unwrap();
    settle(&mut core, &wake);
    (core, wake)
}

#[test]
fn shortcuts_survive_restart_and_reset_only_after_successful_writes() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("studio.sqlite3");
    let (mut core, wake) = open_core(&path);
    let shortcut = Shortcut {
        key: "K".into(),
        ctrl: true,
        alt: false,
        shift: true,
        mac_cmd: false,
        command: false,
    };
    let overrides = BTreeMap::from([
        (Command::SaveFile.id().into(), vec![shortcut]),
        (Command::Undo.id().into(), vec![]),
    ]);
    core.set_shortcut_overrides(overrides.clone()).unwrap();
    settle(&mut core, &wake);
    assert_eq!(core.state().shortcut_overrides, overrides);
    drop(core);

    let (mut core, wake) = open_core(&path);
    assert_eq!(core.state().shortcut_overrides, overrides);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_shortcuts BEFORE UPDATE ON preferences
         WHEN OLD.key = 'shortcut_overrides'
         BEGIN SELECT RAISE(ABORT, 'write rejected'); END;",
    )
    .unwrap();
    core.set_shortcut_overrides(BTreeMap::new()).unwrap();
    settle(&mut core, &wake);
    assert!(core.state().error.is_some());
    assert_eq!(core.state().shortcut_overrides, overrides);

    core.execute(Command::ResetPreferences);
    settle(&mut core, &wake);
    assert!(core.state().shortcut_overrides.is_empty());
    drop(core);
    let (core, _) = open_core(&path);
    assert!(core.state().shortcut_overrides.is_empty());
}

#[test]
fn stale_windows_refresh_shortcuts_without_overwriting_changes() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("studio.sqlite3");
    let (mut first, first_wake) = open_core(&path);
    let (mut second, second_wake) = open_core(&path);
    let shortcut = Shortcut {
        key: "K".into(),
        ctrl: true,
        alt: false,
        shift: false,
        mac_cmd: false,
        command: false,
    };
    let first_map = BTreeMap::from([(Command::SaveFile.id().into(), vec![shortcut])]);
    first.set_shortcut_overrides(first_map.clone()).unwrap();
    settle(&mut first, &first_wake);

    let stale_map = BTreeMap::from([(Command::Undo.id().into(), vec![])]);
    second.set_shortcut_overrides(stale_map).unwrap();
    settle(&mut second, &second_wake);
    assert_eq!(second.state().shortcut_overrides, first_map);
    assert!(
        second
            .state()
            .error
            .as_deref()
            .unwrap()
            .contains("another Studio window")
    );

    let mut updated = second.state().shortcut_overrides.clone();
    updated.insert(Command::Undo.id().into(), vec![]);
    second.set_shortcut_overrides(updated.clone()).unwrap();
    settle(&mut second, &second_wake);
    assert_eq!(second.state().shortcut_overrides, updated);
    assert!(second.state().error.is_none());
    drop(first);
    drop(second);
    let (reopened, _) = open_core(&path);
    assert_eq!(reopened.state().shortcut_overrides, updated);
}

#[test]
fn malformed_shortcuts_do_not_discard_other_preferences() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("studio.sqlite3");
    let store = studio_core::storage::UserStore::open(&path).unwrap();
    store
        .save_preferences(&studio_core::storage::Preferences {
            theme: studio_core::Theme::Dark,
            advanced: true,
        })
        .unwrap();
    drop(store);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO preferences VALUES ('shortcut_overrides', 'invalid json')",
        [],
    )
    .unwrap();
    let (mut core, wake) = open_core(&path);
    assert_eq!(core.state().theme, studio_core::Theme::Dark);
    assert!(core.state().advanced);
    assert!(core.state().shortcut_overrides.is_empty());
    assert!(core.state().error.is_some());
    core.execute(Command::ResetPreferences);
    settle(&mut core, &wake);
    assert!(core.state().shortcut_overrides.is_empty());
}
