mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Result, ensure};
use common::{fixture, write};
use mosaic_yocto::generate_layers;
use serde_json::json;

fn run(command: &mut Command) -> Result<String> {
    let output = command.output()?;
    ensure!(
        output.status.success(),
        "{command:?}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn cmake_install(
    source: &Path,
    build: &Path,
    stage: &Path,
    prefix: &str,
    flags: &str,
) -> Result<()> {
    run(Command::new("cmake")
        .arg("-S")
        .arg(source)
        .arg("-B")
        .arg(build)
        .arg(format!("-DCMAKE_INSTALL_PREFIX={prefix}"))
        .arg("-DCMAKE_INSTALL_BINDIR=bin")
        .args(flags.split_whitespace()))?;
    run(Command::new("cmake").arg("--build").arg(build))?;
    run(Command::new("cmake")
        .arg("--install")
        .arg(build)
        .env("DESTDIR", stage))?;
    Ok(())
}

fn worker_recipe(
    root: &Path,
    manifest: mosaic_manifest::Manifest,
    clients: &Path,
) -> Result<String> {
    let layer = root.join("layer");
    generate_layers(&[manifest], &layer, clients)?;
    Ok(fs::read_to_string(layer.join(
        "recipes-services/mosaic-service-example-worker/mosaic-service-example-worker_1.2.3.bb",
    ))?)
}

fn unpack_sources(recipe: &str, unpack: &Path) -> Result<PathBuf> {
    let search = recipe
        .lines()
        .find_map(|line| line.strip_prefix("FILESEXTRAPATHS:prepend := \""))
        .unwrap()
        .trim_end_matches(":\"");
    let uris = recipe
        .lines()
        .find_map(|line| line.strip_prefix("SRC_URI = \""))
        .unwrap()
        .trim_end_matches('"');
    for uri in uris.split_whitespace() {
        let mut parts = uri.strip_prefix("file://").unwrap().split(';');
        let name = parts.next().unwrap();
        let subdir = parts
            .find_map(|part| part.strip_prefix("subdir="))
            .unwrap_or("");
        let source = search
            .split(':')
            .map(|path| Path::new(path).join(name))
            .find(|path| path.is_dir())
            .unwrap();
        let destination = unpack.join(subdir).join(name);
        fs::create_dir_all(destination.parent().unwrap())?;
        run(Command::new("cp").arg("-R").arg(source).arg(destination))?;
    }

    let source = recipe
        .lines()
        .find_map(|line| line.strip_prefix("S = \""))
        .unwrap()
        .trim_end_matches('"')
        .replace("${UNPACKDIR}", unpack.to_str().unwrap());
    Ok(source.into())
}

fn cargo_build(source: &Path, target: &Path) -> Result<()> {
    run(Command::new(env!("CARGO"))
        .args(["build", "--frozen", "--offline", "--manifest-path"])
        .arg(source.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(target))?;
    Ok(())
}

fn stage_units(recipe: &str, unpack: &Path, stage: &Path) -> Result<()> {
    let body = recipe
        .split_once("do_install:append() {\n")
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0
        .replace("${UNPACKDIR}", unpack.to_str().unwrap())
        .replace("${D}", stage.to_str().unwrap())
        .replace("${systemd_system_unitdir}", "/usr/lib/systemd/system");
    run(Command::new("sh").args(["-eu", "-c", &body]))?;
    Ok(())
}

#[test]
#[ignore = "requires CMake, a native C compiler and Python 3"]
fn cmake_application_installs_executable_and_metadata() -> Result<()> {
    let root = tempfile::tempdir()?;
    let bundle = root.path().join("bundle");
    let name = "æøå \"quoted\" ${PN} \\ e 😀";
    let arguments = json!([
        "",
        " two words ",
        "日本語 😀",
        "'quoted'",
        "\\path",
        "${bindir}",
        "a\n\r\t\u{7f}",
        "\\u0024"
    ]);
    let manifest = fixture(&bundle, |data| {
        data["name"] = json!(name);
        data["app"]["arguments"] = arguments.clone();
    })?;
    write(
        &bundle,
        "app/CMakeLists.txt",
        r#"cmake_minimum_required(VERSION 3.16)
project(test LANGUAGES C)
include(GNUInstallDirs)
add_executable(internal main.c)
target_compile_definitions(internal PRIVATE MOSAIC_APP_ID="${MOSAIC_APP_ID}")
set_target_properties(internal PROPERTIES OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
install(TARGETS internal RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
"#,
    )?;
    write(
        &bundle,
        "app/main.c",
        "#include <stdio.h>\nint main(void) { puts(MOSAIC_APP_ID); }\n",
    )?;
    let layer = root.path().join("layer");
    generate_layers(&[manifest], &layer, Path::new("/shell/rust"))?;
    let recipe = fs::read_to_string(
        layer.join("recipes-apps/mosaic-app-example/mosaic-app-example_1.2.3.bb"),
    )?;
    let flags = recipe
        .lines()
        .find_map(|line| line.strip_prefix("EXTRA_OECMAKE += \""))
        .unwrap()
        .trim_end_matches('"');
    let build = root.path().join("build");
    let stage = root.path().join("stage");
    let exe = stage.join("opt/bin/visible-app");
    let metadata = stage.join("opt/share/mosaic/apps/example/info.json");
    let function = recipe
        .split_once("python mosaic_install_app_metadata() {\n")
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0;
    assert!(!function.contains("${"));
    // Pass the generated function as an argument to preserve its escapes.
    let harness = r#"import sys, textwrap
from types import SimpleNamespace
d = SimpleNamespace(getVar={"D": sys.argv[1], "bindir": "/opt/bin", "datadir": "/opt/share"}.__getitem__)
def fatal(message):
    raise RuntimeError(message)
bb = SimpleNamespace(fatal=fatal)
exec(textwrap.dedent(sys.argv[2]))
"#;
    let invoke = || {
        let mut cmd = Command::new("python3");
        cmd.arg("-c").arg(harness).arg(&stage).arg(function);
        cmd
    };
    let missing = invoke().output()?;
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("MOSAIC_APP_EXECUTABLE"));
    assert!(!metadata.exists());

    cmake_install(&bundle.join("app"), &build, &stage, "/opt", flags)?;
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o644))?;
    let non_executable = invoke().output()?;
    assert!(!non_executable.status.success());
    assert!(String::from_utf8_lossy(&non_executable.stderr).contains("MOSAIC_APP_EXECUTABLE"));
    assert!(!metadata.exists());
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755))?;
    assert_eq!(run(&mut Command::new(&exe))?, "example\n");
    run(&mut invoke())?;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(metadata)?)?,
        json!({
            "id": "example", "name": {"en": name}, "version": "1.2.3",
            "applications": [{
                "id": "example", "code": "/opt/bin/visible-app", "runtime": "native",
                "runtimeParameters": {"arguments": arguments}, "supportsApplicationInterface": false
            }]
        })
    );
    Ok(())
}

#[test]
#[ignore = "requires an offline Cargo build and POSIX shell tools"]
fn notification_service_builds_offline_and_installs_units() -> Result<()> {
    let root = tempfile::tempdir()?;
    let bundle = root.path().join("bundle");
    write(
        &bundle,
        "service/Cargo.toml",
        r#"[package]
name = "worker"
version = "1.0.0"
edition = "2024"
[dependencies]
mosaic-notifications = { path = "../../../shell/rust/mosaic-notifications" }
"#,
    )?;
    write(
        &bundle,
        "service/Cargo.lock",
        r#"version = 4
[[package]]
name = "mosaic-notifications"
version = "0.1.0"
[[package]]
name = "worker"
version = "1.0.0"
dependencies = ["mosaic-notifications"]
"#,
    )?;
    write(
        &bundle,
        "service/src/main.rs",
        "fn main() { println!(\"{}\", mosaic_notifications::name()); }",
    )?;
    let unit = "[Service]\nExecStart=/usr/bin/worker\n";
    write(&bundle, "worker.service", unit)?;
    write(&bundle, "worker.timer", "[Timer]\nOnBootSec=1min\n")?;
    let clients = root.path().join("clients");
    write(
        &clients,
        "mosaic-notifications/Cargo.toml",
        "[package]\nname = \"mosaic-notifications\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )?;
    write(
        &clients,
        "mosaic-notifications/src/lib.rs",
        "pub fn name() -> &'static str { \"shared client\" }",
    )?;
    let manifest = fixture(&bundle, |data| {
        data["services"] = json!([{
            "id": "worker", "source_dir": "service", "unit": ["worker.timer", "worker.service"],
            "start": "boot", "notifications": true, "build_dependencies": ["zlib", "openssl", "zlib"]
        }])
    })?;

    let recipe = worker_recipe(root.path(), manifest, &clients)?;
    assert!(recipe.contains("inherit cargo pkgconfig systemd useradd"));
    assert!(recipe.contains("DEPENDS += \"openssl zlib\""));
    assert!(recipe.contains("RDEPENDS:${PN} += \"shell\""));
    assert!(recipe.contains("SYSTEMD_SERVICE:${PN} = \"worker.service worker.timer\""));
    let unpack = root.path().join("unpack");
    let source = unpack_sources(&recipe, &unpack)?;
    let target = root.path().join("target");
    cargo_build(&source, &target)?;
    assert_eq!(
        run(&mut Command::new(target.join("debug/worker")))?,
        "shared client\n"
    );

    let stage = root.path().join("stage");
    stage_units(&recipe, &unpack, &stage)?;
    let units = stage.join("usr/lib/systemd/system");
    assert_eq!(fs::read_to_string(units.join("worker.service"))?, unit);
    let dropin = units.join("worker.service.d/mosaic-notifications.conf");
    let account = recipe
        .lines()
        .find(|line| line.starts_with("USERADD_PARAM:"))
        .unwrap()
        .trim_end_matches('"')
        .split_whitespace()
        .last()
        .unwrap();
    assert!(account.starts_with("mosaic-notify-"));
    assert_eq!(
        fs::read_to_string(&dropin)?,
        format!("[Service]\nUser={account}\n")
    );
    assert_eq!(fs::metadata(dropin)?.permissions().mode() & 0o777, 0o644);
    assert!(!units.join("worker.timer.d").exists());
    Ok(())
}

const WORKER_UNIT: &str = "[Service]\nExecStart=/usr/bin/worker\n";

fn worker_manifest(bundle: &Path) -> Result<mosaic_manifest::Manifest> {
    write(bundle, "worker.service", WORKER_UNIT)?;
    fixture(bundle, |data| {
        data["services"] = json!([{
            "id": "worker", "source_dir": "service", "unit": "worker.service", "start": "boot"
        }])
    })
}

fn assert_worker_installed(stage: &Path, expected: &str) -> Result<()> {
    let unit = stage.join("usr/lib/systemd/system/worker.service");
    assert_eq!(fs::read_to_string(&unit)?, WORKER_UNIT);
    assert_eq!(fs::metadata(unit)?.permissions().mode() & 0o777, 0o644);
    assert_eq!(
        run(&mut Command::new(stage.join("usr/bin/worker")))?,
        expected
    );
    Ok(())
}

#[test]
#[ignore = "requires CMake, a native C compiler and POSIX shell tools"]
fn cmake_service_installs_executable_and_unit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let bundle = root.path().join("bundle");
    write(
        &bundle,
        "service/CMakeLists.txt",
        r#"cmake_minimum_required(VERSION 3.16)
project(worker LANGUAGES C)
include(GNUInstallDirs)
add_executable(worker main.c)
install(TARGETS worker RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
"#,
    )?;
    write(
        &bundle,
        "service/main.c",
        "#include <stdio.h>\nint main(void) { puts(\"native service\"); }\n",
    )?;
    let recipe = worker_recipe(
        root.path(),
        worker_manifest(&bundle)?,
        Path::new("/shell/rust"),
    )?;
    assert!(recipe.contains("inherit cmake pkgconfig systemd"));
    let unpack = root.path().join("unpack");
    let source = unpack_sources(&recipe, &unpack)?;
    let stage = root.path().join("stage");
    cmake_install(&source, &root.path().join("build"), &stage, "/usr", "")?;
    stage_units(&recipe, &unpack, &stage)?;
    assert_worker_installed(&stage, "native service\n")
}

#[test]
#[ignore = "requires an offline Cargo build and POSIX shell tools"]
fn cargo_workspace_builds_with_bundled_dependency_and_installs_unit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let bundle = root.path().join("bundle");
    write(
        &bundle,
        "service/Cargo.toml",
        r#"[workspace]
members = ["worker", "helper"]
resolver = "3"
"#,
    )?;
    write(
        &bundle,
        "service/worker/Cargo.toml",
        r#"[package]
name = "worker"
version = "1.0.0"
edition = "2024"
[dependencies]
helper = { path = "../helper" }
"#,
    )?;
    write(
        &bundle,
        "service/worker/src/main.rs",
        "fn main() { println!(\"{}\", helper::message()); }",
    )?;
    write(
        &bundle,
        "service/helper/Cargo.toml",
        r#"[package]
name = "helper"
version = "1.0.0"
edition = "2024"
"#,
    )?;
    write(
        &bundle,
        "service/helper/src/lib.rs",
        "pub fn message() -> &'static str { \"bundled helper\" }",
    )?;
    let lock = write(
        &bundle,
        "service/Cargo.lock",
        r#"version = 4

[[package]]
name = "helper"
version = "1.0.0"

[[package]]
name = "worker"
version = "1.0.0"
dependencies = [
 "helper",
]
"#,
    )?;
    let original = fs::read(&lock)?;
    let recipe = worker_recipe(
        root.path(),
        worker_manifest(&bundle)?,
        Path::new("/shell/rust"),
    )?;
    assert!(recipe.contains("inherit cargo pkgconfig systemd"));
    assert!(!recipe.contains("crate://"));
    let unpack = root.path().join("unpack");
    let source = unpack_sources(&recipe, &unpack)?;
    let target = root.path().join("target");
    cargo_build(&source, &target)?;
    assert_eq!(fs::read(source.join("Cargo.lock"))?, original);
    let stage = root.path().join("stage");
    fs::create_dir_all(stage.join("usr/bin"))?;
    fs::copy(target.join("debug/worker"), stage.join("usr/bin/worker"))?;
    stage_units(&recipe, &unpack, &stage)?;
    assert_worker_installed(&stage, "bundled helper\n")
}
