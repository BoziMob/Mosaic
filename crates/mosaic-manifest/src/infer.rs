use std::{fs, path::Path};

use regex::Regex;
use serde_json::{Value, json};

use crate::ManifestError;

/// Infer a bundle manifest from conventional source locations without inventing missing metadata.
/// Existing settings are retained and newly discovered source facts fill missing fields
pub fn infer_manifest(bundle: &Path, existing: Option<&Value>) -> Result<Value, ManifestError> {
    let bundle = bundle
        .canonicalize()
        .map_err(|e| ManifestError::new(bundle, e.to_string()))?;
    let path = bundle.join("mosaic-app.json");
    let fail = |e: std::io::Error| ManifestError::new(&path, e.to_string());
    let name = bundle
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("bundle");
    let id: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let mut data = existing.cloned().unwrap_or_else(|| {
        json!({
            "schema_version": 2, "id": id, "name": name, "enabled": true, "include_in_prod": false
        })
    });
    let object = data
        .as_object_mut()
        .ok_or_else(|| ManifestError::new(&path, "manifest must be an object"))?;
    object.insert("schema_version".into(), json!(2));
    for filename in ["LICENSE", "LICENSE.txt", "COPYING"] {
        if bundle.join(filename).is_file() {
            object.entry("license_file").or_insert(json!(filename));
            let contents = fs::read_to_string(bundle.join(filename)).map_err(fail)?;
            if let Some(spdx) = contents
                .lines()
                .find_map(|line| line.trim().strip_prefix("SPDX-License-Identifier:"))
            {
                object.entry("license").or_insert(json!(spdx.trim()));
            }
            break;
        }
    }
    let source = ["app", "."]
        .into_iter()
        .find(|dir| bundle.join(dir).join("CMakeLists.txt").is_file());
    if let Some(source) = source {
        let contents =
            fs::read_to_string(bundle.join(source).join("CMakeLists.txt")).map_err(fail)?;
        let target = Regex::new(r"(?i)\b(?:qt_?6?_?add_executable|qt_add_executable|add_executable)\s*\(\s*([A-Za-z0-9_+-]+)")
            .unwrap().captures(&contents).map(|c| c[1].to_owned());
        let output =
            Regex::new(r#"(?i)\bOUTPUT_NAME\s+"?(\$\{[A-Za-z_][A-Za-z0-9_]*\}|[A-Za-z0-9._+-]+)"#)
                .unwrap()
                .captures(&contents)
                .map(|c| c[1].to_owned());
        let executable = match output {
            Some(output) if output.starts_with("${") => {
                let variable = &output[2..output.len() - 1];
                let set = Regex::new(&format!(
                    r#"(?i)\bset\s*\(\s*{}\s+"?([A-Za-z0-9._+-]+)"#,
                    regex::escape(variable)
                ))
                .unwrap();
                set.captures(&contents)
                    .map(|c| c[1].to_owned())
                    .or_else(|| {
                        object
                            .get("app")?
                            .get("executable")?
                            .as_str()
                            .map(str::to_owned)
                    })
            }
            Some(output) => Some(output),
            None => target,
        };
        let toolkit = if contents.contains("Qt6::Quick")
            || contents.contains("Qml")
            || contents.contains("Quick")
        {
            Some("quick")
        } else if contents.contains("Widgets") {
            Some("widgets")
        } else {
            None
        };
        if let Some(executable) = executable {
            let app = object.entry("app").or_insert_with(|| json!({}));
            if app.is_null() {
                *app = json!({});
            }
            if let Some(app) = app.as_object_mut() {
                app.entry("source_dir").or_insert(json!(source));
                app.insert("executable".into(), json!(executable));
                if let Some(toolkit) = toolkit {
                    app.entry("ui_toolkit").or_insert(json!(toolkit));
                }
            }
        }
    }
    let services_dir = bundle.join("services");
    if services_dir.is_dir() {
        let notification_client = Regex::new(
            r"(?i)\bfind_package\s*\(\s*MosaicNotifications(?:\s|\))|\bMosaic::Notifications\b",
        )
        .unwrap();
        let mut services = Vec::new();
        let mut entries = fs::read_dir(&services_dir)
            .map_err(fail)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(fail)?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if !entry.file_type().map_err(fail)?.is_dir() {
                continue;
            }
            let dir = entry.path();
            let system = if dir.join("CMakeLists.txt").is_file() {
                "cmake"
            } else if dir.join("Cargo.toml").is_file() {
                "cargo"
            } else if dir.join("pyproject.toml").is_file() {
                "python"
            } else {
                continue;
            };
            let mut units = Vec::new();
            for unit_dir in [dir.clone(), dir.join("systemd")] {
                if !unit_dir.is_dir() {
                    continue;
                }
                for unit in fs::read_dir(unit_dir).map_err(fail)? {
                    let unit = unit.map_err(fail)?.path();
                    if unit.is_file()
                        && unit
                            .extension()
                            .is_some_and(|e| e == "service" || e == "socket" || e == "timer")
                        && let Ok(relative) = unit.strip_prefix(&bundle)
                    {
                        units.push(relative.to_string_lossy().into_owned());
                    }
                }
            }
            units.sort();
            if units.is_empty() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let evidence = fs::read_to_string(dir.join("CMakeLists.txt"))
                .or_else(|_| fs::read_to_string(dir.join("Cargo.toml")))
                .or_else(|_| fs::read_to_string(dir.join("pyproject.toml")))
                .unwrap_or_default();
            let mut service = json!({"id": id, "source_dir": format!("services/{id}"), "unit": units, "start": "boot", "build_system": system});
            let cmake_notifications = system == "cmake" && notification_client.is_match(&evidence);
            if evidence.contains("Qt6::")
                || evidence.contains("find_package(Qt6")
                || cmake_notifications
            {
                service["qt"] = json!(true);
                service["build_dependencies"] = json!(["qtbase"]);
            }
            if evidence.contains("mosaic-notifications")
                || evidence.contains("mosaic_notifications")
                || cmake_notifications
            {
                service["notifications"] = json!(true);
            }
            services.push(service);
        }
        if !services.is_empty() {
            let current = object.entry("services").or_insert_with(|| json!([]));
            if let Some(current) = current.as_array_mut() {
                for service in services {
                    // IDs can be renamed independently of their source directories.
                    let source = bundle
                        .join(service["source_dir"].as_str().unwrap())
                        .canonicalize()
                        .ok();
                    if let Some(previous) = current.iter_mut().find(|s| {
                        s["source_dir"]
                            .as_str()
                            .and_then(|path| bundle.join(path).canonicalize().ok())
                            .is_some_and(|path| Some(path) == source)
                    }) {
                        if let Some(detected) = service["build_dependencies"].as_array() {
                            let mut dependencies = previous["build_dependencies"]
                                .as_array()
                                .cloned()
                                .unwrap_or_default();
                            for dependency in detected {
                                if !dependencies.contains(dependency) {
                                    dependencies.push(dependency.clone());
                                }
                            }
                            previous["build_dependencies"] = json!(dependencies);
                        }
                        for key in ["source_dir", "unit", "build_system", "qt", "notifications"] {
                            if let Some(value) = service.get(key) {
                                previous[key] = value.clone();
                            }
                        }
                    } else {
                        current.push(service);
                    }
                }
            }
        }
    }
    if !object.contains_key("version") {
        let re = Regex::new(r#"(?im)(?:\bproject\s*\([^)]*?\bVERSION\s+|^version\s*=\s*["'])([0-9][A-Za-z0-9.+~]*)"#).unwrap();
        for source in [
            "app/CMakeLists.txt",
            "CMakeLists.txt",
            "Cargo.toml",
            "pyproject.toml",
        ] {
            if let Ok(contents) = fs::read_to_string(bundle.join(source))
                && let Some(version) = re.captures(&contents)
            {
                object.insert("version".into(), json!(&version[1]));
                break;
            }
        }
    }
    let empty = object.get("app").is_none_or(Value::is_null)
        && object
            .get("services")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty);
    object.insert("draft".into(), json!(empty));
    Ok(data)
}
