use serde_json::{Value, json};

fn properties() -> Value {
    json!({
        "schema_version": {"const": 1},
        "name": {"type": "string", "minLength": 1},
        "version": {"type": "string", "pattern": "^[0-9][A-Za-z0-9.+~-]*$"},
        "organization": {"type": ["string", "null"]},
        "description": {"type": ["string", "null"]},
        "author": {"type": ["string", "null"]},
        "license": {"type": ["string", "null"]},
        "targets": {"type": "array", "minItems": 1, "uniqueItems": true, "items": {"type": "string", "pattern": "^[a-z0-9][a-z0-9_-]*$"}},
        "layers": {"type": "array", "uniqueItems": true, "items": {"type": "string", "minLength": 1}},
        "bundles": {"type": ["array", "null"], "uniqueItems": true, "items": {"type": "string", "minLength": 1}}
    })
}

/// JSON Schema for portable project files.
pub fn project_schema() -> Value {
    let mut props = properties();
    props["mosaic_version"] = json!({"type": "string", "minLength": 1});
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Mosaic project",
        "type": "object",
        "additionalProperties": false,
        "required": ["schema_version", "name", "version", "mosaic_version", "targets", "layers"],
        "properties": props
    })
}

/// JSON Schema for a named variant. Lists replace the corresponding base lists.
pub fn variant_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Mosaic project variant",
        "type": "object",
        "additionalProperties": false,
        "required": ["schema_version"],
        "properties": properties()
    })
}
