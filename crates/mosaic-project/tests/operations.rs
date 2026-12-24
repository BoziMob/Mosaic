use mosaic_project::{
    Selection, Template, create, open,
    operations::{
        BundleTemplate, ServiceTemplate, add_service, add_target, adopt_manifest, create_bundle,
        create_layer, remove_bundle, remove_service, rename_bundle, rename_service, save_manifest,
        save_project,
    },
};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn project(root: &Path) {
    create(root, Some("Test"), Template::Empty).unwrap();
}

fn manifest(root: &Path, id: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join("apps").join(id).join("mosaic-app.json")).unwrap())
        .unwrap()
}

#[test]
fn configuration_save_validates_and_detects_external_edits() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    project(&root);
    let file = root.join("mosaic-project.json");
    let before = fs::read(&file).unwrap();
    let mut config = open(&root, &Selection::default()).unwrap().project;
    config.targets.clear();
    assert!(save_project(&root, &before, &config).is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
    config.targets.push("qemu".into());
    config.name = "Updated".into();
    let undo = save_project(&root, &before, &config).unwrap();
    fs::write(&file, "external change").unwrap();
    assert!(undo.clone().undo(&root).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "external change");
}

#[test]
fn managed_bundle_and_service_changes_are_reversible() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    project(&root);
    let draft = create_bundle(&root, "backend", BundleTemplate::Draft).unwrap();
    assert_eq!(manifest(&root, "backend")["draft"], true);
    let unit = temp.path().join("sensor.service");
    fs::write(&unit, "[Service]\nExecStart=/usr/bin/sensor\n").unwrap();
    let service = add_service(&root, "backend", "sensor", ServiceTemplate::Cpp, &unit).unwrap();
    assert!(
        root.join("apps/backend/services/sensor/CMakeLists.txt")
            .is_file()
    );
    assert_eq!(manifest(&root, "backend")["services"][0]["id"], "sensor");
    let rename = rename_service(&root, "backend", "sensor", "telemetry").unwrap();
    assert_eq!(manifest(&root, "backend")["services"][0]["id"], "telemetry");
    rename.undo(&root).unwrap();
    let remove = remove_service(&root, "backend", "sensor").unwrap();
    assert!(!root.join("apps/backend/services/sensor").exists());
    assert_eq!(manifest(&root, "backend")["draft"], true);
    remove.undo(&root).unwrap();
    service.undo(&root).unwrap();
    draft.undo(&root).unwrap();
    assert!(!root.join("apps/backend").exists());
}

#[test]
fn rename_updates_shared_refs_and_selection_and_undo_restores_them() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    project(&root);
    create_bundle(&root, "backend", BundleTemplate::Draft).unwrap();
    let unit = temp.path().join("sensor.service");
    fs::write(&unit, "[Service]\nExecStart=/usr/bin/sensor\n").unwrap();
    add_service(&root, "backend", "sensor", ServiceTemplate::Python, &unit).unwrap();
    create_bundle(&root, "frontend", BundleTemplate::Widgets).unwrap();
    let file = root.join("apps/frontend/mosaic-app.json");
    let bytes = fs::read(&file).unwrap();
    let mut frontend = manifest(&root, "frontend");
    frontend["schema_version"] = 2.into();
    frontend["service_refs"] = json!([{"bundle":"backend","service":"sensor"}]);
    save_manifest(&root, "frontend", &bytes, &frontend).unwrap();
    let service_rename = rename_service(&root, "backend", "sensor", "telemetry").unwrap();
    assert_eq!(
        manifest(&root, "frontend")["service_refs"][0]["service"],
        "telemetry"
    );
    service_rename.undo(&root).unwrap();
    let config = root.join("mosaic-project.json");
    let bytes = fs::read(&config).unwrap();
    let mut project = open(&root, &Selection::default()).unwrap().project;
    project.bundles = Some(vec!["backend".into(), "frontend".into()]);
    save_project(&root, &bytes, &project).unwrap();
    let renamed = rename_bundle(&root, "backend", "shared").unwrap();
    assert_eq!(
        manifest(&root, "frontend")["service_refs"][0]["bundle"],
        "shared"
    );
    assert_eq!(
        open(&root, &Selection::default())
            .unwrap()
            .project
            .bundles
            .unwrap()[0],
        "shared"
    );
    assert!(remove_bundle(&root, "shared").is_err());
    assert!(remove_service(&root, "shared", "sensor").is_err());
    renamed.undo(&root).unwrap();
    assert_eq!(
        manifest(&root, "frontend")["service_refs"][0]["bundle"],
        "backend"
    );
}

#[test]
fn service_templates_and_existing_sources_are_preserved() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    project(&root);
    for (id, template, file) in [
        ("rust", ServiceTemplate::Rust, "Cargo.lock"),
        ("cpp", ServiceTemplate::Cpp, "CMakeLists.txt"),
        ("qt", ServiceTemplate::QtCore, "CMakeLists.txt"),
        ("python", ServiceTemplate::Python, "pyproject.toml"),
    ] {
        create_bundle(&root, id, BundleTemplate::Draft).unwrap();
        let unit = temp.path().join(format!("{id}.service"));
        fs::write(&unit, "[Service]\nExecStart=/usr/bin/example\n").unwrap();
        add_service(&root, id, id, template, &unit).unwrap();
        assert!(
            root.join(format!("apps/{id}/services/{id}/{file}"))
                .is_file()
        );
    }
    create_bundle(&root, "screen", BundleTemplate::Widgets).unwrap();
    let path = root.join("apps/screen/mosaic-app.json");
    let draft = manifest(&root, "screen");
    fs::remove_file(&path).unwrap();
    let adopted = adopt_manifest(&root, "screen", &draft).unwrap();
    assert!(path.is_file());
    adopted.undo(&root).unwrap();
    assert!(!path.exists());
    assert!(root.join("apps/screen/app/CMakeLists.txt").is_file());
}

#[test]
fn removed_content_can_be_restored_or_explicitly_disposed() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    project(&root);
    create_bundle(&root, "screen", BundleTemplate::Widgets).unwrap();
    let removed = remove_bundle(&root, "screen").unwrap();
    let redo = removed.undo(&root).unwrap();
    assert!(root.join("apps/screen/app/CMakeLists.txt").is_file());
    let removed = redo.undo(&root).unwrap();
    removed.discard(&root).unwrap();
    assert!(!root.join("apps/screen").exists());
}

#[test]
fn bundle_workflow_regenerates_excludes_and_updates_variants() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    project(&root);
    create_bundle(&root, "dashboard", BundleTemplate::Widgets).unwrap();
    let unit = temp.path().join("sensor.service");
    fs::write(&unit, "[Service]\nExecStart=/usr/bin/sensor\n").unwrap();
    add_service(&root, "dashboard", "sensor", ServiceTemplate::Rust, &unit).unwrap();
    let directory = root.join("apps/dashboard");
    let file = directory.join("mosaic-app.json");
    let before = fs::read(&file).unwrap();
    let current = manifest(&root, "dashboard");
    let generated = mosaic_manifest::infer_manifest(&directory, Some(&current)).unwrap();
    let regenerated = save_manifest(&root, "dashboard", &before, &generated).unwrap();
    assert_eq!(
        open(&root, &Selection::default()).unwrap().bundles,
        ["dashboard"]
    );
    let before = fs::read(&file).unwrap();
    let mut excluded = generated.clone();
    excluded["enabled"] = false.into();
    save_manifest(&root, "dashboard", &before, &excluded).unwrap();
    assert!(
        open(&root, &Selection::default())
            .unwrap()
            .bundles
            .is_empty()
    );
    assert!(directory.join("services/sensor/Cargo.toml").is_file());
    let before = fs::read(&file).unwrap();
    save_manifest(&root, "dashboard", &before, &generated).unwrap();
    fs::create_dir(root.join("variants")).unwrap();
    let variant = root.join("variants/field.json");
    fs::write(&variant, r#"{"schema_version":1,"bundles":["dashboard"]}"#).unwrap();
    let renamed = rename_bundle(&root, "dashboard", "display").unwrap();
    let selection = Selection {
        variant: Some("field".into()),
        ..Selection::default()
    };
    assert_eq!(open(&root, &selection).unwrap().bundles, ["display"]);
    renamed.undo(&root).unwrap();
    assert_eq!(open(&root, &selection).unwrap().bundles, ["dashboard"]);
    fs::remove_file(variant).unwrap();
    let redo = regenerated.undo(&root).unwrap();
    redo.undo(&root).unwrap();
}

#[test]
fn local_hardware_and_invalid_manifest_are_safe() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    project(&root);
    create_bundle(&root, "screen", BundleTemplate::Quick).unwrap();
    let file = root.join("apps/screen/mosaic-app.json");
    let bytes = fs::read(&file).unwrap();
    let mut invalid = manifest(&root, "screen");
    invalid["app"]["source_dir"] = "../outside".into();
    assert!(save_manifest(&root, "screen", &bytes, &invalid).is_err());
    assert_eq!(fs::read(&file).unwrap(), bytes);
    let layer = create_layer(&root, "board").unwrap();
    let target = add_target(&root, "layers/meta-board", "my-board", "qemuarm64").unwrap();
    assert!(
        root.join("layers/meta-board/conf/multiconfig/my-board.conf")
            .is_file()
    );
    assert!(
        open(&root, &Selection::default())
            .unwrap()
            .targets
            .contains(&"my-board".into())
    );
    target.undo(&root).unwrap();
    layer.undo(&root).unwrap();
    assert!(!root.join("layers/meta-board").exists());
}
