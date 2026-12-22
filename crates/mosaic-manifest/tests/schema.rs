use mosaic_manifest::manifest_schema;
use serde_json::json;

#[test]
fn schema_describes_v1_contract() {
    let schema = manifest_schema();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["properties"]["schema_version"]["const"], 1);
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["properties"]["app"]["additionalProperties"], false);
    assert_eq!(
        schema["properties"]["app"]["properties"]["ui_toolkit"]["enum"],
        json!(["widgets", "quick"])
    );
    assert_eq!(schema, manifest_schema());
}

#[test]
fn existing_bundles_load_and_use_only_declared_fields() {
    let apps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let manifests = mosaic_manifest::load_manifests(&apps).unwrap();
    assert!(!manifests.is_empty());
    let schema = manifest_schema();
    for manifest in manifests {
        let raw = manifest.raw();
        assert_object_fields(raw, &schema);
        assert_object_fields(&raw["app"], &schema["properties"]["app"]);
        if let Some(services) = raw["services"].as_array() {
            for service in services {
                assert_object_fields(service, &schema["properties"]["services"]["items"]);
            }
        }
        if let Some(profiles) = raw["profiles"].as_object() {
            for (name, profile) in profiles {
                assert_object_fields(
                    profile,
                    &schema["properties"]["profiles"]["properties"][name],
                );
            }
        }
    }
}

fn assert_object_fields(value: &serde_json::Value, schema: &serde_json::Value) {
    let fields = value.as_object().unwrap();
    let properties = schema["properties"].as_object().unwrap();
    for field in fields.keys() {
        assert!(properties.contains_key(field), "undeclared field {field}");
    }
    for required in schema["required"].as_array().unwrap() {
        assert!(
            fields.contains_key(required.as_str().unwrap()),
            "missing required field {required}"
        );
    }
}
