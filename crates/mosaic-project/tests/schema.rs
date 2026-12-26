use mosaic_project::{Project, RELEASE, project_schema, variant_schema};
use serde_json::json;

#[test]
fn project_schema_covers_serialized_defaults() {
    let project = Project {
        schema_version: 1,
        name: "Sample".into(),
        version: "0.1.0".into(),
        mosaic_version: RELEASE.into(),
        organization: None,
        description: None,
        author: None,
        license: None,
        targets: vec!["qemu".into()],
        layers: vec![],
        managed_layers: vec![],
        bundles: None,
    };
    let data = serde_json::to_value(project).unwrap();
    let schema = project_schema();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["properties"]["schema_version"]["const"], 1);
    for field in schema["required"].as_array().unwrap() {
        assert!(data.get(field.as_str().unwrap()).is_some());
    }
    for field in data.as_object().unwrap().keys() {
        assert!(schema["properties"].get(field).is_some(), "{field}");
    }
}

#[test]
fn variant_schema_accepts_overrides_and_excludes_release_pin() {
    let schema = variant_schema();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["required"], json!(["schema_version"]));
    assert_eq!(schema["properties"]["schema_version"]["const"], 1);
    assert_eq!(schema["additionalProperties"], false);
    assert!(schema["properties"].get("mosaic_version").is_none());
    for field in [
        "name",
        "version",
        "organization",
        "description",
        "author",
        "license",
        "targets",
        "layers",
        "bundles",
    ] {
        assert!(schema["properties"].get(field).is_some(), "{field}");
    }
}
