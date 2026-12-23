mod common;

use std::{fs, os::unix::fs::symlink, path::Path};

use anyhow::Result;
use common::{fixture, write};
use mosaic_yocto::generate_layers;
use serde_json::json;

#[test]
fn selected_packages_and_replacement_are_deterministic() -> Result<()> {
    let root = tempfile::tempdir()?;
    let first = fixture(&root.path().join("one"), |data| {
        data["id"] = json!("zulu");
        data["name"] = json!("Zulus' ${PN} 😀");
        data["app"]["arguments"] = json!(["two words", "${bindir}", "\""]);
        data["app"]["ui_toolkit"] = json!("quick");
        data["app"]["build_dependencies"] = json!(["zlib", "qtbase", "zlib"]);
        data["app"]["runtime_dependencies"] = json!(["zlib", "qtbase-plugins", "zlib"]);
    })?;
    let second = fixture(&root.path().join("two"), |data| {
        data["id"] = json!("alpha");
        data["include_in_prod"] = json!(false);
    })?;
    let disabled = fixture(&root.path().join("three"), |data| {
        data["id"] = json!("disabled");
        data["enabled"] = json!(false);
    })?;
    let output = root.path().join("out/layer");
    let clients = Path::new("/shell/rust");
    let mut manifests = [first, second, disabled];
    generate_layers(&manifests, &output, clients)?;
    let conf = output.join("conf/layer.conf");
    let config = fs::read_to_string(&conf)?;
    assert!(config.contains("MOSAIC_APPS_COMMON = \"mosaic-app-zulu\""));
    assert!(config.contains("MOSAIC_APPS_DEV_ONLY = \"mosaic-app-alpha\""));
    assert!(config.contains("LAYERSERIES_COMPAT_mosaic-apps = \"wrynose\""));
    assert!(config.contains("BBFILES += \"${LAYERDIR}/recipes-*/*/*.bb\""));
    assert!(!config.contains("disabled"));
    assert_eq!(fs::read_dir(output.join("recipes-apps"))?.count(), 2);
    let app = output.join("recipes-apps/mosaic-app-zulu/mosaic-app-zulu_1.2.3.bb");
    let original = fs::read_to_string(&app)?;
    assert!(original.contains("DEPENDS += \"qtbase qtdeclarative qtdeclarative-native zlib\""));
    assert!(
        original.contains("RDEPENDS:${PN} += \"qtbase-plugins qtdeclarative-qmlplugins zlib\"")
    );
    assert!(original.contains(&format!(";md5={:x}", md5::compute(b"Test license\r\n"))));
    assert!(original.contains(
        r#"json.loads('{"id": "zulu", "name": {"en": "Zulus\' \\u0024{PN} \\ud83d\\ude00"}"#
    ));
    assert!(original.contains(r#""arguments": ["two words", "\\u0024{bindir}", "\\""]"#));
    let stale = write(&output, "recipes-apps/obsolete/obsolete.bb", "stale")?;
    let unrelated = write(root.path(), "out/keep.txt", "keep")?;
    manifests.reverse();
    generate_layers(&manifests, &output, clients)?;
    assert_eq!(fs::read_to_string(&app)?, original);
    assert_eq!(fs::read_to_string(&conf)?, config);
    assert!(!stale.exists());
    assert_eq!(fs::read_to_string(unrelated)?, "keep");
    generate_layers(&[], &output, clients)?;
    assert_eq!(fs::read_dir(&output)?.count(), 1);
    assert!(fs::read_to_string(conf)?.contains("MOSAIC_APPS_COMMON = \"\""));
    Ok(())
}

#[test]
fn overlap_duplicates_and_unserializable_paths_are_rejected_before_replacement() -> Result<()> {
    let root = tempfile::tempdir()?;
    let client = Path::new("/shell/rust");
    let bundle = root.path().join("one");
    let other = root.path().join("two");
    let disabled = fixture(&bundle, |data| data["enabled"] = json!(false))?;
    let alias = root.path().join("alias");
    symlink(&bundle, &alias)?;
    for output in [
        bundle.clone(),
        root.path().into(),
        bundle.join("layer"),
        alias.join("new/layer"),
    ] {
        let error = generate_layers(std::slice::from_ref(&disabled), &output, client).unwrap_err();
        assert!(error.to_string().contains("must not overlap"), "{error}");
    }
    for path in [&bundle, &other] {
        write(path, "service/CMakeLists.txt", "")?;
        write(path, "worker.service", "[Service]\nExecStart=/bin/true\n")?;
    }
    let service_manifest = |path: &Path, id, service_id| {
        fixture(path, |data| {
            data["id"] = json!(id);
            data["services"] = json!([{
                "id": service_id, "source_dir": "service", "unit": "worker.service", "start": "boot"
            }]);
        })
    };
    let first = service_manifest(&bundle, "a-b", "c")?;
    let second = service_manifest(&other, "a", "b-c")?;
    let output = root.path().join("out");
    let previous = write(&output, "previous", "old layer")?;
    let error = generate_layers(&[first, second], &output, client).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("duplicate generated package mosaic-service-a-b-c")
    );
    assert_eq!(fs::read_to_string(&previous)?, "old layer");

    let unsafe_bundle = fixture(&root.path().join("space here"), |_| {})?;
    let unsafe_license = fixture(&bundle, |data| data["license"] = json!("${LICENSE}"))?;
    for (manifest, field) in [(unsafe_bundle, "bundle"), (unsafe_license, "license")] {
        let error = generate_layers(&[manifest], &output, client).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("{field}: cannot serialize")),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&previous)?, "old layer");
    }
    Ok(())
}

#[test]
fn service_recipes_pin_cargo_registry_sources_and_isolate_dependencies() -> Result<()> {
    let root = tempfile::tempdir()?;
    let bundle = root.path().join("bundle");
    write(&bundle, "worker/Cargo.toml", "")?;
    let sha = "a".repeat(64);
    let lock = |name: &str| {
        format!(
            r#"[[package]]
name = "{name}"
version = "0.1.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "{sha}"
"#
        )
    };
    write(
        &bundle,
        "worker/Cargo.lock",
        format!("version = 4\n{}\n{}", lock("zeta"), lock("alpha")),
    )?;
    write(&bundle, "qt/CMakeLists.txt", "")?;
    write(
        &bundle,
        "units@bus:1/worker@bus:1.service",
        "[Service]\nExecStart=/bin/true\n",
    )?;
    write(&bundle, "other.service", "[Service]\nExecStart=/bin/true\n")?;
    let manifest = fixture(&bundle, |data| {
        data["services"] = json!([
            {
                "id": "worker", "source_dir": "worker", "unit": "units@bus:1/worker@bus:1.service",
                "start": "boot", "runtime_dependencies": ["worker-only"],
            },
            {
                "id": "other", "source_dir": "qt", "unit": "other.service",
                "start": "boot", "qt": true, "notifications": true, "build_dependencies": ["qtbase"],
            }
        ])
    })?;
    let layer = root.path().join("layer");
    generate_layers(&[manifest], &layer, Path::new("/shell/rust"))?;
    let cargo = fs::read_to_string(layer.join(
        "recipes-services/mosaic-service-example-worker/mosaic-service-example-worker_1.2.3.bb",
    ))?;
    assert!(
        cargo.contains("SRC_URI += \"crate://crates.io/alpha/0.1.0 crate://crates.io/zeta/0.1.0\"")
    );
    for name in ["alpha", "zeta"] {
        assert!(cargo.contains(&format!("SRC_URI[{name}-0.1.0.sha256sum] = \"{sha}\"")));
    }
    assert!(cargo.contains("RDEPENDS:${PN} += \"worker-only\""));
    assert!(cargo.contains("SYSTEMD_SERVICE:${PN} = \"worker@bus:1.service\""));
    assert!(!cargo.contains("qtbase"));
    assert!(!cargo.contains("useradd"));
    assert!(!cargo.contains("mosaic-notifications"));
    let qt = fs::read_to_string(layer.join(
        "recipes-services/mosaic-service-example-other/mosaic-service-example-other_1.2.3.bb",
    ))?;
    assert!(qt.contains("inherit qt6-cmake pkgconfig systemd useradd"));
    assert!(qt.contains("DEPENDS += \"qtbase\""));
    assert!(qt.contains("RDEPENDS:${PN} += \"shell\""));
    assert!(qt.contains("other.service.d/mosaic-notifications.conf"));
    assert!(!qt.contains("crate://"));
    assert!(!qt.contains("worker-only"));
    let app = fs::read_to_string(
        layer.join("recipes-apps/mosaic-app-example/mosaic-app-example_1.2.3.bb"),
    )?;
    assert!(app.contains("RDEPENDS:${PN} += \"mosaic-service-example-other mosaic-service-example-worker qtbase-plugins\""));
    assert!(!app.contains("qtdeclarative"));
    assert!(!app.contains("worker-only"));
    assert!(
        fs::read_to_string(layer.join("conf/layer.conf"))?
            .contains("LAYERDEPENDS_mosaic-apps = \"core qt6-layer mosaic\"")
    );
    Ok(())
}

#[test]
fn example_telemetry_uses_qt_and_notifications() -> Result<()> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let path = repository
        .join("crates/mosaic-manifest/tests/fixtures/example-application/mosaic-app.json");
    let manifest = mosaic_manifest::load_manifest(&path)?;
    let root = tempfile::tempdir()?;
    let layer = root.path().join("layer");
    generate_layers(&[manifest], &layer, &repository.join("shell/rust"))?;
    let recipe = fs::read_to_string(layer.join("recipes-services/mosaic-service-example-application-telemetry/mosaic-service-example-application-telemetry_0.1.0.bb"))?;
    assert!(recipe.contains("inherit qt6-cmake pkgconfig systemd useradd"));
    assert!(recipe.contains("DEPENDS += \"qtbase\""));
    assert!(recipe.contains("RDEPENDS:${PN} += \"shell\""));
    assert!(recipe.contains("example-application-telemetry.service.d/mosaic-notifications.conf"));
    Ok(())
}

#[test]
fn selected_shared_python_service_is_packaged_once_and_checked_for_eligibility() -> Result<()> {
    use mosaic_yocto::generate_selected_layers;
    let root = tempfile::tempdir()?;
    let owner_path = root.path().join("owner");
    write(
        &owner_path,
        "worker/pyproject.toml",
        "[build-system]\nrequires = [\"setuptools\"]\nbuild-backend = \"setuptools.build_meta\"\n",
    )?;
    write(
        &owner_path,
        "worker.service",
        "[Service]\nExecStart=/usr/bin/worker\n",
    )?;
    let owner = fixture(&owner_path, |data| {
        data["schema_version"] = json!(2);
        data["id"] = json!("owner");
        data.as_object_mut().unwrap().remove("app");
        data["services"] = json!([{"id":"worker","source_dir":"worker","unit":"worker.service","start":"boot","build_system":"python","notifications":true}]);
    })?;
    let consumer = |name: &str| {
        fixture(&root.path().join(name), |data| {
            data["schema_version"] = json!(2);
            data["id"] = json!(name);
            data["service_refs"] = json!([{"bundle":"owner","service":"worker"}]);
        })
    };
    let first = consumer("first")?;
    let second = consumer("second")?;
    let manifests = vec![owner, first, second];
    let output = root.path().join("layer");
    let clients = Path::new("/shell/rust");
    generate_selected_layers(
        &manifests,
        &["first".into(), "second".into()],
        true,
        &output,
        clients,
    )?;
    assert_eq!(fs::read_dir(output.join("recipes-services"))?.count(), 1);
    let recipe = fs::read_to_string(output.join(
        "recipes-services/mosaic-service-owner-worker/mosaic-service-owner-worker_1.2.3.bb",
    ))?;
    assert!(recipe.contains("inherit python_setuptools_build_meta pkgconfig systemd useradd"));
    assert!(fs::read_to_string(output.join("conf/layer.conf"))?.contains("core qt6-layer mosaic"));
    for name in ["first", "second"] {
        let app = fs::read_to_string(output.join(format!(
            "recipes-apps/mosaic-app-{name}/mosaic-app-{name}_1.2.3.bb"
        )))?;
        assert!(app.contains("mosaic-service-owner-worker"));
    }
    generate_selected_layers(&manifests, &["owner".into()], true, &output, clients)?;
    assert!(
        fs::read_to_string(output.join("conf/layer.conf"))?.contains("mosaic-service-owner-worker")
    );
    let manifest_path = owner_path.join("mosaic-app.json");
    let mut raw: serde_json::Value = serde_json::from_slice(&fs::read(&manifest_path)?)?;
    for field in ["enabled", "include_in_prod"] {
        raw[field] = json!(false);
        fs::write(&manifest_path, serde_json::to_vec(&raw)?)?;
        let mut changed = manifests.clone();
        changed[0] = mosaic_manifest::load_manifest(&manifest_path)?;
        assert!(
            generate_selected_layers(&changed, &["first".into()], true, &output, clients).is_err()
        );
        raw[field] = json!(true);
    }
    raw.as_object_mut().unwrap().remove("services");
    raw["draft"] = json!(true);
    fs::write(&manifest_path, serde_json::to_vec(&raw)?)?;
    let draft = mosaic_manifest::load_manifest(&manifest_path)?;
    assert!(
        generate_selected_layers(&[draft], &["owner".into()], false, &output, clients).is_err()
    );
    Ok(())
}
