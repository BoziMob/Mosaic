use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

#[test]
fn independent_build_simulates_bitbake() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let framework = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let cli = env!("CARGO_BIN_EXE_mosaic");
    let project = root.join("project");
    assert!(
        Command::new(cli)
            .args(["project", "new"])
            .arg(&project)
            .arg("--hello-world")
            .status()
            .unwrap()
            .success()
    );
    let config = project.join("mosaic-project.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    data["targets"] = serde_json::json!(["qemu", "stm32mp135f-dk"]);
    fs::write(&config, serde_json::to_vec(&data).unwrap()).unwrap();
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let bitbake = bin.join("bitbake");
    fs::write(
        &bitbake,
        r#"#!/bin/sh
printf 'invocation\n' >> "$MOSAIC_BUILD_DIR/invocations"
printf '%s\n' "$@" >> "$MOSAIC_BUILD_DIR/calls"
[ "${FAIL_BUILD:-}" != 1 ] || exit 1
for arg in "$@"; do
    case "$arg" in
        *:do_populate_sdk)
            config=${arg#mc:}
            config=${config%:mosaic-image:do_populate_sdk}
            dir="tmp-$config/deploy/sdk"
            mkdir -p "$dir"
            printf sdk > "$dir/toolchain.sh"
            continue
            ;;
    esac
    config=${arg#mc:}
    config=${config%:mosaic-image}
    dir="tmp-$config/deploy/images/test-machine"
    mkdir -p "$dir"
    printf image > "$dir/mosaic-image-dev-test-machine.wic"
done
"#,
    )
    .unwrap();
    fs::set_permissions(&bitbake, fs::Permissions::from_mode(0o755)).unwrap();
    let build = root.join("build");
    let export = root.join("export");
    let path = std::env::join_paths(
        std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let invoke = |project: &Path, fail: bool, variant: bool, kind: &str| {
        let mut command = Command::new(cli);
        command.args([
            "project",
            "build-internal",
            "--profile",
            "dev",
            "--kind",
            kind,
        ]);
        if kind == "both" {
            command.args([
                "--sstate-mirror",
                "https://cache.example.com/sstate",
                "--sstate-mirror",
                "file:///mirrors/sstate/PATH",
                "--source-mirror",
                "https://cache.example.com/sources/",
                "--source-mirror",
                "file:///mirrors/sources",
                "--hash-server-upstream",
                "wss://cache.example.com/hash",
            ]);
        }
        if variant {
            command.args(["--variant", "minimal"]);
        }
        command
            .env("MOSAIC_INDEPENDENT", "1")
            .env("MOSAIC_ROOT", &framework)
            .env("MOSAIC_PROJECT_DIR", project)
            .env("MOSAIC_BUILD_DIR", &build)
            .env("MOSAIC_EXPORT_DIR", &export)
            .env("PATH", &path)
            .env("FAIL_BUILD", if fail { "1" } else { "0" })
            .output()
            .unwrap()
    };
    let result = invoke(&project, false, false, "image");
    assert!(result.status.success(), "{:?}", result);
    assert_eq!(
        fs::read_to_string(build.join("calls")).unwrap(),
        "mc:qemu-dev:mosaic-image\nmc:stm32mp135f-dk-dev:mosaic-image\n"
    );
    assert_eq!(
        fs::read_to_string(build.join("invocations")).unwrap(),
        "invocation\n"
    );
    for target in ["qemu", "stm32mp135f-dk"] {
        assert_eq!(
            fs::read(
                export
                    .join(target)
                    .join("mosaic-image-dev-test-machine.wic")
            )
            .unwrap(),
            b"image"
        );
    }
    let combined = invoke(&project, false, false, "both");
    assert!(combined.status.success(), "{combined:?}");
    let local_conf = build.join("conf/local.conf");
    let local = fs::read_to_string(&local_conf).unwrap();
    assert!(local.contains("SSTATE_MIRRORS:append = \" file://.* https://cache.example.com/sstate/PATH;downloadfilename=PATH"));
    assert!(local.contains("file://.* file:///mirrors/sstate/PATH"));
    assert!(
        local.contains("PREMIRRORS:prepend = \" svn://.*/.* https://cache.example.com/sources/")
    );
    assert!(local.contains("git://.*/.* file:///mirrors/sources/"));
    assert!(local.contains("BB_HASHSERVE_UPSTREAM = \"wss://cache.example.com/hash\""));
    let calls = fs::read_to_string(build.join("calls")).unwrap();
    assert!(calls.ends_with("mc:qemu-dev:mosaic-image\nmc:qemu-dev:mosaic-image:do_populate_sdk\nmc:stm32mp135f-dk-dev:mosaic-image\nmc:stm32mp135f-dk-dev:mosaic-image:do_populate_sdk\n"));
    for target in ["qemu", "stm32mp135f-dk"] {
        assert_eq!(
            fs::read(export.join(target).join("sdk/toolchain.sh")).unwrap(),
            b"sdk"
        );
    }
    let recipe = build.join("generated/meta-mosaic-apps/recipes-apps/mosaic-app-hello-application/mosaic-app-hello-application_0.1.0.bb");
    assert!(recipe.is_file());
    fs::create_dir(project.join("variants")).unwrap();
    fs::write(
        project.join("variants/minimal.json"),
        r#"{"schema_version":1,"bundles":[]}"#,
    )
    .unwrap();
    assert!(invoke(&project, false, true, "image").status.success());
    let local = fs::read_to_string(local_conf).unwrap();
    assert!(!local.contains("cache.example.com"));
    assert!(!local.contains("file:///mirrors/"));
    assert!(!recipe.exists());
    assert!(!invoke(&project, true, false, "image").status.success());
    let empty = root.join("empty");
    assert!(
        Command::new(cli)
            .args(["project", "new"])
            .arg(&empty)
            .status()
            .unwrap()
            .success()
    );
    let result = invoke(&empty, false, false, "image");
    assert!(result.status.success(), "{:?}", result);
}
