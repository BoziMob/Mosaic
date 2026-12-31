use mosaic_project::{
    RELEASE, ReleaseMismatch, Selection, Template, create, open, upgrade, upgrade_from,
};
use std::fs;

#[test]
fn creates_independent_projects_without_overwriting() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Kitchen Display");
    create(&root, None, Template::Empty).unwrap();
    let project = open(&root, &Selection::default()).unwrap();
    assert_eq!(project.project.name, "Kitchen Display");
    assert!(!root.join("apps").exists());
    assert!(
        fs::read_to_string(root.join(".gitignore"))
            .unwrap()
            .contains(".mosaic/")
    );
    let original = fs::read(root.join("mosaic-project.json")).unwrap();
    assert!(create(&root, Some("Other"), Template::HelloWorld).is_err());
    assert_eq!(
        original,
        fs::read(root.join("mosaic-project.json")).unwrap()
    );
}

#[test]
fn hello_world_is_embedded_and_valid() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    create(&root, Some("Example"), Template::HelloWorld).unwrap();
    assert!(root.join("apps/hello-world/app/src/main.cpp").is_file());
    assert!(root.join("apps/hello-world/LICENSE").is_file());
    let resolved = open(&root, &Selection::default()).unwrap();
    assert_eq!(resolved.project.name, "Example");
    assert_eq!(resolved.bundles.len(), 1);
}

#[test]
fn upgrade_only_changes_supported_pin_and_preserves_data() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    create(&root, None, Template::Empty).unwrap();
    let file = root.join("mosaic-project.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    value["mosaic_version"] = "0.1.0-rc.1".into();
    value["organization"] = "Example".into();
    fs::write(&file, serde_json::to_vec(&value).unwrap()).unwrap();
    let mismatch = open(&root, &Selection::default())
        .unwrap_err()
        .downcast::<ReleaseMismatch>()
        .unwrap();
    assert_eq!(
        mismatch,
        ReleaseMismatch {
            required: "0.1.0-rc.1".into(),
            installed: RELEASE.into(),
            can_upgrade: true,
        }
    );
    upgrade(&root).unwrap();
    value["mosaic_version"] = mosaic_project::RELEASE.into();
    assert_eq!(
        value,
        serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap()
    );
    open(&root, &Selection::default()).unwrap();
}

#[test]
fn confirmed_upgrade_requires_the_same_pin() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    create(&root, None, Template::Empty).unwrap();
    let file = root.join("mosaic-project.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    value["mosaic_version"] = "0.2.0".into();
    let original = serde_json::to_vec(&value).unwrap();
    fs::write(&file, &original).unwrap();
    assert!(upgrade_from(&root, "0.1.0").is_err());
    assert_eq!(fs::read(&file).unwrap(), original);
    upgrade_from(&root, "0.2.0").unwrap();
    open(&root, &Selection::default()).unwrap();
}

#[test]
fn future_releases_and_unsupported_schemas_do_not_offer_upgrade() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    create(&root, None, Template::Empty).unwrap();
    let file = root.join("mosaic-project.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    for (schema, pin) in [(1, "0.99.0"), (2, "0.2.0"), (1, "9.0.0")] {
        value["schema_version"] = schema.into();
        value["mosaic_version"] = pin.into();
        fs::write(&file, serde_json::to_vec(&value).unwrap()).unwrap();
        let mismatch = open(&root, &Selection::default())
            .unwrap_err()
            .downcast::<ReleaseMismatch>()
            .unwrap();
        assert!(!mismatch.can_upgrade);
        assert!(!mismatch.to_string().contains("upgrade"));
    }
}

#[test]
fn unsupported_or_invalid_upgrade_leaves_original_intact() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    create(&root, None, Template::Empty).unwrap();
    let file = root.join("mosaic-project.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    for version in ["9.0.0", "0.1.0-rc.1"] {
        value["mosaic_version"] = version.into();
        value["targets"] = serde_json::json!([]);
        let original = serde_json::to_vec(&value).unwrap();
        fs::write(&file, &original).unwrap();
        assert!(upgrade(&root).is_err());
        assert_eq!(original, fs::read(&file).unwrap());
    }
}

#[test]
fn invalid_creation_never_publishes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    assert!(create(&root, Some("  "), Template::Empty).is_err());
    assert!(!root.exists());
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(
        create(
            &checkout.join("invalid-new-project"),
            Some("Example"),
            Template::Empty
        )
        .is_err()
    );
    assert!(!checkout.join("invalid-new-project").exists());
}

#[test]
fn invalid_variant_prevents_upgrade() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    create(&root, None, Template::Empty).unwrap();
    let file = root.join("mosaic-project.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    value["mosaic_version"] = "0.1.0-rc.1".into();
    let original = serde_json::to_vec(&value).unwrap();
    fs::write(&file, &original).unwrap();
    fs::create_dir(root.join("variants")).unwrap();
    fs::write(root.join("variants/broken.json"), "{}").unwrap();
    assert!(upgrade(&root).is_err());
    assert_eq!(fs::read(file).unwrap(), original);
}

#[test]
fn upgrade_rejects_linked_variants() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    create(&root, None, Template::Empty).unwrap();
    let file = root.join("mosaic-project.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    value["mosaic_version"] = "0.1.0-rc.1".into();
    let original = serde_json::to_vec(&value).unwrap();
    fs::write(&file, &original).unwrap();
    symlink(temp.path().join("missing"), root.join("variants")).unwrap();
    assert!(upgrade(&root).is_err());
    assert_eq!(fs::read(file).unwrap(), original);
}

#[test]
fn upgrades_the_previous_published_release() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("example");
    create(&root, None, Template::HelloWorld).unwrap();
    let file = root.join("mosaic-project.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    value["mosaic_version"] = "0.7.0".into();
    fs::write(&file, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    upgrade_from(&root, "0.7.0").unwrap();
    value["mosaic_version"] = RELEASE.into();
    assert_eq!(
        value,
        serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap()
    );
    assert_eq!(open(&root, &Selection::default()).unwrap().bundles.len(), 1);
}
