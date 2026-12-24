use std::{fs, process::Command};

use serde_json::Value;

#[test]
fn generate_and_regenerate_validate_before_replacing() {
    let root = tempfile::tempdir().unwrap();
    let bundle = root.path().join("example");
    fs::create_dir_all(bundle.join("app")).unwrap();
    fs::write(bundle.join("LICENSE"), "SPDX-License-Identifier: MIT\n").unwrap();
    let cmake = bundle.join("app/CMakeLists.txt");
    fs::write(&cmake, "project(Example VERSION 1.2.3)\nadd_executable(first main.cpp)\nfind_package(Qt6 COMPONENTS Widgets)\n").unwrap();
    let run = |regenerate: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mosaic"));
        command
            .args(["manifest", "generate", "--bundle"])
            .arg(&bundle);
        if regenerate {
            command.arg("--regenerate");
        }
        command.output().unwrap()
    };
    assert!(run(false).status.success());
    let path = bundle.join("mosaic-app.json");
    let original = fs::read(&path).unwrap();
    assert!(!run(false).status.success());
    assert_eq!(fs::read(&path).unwrap(), original);
    fs::write(&cmake, "project(Example VERSION 1.2.3)\nadd_executable(second main.cpp)\nfind_package(Qt6 COMPONENTS Widgets)\n").unwrap();
    assert!(run(true).status.success());
    let updated: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(updated["app"]["executable"], "second");
    let saved = fs::read(&path).unwrap();
    fs::remove_file(bundle.join("LICENSE")).unwrap();
    assert!(!run(true).status.success());
    assert_eq!(fs::read(path).unwrap(), saved);
}
