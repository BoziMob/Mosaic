use std::{fs, os::unix::fs::symlink, path::PathBuf};

#[test]
fn config_selects_profiles_and_custom_machines() {
    let framework = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    let build = temp.path().join("build");
    fs::create_dir_all(project.join("layers/meta-board/conf/machine")).unwrap();
    fs::write(
        project.join("layers/meta-board/conf/machine/board.conf"),
        "",
    )
    .unwrap();
    let configs = mosaic_yocto::configure(
        &framework,
        &project,
        &build,
        &["layers/meta-board".into()],
        &["qemu".into(), "board".into()],
        mosaic_yocto::BuildConfiguration {
            profile: "prod",
            jobs: Some(3),
            mirrors: &Default::default(),
        },
    )
    .unwrap();
    assert_eq!(configs, ["qemu-prod", "board-prod"]);
    let local = fs::read_to_string(build.join("conf/local.conf")).unwrap();
    assert!(local.contains("BBMULTICONFIG = \"qemu-prod board-prod\""));
    assert!(local.contains("BB_NUMBER_THREADS = \"3\""));
    assert!(local.contains("BB_DISKMON_DIRS"));
    let custom = fs::read_to_string(build.join("conf/multiconfig/board-prod.conf")).unwrap();
    assert!(custom.contains("MACHINE = \"board\""));
    assert!(
        fs::read_to_string(build.join("conf/bblayers.conf"))
            .unwrap()
            .contains("layers/meta-board")
    );
}

#[test]
fn staging_requires_an_image_and_rejects_escaping_links() {
    let temp = tempfile::tempdir().unwrap();
    let deploy = temp.path().join("deploy");
    let machine = deploy.join("qemuarm64");
    let output = temp.path().join("out");
    fs::create_dir_all(&machine).unwrap();
    fs::write(machine.join("mosaic-image-dev-qemu.wic.bmap"), "map").unwrap();
    fs::write(
        machine.join("mosaic-image-dev-qemu.ext4.manifest"),
        "manifest",
    )
    .unwrap();
    fs::write(machine.join("mosaic-image-dev-qemu.wic.sha256"), "checksum").unwrap();
    assert!(mosaic_yocto::stage_images(&deploy, &output, "dev").is_err());
    fs::write(machine.join("mosaic-image-dev-qemu.wic"), "image").unwrap();
    fs::write(temp.path().join("outside"), "private").unwrap();
    symlink(temp.path().join("outside"), machine.join("escape")).unwrap();
    assert!(mosaic_yocto::stage_images(&deploy, &output, "dev").is_err());
    fs::remove_file(machine.join("escape")).unwrap();
    symlink("mosaic-image-dev-qemu.wic", machine.join("alias")).unwrap();
    let versioned = "mosaic-image-dev-qemuarm64.rootfs-20261231090000.spdx.json";
    let stable = "mosaic-image-dev-qemuarm64.rootfs.spdx.json";
    fs::write(machine.join(versioned), "SPDX document").unwrap();
    symlink(versioned, machine.join(stable)).unwrap();
    mosaic_yocto::stage_images(&deploy, &output, "dev").unwrap();
    assert!(
        fs::symlink_metadata(output.join("alias"))
            .unwrap()
            .is_file()
    );
    assert!(fs::symlink_metadata(output.join(stable)).unwrap().is_file());
    assert_eq!(
        fs::read_to_string(output.join(stable)).unwrap(),
        "SPDX document"
    );
    fs::create_dir(deploy.join("other-machine")).unwrap();
    assert!(mosaic_yocto::stage_images(&deploy, &output, "dev").is_err());
}

#[test]
fn sdk_staging_requires_an_installer_and_rejects_escaping_links() {
    let temp = tempfile::tempdir().unwrap();
    let deploy = temp.path().join("sdk");
    let output = temp.path().join("out");
    fs::create_dir(&deploy).unwrap();
    fs::write(deploy.join("toolchain.manifest"), "manifest").unwrap();
    assert!(mosaic_yocto::stage_sdk(&deploy, &output).is_err());
    fs::write(deploy.join("toolchain.sh"), "installer").unwrap();
    fs::write(temp.path().join("outside"), "private").unwrap();
    symlink(temp.path().join("outside"), deploy.join("escape")).unwrap();
    assert!(mosaic_yocto::stage_sdk(&deploy, &output).is_err());
    fs::remove_file(deploy.join("escape")).unwrap();
    mosaic_yocto::stage_sdk(&deploy, &output).unwrap();
    assert_eq!(
        fs::read_to_string(output.join("toolchain.sh")).unwrap(),
        "installer"
    );
}
