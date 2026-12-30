use super::catalog::{Branch, Dependency};
use super::*;
use std::process::Command;

#[test]
fn release_mapping_required_closure_and_scoped_providers() {
    let catalog = Catalog {
        release: "wrynose".into(),
        items: serde_json::from_str(r#"[{"id":1,"name":"meta-one","vcs_url":"https://example.org/layers"},{"id":2,"name":"meta-two","vcs_url":"https://example.org/layers"},{"id":3,"name":"meta-optional","vcs_url":"https://example.org/optional"}]"#).unwrap(),
        branches: serde_json::from_str(r#"[{"id":11,"layer":1,"actual_branch":"vendor/stable","vcs_subdir":"meta-one","collection":"one"},{"id":12,"layer":2,"collection":"two"},{"id":13,"layer":3,"collection":"optional"}]"#).unwrap(),
        dependencies: serde_json::from_str(r#"[{"layerbranch":11,"dependency":2,"required":true},{"layerbranch":12,"dependency":1,"required":true},{"layerbranch":11,"dependency":3,"required":false}]"#).unwrap(),
    };
    let found = catalog.search("one");
    assert_eq!(found[0].branch.as_deref(), Some("vendor/stable"));
    assert_eq!(found[0].subdir, "meta-one");
    let mut sorted_catalog = catalog.clone();
    sorted_catalog.items.push(Item {
        id: 4,
        name: "aaa-unmapped".into(),
        summary: String::new(),
        description: None,
        vcs_url: "https://example.org/unmapped".into(),
    });
    assert_eq!(
        sorted_catalog.search("").last().unwrap().name,
        "aaa-unmapped"
    );
    let mut result = Vec::new();
    expand(
        &catalog,
        &catalog.items[0],
        &[],
        &BTreeMap::new(),
        &mut HashSet::new(),
        &mut result,
        true,
    )
    .unwrap();
    assert_eq!(
        result.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
        ["meta-two", "meta-one"]
    );
    let providers = BTreeMap::from([("a".into(), vec!["two".into()]), ("b".into(), vec![])]);
    assert!(provided(&providers, &["a".into()], "two"));
    assert!(!provided(&providers, &[], "two"));
    assert_eq!(
        literal(
            "BBFILE_COLLECTIONS += \"one two\"\nLAYERSERIES_COMPAT_one = \"wrynose\"",
            "BBFILE_COLLECTIONS"
        ),
        Some(vec!["one".into(), "two".into()])
    );
    assert!(
        literal(
            "BBFILE_COLLECTIONS = \"${SOMETHING}\"",
            "BBFILE_COLLECTIONS"
        )
        .is_none()
    );
}
#[test]
fn plans_pin_sibling_layers_and_update_the_whole_source() {
    let repository = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(repository.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-b", "vendor"]);
    git(&["config", "user.name", "Layer test"]);
    git(&["config", "user.email", "test@example.org"]);
    for name in ["one", "two"] {
        let dir = repository.path().join(format!("meta-{name}/conf"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("layer.conf"),
            format!("BBFILE_COLLECTIONS += \"{name}\"\nLAYERSERIES_COMPAT_{name} = \"wrynose\"\n"),
        )
        .unwrap();
    }
    git(&["add", "."]);
    git(&["commit", "-m", "initial"]);
    git(&["commit", "--allow-empty", "-m", "tip"]);
    let url = repository.path().to_str().unwrap().to_owned();
    let catalog = Catalog {
        release: "wrynose".into(),
        items: vec![
            Item {
                id: 1,
                name: "meta-one".into(),
                summary: String::new(),
                description: None,
                vcs_url: url.clone(),
            },
            Item {
                id: 2,
                name: "meta-two".into(),
                summary: String::new(),
                description: None,
                vcs_url: url.clone(),
            },
        ],
        branches: vec![
            Branch {
                id: 11,
                layer: 1,
                actual_branch: "vendor".into(),
                vcs_subdir: "meta-one".into(),
                collection: Some("one".into()),
            },
            Branch {
                id: 12,
                layer: 2,
                actual_branch: "vendor".into(),
                vcs_subdir: "meta-two".into(),
                collection: Some("two".into()),
            },
        ],
        dependencies: vec![Dependency {
            layerbranch: 11,
            dependency: 2,
            required: true,
        }],
    };
    assert!(
        prepare_add(
            root.path(),
            &catalog,
            &[],
            &BTreeMap::new(),
            "meta-one",
            None,
            &[],
            false,
            &|| false
        )
        .is_err()
    );
    let messages = std::cell::RefCell::new(Vec::new());
    let added = prepare_add_with_subdir(
        root.path(),
        &catalog,
        &[],
        &BTreeMap::new(),
        "meta-one",
        None,
        None,
        &[],
        true,
        &|message| messages.borrow_mut().push(message),
        &|| false,
    )
    .unwrap();
    let messages = messages.into_inner();
    assert!(messages[0].contains("for meta-two (1/2)"));
    assert_eq!(messages[1], "Checking meta-one (2/2)…");
    assert_eq!(messages[2], "Validating layer metadata…");
    let cache = checkout_path(root.path(), &url, &added.sources[0].commit);
    assert!(
        cache
            .parent()
            .unwrap()
            .join("repository.git/shallow")
            .is_file()
    );
    assert_eq!(added.sources.len(), 1);
    assert_eq!(added.sources[0].layers.len(), 2);
    assert!(!added.needs_bitbake);
    fs::write(repository.path().join("README"), "new revision").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "update"]);
    let updated = prepare_update(
        root.path(),
        &catalog,
        &added.sources,
        &BTreeMap::new(),
        &url,
        true,
        &|| false,
    )
    .unwrap();
    assert_ne!(updated.sources[0].commit, added.sources[0].commit);
    assert_eq!(updated.affected, ["meta-one", "meta-two"]);
    assert_eq!(updated.sources[0].layers, added.sources[0].layers);
}

#[test]
fn descriptions_are_loaded_on_demand_without_affecting_search() {
    let catalog = Catalog {
        release: "wrynose".into(),
        items: serde_json::from_str(r#"[
            {"id":1,"name":"one","summary":"short","description":"full details","vcs_url":"https://example.org/one"},
            {"id":2,"name":"two","summary":"fallback","description":null,"vcs_url":"https://example.org/two"},
            {"id":3,"name":"three","summary":"other","vcs_url":"https://example.org/three"},
            {"id":4,"name":"four","summary":"blank fallback","description":"  ","vcs_url":"https://example.org/four"}
        ]"#).unwrap(),
        branches: vec![],
        dependencies: vec![],
    };
    assert_eq!(catalog.description("one"), Some("full details"));
    assert_eq!(catalog.description("two"), Some("fallback"));
    assert_eq!(catalog.description("three"), Some("other"));
    assert_eq!(catalog.description("four"), Some("blank fallback"));
    assert_eq!(catalog.description("missing"), None);
    assert!(catalog.search("full details").is_empty());
    assert_eq!(catalog.search("short")[0].name, "one");
}
