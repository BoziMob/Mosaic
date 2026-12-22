use std::fs;
use std::process::Command;

#[test]
fn validate_and_generate_use_the_checkout_from_outside_it() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("checkout");
    let bundle = root.join("apps/broken");
    let output = temp.path().join("layer");
    fs::create_dir_all(&bundle).unwrap();
    let mut mosaic = Command::new(env!("CARGO_BIN_EXE_mosaic"));
    mosaic.current_dir(temp.path()).env("MOSAIC_ROOT", &root);
    assert!(mosaic.arg("validate").status().unwrap().success());

    let manifest = bundle.join("mosaic-app.json");
    fs::write(&manifest, "{}").unwrap();
    let response = Command::new(env!("CARGO_BIN_EXE_mosaic"))
        .current_dir(temp.path())
        .env("MOSAIC_ROOT", &root)
        .args(["layer", "generate", "--output"])
        .arg(&output)
        .output()
        .unwrap();
    assert!(!response.status.success());
    let error = String::from_utf8(response.stderr).unwrap();
    assert!(error.contains("apps/broken/mosaic-app.json"), "{error}");
    assert!(!output.exists());

    fs::remove_file(&manifest).unwrap();
    assert!(
        Command::new(env!("CARGO_BIN_EXE_mosaic"))
            .current_dir(temp.path())
            .env("MOSAIC_ROOT", &root)
            .args(["layer", "generate", "--output"])
            .arg(&output)
            .status()
            .unwrap()
            .success()
    );
    assert!(output.join("conf/layer.conf").is_file());
}

#[test]
fn missing_default_apps_are_empty_but_explicit_paths_must_exist() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("checkout");
    fs::create_dir(&root).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_mosaic"))
            .env("MOSAIC_ROOT", &root)
            .args(args)
            .output()
            .unwrap()
    };
    assert!(run(&["validate"]).status.success());
    let layer = temp.path().join("layer");
    let generated = run(&["layer", "generate", "--output", layer.to_str().unwrap()]);
    assert!(generated.status.success(), "{generated:?}");
    assert!(layer.join("conf/layer.conf").is_file());
    let missing = root.join("missing");
    let response = run(&["validate", "--apps-dir", missing.to_str().unwrap()]);
    assert!(!response.status.success());
    assert!(String::from_utf8_lossy(&response.stderr).contains("missing"));
    let explicit = run(&[
        "layer",
        "generate",
        "--apps-dir",
        missing.to_str().unwrap(),
        "--output",
        temp.path().join("missing-layer").to_str().unwrap(),
    ]);
    assert!(!explicit.status.success());
    assert!(!temp.path().join("missing-layer").exists());
}
