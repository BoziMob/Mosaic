use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use mosaic_project::Profile;
use studio_core::workspace::{ProjectLock, Workspace};

#[test]
fn studio_lock_excludes_independent_process_and_releases_on_drop() {
    let project = tempfile::tempdir().unwrap();
    let guard = ProjectLock::acquire(project.path()).unwrap();
    let probe = |expected| {
        let run = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "project_lock_probe"])
            .env("STUDIO_LOCK_PROBE", project.path())
            .env("STUDIO_LOCK_EXPECT", expected)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stdout)
        );
    };
    probe("busy");
    drop(guard);
    probe("free");
}

#[test]
fn project_lock_probe() {
    if let Some(root) = std::env::var_os("STUDIO_LOCK_PROBE") {
        match std::env::var("STUDIO_LOCK_EXPECT").unwrap().as_str() {
            "busy" => assert!(
                ProjectLock::acquire(Path::new(&root))
                    .unwrap_err()
                    .to_string()
                    .contains("already open")
            ),
            "free" => assert!(ProjectLock::acquire(Path::new(&root)).is_ok()),
            other => panic!("unexpected probe mode {other}"),
        }
    }
}

#[test]
fn workspace_round_trips_and_filters_unsafe_paths_and_stale_targets() {
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = project.path();
    let tab = PathBuf::from("project.json");
    fs::write(root.join(&tab), "{}").unwrap();
    fs::create_dir(root.join("bundles")).unwrap();
    fs::write(outside.path().join("secret"), "").unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret"), root.join("external")).unwrap();

    assert_eq!(Workspace::load(root).unwrap(), Workspace::default());
    let saved = Workspace {
        tabs: vec![
            tab.clone(),
            tab.clone(),
            "external".into(),
            "../bad".into(),
            "absent".into(),
        ],
        expanded: vec!["bundles".into(), ".".into()],
        active_tab: Some("external".into()),
        targets: vec!["stale".into(), "qemu".into()],
        profile: Profile::Prod,
        explorer_width: 10000.0,
        details_height: 215.0,
        explorer_visible: false,
        details_visible: false,
        ..Workspace::default()
    };
    saved.save(root).unwrap();
    let mut restored = Workspace::load(root).unwrap();
    assert_eq!(restored, saved);
    restored.sanitize(root, &["qemu".into()]);
    assert_eq!(restored.tabs.as_slice(), std::slice::from_ref(&tab));
    assert_eq!(restored.active_tab, Some(tab));
    assert_eq!(restored.expanded, [PathBuf::from("bundles")]);
    assert_eq!(restored.targets, ["qemu"]);
    assert_eq!(restored.profile, Profile::Prod);
    assert_eq!(restored.explorer_width, 600.0);
    assert_eq!(restored.details_height, 215.0);
    assert!(!restored.explorer_visible);
    assert!(!restored.details_visible);
    restored.save(root).unwrap();
    assert_eq!(Workspace::load(root).unwrap(), restored);
}

#[test]
fn symlinked_workspace_directory_is_rejected() {
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), project.path().join(".mosaic")).unwrap();
    assert!(ProjectLock::acquire(project.path()).is_err());
    assert!(Workspace::load(project.path()).is_err());
    assert!(Workspace::default().save(project.path()).is_err());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}
