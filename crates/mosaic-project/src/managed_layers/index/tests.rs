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
            &|| false,
            None,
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
        None,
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
        None,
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

#[test]
fn prepares_bundled_dependencies_and_expands_scope_without_git() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().canonicalize().unwrap();
    let framework = tempfile::tempdir().unwrap();
    let repo = framework.path().join("yocto/sources/meta-openembedded");
    for layer in ["meta-oe", "meta-perl", "meta-python"] {
        let conf = repo.join(layer).join("conf");
        fs::create_dir_all(&conf).unwrap();
        fs::write(
            conf.join("layer.conf"),
            format!("BBFILE_COLLECTIONS = \"{layer}\"\nLAYERSERIES_COMPAT_{layer} = \"wrynose\"\n"),
        )
        .unwrap();
    }
    fs::create_dir(project.join("variants")).unwrap();
    fs::write(project.join("variants/a.json"), "{}").unwrap();
    let catalog = Catalog {
        release: "wrynose".into(),
        items: serde_json::from_str(r#"[
            {"id":1,"name":"meta-perl","vcs_url":"https://git.openembedded.org/meta-openembedded"},
            {"id":2,"name":"meta-oe","vcs_url":"https://github.com/openembedded/meta-openembedded.git"},
            {"id":3,"name":"meta-python","vcs_url":"https://github.com/openembedded/meta-openembedded.git"},
            {"id":4,"name":"meta-external","vcs_url":"https://example.invalid/meta-external"}
        ]"#).unwrap(),
        branches: serde_json::from_str(r#"[
            {"id":11,"layer":1,"collection":"meta-perl"},
            {"id":12,"layer":2,"collection":"meta-oe","vcs_subdir":"meta-oe"},
            {"id":13,"layer":3,"collection":"meta-python"},
            {"id":14,"layer":4,"collection":"meta-external"}
        ]"#).unwrap(),
        dependencies: serde_json::from_str(r#"[
            {"layerbranch":11,"dependency":2,"required":true},
            {"layerbranch":11,"dependency":3,"required":true},
            {"layerbranch":14,"dependency":1,"required":true}
        ]"#).unwrap(),
    };
    let mut providers = BTreeMap::from([
        (String::new(), vec!["meta-oe".into()]),
        ("a".into(), vec!["meta-oe".into()]),
    ]);
    let scope = ["a".into()];
    let plan = prepare_add(
        &project,
        &catalog,
        &[],
        &providers,
        "meta-perl",
        None,
        &scope,
        true,
        &|| false,
        Some(framework.path()),
    )
    .unwrap();
    assert_eq!(plan.affected, ["meta-python", "meta-perl"]);
    assert_eq!(plan.sources.len(), 1);
    let source = &plan.sources[0];
    assert_eq!(source.url, "framework://meta-openembedded");
    let serialized = serde_json::to_value(source).unwrap();
    assert!(serialized.get("branch").is_none());
    assert!(serialized.get("commit").is_none());
    assert_eq!(
        serde_json::from_value::<ManagedSource>(serialized).unwrap(),
        *source
    );
    assert_eq!(
        super::super::bundled_layers(framework.path(), &plan.sources, Some("a"))
            .unwrap()
            .len(),
        2
    );
    assert!(
        super::super::bundled_layers(framework.path(), &plan.sources, None)
            .unwrap()
            .is_empty()
    );
    super::super::restore(&project, &plan.sources, Some("a"), &|| false).unwrap();

    providers
        .get_mut("a")
        .unwrap()
        .extend(["meta-perl".into(), "meta-python".into()]);
    let promoted = prepare_add(
        &project,
        &catalog,
        &plan.sources,
        &providers,
        "meta-perl",
        None,
        &[],
        true,
        &|| false,
        Some(framework.path()),
    )
    .unwrap();
    assert!(
        promoted.sources[0]
            .layers
            .iter()
            .all(|layer| layer.variants.is_empty())
    );

    let overridden = prepare_add(
        &project,
        &catalog,
        &[],
        &providers,
        "meta-perl",
        Some("other"),
        &[],
        true,
        &|| false,
        Some(framework.path()),
    )
    .unwrap_err();
    assert!(overridden.to_string().contains("cannot override"));
    let update = prepare_update(
        &project,
        &catalog,
        &plan.sources,
        &providers,
        &source.url,
        true,
        &|| false,
        Some(framework.path()),
    )
    .unwrap_err();
    assert!(update.to_string().contains("updates with Mosaic"));

    fs::remove_file(repo.join("meta-perl/conf/layer.conf")).unwrap();
    let messages = std::cell::RefCell::new(Vec::new());
    let missing = prepare_add_with_subdir(
        &project,
        &catalog,
        &[],
        &BTreeMap::new(),
        "meta-external",
        None,
        None,
        &[],
        true,
        &|message| messages.borrow_mut().push(message),
        &|| false,
        Some(framework.path()),
    )
    .unwrap_err();
    assert!(missing.to_string().contains("framework layer meta-perl"));
    assert!(
        messages
            .into_inner()
            .iter()
            .all(|message| !message.contains("Fetching"))
    );
}

#[cfg(unix)]
#[test]
fn rejects_external_pins_for_framework_aliases_and_escaping_layers() {
    use std::os::unix::fs::symlink;

    let framework = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let repo = framework.path().join("yocto/sources/meta-openembedded");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir(outside.path().join("conf")).unwrap();
    fs::write(outside.path().join("conf/layer.conf"), "").unwrap();
    symlink(outside.path(), repo.join("meta-perl")).unwrap();

    let mut source = ManagedSource {
        url: "https://github.com/openembedded/meta-openembedded.git".into(),
        branch: "wrynose".into(),
        commit: "1".repeat(40),
        layers: vec![ManagedLayer {
            name: "meta-perl".into(),
            subdir: "meta-perl".into(),
            variants: Vec::new(),
        }],
    };
    let error = super::super::validate(std::slice::from_ref(&source)).unwrap_err();
    assert!(error.to_string().contains("framework://meta-openembedded"));
    source.url = "framework://meta-openembedded".into();
    assert!(super::super::validate(std::slice::from_ref(&source)).is_err());
    source.branch.clear();
    source.commit.clear();
    super::super::validate(std::slice::from_ref(&source)).unwrap();
    assert!(bundled_path(framework.path(), &source).is_err());
}
