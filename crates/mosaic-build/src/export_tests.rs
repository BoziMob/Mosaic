use super::*;
use std::fs;

fn write_stage(stage: &Stage, target: &str, contents: &str) {
    let dir = stage.path().join(target);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("image.wic"), contents).unwrap();
}

#[test]
fn publishes_selected_targets_without_touching_other_outputs() {
    let project = tempfile::tempdir().unwrap();
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "first");
    stage.publish(None, Profile::Dev, &["qemu".into()]).unwrap();
    let base = project
        .path()
        .join("build/artifacts/base/qemu/dev/image.wic");
    assert_eq!(fs::read_to_string(&base).unwrap(), "first");
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "variant");
    stage
        .publish(Some("base"), Profile::Dev, &["qemu".into()])
        .unwrap();
    assert_eq!(fs::read_to_string(base).unwrap(), "first");
    assert_eq!(
        fs::read_to_string(
            project
                .path()
                .join("build/artifacts/variants/base/qemu/dev/image.wic")
        )
        .unwrap(),
        "variant"
    );
}

#[test]
fn missing_target_preserves_all_previous_outputs() {
    let project = tempfile::tempdir().unwrap();
    let targets: Vec<String> = vec!["qemu".into(), "raspberrypi".into()];
    let stage = Stage::new(project.path()).unwrap();
    for target in &targets {
        write_stage(&stage, target, "old");
    }
    stage.publish(None, Profile::Prod, &targets).unwrap();
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "new");
    assert!(stage.publish(None, Profile::Prod, &targets).is_err());
    for target in targets {
        assert_eq!(
            fs::read_to_string(
                project
                    .path()
                    .join(format!("build/artifacts/base/{target}/prod/image.wic"))
            )
            .unwrap(),
            "old"
        );
    }
}

#[test]
fn failed_rename_restores_every_previous_target() {
    let project = tempfile::tempdir().unwrap();
    let targets: Vec<String> = vec!["qemu".into(), "raspberrypi".into()];
    let stage = Stage::new(project.path()).unwrap();
    for target in &targets {
        write_stage(&stage, target, "old");
    }
    stage.publish(None, Profile::Dev, &targets).unwrap();
    let stage = Stage::new(project.path()).unwrap();
    for target in &targets {
        write_stage(&stage, target, "new");
    }
    let mut calls = 0;
    let result = stage.publish_with(None, Profile::Dev, &targets, |from, to| {
        calls += 1;
        if calls == 4 {
            return Err(std::io::Error::other("injected publish failure"));
        }
        fs::rename(from, to)
    });
    assert!(result.is_err());
    for target in targets {
        assert_eq!(
            fs::read_to_string(
                project
                    .path()
                    .join(format!("build/artifacts/base/{target}/dev/image.wic"))
            )
            .unwrap(),
            "old"
        );
    }
}

#[test]
fn empty_files_cannot_replace_previous_output() {
    let project = tempfile::tempdir().unwrap();
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "old");
    stage.publish(None, Profile::Dev, &["qemu".into()]).unwrap();
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "");
    assert!(stage.publish(None, Profile::Dev, &["qemu".into()]).is_err());
    assert_eq!(
        fs::read_to_string(
            project
                .path()
                .join("build/artifacts/base/qemu/dev/image.wic")
        )
        .unwrap(),
        "old"
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_in_stage_and_destination() {
    use std::os::unix::fs::symlink;
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "image");
    symlink(outside.path(), stage.path().join("qemu/link")).unwrap();
    assert!(stage.publish(None, Profile::Dev, &["qemu".into()]).is_err());
    fs::remove_dir_all(project.path().join("build/artifacts/base")).ok();
    symlink(outside.path(), project.path().join("build/artifacts/base")).unwrap();
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "image");
    assert!(stage.publish(None, Profile::Dev, &["qemu".into()]).is_err());
    assert!(!outside.path().join("qemu").exists());
}
