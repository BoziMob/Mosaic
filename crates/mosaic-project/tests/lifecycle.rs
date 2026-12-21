use mosaic_project::{Selection, Template, create, open};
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
