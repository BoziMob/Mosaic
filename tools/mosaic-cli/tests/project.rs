use std::path::Path;
use std::process::{Command, Output};

fn mosaic(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mosaic"))
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn new_validate_schema_and_clone() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for args in [
        vec![
            "project",
            "new",
            "example",
            "--name",
            "Kitchen",
            "--hello-world",
        ],
        vec![
            "project",
            "validate",
            "example",
            "--profile",
            "prod",
            "--target",
            "qemu",
        ],
    ] {
        let output = mosaic(&args, root);
        assert!(output.status.success(), "{output:?}");
        if args[1] == "validate" {
            let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(value["project"]["name"], "Kitchen");
        }
    }
    for schema in ["project", "variant", "manifest", "manifest-v2"] {
        let output = mosaic(&["schema", schema], root);
        assert!(output.status.success(), "{output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(value.is_object());
    }
    let git = |args: &[&str], dir: &Path| {
        let output = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    git(&["init", "-q", "example"], root);
    git(&["add", "."], &root.join("example"));
    git(
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "project",
        ],
        &root.join("example"),
    );
    git(&["clone", "-q", "example", "clone"], root);
    let output = mosaic(&["project", "validate", "clone"], root);
    assert!(output.status.success(), "{output:?}");
    assert!(!mosaic(&["project", "new", "clone"], root).status.success());
    assert!(
        !mosaic(&["project", "validate", "clone", "--profile", "bad"], root)
            .status
            .success()
    );
    assert!(
        !mosaic(
            &["project", "validate", "clone", "--target", "missing"],
            root
        )
        .status
        .success()
    );
}

#[test]
fn mismatch_requires_explicit_supported_upgrade() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    assert!(
        mosaic(&["project", "new", "example"], root)
            .status
            .success()
    );
    let file = root.join("example/mosaic-project.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    value["mosaic_version"] = "9.0.0".into();
    let bytes = serde_json::to_vec(&value).unwrap();
    std::fs::write(&file, &bytes).unwrap();
    assert!(
        !mosaic(&["project", "validate", "example"], root)
            .status
            .success()
    );
    assert!(
        !mosaic(&["project", "upgrade", "example"], root)
            .status
            .success()
    );
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    value["mosaic_version"] = "0.9999.0".into();
    let bytes = serde_json::to_vec(&value).unwrap();
    std::fs::write(&file, &bytes).unwrap();
    assert!(
        !mosaic(&["project", "upgrade", "example"], root)
            .status
            .success()
    );
    assert_eq!(std::fs::read(&file).unwrap(), bytes);

    value["mosaic_version"] = "0.1.0".into();
    std::fs::write(&file, serde_json::to_vec(&value).unwrap()).unwrap();
    let mismatch = mosaic(&["project", "validate", "example"], root);
    assert!(!mismatch.status.success());
    let diagnostic = String::from_utf8(mismatch.stderr).unwrap();
    assert!(diagnostic.contains("requires Mosaic 0.1.0. This installation is Mosaic"));
    assert!(diagnostic.contains("mosaic project upgrade"));
    assert!(
        mosaic(&["project", "upgrade", "example"], root)
            .status
            .success()
    );
    assert!(
        mosaic(&["project", "validate", "example"], root)
            .status
            .success()
    );
}
