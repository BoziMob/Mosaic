use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn setup_preserves_the_callers_environment_in_bash_and_zsh() {
    for shell in ["bash", "zsh"] {
        match Command::new(shell).arg("--version").output() {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && shell == "zsh" => {
                continue;
            }
            Err(error) => panic!("cannot run {shell}: {error}"),
        }

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("mosaic checkout");
        let template = root.join("yocto/layers/meta-mosaic-product/conf/templates/mosaic");
        fs::create_dir_all(&template).unwrap();
        for name in ["local.conf.sample", "bblayers.conf.sample"] {
            fs::write(template.join(name), "").unwrap();
        }
        let oe = root.join("yocto/sources/openembedded-core");
        fs::create_dir_all(&oe).unwrap();
        fs::write(
            oe.join("oe-init-build-env"),
            "mkdir -p \"$1\" && cd \"$1\"\n",
        )
        .unwrap();
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../setup-build-env"),
            root.join("setup-build-env"),
        )
        .unwrap();

        let output = Command::new(shell)
            .current_dir(temp.path())
            .env("TEST_ROOT", &root)
            .env_remove("MOSAIC_PREBUILT_CLI")
            .env_remove("BB_ENV_PASSTHROUGH_ADDITIONS")
            .args([
                "-c",
                r#"
git() { :; }
cargo() {
    test "$*" = "build --locked --manifest-path $TEST_ROOT/Cargo.toml --target-dir $TEST_ROOT/target -p mosaic-cli" || return 10
    test "$FAIL_CARGO" = no || return 11
    mkdir -p "$TEST_ROOT/target/debug" || return
    printf '%s\n' '#!/bin/sh' 'echo mosaic-cli 1.2.3' > "$TEST_ROOT/target/debug/mosaic" || return
    chmod +x "$TEST_ROOT/target/debug/mosaic"
}
FAIL_CARGO=yes
if source "$TEST_ROOT/setup-build-env"; then exit 12; fi
test ! -d "$TEST_ROOT/build" || exit 13
FAIL_CARGO=no
source "$TEST_ROOT/setup-build-env" || exit $?
source "$TEST_ROOT/setup-build-env" || exit $?
test "$MOSAIC_DISTRO_VERSION" = 1.2.3 || exit 19
test "$BB_ENV_PASSTHROUGH_ADDITIONS" = MOSAIC_DISTRO_VERSION || exit 20
printf '%s\n' "$MOSAIC_ROOT" "$PWD" "$(command -v mosaic)" "$PATH"
"#,
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{shell}: {:?}", output);
        let stdout = String::from_utf8(output.stdout).unwrap();
        let mut lines = stdout.lines();
        assert_eq!(lines.next().map(Path::new), Some(root.as_path()));
        assert_eq!(
            lines.next().map(Path::new),
            Some(root.join("build").as_path())
        );
        let bin = root.join("target/debug");
        assert_eq!(
            lines.next().map(Path::new),
            Some(bin.join("mosaic").as_path())
        );
        assert_eq!(
            lines
                .next()
                .unwrap()
                .split(':')
                .filter(|entry| Path::new(entry) == bin)
                .count(),
            1
        );

        let output = Command::new(shell)
            .current_dir(temp.path())
            .env("TEST_ROOT", &root)
            .args([
                "-c",
                r#"
git() { :; }
cargo() { exit 14; }
export MOSAIC_PREBUILT_CLI="$TEST_ROOT/prebuilt tools/mosaic"
if source "$TEST_ROOT/setup-build-env"; then exit 15; fi
prebuilt="$TEST_ROOT/prebuilt tools"
old="$TEST_ROOT/target/debug"
mkdir -p "$prebuilt" || exit 16
cp "$old/mosaic" "$prebuilt/mosaic" || exit 17
export PATH="$old:$prebuilt:$PATH"
source "$TEST_ROOT/setup-build-env" || exit $?
test "$(command -v mosaic)" = "$prebuilt/mosaic" || exit 18
saved_path=$PATH
source "$TEST_ROOT/setup-build-env" || exit $?
test "$PATH" = "$saved_path"
"#,
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{shell}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("docker compose build"),
            "{shell}: {output:?}"
        );
    }
}

mod independent {
    use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

    #[test]
    fn independent_setup_does_not_run_git() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let template = root.join("yocto/layers/meta-mosaic-product/conf/templates/mosaic");
        fs::create_dir_all(&template).unwrap();
        fs::write(template.join("local.conf.sample"), "").unwrap();
        fs::write(template.join("bblayers.conf.sample"), "").unwrap();
        let oe = root.join("yocto/sources/openembedded-core");
        fs::create_dir_all(&oe).unwrap();
        fs::write(
            oe.join("oe-init-build-env"),
            "test \"$1\" = \"$EXPECTED_BUILD\"\n",
        )
        .unwrap();
        fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../setup-build-env"),
            root.join("setup-build-env"),
        )
        .unwrap();
        let cli = root.join("mosaic");
        fs::write(&cli, "#!/bin/sh\necho mosaic-cli 1.2.3\n").unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
        let status = Command::new("bash")
            .args([
                "-c",
                "git() { return 99; }; source \"$1/setup-build-env\"",
                "--",
            ])
            .arg(root)
            .env("MOSAIC_INDEPENDENT", "1")
            .env("MOSAIC_BUILD_DIR", root.join("separate-build"))
            .env("EXPECTED_BUILD", root.join("separate-build"))
            .env("MOSAIC_PREBUILT_CLI", cli)
            .status()
            .unwrap();
        assert!(status.success());
    }
}
