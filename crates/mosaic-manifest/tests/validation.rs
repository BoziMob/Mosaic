use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use mosaic_manifest::{BuildSystem, Manifest, UiToolkit, load_manifest, load_manifests};
use serde_json::{Value, json};
use tempfile::TempDir;

struct Bundle {
    root: PathBuf,
    data: Value,
}

impl Bundle {
    fn new(apps: &Path, directory: &str) -> Self {
        let root = apps.join(directory);
        fs::create_dir_all(root.join("app/resources")).unwrap();
        fs::create_dir(root.join("service")).unwrap();
        fs::write(root.join("LICENSE"), "License").unwrap();
        fs::write(root.join("app/CMakeLists.txt"), "").unwrap();
        fs::write(root.join("service/CMakeLists.txt"), "").unwrap();
        fs::write(
            root.join("worker.service"),
            "[Service]\nExecStart=/usr/bin/worker\n",
        )
        .unwrap();
        let data = json!({
            "schema_version": 1, "id": "example", "name": "Example", "version": "1.2.3",
            "enabled": true, "include_in_prod": false, "license": "MIT", "license_file": "LICENSE",
            "app": {"ui_toolkit": "widgets", "source_dir": "app", "executable": "example"},
            "services": [{"id": "worker", "source_dir": "service", "unit": "worker.service", "start": "boot"}],
            "profiles": {"dev": {"settings": {"nested": [true, null, 1, "test"]}}}
        });
        Self { root, data }
    }

    fn path(&self) -> PathBuf {
        self.root.join("mosaic-app.json")
    }

    fn write(&self) {
        fs::write(self.path(), serde_json::to_vec(&self.data).unwrap()).unwrap();
    }

    fn load(&self) -> Manifest {
        self.write();
        load_manifest(&self.path()).unwrap()
    }

    fn rejects(&self, message: &str) {
        self.write();
        reject(&self.path(), message);
    }

    fn cargo(&self, lock: &str) {
        let cmake = self.root.join("service/CMakeLists.txt");
        if cmake.is_file() {
            fs::remove_file(cmake).unwrap();
        }
        fs::write(
            self.root.join("service/Cargo.toml"),
            "[package]\nname = \"worker\"",
        )
        .unwrap();
        fs::write(self.root.join("service/Cargo.lock"), lock).unwrap();
    }
}

fn reject(path: &Path, message: &str) {
    let error = load_manifest(path).unwrap_err().to_string();
    assert!(error.contains(path.to_str().unwrap()), "{error}");
    assert!(error.contains(message), "expected {message:?}, got {error}");
}

#[test]
fn loads_existing_example_without_writes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/example-application/mosaic-app.json")
        .canonicalize()
        .unwrap();
    let original = fs::read(&path).unwrap();
    let manifest = load_manifest(&path).unwrap();
    let service = &manifest.services()[0];
    assert_eq!(manifest.manifest_path(), path);
    assert_eq!(manifest.id(), "example-application");
    assert_eq!(
        manifest.application().unwrap().ui_toolkit(),
        UiToolkit::Widgets
    );
    assert_eq!(
        manifest.application().unwrap().source_dir(),
        path.parent().unwrap().join("app")
    );
    assert!(
        manifest
            .application()
            .unwrap()
            .build_dependencies()
            .is_empty()
    );
    assert_eq!(service.id(), "telemetry");
    assert_eq!(service.build_system(), BuildSystem::Cmake);
    assert!(service.qt());
    assert!(service.notifications());
    assert_eq!(service.build_dependencies(), ["qtbase"]);
    assert_eq!(
        service.unit()[0],
        path.parent()
            .unwrap()
            .join("services/telemetry/systemd/example-application-telemetry.service")
    );
    assert_eq!(manifest.raw()["app"]["source_dir"], "app");
    assert_eq!(
        *manifest.raw(),
        serde_json::from_slice::<Value>(&original).unwrap()
    );
    for (key, profile) in manifest.profiles() {
        assert_eq!(
            manifest.raw()["profiles"][key]["settings"].as_object(),
            Some(profile.settings())
        );
    }
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn normalizes_units_and_preserves_order_and_arguments() {
    let directory = TempDir::new().unwrap();
    let mut bundle = Bundle::new(directory.path(), "app");
    bundle.data["app"]["ui_toolkit"] = json!("quick");
    bundle.data["app"]["arguments"] = json!(["--label", "two words", "", "newline\n"]);
    bundle.data["app"]["build_dependencies"] = json!(["qtdeclarative-native", "qtbase", "qtbase"]);
    bundle.data["app"]["runtime_dependencies"] = json!(["qtbase-plugins"]);
    bundle.data["services"][0]["runtime_dependencies"] = json!(["bash"]);
    bundle.data["services"][0]["unit"] = json!(["worker.service", "worker@bus:1.timer"]);
    fs::write(
        bundle.root.join("worker@bus:1.timer"),
        "[Timer]\nOnBootSec=10\n",
    )
    .unwrap();
    let manifest = bundle.load();
    assert_eq!(
        manifest.application().unwrap().ui_toolkit(),
        UiToolkit::Quick
    );
    assert_eq!(
        manifest.application().unwrap().arguments(),
        ["--label", "two words", "", "newline\n"]
    );
    assert_eq!(
        manifest.application().unwrap().build_dependencies(),
        ["qtdeclarative-native", "qtbase", "qtbase"]
    );
    assert_eq!(
        manifest.application().unwrap().runtime_dependencies(),
        ["qtbase-plugins"]
    );
    let service = &manifest.services()[0];
    assert_eq!(service.runtime_dependencies(), ["bash"]);
    assert!(!service.qt());
    assert!(!service.notifications());
    assert!(service.crates().is_empty());
    assert_eq!(
        service.unit()[1],
        bundle
            .root
            .canonicalize()
            .unwrap()
            .join("worker@bus:1.timer")
    );
    assert_eq!(
        manifest.profiles()["dev"].settings()["nested"],
        json!([true, null, 1, "test"])
    );
}

#[test]
fn rejects_invalid_fields_with_field_context() {
    let directory = TempDir::new().unwrap();
    let mut bundle = Bundle::new(directory.path(), "app");
    let original = bundle.data.clone();
    for (pointer, value, field) in [
        ("/schema_version", json!(true), "schema_version"),
        ("/schema_version", json!(1.0), "schema_version"),
        ("/schema_version", json!("1"), "schema_version"),
        ("/schema_version", json!(3), "schema_version"),
        ("/enabled", json!(1), "enabled"),
        ("/enabled", json!("true"), "enabled"),
        ("/id", json!("../app"), "id"),
        ("/version", json!("0.1/escape"), "version"),
        ("/name", json!("  "), "name"),
        ("/name", json!("bad\tname"), "name"),
        ("/license_file", json!("missing"), "license_file"),
        ("/license_file", json!("../outside"), "license_file"),
        ("/license_file", json!("app"), "license_file"),
        ("/app", json!([]), "app"),
        ("/app/source_dir", json!("missing"), "app.source_dir"),
        ("/app/source_dir", json!("app/resources"), "app.source_dir"),
        ("/app/ui_toolkit", json!("qml"), "app.ui_toolkit"),
        ("/app/ui_toolkit", json!(""), "app.ui_toolkit"),
        ("/app/ui_toolkit", Value::Null, "app.ui_toolkit"),
        ("/app/ui_toolkit", json!(true), "app.ui_toolkit"),
        ("/app/executable", json!("app --flag"), "app.executable"),
        ("/app/arguments", json!("--flag"), "app.arguments"),
        ("/app/arguments", json!([false]), "app.arguments[0]"),
        (
            "/app/arguments",
            json!(["bad\0argument"]),
            "app.arguments[0]",
        ),
        ("/app/unknown", json!(true), "app.unknown"),
        (
            "/app/build_dependencies",
            json!(["${INJECT}"]),
            "app.build_dependencies[0]",
        ),
        (
            "/app/runtime_dependencies",
            json!("bash"),
            "app.runtime_dependencies",
        ),
        ("/services", json!({}), "services"),
        ("/services/0/start", json!("app"), "services[0].start"),
        ("/services/0/qt", json!("true"), "services[0].qt"),
        ("/services/0/qt", json!(1), "services[0].qt"),
        (
            "/services/0/notifications",
            json!(1),
            "services[0].notifications",
        ),
        ("/services/0/unit", json!([]), "services[0].unit"),
        (
            "/services/0/unit",
            json!("missing.service"),
            "services[0].unit[0]",
        ),
        (
            "/services/0/build_system",
            json!("cmake"),
            "services[0].build_system",
        ),
        ("/services/0/crates", json!([]), "services[0].crates"),
        ("/profiles/dev/settings", json!([]), "profiles.dev.settings"),
        ("/profiles/unknown", json!({}), "profiles.unknown"),
        ("/profiles/dev/extra", json!({}), "profiles.dev.extra"),
        ("/manifest_path", json!("supplied"), "manifest_path"),
        ("/unknown", json!(true), "unknown"),
    ] {
        bundle.data = original.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        bundle.data.pointer_mut(parent).unwrap()[key] = value;
        bundle.rejects(&format!("manifest.{field}:"));
    }
    bundle.data = original.clone();
    bundle.data.as_object_mut().unwrap().remove("name");
    bundle.rejects("manifest.name: field is required");
    bundle.data = original;
    bundle.data["app"]
        .as_object_mut()
        .unwrap()
        .remove("ui_toolkit");
    bundle.rejects("manifest.app.ui_toolkit: field is required");
}

#[test]
fn rejects_bad_json_and_duplicate_keys_at_any_depth() {
    let directory = TempDir::new().unwrap();
    let bundle = Bundle::new(directory.path(), "app");
    for (contents, message) in [
        ("{", "line"),
        ("[]", "manifest"),
        (r#"{"id": 1, "id": 2}"#, "duplicate JSON key"),
        (r#"{"settings":[{"x":0,"\u0078":2}]}"#, "duplicate JSON key"),
        (r#"{"value": NaN}"#, "invalid JSON value"),
        (r#"{"value": Infinity}"#, "invalid JSON value"),
    ] {
        fs::write(bundle.path(), contents).unwrap();
        reject(&bundle.path(), message);
    }
}

#[test]
fn rejects_absolute_paths_and_symlinks_outside_the_bundle() {
    let directory = TempDir::new().unwrap();
    let mut bundle = Bundle::new(directory.path(), "app");
    fs::write(directory.path().join("license"), "outside").unwrap();
    symlink(
        directory.path().join("license"),
        bundle.root.join("external-license"),
    )
    .unwrap();
    symlink(directory.path(), bundle.root.join("outside")).unwrap();
    symlink("loop", bundle.root.join("loop")).unwrap();
    bundle.data["license_file"] = json!("external-license");
    bundle.rejects("license_file: path must stay inside");
    bundle.data["license_file"] = json!("LICENSE");
    bundle.data["app"]["source_dir"] = json!(bundle.root.join("app"));
    bundle.rejects("bundle-relative path");
    bundle.data["app"]["source_dir"] = json!("outside");
    bundle.rejects("app.source_dir: path must stay inside");
    bundle.data["app"]["source_dir"] = json!("loop");
    bundle.rejects("app.source_dir:");
    bundle.data["app"]["source_dir"] = json!("app");
    fs::write(bundle.root.join("bad unit.service"), "").unwrap();
    bundle.data["services"][0]["unit"] = json!("bad unit.service");
    bundle.rejects("services[0].unit[0]: invalid unit filename");
}

#[test]
fn rejects_duplicates_within_and_across_bundles() {
    let directory = TempDir::new().unwrap();
    let mut first = Bundle::new(directory.path(), "first");
    let service = first.data["services"][0].clone();
    first.data["services"].as_array_mut().unwrap().push(service);
    first.rejects("services[1].id: duplicate service ID");
    first.data["services"][1]["id"] = json!("other");
    first.rejects("services[1].unit: duplicate unit filename");
    first.data["services"].as_array_mut().unwrap().pop();
    first.write();
    let mut second = Bundle::new(directory.path(), "second");
    second.data["enabled"] = json!(false);
    for (id, field) in [("example", "id:"), ("other", "services[0].unit:")] {
        second.data["id"] = json!(id);
        second.write();
        let error = load_manifests(directory.path()).unwrap_err().to_string();
        assert!(error.contains(second.path().to_str().unwrap()), "{error}");
        assert!(error.contains(first.path().to_str().unwrap()), "{error}");
        assert!(
            error.contains(field) && error.contains("already declared"),
            "{error}"
        );
    }
}

#[test]
fn validates_disabled_bundles_and_loads_directory_order() {
    let directory = TempDir::new().unwrap();
    assert!(load_manifests(directory.path()).unwrap().is_empty());
    assert!(
        load_manifests(&directory.path().join("missing"))
            .unwrap_err()
            .to_string()
            .contains("apps_dir")
    );
    fs::write(directory.path().join("unrelated.txt"), "").unwrap();
    let enabled = Bundle::new(directory.path(), "z");
    enabled.write();
    let mut disabled = Bundle::new(directory.path(), "a");
    disabled.data["enabled"] = json!(false);
    disabled.data["id"] = json!("disabled");
    let data = disabled.data.as_object_mut().unwrap();
    data.remove("services");
    data.remove("profiles");
    disabled.write();
    let manifests = load_manifests(directory.path()).unwrap();
    assert_eq!(
        manifests.iter().map(Manifest::id).collect::<Vec<_>>(),
        ["disabled", "example"]
    );
    assert!(!manifests[0].enabled());
    assert!(manifests[0].services().is_empty());
    assert!(manifests[0].profiles().is_empty());
    assert!(manifests[0].application().unwrap().arguments().is_empty());
    disabled.data["app"]["source_dir"] = json!("missing");
    disabled.write();
    assert!(
        load_manifests(directory.path())
            .unwrap_err()
            .to_string()
            .contains("app.source_dir")
    );
}

const LOCAL_LOCK: &str = "[[package]]\nname = 'worker'\nversion = '1.0.0'\n";
const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";

fn registry(name: &str, version: &str, checksum: &str) -> String {
    format!(
        "[[package]]\nname = {name:?}\nversion = {version:?}\nsource = {REGISTRY:?}\nchecksum = {checksum:?}\n"
    )
}

#[test]
fn detects_service_build_system_and_checks_required_files() {
    let directory = TempDir::new().unwrap();
    let mut bundle = Bundle::new(directory.path(), "app");
    bundle.data["enabled"] = json!(false);
    bundle.cargo(LOCAL_LOCK);
    assert_eq!(
        bundle.load().services()[0].build_system(),
        BuildSystem::Cargo
    );
    assert!(bundle.load().services()[0].crates().is_empty());
    bundle.data["services"][0]["qt"] = json!(true);
    bundle.rejects("qt: requires a CMake service");
    bundle.data["services"][0]["qt"] = json!(false);
    fs::write(bundle.root.join("service/CMakeLists.txt"), "").unwrap();
    bundle.rejects("require exactly one");
    fs::remove_file(bundle.root.join("service/Cargo.toml")).unwrap();
    fs::remove_file(bundle.root.join("service/CMakeLists.txt")).unwrap();
    fs::create_dir(bundle.root.join("service/nested")).unwrap();
    fs::write(bundle.root.join("service/nested/CMakeLists.txt"), "").unwrap();
    bundle.rejects("require exactly one");
    bundle.cargo(LOCAL_LOCK);
    fs::remove_file(bundle.root.join("service/Cargo.lock")).unwrap();
    bundle.rejects("missing Cargo.lock");
    fs::create_dir(bundle.root.join("service/Cargo.lock")).unwrap();
    bundle.rejects("missing Cargo.lock");
    fs::remove_file(bundle.root.join("app/CMakeLists.txt")).unwrap();
    fs::write(bundle.root.join("app/Cargo.toml"), "").unwrap();
    bundle.rejects("app.source_dir: missing CMakeLists.txt");
}

#[test]
fn service_build_files_cannot_escape_bundle() {
    let directory = TempDir::new().unwrap();
    for (index, filename) in ["CMakeLists.txt", "Cargo.toml", "Cargo.lock"]
        .into_iter()
        .enumerate()
    {
        let bundle = Bundle::new(directory.path(), &index.to_string());
        if filename != "CMakeLists.txt" {
            bundle.cargo(LOCAL_LOCK);
        }
        let target = directory.path().join(filename);
        fs::write(&target, "").unwrap();
        let link = bundle.root.join("service").join(filename);
        fs::remove_file(&link).unwrap();
        symlink(target, link).unwrap();
        bundle.rejects(&format!("{filename}: path must stay inside"));
    }
}

#[test]
fn cargo_crates_are_sorted_deduplicated_and_lowercase() {
    let directory = TempDir::new().unwrap();
    let bundle = Bundle::new(directory.path(), "app");
    let lowercase = "a".repeat(64);
    let lock = [
        registry("zeta", "0.2.1", &lowercase),
        registry("libc", "0.2.2+build.1", &lowercase),
        registry("libc", "0.2.1", &lowercase),
        registry("libc", "0.2.1", &lowercase.to_uppercase()),
        LOCAL_LOCK.to_owned(),
    ]
    .concat();
    bundle.cargo(&lock);
    let manifest = bundle.load();
    let service = &manifest.services()[0];
    let crates: Vec<_> = service
        .crates()
        .iter()
        .map(|entry| (entry.name(), entry.version(), entry.checksum()))
        .collect();
    assert_eq!(
        crates,
        [
            ("libc", "0.2.1", lowercase.as_str()),
            ("libc", "0.2.2+build.1", lowercase.as_str()),
            ("zeta", "0.2.1", lowercase.as_str()),
        ]
    );
    assert!(manifest.raw()["services"][0].get("crates").is_none());
    assert!(manifest.raw()["services"][0].get("build_system").is_none());
}

#[test]
fn rejects_malformed_lockfiles_and_registry_metadata() {
    let directory = TempDir::new().unwrap();
    let bundle = Bundle::new(directory.path(), "app");
    for invalid in [
        "not TOML {",
        "version = 3",
        "package = []",
        "package = [1]",
        "[package]\nname = 'x'",
        "[[package]]\nname = 'x'",
    ] {
        bundle.cargo(invalid);
        bundle.rejects("services[0].source_dir: Cargo.lock");
    }
    let checksum = "a".repeat(64);
    let good = registry("libc", "1.0.0", &checksum);
    for (invalid, field) in [
        (registry("bad/name", "1.0.0", &checksum), "name"),
        (registry("${PN}", "1.0.0", &checksum), "name"),
        (good.replace("name = \"libc\"", "name = 1"), "name"),
        (registry("libc", "1.0.0;name=evil", &checksum), "version"),
        (registry("libc", "1.0.0\n", &checksum), "version"),
        (
            good.replace("version = \"1.0.0\"", "version = 1"),
            "version",
        ),
        (registry("libc", "1.0.0", &"z".repeat(64)), "checksum"),
        (registry("libc", "1.0.0", &"a".repeat(63)), "checksum"),
        (good.replace(&format!("\"{checksum}\""), "1"), "checksum"),
        (
            good.replace(REGISTRY, "git+https://example.com/repo#abc"),
            "source",
        ),
        (
            good.replace(REGISTRY, "registry+https://example.com/index"),
            "source",
        ),
        (good.replace(&format!("\"{REGISTRY}\""), "1"), "source"),
        (
            good.lines().take(4).collect::<Vec<_>>().join("\n"),
            "checksum",
        ),
        (format!("{LOCAL_LOCK}checksum = {checksum:?}"), "checksum"),
    ] {
        bundle.cargo(&invalid);
        bundle.rejects(&format!("Cargo.lock: package[0].{field}:"));
    }
    bundle.cargo(&(good + &registry("libc", "1.0.0", &"b".repeat(64))));
    bundle.rejects("conflicting duplicate");
}

#[test]
fn notification_services_require_readable_units_without_user_directives() {
    let directory = TempDir::new().unwrap();
    let mut bundle = Bundle::new(directory.path(), "app");
    bundle.data["services"][0]["notifications"] = json!(true);
    assert!(bundle.load().services()[0].notifications());
    fs::write(bundle.root.join("worker.timer"), "[Timer]\n").unwrap();
    bundle.data["services"][0]["unit"] = json!("worker.timer");
    bundle.rejects("requires at least one .service unit");
    bundle.data["services"][0]["unit"] = json!(["worker.timer", "worker.service"]);
    for directive in ["User", "DynamicUser"] {
        fs::write(
            bundle.root.join("worker.service"),
            format!("[Service]\r\t{directive} = yes\r\n"),
        )
        .unwrap();
        bundle.rejects(&format!("leave {directive}= unset"));
    }
    fs::write(bundle.root.join("worker.service"), [0xff]).unwrap();
    bundle.rejects("unit: cannot read worker.service");
}

#[test]
fn application_build_file_cannot_escape_bundle() {
    let directory = TempDir::new().unwrap();
    let bundle = Bundle::new(directory.path(), "app");
    let target = directory.path().join("external-cmake");
    fs::write(&target, "").unwrap();
    let link = bundle.root.join("app/CMakeLists.txt");
    fs::remove_file(&link).unwrap();
    symlink(target, link).unwrap();
    bundle.rejects("CMakeLists.txt: path must stay inside");
}

#[test]
fn discovered_bundles_and_manifests_must_stay_inside_apps() {
    let directory = TempDir::new().unwrap();
    let apps = directory.path().join("apps");
    fs::create_dir(&apps).unwrap();
    let outside = Bundle::new(directory.path(), "outside");
    outside.write();
    let link = apps.join("linked");
    symlink(&outside.root, &link).unwrap();
    assert!(
        load_manifests(&apps)
            .unwrap_err()
            .to_string()
            .contains("bundle must stay inside apps")
    );
    fs::remove_file(&link).unwrap();

    let inside = Bundle::new(&apps, "inside");
    symlink(outside.path(), inside.path()).unwrap();
    assert!(
        load_manifests(&apps)
            .unwrap_err()
            .to_string()
            .contains("manifest must stay inside its bundle")
    );
    fs::remove_file(inside.path()).unwrap();
    fs::create_dir(inside.path()).unwrap();
    assert!(
        load_manifests(&apps)
            .unwrap_err()
            .to_string()
            .contains("regular file")
    );
    assert!(
        load_manifest(&inside.path())
            .unwrap_err()
            .to_string()
            .contains("regular file")
    );
}

#[test]
fn v2_supports_drafts_service_only_and_shared_references() {
    let temp = TempDir::new().unwrap();
    let apps = temp.path();
    let mut owner = Bundle::new(apps, "owner");
    owner.data["schema_version"] = json!(2);
    owner.data["id"] = json!("owner");
    owner.data.as_object_mut().unwrap().remove("app");
    owner.write();
    let mut consumer = Bundle::new(apps, "consumer");
    consumer.data["schema_version"] = json!(2);
    consumer.data["id"] = json!("consumer");
    consumer.data.as_object_mut().unwrap().remove("services");
    consumer.data["service_refs"] = json!([{"bundle":"owner","service":"worker"}]);
    consumer.write();
    let manifests = load_manifests(apps).unwrap();
    assert!(
        manifests
            .iter()
            .find(|m| m.id() == "owner")
            .unwrap()
            .application()
            .is_none()
    );
    consumer.data["service_refs"][0]["service"] = json!("missing");
    consumer.write();
    assert!(
        load_manifests(apps)
            .unwrap_err()
            .to_string()
            .contains("unknown service")
    );
    let mut draft = Bundle::new(apps, "draft");
    draft.data["schema_version"] = json!(2);
    draft.data["draft"] = json!(true);
    draft.data.as_object_mut().unwrap().remove("app");
    draft.data.as_object_mut().unwrap().remove("services");
    assert!(draft.load().is_draft());
}

#[test]
fn inference_refreshes_source_evidence_and_preserves_metadata() {
    let temp = TempDir::new().unwrap();
    let bundle = temp.path().join("sample");
    fs::create_dir_all(bundle.join("app")).unwrap();
    fs::write(bundle.join("app/CMakeLists.txt"), "cmake_minimum_required(VERSION 3.20)\nproject(Sample VERSION 1.2.3)\nqt_add_executable(first main.cpp)\nfind_package(Qt6 COMPONENTS Widgets)\n").unwrap();
    let mut data = mosaic_manifest::infer_manifest(&bundle, None).unwrap();
    assert_eq!(data["version"], "1.2.3");
    assert_eq!(data["app"]["executable"], "first");
    data["license"] = json!("MIT");
    fs::write(
        bundle.join("app/CMakeLists.txt"),
        "add_executable(second main.cpp)\nQt6::Widgets\n",
    )
    .unwrap();
    let updated = mosaic_manifest::infer_manifest(&bundle, Some(&data)).unwrap();
    assert_eq!(updated["app"]["executable"], "second");
    assert_eq!(updated["license"], "MIT");
}

#[test]
fn inference_uses_installed_cmake_name() {
    let temp = TempDir::new().unwrap();
    let app = temp.path().join("app");
    fs::create_dir(&app).unwrap();
    let template = include_str!("../../mosaic-project/templates/hello-world/app/CMakeLists.txt");
    fs::write(app.join("CMakeLists.txt"), template).unwrap();
    let data = mosaic_manifest::infer_manifest(temp.path(), None).unwrap();
    assert_eq!(data["app"]["executable"], "hello-application");
    fs::write(app.join("CMakeLists.txt"), "add_executable(internal main.cpp)\nset_target_properties(internal PROPERTIES OUTPUT_NAME \"installed\")").unwrap();
    let updated = mosaic_manifest::infer_manifest(temp.path(), Some(&data)).unwrap();
    assert_eq!(updated["app"]["executable"], "installed");
}

#[test]
fn inference_preserves_renamed_service_ids() {
    let temp = TempDir::new().unwrap();
    let bundle = temp.path();
    let source = bundle.join("services/sensor");
    fs::create_dir_all(&source).unwrap();
    fs::write(bundle.join("LICENSE"), "MIT").unwrap();
    fs::write(source.join("CMakeLists.txt"), "project(sensor)").unwrap();
    fs::write(
        source.join("sensor.service"),
        "[Service]\nExecStart=/usr/bin/sensor\n",
    )
    .unwrap();
    let original = json!({
        "schema_version": 2, "id": "backend", "name": "Backend", "version": "1.0",
        "enabled": true, "include_in_prod": true, "license": "MIT", "license_file": "LICENSE",
        "services": [{"id": "telemetry", "source_dir": "services/sensor",
            "unit": "services/sensor/sensor.service", "start": "boot"}]
    });
    let generated = mosaic_manifest::infer_manifest(bundle, Some(&original)).unwrap();
    assert_eq!(generated["services"].as_array().unwrap().len(), 1);
    assert_eq!(generated["services"][0]["id"], "telemetry");
    let path = bundle.join("mosaic-app.json");
    fs::write(&path, serde_json::to_vec(&generated).unwrap()).unwrap();
    assert_eq!(
        load_manifest(&path).unwrap().services()[0].id(),
        "telemetry"
    );
}

#[test]
fn inference_detects_cmake_notification_clients() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("services/worker");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        source.join("worker.service"),
        "[Service]\nExecStart=/usr/bin/worker\n",
    )
    .unwrap();
    for cmake in [
        "find_package( MosaicNotifications REQUIRED )",
        "target_link_libraries(worker PRIVATE Mosaic::Notifications)",
    ] {
        fs::write(source.join("CMakeLists.txt"), cmake).unwrap();
        let data = mosaic_manifest::infer_manifest(temp.path(), None).unwrap();
        assert_eq!(data["services"][0]["qt"], true);
        assert_eq!(data["services"][0]["notifications"], true);
        assert_eq!(data["services"][0]["build_dependencies"], json!(["qtbase"]));
        let mut existing = data;
        existing["services"][0]["build_dependencies"] = json!(["zlib"]);
        let updated = mosaic_manifest::infer_manifest(temp.path(), Some(&existing)).unwrap();
        assert_eq!(
            updated["services"][0]["build_dependencies"],
            json!(["zlib", "qtbase"])
        );
    }
}
