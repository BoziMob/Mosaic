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
    stage
        .publish(None, Profile::Dev, &["qemu".into()], BuildKind::Image)
        .unwrap();
    let base = project
        .path()
        .join("build/artifacts/base/qemu/dev/image.wic");
    assert_eq!(fs::read_to_string(&base).unwrap(), "first");
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "variant");
    stage
        .publish(
            Some("base"),
            Profile::Dev,
            &["qemu".into()],
            BuildKind::Image,
        )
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
    stage
        .publish(None, Profile::Prod, &targets, BuildKind::Image)
        .unwrap();
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "new");
    assert!(
        stage
            .publish(None, Profile::Prod, &targets, BuildKind::Image)
            .is_err()
    );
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
    stage
        .publish(None, Profile::Dev, &targets, BuildKind::Image)
        .unwrap();
    let stage = Stage::new(project.path()).unwrap();
    for target in &targets {
        write_stage(&stage, target, "new");
    }
    let mut calls = 0;
    let result = stage.publish_with(
        None,
        Profile::Dev,
        &targets,
        BuildKind::Image,
        |from, to| {
            calls += 1;
            if calls == 4 {
                return Err(std::io::Error::other("injected publish failure"));
            }
            fs::rename(from, to)
        },
    );
    assert!(result.is_err());
    assert_eq!(crate::analysis::history(project.path()).unwrap().len(), 2);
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
    stage
        .publish(None, Profile::Dev, &["qemu".into()], BuildKind::Image)
        .unwrap();
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "");
    assert!(
        stage
            .publish(None, Profile::Dev, &["qemu".into()], BuildKind::Image)
            .is_err()
    );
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
    assert!(
        stage
            .publish(None, Profile::Dev, &["qemu".into()], BuildKind::Image)
            .is_err()
    );
    fs::remove_dir_all(project.path().join("build/artifacts/base")).ok();
    symlink(outside.path(), project.path().join("build/artifacts/base")).unwrap();
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "image");
    assert!(
        stage
            .publish(None, Profile::Dev, &["qemu".into()], BuildKind::Image)
            .is_err()
    );
    assert!(!outside.path().join("qemu").exists());
}

#[test]
fn sdk_and_image_are_independent_and_combined_requires_both() {
    let project = tempfile::tempdir().unwrap();
    let targets = ["qemu".into()];
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "old image");
    stage
        .publish(None, Profile::Dev, &targets, BuildKind::Image)
        .unwrap();
    let stage = Stage::new(project.path()).unwrap();
    fs::create_dir_all(stage.path().join("qemu/sdk")).unwrap();
    fs::write(stage.path().join("qemu/sdk/toolchain.sh"), "old sdk").unwrap();
    stage
        .publish(None, Profile::Dev, &targets, BuildKind::Sdk)
        .unwrap();
    let stage = Stage::new(project.path()).unwrap();
    fs::create_dir_all(stage.path().join("qemu/sdk")).unwrap();
    fs::write(stage.path().join("qemu/sdk/toolchain.sh"), "new sdk").unwrap();
    assert!(
        stage
            .publish(None, Profile::Dev, &targets, BuildKind::ImageAndSdk)
            .is_err()
    );
    let base = project.path().join("build/artifacts/base/qemu");
    assert_eq!(
        fs::read_to_string(base.join("dev/image.wic")).unwrap(),
        "old image"
    );
    assert_eq!(
        fs::read_to_string(base.join("dev-sdk/toolchain.sh")).unwrap(),
        "old sdk"
    );
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu", "new image");
    fs::create_dir_all(stage.path().join("qemu/sdk")).unwrap();
    fs::write(stage.path().join("qemu/sdk/toolchain.sh"), "new sdk").unwrap();
    stage
        .publish(None, Profile::Dev, &targets, BuildKind::ImageAndSdk)
        .unwrap();
    assert_eq!(
        fs::read_to_string(base.join("dev/image.wic")).unwrap(),
        "new image"
    );
    assert_eq!(
        fs::read_to_string(base.join("dev-sdk/toolchain.sh")).unwrap(),
        "new sdk"
    );
}

#[test]
fn image_history_retains_each_publication_and_skips_sdk() {
    let project = tempfile::tempdir().unwrap();
    for profile in [Profile::Dev, Profile::Prod, Profile::Dev] {
        let stage = Stage::new(project.path()).unwrap();
        let dir = stage.path().join("qemu");
        fs::create_dir(&dir).unwrap();
        let prefix = if profile == Profile::Dev {
            "mosaic-image-dev-qemu.rootfs"
        } else {
            "mosaic-image-prod-qemu.rootfs"
        };
        for (ext, data) in [
            ("wic.bz2", "abc"),
            ("wic", "abcdefgh"),
            ("manifest", "libfoo1 arm 1.2-r0\nbar all 2\n"),
        ] {
            fs::write(dir.join(format!("{prefix}.{ext}")), data).unwrap();
            fs::write(dir.join(format!("{prefix}-20261231093000.{ext}")), data).unwrap();
        }
        fs::write(dir.join("mosaic-packages.json"), format!(r#"{{"image":"{prefix}-20261231093000","packages":{{"libfoo1":{{"installed_bytes":1048576,"recipe":"foo","dependencies":"bar"}}}}}}"#)).unwrap();
        stage
            .publish(Some("board"), profile, &["qemu".into()], BuildKind::Image)
            .unwrap();
    }
    let stage = Stage::new(project.path()).unwrap();
    write_stage(&stage, "qemu/sdk", "installer");
    stage
        .publish(None, Profile::Dev, &["qemu".into()], BuildKind::Sdk)
        .unwrap();
    let reports = crate::analysis::history(project.path()).unwrap();
    assert_eq!(reports.len(), 3);
    let report = &reports[0];
    assert_eq!(report.variant.as_deref(), Some("board"));
    assert_eq!(report.images.len(), 2);
    assert_eq!(report.images["wic.bz2"], 3);
    assert_eq!(report.images["wic"], 8);
    let packages = report.packages.as_ref().unwrap();
    assert_eq!(packages.len(), 2);
    assert_eq!(packages["libfoo1"].details.installed_bytes, Some(1048576));
    assert_eq!(
        packages["libfoo1"].details.dependencies.as_deref(),
        Some("bar")
    );
    assert_eq!(packages["bar"].details.installed_bytes, None);
}
