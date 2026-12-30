use serde_json::{Value, json};

fn properties() -> Value {
    let bundled_urls = crate::managed_layers::bundled_urls().collect::<Vec<_>>();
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
        "bundles": {"type": ["array", "null"], "uniqueItems": true, "items": {"type": "string", "minLength": 1}},
        "managed_layers": {"type": "array", "items": {
            "type": "object", "additionalProperties": false,
            "required": ["url", "layers"],
            "oneOf": [
                {
                    "properties": {"url": {"enum": bundled_urls}},
                    "not": {"anyOf": [{"required": ["branch"]}, {"required": ["commit"]}]}
                },
                {
                    "properties": {"url": {"not": {"pattern": "^framework://"}}},
                    "required": ["branch", "commit"]
                }
            ],
            "properties": {
                "url": {"type": "string", "minLength": 1},
                "branch": {"type": "string", "minLength": 1},
                "commit": {"type": "string", "pattern": "^[0-9a-f]{40}$"},
                "layers": {"type": "array", "minItems": 1, "items": {
                    "type": "object", "additionalProperties": false,
                    "required": ["name", "subdir", "variants"],
                    "properties": {
                        "name": {"type": "string", "pattern": "^[a-z0-9][a-z0-9_-]*$"},
                        "subdir": {"type": "string", "minLength": 1},
                        "variants": {"type": "array", "uniqueItems": true, "items": {"type": "string", "pattern": "^[a-z0-9][a-z0-9_-]*$"}}
                    }
                }}
            }
        }}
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
    let mut props = properties();
    props.as_object_mut().unwrap().remove("managed_layers");
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Mosaic project variant",
        "type": "object",
        "additionalProperties": false,
        "required": ["schema_version"],
        "properties": props
    })
}
