use mosaic_project::{Profile, RELEASE, Selection, open};
use std::{fs, path::Path};
use tempfile::tempdir;

fn write(root: &Path, path: &str, content: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn project(root: &Path, release: &str) {
    write(
        root,
        "mosaic-project.json",
        &format!(
            r#"{{"schema_version":1,"name":"Example","version":"1.0.0","mosaic_version":"{release}","targets":["qemu"],"layers":[]}}"#
        ),
    );
}

#[test]
fn opens_and_selects_variant_targets() {
    let dir = tempdir().unwrap();
    project(dir.path(), RELEASE);
    write(
        dir.path(),
        "variants/field.json",
        r#"{"schema_version":1,"name":"Field"}"#,
    );
    let selection = Selection {
        variant: Some("field".into()),
        profile: Profile::Prod,
        targets: vec![],
    };
    let resolved = open(dir.path(), &selection).unwrap();
    assert_eq!(resolved.project.name, "Field");
    assert_eq!(resolved.targets, ["qemu"]);
    assert_eq!(resolved.profile, Profile::Prod);
}

#[test]
fn release_is_checked_before_invalid_fields() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "mosaic-project.json",
        r#"{"mosaic_version":"old","targets":false}"#,
    );
    assert!(
        open(dir.path(), &Selection::default())
            .unwrap_err()
            .to_string()
            .contains("old")
    );
}

#[test]
fn rejects_missing_layer_and_unknown_target() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "mosaic-project.json",
        &format!(
            r#"{{"schema_version":1,"name":"Example","version":"1","mosaic_version":"{RELEASE}","targets":["unknown"],"layers":[]}}"#
        ),
    );
    assert!(open(dir.path(), &Selection::default()).is_err());
    write(
        dir.path(),
        "mosaic-project.json",
        &format!(
            r#"{{"schema_version":1,"name":"Example","version":"1","mosaic_version":"{RELEASE}","targets":["qemu"],"layers":["../escape"]}}"#
        ),
    );
    assert!(open(dir.path(), &Selection::default()).is_err());
}

#[test]
fn profiles_filter_bundles_independently_of_targets() {
    let dir = tempdir().unwrap();
    project(dir.path(), RELEASE);
    write(dir.path(), "layers/meta-test/conf/layer.conf", "");
    write(dir.path(), "layers/meta-test/conf/machine/board.conf", "");
    write(
        dir.path(),
        "variants/board.json",
        r#"{"schema_version":1,"targets":["qemu","board"],"layers":["layers/meta-test"]}"#,
    );
    let template = include_str!("../templates/hello-world/mosaic-app.json");
    for (id, enabled, prod) in [
        ("one", true, true),
        ("two", true, false),
        ("three", false, true),
    ] {
        let mut manifest: serde_json::Value = serde_json::from_str(template).unwrap();
        manifest["id"] = id.into();
        manifest["enabled"] = enabled.into();
        manifest["include_in_prod"] = prod.into();
        write(
            dir.path(),
            &format!("apps/{id}/mosaic-app.json"),
            &manifest.to_string(),
        );
        write(dir.path(), &format!("apps/{id}/LICENSE"), "license");
        write(dir.path(), &format!("apps/{id}/app/CMakeLists.txt"), "");
    }
    let mut selection = Selection {
        variant: Some("board".into()),
        targets: vec!["board".into()],
        ..Selection::default()
    };
    assert_eq!(
        open(dir.path(), &selection).unwrap().bundles,
        ["one", "two"]
    );
    selection.profile = Profile::Prod;
    selection.targets = vec!["qemu".into()];
    let (resolved, manifests) =
        mosaic_project::open_with_manifests(dir.path(), &selection).unwrap();
    assert_eq!(resolved, open(dir.path(), &selection).unwrap());
    assert_eq!(resolved.bundles, ["one"]);
    assert_eq!(
        manifests
            .iter()
            .map(|manifest| manifest.id())
            .collect::<Vec<_>>(),
        ["one", "three", "two"]
    );
}

#[test]
fn variant_replaces_lists_and_cannot_change_release() {
    let dir = tempdir().unwrap();
    project(dir.path(), RELEASE);
    write(
        dir.path(),
        "variants/empty.json",
        r#"{"schema_version":1,"targets":[]}"#,
    );
    let selection = Selection {
        variant: Some("empty".into()),
        ..Selection::default()
    };
    assert!(open(dir.path(), &selection).is_err());
    write(
        dir.path(),
        "variants/empty.json",
        r#"{"schema_version":1,"mosaic_version":"other"}"#,
    );
    assert!(open(dir.path(), &selection).is_err());
    write(dir.path(), "variants/empty.json", r#"{"schema_version":2}"#);
    assert!(open(dir.path(), &selection).is_err());
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_outside_project() {
    use std::os::unix::fs::symlink;
    let dir = tempdir().unwrap();
    let outside = tempdir().unwrap();
    project(dir.path(), RELEASE);
    write(outside.path(), "conf/layer.conf", "");
    symlink(outside.path(), dir.path().join("layer")).unwrap();
    write(
        dir.path(),
        "mosaic-project.json",
        &format!(
            r#"{{"schema_version":1,"name":"Example","version":"1","mosaic_version":"{RELEASE}","targets":["qemu"],"layers":["layer"]}}"#
        ),
    );
    assert!(open(dir.path(), &Selection::default()).is_err());
}

#[test]
fn rejects_duplicate_keys_invalid_version_and_non_files() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "mosaic-project.json",
        &format!(
            r#"{{"schema_version":1,"name":"A","name":"B","version":"1","mosaic_version":"{RELEASE}","targets":["qemu"],"layers":[]}}"#
        ),
    );
    assert!(
        open(dir.path(), &Selection::default())
            .unwrap_err()
            .to_string()
            .contains("invalid JSON")
    );
    write(
        dir.path(),
        "mosaic-project.json",
        &format!(
            r#"{{"schema_version":1,"name":"A","version":"bad","mosaic_version":"{RELEASE}","targets":["qemu"],"layers":[]}}"#
        ),
    );
    assert!(
        open(dir.path(), &Selection::default())
            .unwrap_err()
            .to_string()
            .contains("version")
    );
    fs::remove_file(dir.path().join("mosaic-project.json")).unwrap();
    fs::create_dir(dir.path().join("mosaic-project.json")).unwrap();
    assert!(open(dir.path(), &Selection::default()).is_err());
}

#[test]
fn rejects_unknown_selected_bundles_and_targets() {
    let dir = tempdir().unwrap();
    project(dir.path(), RELEASE);
    let selection = Selection {
        targets: vec!["other".into()],
        ..Selection::default()
    };
    assert!(open(dir.path(), &selection).is_err());
    write(
        dir.path(),
        "variants/missing.json",
        r#"{"schema_version":1,"bundles":["missing"]}"#,
    );
    let selection = Selection {
        variant: Some("missing".into()),
        ..Selection::default()
    };
    assert!(open(dir.path(), &selection).is_err());
}

#[test]
fn builtin_targets_match_framework_multiconfigs() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../yocto/layers/meta-mosaic-product/conf/multiconfig");
    let mut targets: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter_map(|p| {
            let name = p
                .file_name()?
                .to_str()?
                .strip_suffix("-dev.conf")?
                .to_owned();
            dir.join(format!("{name}-prod.conf"))
                .is_file()
                .then_some(name)
        })
        .collect();
    targets.sort();
    let mut builtins = mosaic_project::BUILTIN_TARGETS.to_vec();
    builtins.sort();
    assert_eq!(targets, builtins);
}

#[test]
fn metadata_round_trips_and_absent_fields_are_omitted() {
    let dir = tempdir().unwrap();
    let data = serde_json::json!({
        "schema_version": 1, "name": "Kitchen", "version": "1.2.3-rc.1",
        "mosaic_version": RELEASE, "organization": "Example",
        "description": "A display", "author": "Developer", "license": "MIT",
        "targets": ["qemu"], "layers": []
    });
    write(dir.path(), "mosaic-project.json", &data.to_string());
    let resolved = open(dir.path(), &Selection::default()).unwrap().project;
    assert_eq!(serde_json::to_value(resolved).unwrap(), data);
    project(dir.path(), RELEASE);
    let project = open(dir.path(), &Selection::default()).unwrap().project;
    let serialized = serde_json::to_value(project).unwrap();
    for field in [
        "organization",
        "description",
        "author",
        "license",
        "bundles",
    ] {
        assert!(serialized.get(field).is_none());
    }
}

#[test]
fn variant_overrides_metadata_and_rejects_invalid_fields() {
    let dir = tempdir().unwrap();
    let data = serde_json::json!({
        "schema_version": 1, "name": "Base", "version": "1.0",
        "mosaic_version": RELEASE, "organization": "Example",
        "targets": ["qemu"], "layers": []
    });
    write(dir.path(), "mosaic-project.json", &data.to_string());
    let selection = Selection {
        variant: Some("field".into()),
        ..Selection::default()
    };
    write(
        dir.path(),
        "variants/field.json",
        r#"{"schema_version":1,"organization":null,"author":"Ada","version":"2.0"}"#,
    );
    let resolved = open(dir.path(), &selection).unwrap();
    assert_eq!(resolved.project.organization, None);
    assert_eq!(resolved.project.author.as_deref(), Some("Ada"));
    assert_eq!(resolved.project.version, "2.0");
    for variant in [
        r#"{"schema_version":1,"unknown":true}"#,
        r#"{"schema_version":1,"version":false}"#,
        r#"{"schema_version":1,"version":"bad"}"#,
        r#"{"schema_version":1,"mosaic_version":"0.1.0"}"#,
    ] {
        write(dir.path(), "variants/field.json", variant);
        assert!(open(dir.path(), &selection).is_err(), "{variant}");
    }
    let selection = Selection {
        variant: Some("../field".into()),
        ..Selection::default()
    };
    assert!(open(dir.path(), &selection).is_err());
}

#[cfg(unix)]
#[test]
fn rejects_dangling_apps_and_non_file_manifests() {
    use std::os::unix::fs::symlink;
    let dir = tempdir().unwrap();
    project(dir.path(), RELEASE);
    symlink(dir.path().join("missing"), dir.path().join("apps")).unwrap();
    assert!(open(dir.path(), &Selection::default()).is_err());
    fs::remove_file(dir.path().join("apps")).unwrap();
    fs::create_dir_all(dir.path().join("apps/test/mosaic-app.json")).unwrap();
    assert!(open(dir.path(), &Selection::default()).is_err());
}

#[test]
fn variant_lists_replace_and_targets_do_not_change_bundle_membership() {
    let dir = tempdir().unwrap();
    let data = serde_json::json!({
        "schema_version": 1, "name": "Base", "version": "1.0",
        "mosaic_version": RELEASE, "targets": ["qemu", "raspberrypi"],
        "layers": [], "bundles": ["one", "two"]
    });
    write(dir.path(), "mosaic-project.json", &data.to_string());
    let template = include_str!("../templates/hello-world/mosaic-app.json");
    for id in ["one", "two", "three"] {
        let mut manifest: serde_json::Value = serde_json::from_str(template).unwrap();
        manifest["id"] = id.into();
        write(
            dir.path(),
            &format!("apps/{id}/mosaic-app.json"),
            &manifest.to_string(),
        );
        write(dir.path(), &format!("apps/{id}/LICENSE"), "license");
        write(dir.path(), &format!("apps/{id}/app/CMakeLists.txt"), "");
    }
    let mut selection = Selection {
        targets: vec!["qemu".into()],
        ..Selection::default()
    };
    let qemu_bundles = open(dir.path(), &selection).unwrap().bundles;
    selection.targets = vec!["raspberrypi".into()];
    assert_eq!(qemu_bundles, ["one", "two"]);
    assert_eq!(open(dir.path(), &selection).unwrap().bundles, qemu_bundles);

    write(
        dir.path(),
        "variants/field.json",
        r#"{"schema_version":1,"targets":["qemu"],"bundles":["two"]}"#,
    );
    selection.variant = Some("field".into());
    selection.targets.clear();
    let field = open(dir.path(), &selection).unwrap();
    assert_eq!(field.targets, ["qemu"]);
    assert_eq!(field.bundles, ["two"]);

    write(
        dir.path(),
        "variants/field.json",
        r#"{"schema_version":1,"bundles":[]}"#,
    );
    assert!(open(dir.path(), &selection).unwrap().bundles.is_empty());
    write(
        dir.path(),
        "variants/field.json",
        r#"{"schema_version":1,"bundles":null}"#,
    );
    assert_eq!(
        open(dir.path(), &selection).unwrap().bundles,
        ["one", "three", "two"]
    );
}
