//! JSON Schema for portable v1 manifest data. Filesystem checks remain in validation.

use serde_json::{Value, json};

use crate::{Start, UiToolkit, validate};

fn patterned(pattern: &str) -> Value {
    // The final negative lookahead also excludes a trailing newline in ECMA regexes.
    json!({"type": "string", "pattern": format!("^{pattern}$(?![\\s\\S])")})
}

fn text() -> Value {
    json!({"type": "string", "pattern": "^(?![\\s\\S]*[\\u0000-\\u001f\\u007f])(?=[\\s\\S]*\\S)[\\s\\S]+$"})
}

fn path() -> Value {
    json!({"allOf": [text(), {"not": {"pattern": "^/"}}], "description": "Bundle-relative path. Existence and containment are checked by Mosaic."})
}

fn dependencies() -> Value {
    json!({"type": "array", "items": patterned(validate::DEPENDENCY_PATTERN), "default": []})
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

/// Return the deterministic Draft 2020-12 schema for a v1 application manifest.
///
/// File existence, symlink containment, build files, duplicate IDs and unit
/// names, and notification unit contents are checked when loading the bundle.
pub fn manifest_schema() -> Value {
    let app = object(
        json!({
            "source_dir": path(),
            "build_dependencies": dependencies(),
            "runtime_dependencies": dependencies(),
            "ui_toolkit": {"type": "string", "enum": [UiToolkit::Widgets.as_str(), UiToolkit::Quick.as_str()]},
            "executable": patterned(validate::EXECUTABLE_PATTERN),
            "arguments": {"type": "array", "items": {"type": "string", "pattern": "^[^\\u0000]*$"}, "default": []}
        }),
        &["source_dir", "ui_toolkit", "executable"],
    );
    let service = object(
        json!({
            "id": patterned(validate::ID_PATTERN),
            "source_dir": path(),
            "unit": {"oneOf": [path(), {"type": "array", "minItems": 1, "items": path()}]},
            "start": {"const": Start::Boot.as_str()},
            "qt": {"type": "boolean", "default": false, "description": "Requires a CMake service when true."},
            "notifications": {"type": "boolean", "default": false},
            "build_dependencies": dependencies(),
            "runtime_dependencies": dependencies()
        }),
        &["id", "source_dir", "unit", "start"],
    );
    let profile = object(
        json!({"settings": {"type": "object", "additionalProperties": true}}),
        &["settings"],
    );
    let mut schema = object(
        json!({
            "schema_version": {"const": validate::SCHEMA_VERSION},
            "id": patterned(validate::ID_PATTERN),
            "name": text(),
            "version": patterned(validate::VERSION_PATTERN),
            "enabled": {"type": "boolean"},
            "include_in_prod": {"type": "boolean"},
            "license": text(),
            "license_file": path(),
            "app": app,
            "services": {"type": "array", "items": service, "default": []},
            "profiles": {"type": "object", "properties": {"dev": profile, "prod": profile}, "additionalProperties": false, "default": {}}
        }),
        &[
            "schema_version",
            "id",
            "name",
            "version",
            "enabled",
            "include_in_prod",
            "license",
            "license_file",
            "app",
        ],
    );
    schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    schema["title"] = json!("Mosaic application manifest v1");
    schema
}
