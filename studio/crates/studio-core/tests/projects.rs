use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
use studio_core::{
    Command, Core, Effect, EntryKind, FileChange, Profile, QemuState, Template, Theme,
    ValidationResult, storage::UserStore, workspace::ProjectLock,
};

fn core(store: &Path) -> (Core, mpsc::Receiver<()>) {
    let (send, wake) = mpsc::channel();
    let mut core = Core::with_store_path(store.to_owned(), move || {
        let _ = send.send(());
    })
    .unwrap();
    settle(&mut core, &wake);
    (core, wake)
}

fn settle(core: &mut Core, wake: &mpsc::Receiver<()>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        core.drain();
        if !core.state().busy && core.state().task.is_none() {
            break;
        }
        wake.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
    }
}

fn open(core: &mut Core, path: PathBuf) {
    let Some(Effect::PickProject { request }) = core.execute(Command::OpenProject) else {
        panic!("expected open picker");
    };
    core.project_picked(request, Some(path));
}

#[test]
fn qemu_command_reports_a_missing_export_and_allows_retry() {
    let temp = tempfile::tempdir().unwrap();
    let (mut core, wake) = core(&temp.path().join("preferences.sqlite"));
    assert_eq!(core.execute(Command::LaunchQemu), None);
    let root = temp.path().join("project");
    mosaic_project::create(&root, None, Template::Empty).unwrap();
    let path = root.join("mosaic-project.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["targets"] = serde_json::json!(["qemu", "stm32mp135f-dk"]);
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    open(&mut core, path);
    settle(&mut core, &wake);

    core.workspace_mut().unwrap().targets = vec!["stm32mp135f-dk".into()];
    assert_eq!(core.execute(Command::LaunchQemu), None);
    core.workspace_mut().unwrap().targets.clear();
    assert_eq!(core.execute(Command::LaunchQemu), Some(Effect::Devices));
    assert_eq!(core.state().qemu, QemuState::Starting);
    assert_eq!(core.execute(Command::LaunchQemu), None);
    assert!(core.availability(Command::CloseProject).is_enabled());

    let deadline = Instant::now() + Duration::from_secs(10);
    while core.state().qemu == QemuState::Starting {
        core.drain();
        if core.state().qemu == QemuState::Starting {
            wake.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
        }
    }
    assert!(
        matches!(&core.state().qemu, QemuState::Failed(error) if error.contains("Build a QEMU image"))
    );
    assert!(core.availability(Command::LaunchQemu).is_enabled());
}

#[test]
fn create_close_and_shutdown_restore_workspace_and_release_lock() {
    let temp = tempfile::tempdir().unwrap();
    let store = temp.path().join("preferences.sqlite");
    let root = temp.path().join("example");
    let path = root.join("mosaic-project.json");
    let (mut first, wake) = core(&store);
    first.create_project(root.clone(), "Example".into(), Template::HelloWorld);
    settle(&mut first, &wake);
    let project = first.state().project.as_ref().unwrap();
    assert_eq!(project.name, "Example");
    let manifest: PathBuf = "apps/hello-world/mosaic-app.json".into();
    assert_eq!(project.bundles[0].manifest, manifest);
    assert!(project.manifest_text[&manifest].contains("hello-application"));
    assert_eq!(project.mosaic_version, mosaic_project::RELEASE);
    assert!(!first.availability(Command::OpenProject).is_enabled());

    let (mut second, second_wake) = core(&store);
    open(&mut second, path.clone());
    settle(&mut second, &second_wake);
    assert!(second.state().project.is_none());
    assert!(
        second
            .state()
            .error
            .as_deref()
            .unwrap()
            .contains("already open")
    );

    let workspace = first.workspace_mut().unwrap();
    workspace.tabs.push(manifest.clone());
    workspace.active_tab = Some(manifest.clone());
    workspace.explorer_width = 275.0;
    workspace.details_visible = false;
    workspace.targets.push("qemu".into());
    workspace.profile = Profile::Prod;

    first.execute(Command::CloseProject);
    settle(&mut first, &wake);
    assert!(first.state().project.is_none());
    second.open_recent(path.clone());
    settle(&mut second, &second_wake);
    let workspace = second.workspace_mut().unwrap();
    assert_eq!(workspace.active_tab, Some(manifest));
    assert_eq!(workspace.explorer_width, 275.0);
    assert!(!workspace.details_visible);
    assert_eq!(workspace.targets, ["qemu"]);
    assert_eq!(workspace.profile, Profile::Prod);

    workspace.explorer_width = 310.0;
    assert!(!second.request_shutdown());
    settle(&mut second, &second_wake);
    assert!(second.request_shutdown());
    second.shutdown();

    open(&mut first, path);
    settle(&mut first, &wake);
    assert_eq!(first.workspace_mut().unwrap().explorer_width, 310.0);
}

#[test]
fn rejects_incompatible_projects_without_writes_and_keeps_recent_on_failed_relocation() {
    let temp = tempfile::tempdir().unwrap();
    let store = temp.path().join("preferences.sqlite");
    let root = temp.path().join("original");
    let path = root.join("mosaic-project.json");
    let (mut core, wake) = core(&store);
    core.create_project(root.clone(), "Original".into(), Template::Empty);
    settle(&mut core, &wake);
    core.execute(Command::CloseProject);
    settle(&mut core, &wake);

    let moved = temp.path().join("moved");
    fs::rename(root, &moved).unwrap();
    let mismatch = temp.path().join("mismatch");
    mosaic_project::create(&mismatch, None, Template::Empty).unwrap();
    let wrong_path = mismatch.join("mosaic-project.json");
    let original = fs::read_to_string(&wrong_path).unwrap().replace(
        &format!("\"mosaic_version\": \"{}\"", mosaic_project::RELEASE),
        "\"mosaic_version\": \"99.0.0\"",
    );
    fs::write(&wrong_path, &original).unwrap();

    let old_recent = core.state().recents[0].path.clone();
    let Some(Effect::PickProject { request }) = core.locate_recent(old_recent.clone()) else {
        panic!("expected relocation picker");
    };
    core.project_picked(request, Some(wrong_path.clone()));
    settle(&mut core, &wake);
    assert!(core.state().project.is_none());
    assert!(core.state().error.as_deref().unwrap().contains("99.0.0"));
    assert_eq!(core.state().recents[0].path, old_recent);
    assert!(!mismatch.join(".mosaic").exists());
    assert_eq!(fs::read_to_string(wrong_path).unwrap(), original);

    let moved_path = moved.join("mosaic-project.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&moved_path).unwrap()).unwrap();
    manifest["mosaic_version"] = "0.2.0".into();
    fs::write(&moved_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let Some(Effect::PickProject { request }) = core.locate_recent(old_recent) else {
        panic!("expected relocation picker");
    };
    core.project_picked(request, Some(moved_path.clone()));
    settle(&mut core, &wake);
    assert!(matches!(
        core.state().result,
        Some(ValidationResult::UpgradeAvailable { .. })
    ));
    core.upgrade_project(moved_path, "0.2.0".into());
    settle(&mut core, &wake);
    assert!(core.state().project.is_some());
    assert!(!path.exists());
    assert_eq!(core.state().recents.len(), 1);
    assert_eq!(
        core.state().recents[0].path,
        moved.canonicalize().unwrap().join("mosaic-project.json")
    );

    core.set_theme(Theme::Dark);
    settle(&mut core, &wake);
    core.set_advanced(true);
    settle(&mut core, &wake);
    assert!(
        UserStore::open(&store)
            .unwrap()
            .preferences()
            .unwrap()
            .advanced
    );
    core.execute(Command::ResetPreferences);
    settle(&mut core, &wake);
    assert!(!core.state().advanced);
    assert_eq!(core.state().theme, Theme::System);
    assert_eq!(core.state().recents.len(), 1);
}

#[test]
fn opening_an_upgrade_candidate_respects_the_project_lock_and_current_pin() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("demo");
    mosaic_project::create(&root, Some("Demo"), Template::Empty).unwrap();
    let path = root.join("mosaic-project.json");
    let mut project: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let previous = "0.2.0";
    project["mosaic_version"] = previous.into();
    let original = serde_json::to_vec_pretty(&project).unwrap();
    fs::write(&path, &original).unwrap();

    let (mut core, wake) = core(&temp.path().join("preferences.sqlite"));
    let Some(Effect::PickProject { request }) = core.execute(Command::ValidateProject) else {
        panic!("expected validation picker");
    };
    core.project_picked(request, Some(path.clone()));
    settle(&mut core, &wake);
    assert!(matches!(
        &core.state().result,
        Some(ValidationResult::UpgradeAvailable { path: candidate, mismatch })
            if candidate == &path && mismatch.required == previous
    ));
    core.upgrade_project(path.clone(), "0.1.0".into());
    assert!(!core.state().busy);

    let lock = ProjectLock::acquire(&root).unwrap();
    core.upgrade_project(path.clone(), previous.into());
    settle(&mut core, &wake);
    assert!(
        core.state()
            .error
            .as_deref()
            .unwrap()
            .contains("already open")
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    drop(lock);

    core.open_recent(path.clone());
    settle(&mut core, &wake);
    assert!(core.state().error.is_none());
    project["mosaic_version"] = "0.1.0".into();
    let changed = serde_json::to_vec_pretty(&project).unwrap();
    fs::write(&path, &changed).unwrap();
    core.upgrade_project(path.clone(), previous.into());
    settle(&mut core, &wake);
    assert!(core.state().project.is_none());
    assert!(core.state().error.is_some());
    assert_eq!(fs::read(&path).unwrap(), changed);

    core.open_recent(path.clone());
    settle(&mut core, &wake);
    core.upgrade_project(path, "0.1.0".into());
    settle(&mut core, &wake);
    assert!(core.state().error.is_none());
    assert_eq!(
        core.state().project.as_ref().unwrap().mosaic_version,
        mosaic_project::RELEASE
    );
    assert!(ProjectLock::acquire(&root).is_err());
}

#[test]
fn explorer_groups_excluded_sources_and_protects_bundle_references() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    mosaic_project::create(&root, None, Template::HelloWorld).unwrap();
    let bundle = root.join("apps/hello-world");
    fs::create_dir(bundle.join("daemon")).unwrap();
    fs::write(bundle.join("daemon/CMakeLists.txt"), "").unwrap();
    fs::write(
        bundle.join("daemon.service"),
        "[Service]\nExecStart=/usr/bin/daemon\n",
    )
    .unwrap();
    let manifest = bundle.join("mosaic-app.json");
    let mut data: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    data["enabled"] = false.into();
    data["services"] = serde_json::json!([{
        "id": "daemon", "source_dir": "daemon", "unit": "daemon.service",
        "start": "boot", "build_dependencies": [], "runtime_dependencies": []
    }]);
    fs::write(&manifest, serde_json::to_vec(&data).unwrap()).unwrap();

    let (mut core, wake) = core(&temp.path().join("preferences.sqlite"));
    core.open_recent(root.join("mosaic-project.json"));
    settle(&mut core, &wake);
    let project = core.state().project.as_ref().expect("opened project");
    let [bundle] = project.bundles.as_slice() else {
        panic!("expected one bundle")
    };
    assert!(!bundle.selected);
    assert_eq!(
        bundle.manifest,
        Path::new("apps/hello-world/mosaic-app.json")
    );
    assert_eq!(
        bundle.application.as_ref().unwrap().directory,
        Path::new("apps/hello-world/app")
    );
    let [service] = bundle.services.as_slice() else {
        panic!("expected one service")
    };
    assert_eq!(service.directory, Path::new("apps/hello-world/daemon"));
    assert_eq!(
        service.units,
        [PathBuf::from("apps/hello-world/daemon.service")]
    );
    let entries = core
        .read_directory(
            bundle.application.as_ref().unwrap().directory.clone(),
            false,
        )
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
    assert!(
        entries
            .iter()
            .any(|entry| entry.name == "src" && entry.kind == EntryKind::Directory)
    );

    let source = PathBuf::from("apps/hello-world/app/src/main.cpp");
    let files = project.file_policy();
    assert!(files.edit_path(&source).is_ok());
    assert!(
        files
            .edit_path(Path::new("apps/hello-world/MOSAIC-APP.JSON"))
            .is_err()
    );
    assert!(files.is_internal(Path::new(".MOSAIC/workspace.json")));
    assert!(!files.can_move(Path::new("apps/new-bundle"), &[]));
    assert!(!files.can_move(&service.units[0], &[]));
    assert!(!files.can_move(source.parent().unwrap(), std::slice::from_ref(&source)));

    let notes = PathBuf::from("apps/hello-world/app/notes.txt");
    core.change_file(FileChange::NewFile(notes.clone()));
    settle(&mut core, &wake);
    assert!(root.join(&notes).is_file());
    core.change_file(FileChange::Rename {
        path: notes.clone(),
        to: notes.with_file_name("CMakeLists.txt"),
    });
    settle(&mut core, &wake);
    assert!(core.state().error.is_some());
    assert!(root.join(&notes).is_file());
    let renamed = notes.with_file_name("renamed.txt");
    core.change_file(FileChange::Rename {
        path: notes.clone(),
        to: renamed.clone(),
    });
    settle(&mut core, &wake);
    assert!(!root.join(notes).exists());
    assert!(root.join(&renamed).is_file());
    core.change_file(FileChange::Delete(renamed.clone()));
    settle(&mut core, &wake);
    assert!(!root.join(renamed).exists());
}

#[test]
fn picker_exclusion_and_failed_shutdown_save_can_be_retried() {
    let temp = tempfile::tempdir().unwrap();
    let store = temp.path().join("preferences.sqlite");
    let root = temp.path().join("project");
    let (mut core, wake) = core(&store);
    let Some(Effect::PickProject { request }) = core.execute(Command::OpenProject) else {
        panic!("expected open picker");
    };
    assert!(!core.availability(Command::ValidateProject).is_enabled());
    assert_eq!(core.execute(Command::ValidateProject), None);
    core.project_picked(request, None);
    assert!(core.availability(Command::ValidateProject).is_enabled());

    core.create_project(root.clone(), "Project".into(), Template::Empty);
    settle(&mut core, &wake);
    let workspace_path = root.join(".mosaic/workspace.json");
    fs::create_dir(&workspace_path).unwrap();
    assert!(!core.request_shutdown());
    settle(&mut core, &wake);
    assert!(!core.state().shutting_down());
    assert!(core.state().project.is_some());
    assert!(core.state().error.is_some());

    fs::remove_dir(workspace_path).unwrap();
    assert!(!core.request_shutdown());
    settle(&mut core, &wake);
    assert!(core.request_shutdown());
    assert!(core.state().project.is_none());
}

#[test]
fn toggling_theme_uses_system_appearance() {
    let temp = tempfile::tempdir().unwrap();
    let (mut core, wake) = core(&temp.path().join("preferences.sqlite"));
    assert_eq!(core.state().theme, Theme::System);
    core.set_system_dark(true);
    core.execute(Command::ToggleTheme);
    settle(&mut core, &wake);
    assert_eq!(core.state().theme, Theme::Light);
    core.execute(Command::ToggleTheme);
    settle(&mut core, &wake);
    assert_eq!(core.state().theme, Theme::Dark);
}

#[test]
fn remove_recent_persists_without_changing_project_files_or_other_entries() {
    let temp = tempfile::tempdir().unwrap();
    let store = temp.path().join("preferences.sqlite");
    let (mut studio, wake) = core(&store);
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    for project in [&first, &second] {
        studio.create_project(project.clone(), "Example".into(), Template::Empty);
        settle(&mut studio, &wake);
        studio.execute(Command::CloseProject);
        settle(&mut studio, &wake);
    }

    let first_path = first.canonicalize().unwrap().join("mosaic-project.json");
    let project_file = fs::read(&first_path).unwrap();
    let workspace_file = first.join(".mosaic/workspace.json");
    let workspace = fs::read(&workspace_file).unwrap();
    let remaining = studio.state().recents[0].clone();
    studio.remove_recent(first_path.clone());
    settle(&mut studio, &wake);
    assert_eq!(studio.state().recents, std::slice::from_ref(&remaining));
    assert_eq!(fs::read(first_path).unwrap(), project_file);
    assert_eq!(fs::read(workspace_file).unwrap(), workspace);

    let (reopened, _) = core(&store);
    assert_eq!(reopened.state().recents, [remaining]);
}

#[test]
fn managed_changes_support_multiple_undo_redo_and_preserve_failed_history() {
    use studio_core::{BundleTemplate, ConfigurationChange};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    let (mut core, wake) = core(&temp.path().join("preferences.sqlite"));
    core.create_project(root.clone(), "Example".into(), Template::Empty);
    settle(&mut core, &wake);
    for id in ["first", "second"] {
        core.change_configuration(ConfigurationChange::CreateBundle {
            id: id.into(),
            template: BundleTemplate::Draft,
        });
        settle(&mut core, &wake);
        assert!(core.state().error.is_none(), "{:?}", core.state().error);
    }
    for _ in 0..2 {
        core.change_configuration(ConfigurationChange::Undo);
        settle(&mut core, &wake);
        assert!(core.state().error.is_none(), "{:?}", core.state().error);
    }
    assert!(core.state().project.as_ref().unwrap().bundles.is_empty());
    for _ in 0..2 {
        core.change_configuration(ConfigurationChange::Redo);
        settle(&mut core, &wake);
        assert!(core.state().error.is_none(), "{:?}", core.state().error);
    }
    assert_eq!(core.state().project.as_ref().unwrap().bundles.len(), 2);

    core.change_configuration(ConfigurationChange::RenameBundle {
        old: "second".into(),
        new: "third".into(),
    });
    settle(&mut core, &wake);
    assert!(core.state().error.is_none(), "{:?}", core.state().error);
    let manifest = root.join("apps/third/mosaic-app.json");
    let original = fs::read(&manifest).unwrap();
    fs::write(&manifest, b"external change").unwrap();
    core.change_configuration(ConfigurationChange::Undo);
    settle(&mut core, &wake);
    assert!(core.state().error.is_some());
    assert!(core.can_undo_configuration());
    assert_eq!(fs::read(&manifest).unwrap(), b"external change");
    fs::write(&manifest, original).unwrap();
    core.change_configuration(ConfigurationChange::Undo);
    settle(&mut core, &wake);
    assert!(core.state().error.is_none(), "{:?}", core.state().error);
}

#[test]
fn git_bundle_cancel_keeps_the_project_busy_until_the_worker_finishes() {
    use studio_core::GitBundleImport;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    let (mut core, wake) = core(&temp.path().join("preferences.sqlite"));
    core.create_project(root.clone(), "Example".into(), Template::Empty);
    settle(&mut core, &wake);

    let (release_worker, until_released) = mpsc::channel::<()>();
    let (worker_ready, started) = mpsc::channel();
    let pending = core.run_file_task(move |_| {
        worker_ready.send(()).unwrap();
        until_released.recv().unwrap();
        Ok(())
    });
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    let request = || GitBundleImport {
        url: temp.path().join("missing-origin").display().to_string(),
        revision: "HEAD".into(),
        path: None,
        update: None,
    };
    assert!(core.can_import_git_bundle());
    core.import_git_bundle(request());
    assert!(!core.can_import_git_bundle());
    assert!(!core.availability(Command::CloseProject).is_enabled());
    assert!(!core.availability(Command::BuildImage).is_enabled());
    assert!(!core.availability(Command::Undo).is_enabled());
    assert!(core.availability(Command::Cancel).is_enabled());
    core.execute(Command::Cancel);
    assert!(core.state().git_bundle.as_ref().unwrap().cancelling());
    assert!(core.state().busy);
    assert!(!core.availability(Command::Cancel).is_enabled());

    release_worker.send(()).unwrap();
    pending
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
    settle(&mut core, &wake);
    assert!(core.state().git_bundle.is_none());
    assert!(core.state().error.is_none());
    assert!(core.state().project.as_ref().unwrap().bundles.is_empty());
    assert!(!core.can_undo_configuration());
    assert!(core.can_import_git_bundle());

    core.import_git_bundle(request());
    settle(&mut core, &wake);
    assert!(core.state().error.is_some());
    assert!(core.state().project.as_ref().unwrap().bundles.is_empty());
    assert!(!core.can_undo_configuration());
    assert!(core.can_import_git_bundle());
}

#[test]
fn saving_managed_layers_checks_configuration_and_supports_undo_without_bitbake() {
    use studio_core::{CancellationToken, ConfigurationChange};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    let (mut core, wake) = core(&temp.path().join("preferences.sqlite"));
    core.create_project(root.clone(), "Example".into(), Template::Empty);
    settle(&mut core, &wake);

    let path = root.join("mosaic-project.json");
    let expected = fs::read_to_string(&path).unwrap();
    let mut sources: Vec<mosaic_project::managed_layers::ManagedSource> =
        serde_json::from_value(serde_json::json!([{
            "url": "framework://meta-openembedded",
            "layers": [{ "subdir": "meta-oe", "name": "meta-oe", "variants": [] }]
        }]))
        .unwrap();
    let save = |sources| ConfigurationChange::SaveManagedLayers {
        expected: expected.clone(),
        sources,
        cancel: CancellationToken::default(),
    };

    sources[0].layers[0].variants = vec!["missing-variant".into()];
    core.change_configuration(save(sources.clone()));
    settle(&mut core, &wake);
    assert!(core.state().error.is_some());
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    assert!(!core.can_undo_configuration());

    sources[0].layers[0].variants.clear();
    core.change_configuration(save(sources.clone()));
    settle(&mut core, &wake);
    assert!(core.state().error.is_none(), "{:?}", core.state().error);
    assert_eq!(
        core.state().project.as_ref().unwrap().managed_layers,
        sources
    );
    assert!(core.can_undo_configuration());

    core.change_configuration(ConfigurationChange::Undo);
    settle(&mut core, &wake);
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
}

#[test]
fn cancelling_managed_layer_validation_preserves_project_configuration() {
    use studio_core::CancellationToken;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    let (mut core, wake) = core(&temp.path().join("preferences.sqlite"));
    core.create_project(root.clone(), "Example".into(), Template::Empty);
    settle(&mut core, &wake);
    let path = root.join("mosaic-project.json");
    let expected = fs::read(&path).unwrap();
    let revision = core.state().configuration_revision;

    let cancel = CancellationToken::default();
    cancel.cancel();
    let result = core.validate_managed_layers(|_| {}, cancel);
    assert!(core.state().busy);
    assert!(!core.availability(Command::CloseProject).is_enabled());
    assert_eq!(
        result.recv_timeout(Duration::from_secs(10)).unwrap(),
        Err("Layer validation cancelled".to_owned())
    );
    settle(&mut core, &wake);
    assert_eq!(fs::read(&path).unwrap(), expected);
    assert_eq!(core.state().configuration_revision, revision);
    assert!(!core.can_undo_configuration());
}
