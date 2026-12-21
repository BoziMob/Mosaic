use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

#[test]
fn build_generates_layer_and_forwards_requested_pi_profiles() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("apps")).unwrap();
    fs::create_dir(root.join("build")).unwrap();
    let bitbake = root.join("bitbake");
    fs::write(
        &bitbake,
        r#"#!/bin/sh
test -f generated/meta-mosaic-apps/conf/layer.conf || exit 42
printf '%s\n' "$MOSAIC_RPI_CONFIGS" "$BB_ENV_PASSTHROUGH_ADDITIONS" "$@"
exit 12
"#,
    )
    .unwrap();
    fs::set_permissions(&bitbake, fs::Permissions::from_mode(0o755)).unwrap();
    let args = [
        "--",
        "--help",
        "--dry-run",
        "mc:raspberrypi4-64-dev:mosaic-image",
        "mc:qemu-prod:mosaic-image",
        "mc:raspberrypi4-64-dev:shell",
        "mc:raspberrypi-cm5-io-board-prod:mosaic-image",
        "--postread",
        "path with spaces",
    ];
    let output = Command::new(env!("CARGO_BIN_EXE_mosaic"))
        .env("MOSAIC_ROOT", root)
        .env("PATH", root)
        .env("BB_ENV_PASSTHROUGH_ADDITIONS", "EXISTING")
        .arg("build")
        .args(args)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(12), "{:?}", output);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    assert_eq!(
        lines.next(),
        Some("raspberrypi4-64-dev raspberrypi-cm5-io-board-prod")
    );
    assert_eq!(lines.next(), Some("EXISTING MOSAIC_RPI_CONFIGS"));
    assert!(lines.eq(args));
}

#[test]
fn invalid_bundle_leaves_previous_layer_and_never_starts_bitbake() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let bundle = root.join("apps/broken");
    let layer = root.join("build/generated/meta-mosaic-apps/conf");
    fs::create_dir_all(&bundle).unwrap();
    fs::write(bundle.join("mosaic-app.json"), "{}").unwrap();
    fs::create_dir_all(&layer).unwrap();
    let config = layer.join("layer.conf");
    fs::write(&config, "previous layer\n").unwrap();
    let bitbake = root.join("bitbake");
    fs::write(&bitbake, "#!/bin/sh\n> bitbake-ran\n").unwrap();
    fs::set_permissions(&bitbake, fs::Permissions::from_mode(0o755)).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_mosaic"))
        .env("MOSAIC_ROOT", root)
        .env("PATH", root)
        .arg("build")
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("apps/broken/mosaic-app.json"));
    assert_eq!(fs::read_to_string(config).unwrap(), "previous layer\n");
    assert!(!root.join("build/bitbake-ran").exists());
}

#[test]
fn raspberry_pi_profiles_cover_initialized_bsp() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let machines = root.join("yocto/sources/meta-raspberrypi/conf/machine");
    if !machines.is_dir() {
        return;
    }
    let configs = root.join("yocto/layers/meta-mosaic-product/conf/multiconfig");
    let mut expected = Vec::new();
    for path in raspberry_pi_configs(&machines) {
        let machine = path.file_stem().unwrap().to_str().unwrap();
        for profile in ["dev", "prod"] {
            let config = configs.join(format!("{machine}-{profile}.conf"));
            let content = fs::read_to_string(&config).unwrap();
            assert!(content.contains(&format!("MACHINE = \"{machine}\"")));
            assert!(content.contains(&format!("MOSAIC_BUILD_PROFILE = \"{profile}\"")));
            assert!(content.contains("require conf/multiconfig/rpi.inc"));
            expected.push(config);
        }
    }
    expected.sort();
    assert_eq!(expected, raspberry_pi_configs(&configs));
}

fn raspberry_pi_configs(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("raspberrypi")
                && path
                    .extension()
                    .is_some_and(|extension| extension == "conf")
        })
        .collect();
    paths.sort();
    paths
}
