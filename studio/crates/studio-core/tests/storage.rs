use studio_core::storage::{Preferences, RecentProject, Theme, UserStore};

#[test]
fn recent_projects_survive_preference_reset_and_relocation() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("data/studio.sqlite3");
    let old = RecentProject {
        path: temp.path().join("old/project.json"),
        name: "Moved project".into(),
        available: false,
    };
    let other = RecentProject {
        path: temp.path().join("other/project.json"),
        name: "Other project".into(),
        available: false,
    };
    let preferences = Preferences {
        theme: Theme::Dark,
        advanced: true,
    };

    let store = UserStore::open(&db).unwrap();
    store.save_preferences(&preferences).unwrap();
    store.record_open(&old, None).unwrap();
    store.record_open(&other, None).unwrap();
    store.record_open(&old, None).unwrap();
    assert_eq!(store.recents().unwrap(), [old.clone(), other.clone()]);
    drop(store);

    let store = UserStore::open(&db).unwrap();
    assert_eq!(store.preferences().unwrap(), preferences);
    let new = RecentProject {
        path: temp.path().join("project.json"),
        available: true,
        ..old.clone()
    };
    std::fs::write(&new.path, "{}").unwrap();
    store.record_open(&new, Some(&old.path)).unwrap();
    store.reset_preferences().unwrap();
    assert_eq!(store.preferences().unwrap(), Preferences::default());
    assert_eq!(store.recents().unwrap(), [new, other]);
    store.save_preferences(&preferences).unwrap();
    store.clear_recents().unwrap();
    assert!(store.recents().unwrap().is_empty());
    assert_eq!(store.preferences().unwrap(), preferences);
}
