use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use crate::project_manifests;

use super::files::{self, Edit, Undo};

/// Initial content for a bundle.
#[derive(Debug, Clone, Copy)]
pub enum BundleTemplate {
    Draft,
    Widgets,
    Quick,
}

/// Source layout for a service with a supplied systemd unit.
#[derive(Debug, Clone, Copy)]
pub enum ServiceTemplate {
    Rust,
    Cpp,
    QtCore,
    Python,
}

pub(super) fn id_valid(id: &str) -> bool {
    id.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

fn manifest_path(root: &Path, id: &str) -> Result<PathBuf> {
    project_manifests(root)?
        .into_iter()
        .find(|m| m.id() == id)
        .map(|m| m.manifest_path().strip_prefix(root).map(Path::to_owned))
        .transpose()?
        .with_context(|| format!("unknown bundle {id:?}"))
}

fn write_tree_file(root: &Path, path: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
    let path = root.join(path);
    fs::create_dir_all(path.parent().context("missing parent")?)?;
    fs::write(path, bytes)?;
    Ok(())
}

fn base_manifest(id: &str) -> Value {
    json!({
        "schema_version": 2, "id": id, "name": id, "version": "0.1.0",
        "enabled": true, "include_in_prod": true, "license": "GPL-3.0-only",
        "license_file": "LICENSE"
    })
}

/// Create an app bundle or an explicit incomplete draft.
pub fn create_bundle(root: &Path, id: &str, template: BundleTemplate) -> Result<Undo> {
    ensure!(id_valid(id), "invalid bundle identifier");
    let root = root.canonicalize()?;
    let apps = files::safe_path(&root, Path::new("apps"))?;
    fs::create_dir_all(apps)?;
    let destination = Path::new("apps").join(id);
    ensure!(
        !files::safe_path(&root, &destination)?.try_exists()?,
        "bundle directory already exists"
    );
    let slot = files::slot(&root)?;
    let staged = files::safe_path(&root, &slot)?;
    fs::create_dir(&staged)?;
    write_tree_file(
        &staged,
        "LICENSE",
        include_bytes!("../../templates/hello-world/LICENSE"),
    )?;
    let mut manifest = base_manifest(id);
    match template {
        BundleTemplate::Draft => manifest["draft"] = true.into(),
        BundleTemplate::Widgets | BundleTemplate::Quick => {
            manifest["schema_version"] = 1.into();
            let quick = matches!(template, BundleTemplate::Quick);
            manifest["app"] = json!({
                "ui_toolkit": if quick { "quick" } else { "widgets" },
                "source_dir": "app", "executable": id, "arguments": []
            });
            match template {
                BundleTemplate::Widgets => {
                    let cmake = include_str!("../../templates/hello-world/app/CMakeLists.txt")
                        .replace("hello-application", id);
                    write_tree_file(&staged, "app/CMakeLists.txt", cmake)?;
                    write_tree_file(
                        &staged,
                        "app/src/main.cpp",
                        include_bytes!("../../templates/hello-world/app/src/main.cpp"),
                    )?;
                    write_tree_file(
                        &staged,
                        "app/src/mainwindow.cpp",
                        include_bytes!("../../templates/hello-world/app/src/mainwindow.cpp"),
                    )?;
                    write_tree_file(
                        &staged,
                        "app/src/mainwindow.h",
                        include_bytes!("../../templates/hello-world/app/src/mainwindow.h"),
                    )?;
                }
                BundleTemplate::Quick => {
                    write_tree_file(
                        &staged,
                        "app/CMakeLists.txt",
                        format!(
                            r#"cmake_minimum_required(VERSION 3.19)
project(mosaic_app LANGUAGES CXX)
include(GNUInstallDirs)
find_package(Qt6 6.5 REQUIRED COMPONENTS Quick)
qt_standard_project_setup(REQUIRES 6.5)
qt_add_executable(mosaic_app src/main.cpp)
qt_add_qml_module(mosaic_app URI MosaicApp VERSION 1.0 QML_FILES Main.qml)
target_link_libraries(mosaic_app PRIVATE Qt6::Quick)
set_target_properties(mosaic_app PROPERTIES OUTPUT_NAME "{id}")
install(TARGETS mosaic_app RUNTIME DESTINATION "${{CMAKE_INSTALL_BINDIR}}")
"#
                        ),
                    )?;
                    write_tree_file(
                        &staged,
                        "app/src/main.cpp",
                        r#"#include <QGuiApplication>
#include <QQmlApplicationEngine>

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    QQmlApplicationEngine engine;
    engine.loadFromModule("MosaicApp", "Main");
    if (engine.rootObjects().isEmpty())
        return 1;
    return app.exec();
}
"#,
                    )?;
                    write_tree_file(
                        &staged,
                        "app/Main.qml",
                        r#"import QtQuick

Window {
    width: 800
    height: 480
    visible: true
    title: "Mosaic application"
}
"#,
                    )?;
                }
                BundleTemplate::Draft => unreachable!(),
            }
        }
    }
    write_tree_file(&staged, "mosaic-app.json", files::json_bytes(&manifest)?)?;
    files::apply(
        &root,
        vec![Edit::Move {
            from: slot,
            to: destination,
        }],
    )
}

/// Add a manifest to an existing project bundle without replacing any source files.
pub fn adopt_manifest(root: &Path, bundle: &str, draft: &Value) -> Result<Undo> {
    ensure!(id_valid(bundle), "invalid bundle directory name");
    let root = root.canonicalize()?;
    let destination = Path::new("apps").join(bundle).join("mosaic-app.json");
    let path = files::safe_path(&root, &destination)?;
    ensure!(
        path.parent().is_some_and(Path::is_dir),
        "bundle directory does not exist"
    );
    ensure!(!path.try_exists()?, "bundle already has a manifest");
    validate_manifest(path.parent().unwrap(), draft)?;
    let slot = files::slot(&root)?;
    fs::write(files::safe_path(&root, &slot)?, files::json_bytes(draft)?)?;
    files::apply(
        &root,
        vec![Edit::Move {
            from: slot,
            to: destination,
        }],
    )
}

// The temporary file must be alongside the manifest so relative paths resolve normally.
fn validate_manifest(directory: &Path, draft: &Value) -> Result<()> {
    let mut staged = tempfile::NamedTempFile::new_in(directory)?;
    staged.write_all(&files::json_bytes(draft)?)?;
    staged.flush()?;
    mosaic_manifest::load_manifest(staged.path())?;
    Ok(())
}

/// Save a manifest after validating its fields and project references.
pub fn save_manifest(root: &Path, bundle: &str, expected: &[u8], draft: &Value) -> Result<Undo> {
    let root = root.canonicalize()?;
    let path = manifest_path(&root, bundle)?;
    let absolute = files::safe_path(&root, &path)?;
    ensure!(
        draft.get("id").and_then(Value::as_str) == Some(bundle),
        "use rename_bundle to change the bundle identifier"
    );
    validate_manifest(
        absolute.parent().context("missing bundle directory")?,
        draft,
    )?;
    files::apply(
        &root,
        vec![Edit::write(path, expected, files::json_bytes(draft)?)],
    )
}

/// Add a service using a supplied unit file. The unit is copied into the bundle.
pub fn add_service(
    root: &Path,
    bundle: &str,
    id: &str,
    template: ServiceTemplate,
    unit: &Path,
) -> Result<Undo> {
    ensure!(id_valid(id), "invalid service identifier");
    let root = root.canonicalize()?;
    let manifest = manifest_path(&root, bundle)?;
    let absolute = files::safe_path(&root, &manifest)?;
    let before = fs::read(&absolute)?;
    let mut draft = mosaic_manifest::parse_json(std::str::from_utf8(&before)?)?;
    let unit = if unit.is_absolute() {
        unit.to_owned()
    } else {
        root.join(unit)
    };
    let unit_name = unit
        .file_name()
        .and_then(|s| s.to_str())
        .context("invalid unit filename")?;
    ensure!(
        unit.extension().is_some_and(|s| s == "service"),
        "supply a .service unit"
    );
    let unit_bytes = fs::read(&unit).context("reading supplied unit")?;
    let dir = manifest
        .parent()
        .context("missing bundle directory")?
        .join("services")
        .join(id);
    let dir_path = files::safe_path(&root, &dir)?;
    ensure!(
        !dir_path.try_exists()?,
        "service source directory already exists"
    );
    fs::create_dir_all(dir_path.parent().unwrap())?;
    let slot = files::slot(&root)?;
    let staged = files::safe_path(&root, &slot)?;
    fs::create_dir(&staged)?;
    write_tree_file(&staged, unit_name, unit_bytes)?;
    match template {
        ServiceTemplate::Rust => {
            write_tree_file(
                &staged,
                "Cargo.toml",
                format!("[package]\nname = \"{id}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
            )?;
            write_tree_file(
                &staged,
                "Cargo.lock",
                format!(
                    "# This file is automatically @generated by Cargo.\nversion = 4\n\n[[package]]\nname = \"{id}\"\nversion = \"0.1.0\"\n"
                ),
            )?;
            write_tree_file(&staged, "src/main.rs", "fn main() {}\n")?;
        }
        ServiceTemplate::Cpp | ServiceTemplate::QtCore => {
            let qt = matches!(template, ServiceTemplate::QtCore);
            let qt_setup = if qt {
                "find_package(Qt6 6.5 REQUIRED COMPONENTS Core)\ntarget_link_libraries(service PRIVATE Qt6::Core)\n"
            } else {
                ""
            };
            write_tree_file(
                &staged,
                "CMakeLists.txt",
                format!(
                    r#"cmake_minimum_required(VERSION 3.19)
project(mosaic_service LANGUAGES CXX)
include(GNUInstallDirs)
add_executable(service src/main.cpp)
{qt_setup}set_target_properties(service PROPERTIES OUTPUT_NAME "{id}")
install(TARGETS service RUNTIME DESTINATION "${{CMAKE_INSTALL_BINDIR}}")
"#
                ),
            )?;
            let source = if qt {
                "#include <QCoreApplication>\n\nint main(int argc, char *argv[])\n{\n    QCoreApplication app(argc, argv);\n    return app.exec();\n}\n"
            } else {
                "int main() { return 0; }\n"
            };
            write_tree_file(&staged, "src/main.cpp", source)?;
        }
        ServiceTemplate::Python => {
            let module = format!("mosaic_service_{}", id.replace('-', "_"));
            write_tree_file(
                &staged,
                "pyproject.toml",
                format!(
                    r#"[build-system]
requires = ["setuptools"]
build-backend = "setuptools.build_meta"

[project]
name = "{id}"
version = "0.1.0"

[project.scripts]
"{id}" = "{module}:main"

[tool.setuptools]
py-modules = ["{module}"]
"#
                ),
            )?;
            write_tree_file(&staged, &format!("{module}.py"), "def main():\n    pass\n")?;
        }
    }
    let relative_dir = dir
        .strip_prefix(manifest.parent().unwrap())?
        .to_str()
        .context("non-UTF-8 service path")?;
    let relative_unit = format!("{relative_dir}/{unit_name}");
    let (system, qt) = match template {
        ServiceTemplate::Rust => ("cargo", false),
        ServiceTemplate::Cpp => ("cmake", false),
        ServiceTemplate::QtCore => ("cmake", true),
        ServiceTemplate::Python => ("python", false),
    };
    draft["schema_version"] = 2.into();
    draft
        .as_object_mut()
        .context("invalid manifest")?
        .remove("draft");
    let mut service = json!({"id": id, "source_dir": relative_dir, "unit": relative_unit, "start": "boot", "build_system": system, "qt": qt});
    if matches!(template, ServiceTemplate::QtCore) {
        service["build_dependencies"] = json!(["qtbase"]);
    }
    let services = draft
        .as_object_mut()
        .unwrap()
        .entry("services")
        .or_insert_with(|| json!([]));
    services
        .as_array_mut()
        .context("invalid services")?
        .push(service);
    files::apply(
        &root,
        vec![
            Edit::Move {
                from: slot,
                to: dir,
            },
            Edit::write(manifest, &before, files::json_bytes(&draft)?),
        ],
    )
}

fn update_configs(root: &Path, old: &str, new: Option<&str>) -> Result<Vec<Edit>> {
    let mut paths = vec![PathBuf::from("mosaic-project.json")];
    let variants = files::safe_path(root, Path::new("variants"))?;
    if variants.try_exists()? {
        for entry in fs::read_dir(variants)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json") {
                paths.push(path.strip_prefix(root)?.to_owned());
            }
        }
    }
    let mut edits = Vec::new();
    for path in paths {
        let before = fs::read(files::safe_path(root, &path)?)?;
        let mut value = mosaic_manifest::parse_json(std::str::from_utf8(&before)?)?;
        if let Some(ids) = value.get_mut("bundles").and_then(Value::as_array_mut) {
            let original = ids.clone();
            ids.retain_mut(|id| {
                if id.as_str() == Some(old) {
                    if let Some(new) = new {
                        *id = new.into();
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            });
            if *ids != original {
                edits.push(Edit::write(path, &before, files::json_bytes(&value)?));
            }
        }
    }
    Ok(edits)
}

/// Rename a bundle and update project, variant and shared service references.
pub fn rename_bundle(root: &Path, old: &str, new: &str) -> Result<Undo> {
    ensure!(id_valid(new) && old != new, "invalid new bundle identifier");
    let root = root.canonicalize()?;
    let manifest = manifest_path(&root, old)?;
    let from = manifest
        .parent()
        .context("missing bundle directory")?
        .to_owned();
    let to = Path::new("apps").join(new);
    let mut edits = Vec::new();
    if from != to {
        edits.push(Edit::Move {
            from,
            to: to.clone(),
        });
    }
    for m in project_manifests(&root)? {
        let path = m.manifest_path().strip_prefix(&root)?.to_owned();
        let dest = if m.id() == old {
            to.join("mosaic-app.json")
        } else {
            path.clone()
        };
        let before = fs::read(files::safe_path(&root, &path)?)?;
        let mut draft = m.raw().clone();
        if m.id() == old {
            draft["id"] = new.into();
        }
        if let Some(refs) = draft.get_mut("service_refs").and_then(Value::as_array_mut) {
            for reference in refs {
                if reference.get("bundle").and_then(Value::as_str) == Some(old) {
                    reference["bundle"] = new.into();
                }
            }
        }
        if draft != *m.raw() {
            edits.push(Edit::write(dest, &before, files::json_bytes(&draft)?));
        }
    }
    edits.extend(update_configs(&root, old, Some(new))?);
    files::apply(&root, edits)
}

/// Move a bundle into local recovery storage. Referenced bundles cannot be removed.
pub fn remove_bundle(root: &Path, id: &str) -> Result<Undo> {
    let root = root.canonicalize()?;
    let path = manifest_path(&root, id)?;
    let slot = files::slot(&root)?;
    let mut edits = vec![Edit::Move {
        from: path.parent().unwrap().to_owned(),
        to: slot,
    }];
    edits.extend(update_configs(&root, id, None)?);
    files::apply(&root, edits)
}

/// Rename a service ID and update all shared references to it.
pub fn rename_service(root: &Path, bundle: &str, old: &str, new: &str) -> Result<Undo> {
    ensure!(
        id_valid(new) && old != new,
        "invalid new service identifier"
    );
    let root = root.canonicalize()?;
    let manifests = project_manifests(&root)?;
    ensure!(
        manifests
            .iter()
            .any(|m| m.id() == bundle && m.services().iter().any(|s| s.id() == old)),
        "unknown service"
    );
    let mut edits = Vec::new();
    for m in manifests {
        let path = m.manifest_path().strip_prefix(&root)?.to_owned();
        let before = fs::read(files::safe_path(&root, &path)?)?;
        let mut draft = m.raw().clone();
        if m.id() == bundle
            && let Some(services) = draft.get_mut("services").and_then(Value::as_array_mut)
        {
            for service in services {
                if service.get("id").and_then(Value::as_str) == Some(old) {
                    service["id"] = new.into();
                }
            }
        }
        if let Some(refs) = draft.get_mut("service_refs").and_then(Value::as_array_mut) {
            for reference in refs {
                if reference.get("bundle").and_then(Value::as_str) == Some(bundle)
                    && reference.get("service").and_then(Value::as_str) == Some(old)
                {
                    reference["service"] = new.into();
                }
            }
        }
        if draft != *m.raw() {
            edits.push(Edit::write(path, &before, files::json_bytes(&draft)?));
        }
    }
    files::apply(&root, edits)
}

/// Remove a service declaration, preserving its source and unit files in recovery storage.
pub fn remove_service(root: &Path, bundle: &str, id: &str) -> Result<Undo> {
    let root = root.canonicalize()?;
    let manifests = project_manifests(&root)?;
    let m = manifests
        .iter()
        .find(|m| m.id() == bundle)
        .context("unknown bundle")?;
    let service = m
        .services()
        .iter()
        .find(|s| s.id() == id)
        .context("unknown service")?;
    let source = service.source_dir();
    let directory = m.manifest_path().parent().unwrap();
    ensure!(
        source != directory && source.starts_with(directory),
        "unsafe service source directory"
    );
    // Never move a directory containing content owned by the app or another service.
    ensure!(
        !m.license_file().starts_with(source),
        "service source contains the bundle license"
    );
    if let Some(app) = m.application() {
        ensure!(
            !app.source_dir().starts_with(source) && !source.starts_with(app.source_dir()),
            "service source overlaps the application"
        );
    }
    for other in m.services().iter().filter(|s| s.id() != id) {
        ensure!(
            !other.source_dir().starts_with(source)
                && !source.starts_with(other.source_dir())
                && !other.unit().iter().any(|p| p.starts_with(source)),
            "service source is shared"
        );
    }
    let relative = source.strip_prefix(&root)?.to_owned();
    files::safe_path(&root, &relative)?;
    let slot = files::slot(&root)?;
    let mut edits = vec![Edit::Move {
        from: relative,
        to: slot,
    }];
    for unit in service.unit().iter().filter(|p| !p.starts_with(source)) {
        ensure!(
            !m.services()
                .iter()
                .filter(|s| s.id() != id)
                .any(|s| s.unit().contains(unit)),
            "service unit is shared"
        );
        if let Some(app) = m.application() {
            ensure!(
                !unit.starts_with(app.source_dir()),
                "service unit belongs to the application"
            );
        }
        ensure!(
            !unit.starts_with(directory) || unit != m.license_file(),
            "cannot remove bundle license"
        );
        let relative = unit.strip_prefix(&root)?.to_owned();
        files::safe_path(&root, &relative)?;
        let slot = files::slot(&root)?;
        edits.push(Edit::Move {
            from: relative,
            to: slot,
        });
    }
    let path = m.manifest_path().strip_prefix(&root)?.to_owned();
    let before = fs::read(files::safe_path(&root, &path)?)?;
    let mut draft = m.raw().clone();
    draft["services"]
        .as_array_mut()
        .context("invalid services")?
        .retain(|s| s.get("id").and_then(Value::as_str) != Some(id));
    if draft["services"].as_array().is_some_and(Vec::is_empty) && m.application().is_none() {
        draft["draft"] = true.into();
    }
    edits.push(Edit::write(path, &before, files::json_bytes(&draft)?));
    files::apply(&root, edits)
}
