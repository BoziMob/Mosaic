use mosaic_project::{
    Selection, Template, create,
    managed_layers::{
        ManagedLayer, ManagedSource, branches, checkout_branch, checkout_path, is_ancestor,
        prune_unused_checkouts, restore,
    },
    open, open_for_edit, open_with_managed_layers,
    operations::save_managed_layers,
};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn repository(root: &Path) -> String {
    fs::create_dir_all(root.join("meta-example/conf")).unwrap();
    fs::write(root.join("meta-example/conf/layer.conf"), "# fixture\n").unwrap();
    fs::write(root.join("meta-example/conf/machine.conf"), "# fixture\n").unwrap();
    git(root, &["init", "-b", "main"]);
    git(root, &["config", "user.email", "test@example.invalid"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial"]);
    git(root, &["rev-parse", "HEAD"])
}

fn source(url: &Path, commit: String) -> ManagedSource {
    ManagedSource {
        url: url.to_str().unwrap().into(),
        branch: "main".into(),
        commit,
        layers: vec![ManagedLayer {
            name: "meta-example".into(),
            subdir: "meta-example".into(),
            variants: vec![],
        }],
    }
}

#[test]
fn restored_layers_are_pinned_portable_and_undoable() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    let commit = repository(&remote);
    create(&root, None, Template::Empty).unwrap();
    let source = source(&remote, commit);
    assert!(
        open_with_managed_layers(&root, &Selection::default(), std::slice::from_ref(&source))
            .is_err()
    );
    restore(&root, std::slice::from_ref(&source), None, &|| false).unwrap();
    let file = root.join("mosaic-project.json");
    let before = fs::read(&file).unwrap();
    let undo = save_managed_layers(&root, &before, std::slice::from_ref(&source)).unwrap();
    let resolved = open(&root, &Selection::default()).unwrap();
    assert!(resolved.project.layers.is_empty());
    assert_eq!(resolved.layers.len(), 1);
    assert!(
        root.join(&resolved.layers[0])
            .join("conf/layer.conf")
            .is_file()
    );
    assert!(checkout_path(&root, &source.url, &source.commit).is_absolute());
    let saved = fs::read_to_string(&file).unwrap();
    assert!(!saved.contains(".mosaic/"));
    fs::rename(&remote, temp.path().join("offline")).unwrap();
    restore(&root, &[source], None, &|| false).unwrap();
    undo.undo(&root).unwrap();
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn branch_updates_share_repository_and_preserve_pinned_checkout() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    let first = repository(&remote);
    create(&root, None, Template::Empty).unwrap();
    let url = remote.to_str().unwrap();
    assert_eq!(
        checkout_branch(&root, url, "main", &|| false).unwrap(),
        first
    );
    fs::write(remote.join("new-file"), "update").unwrap();
    git(&remote, &["add", "."]);
    git(&remote, &["commit", "-m", "update"]);
    let second = checkout_branch(&root, url, "main", &|| false).unwrap();
    assert_ne!(first, second);
    assert!(is_ancestor(&root, url, &first, &second, &|| false).unwrap());
    assert!(!is_ancestor(&root, url, &second, &first, &|| false).unwrap());
    assert!(checkout_path(&root, url, &first).is_dir());
    assert_eq!(
        fs::read_dir(root.join(".mosaic/layers")).unwrap().count(),
        1
    );
}

#[test]
fn pruning_keeps_project_references_and_modified_checkouts() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    repository(&remote);
    create(&root, None, Template::Empty).unwrap();
    let url = remote.to_str().unwrap();
    let stage = |message: &str| {
        fs::write(remote.join("revision"), message).unwrap();
        git(&remote, &["add", "."]);
        git(&remote, &["commit", "-m", message]);
        checkout_branch(&root, url, "main", &|| false).unwrap()
    };
    let old = source(&remote, stage("old pin"));
    let file = root.join("mosaic-project.json");
    save_managed_layers(&root, &fs::read(&file).unwrap(), std::slice::from_ref(&old)).unwrap();
    let variant_checkout = checkout_path(&root, url, &stage("variant"));
    let modified = checkout_path(&root, url, &stage("local edits"));
    fs::write(modified.join("local-edit"), "keep me").unwrap();
    let current = source(&remote, stage("current pin"));
    let active = checkout_path(&root, url, &current.commit);
    let undo = save_managed_layers(
        &root,
        &fs::read(&file).unwrap(),
        std::slice::from_ref(&current),
    )
    .unwrap();
    let old_checkout = checkout_path(&root, url, &old.commit);
    assert!(old_checkout.is_dir());
    let redo = undo.undo(&root).unwrap();
    assert_eq!(
        open(&root, &Selection::default())
            .unwrap()
            .project
            .managed_layers
            .as_slice(),
        std::slice::from_ref(&old)
    );
    redo.undo(&root).unwrap();

    fs::create_dir(root.join("variants")).unwrap();
    let manual_layer = variant_checkout
        .strip_prefix(&root)
        .unwrap()
        .join("meta-example");
    fs::write(
        root.join("variants/manual.json"),
        serde_json::json!({"schema_version": 1, "layers": [manual_layer]}).to_string(),
    )
    .unwrap();
    let preview = checkout_path(&root, url, &stage("cancelled preview"));
    let unknown = preview.parent().unwrap().join("user-files");
    fs::create_dir(&unknown).unwrap();
    prune_unused_checkouts(&root).unwrap();
    prune_unused_checkouts(&root).unwrap();

    assert!(!old_checkout.exists());
    assert!(!preview.exists());
    assert!(active.is_dir());
    assert!(variant_checkout.is_dir());
    assert!(modified.join("local-edit").is_file());
    assert!(unknown.is_dir());
    assert!(preview.parent().unwrap().join("repository.git").is_dir());

    fs::rename(&remote, temp.path().join("offline")).unwrap();
    restore(&root, &[old], None, &|| false).unwrap();
    assert!(old_checkout.is_dir());
}

#[test]
fn rejects_modified_checkouts_and_cancellation() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    let commit = repository(&remote);
    create(&root, None, Template::Empty).unwrap();
    let source = source(&remote, commit);
    assert!(restore(&root, std::slice::from_ref(&source), None, &|| true).is_err());
    assert!(!root.join(".mosaic/layers").exists());
    restore(&root, std::slice::from_ref(&source), None, &|| false).unwrap();
    let checkout = checkout_path(&root, &source.url, &source.commit);
    fs::write(checkout.join("untracked"), "local change").unwrap();
    assert!(restore(&root, std::slice::from_ref(&source), None, &|| false).is_err());
    assert!(open_with_managed_layers(&root, &Selection::default(), &[source]).is_err());
    assert_eq!(
        fs::read_to_string(checkout.join("untracked")).unwrap(),
        "local change"
    );
}

#[test]
fn variant_scopes_are_validated_without_serializing_local_paths() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    let commit = repository(&remote);
    create(&root, None, Template::Empty).unwrap();
    fs::create_dir(root.join("variants")).unwrap();
    fs::write(root.join("variants/field.json"), r#"{"schema_version":1}"#).unwrap();
    let mut source = source(&remote, commit);
    source.layers[0].variants = vec!["field".into()];
    restore(&root, std::slice::from_ref(&source), None, &|| false).unwrap();
    assert!(!root.join(".mosaic/layers").exists());
    let file = root.join("mosaic-project.json");
    let before = fs::read(&file).unwrap();
    assert!(save_managed_layers(&root, &before, std::slice::from_ref(&source)).is_err());
    restore(&root, std::slice::from_ref(&source), Some("field"), &|| {
        false
    })
    .unwrap();
    save_managed_layers(&root, &before, std::slice::from_ref(&source)).unwrap();
    assert!(
        open(&root, &Selection::default())
            .unwrap()
            .layers
            .is_empty()
    );
    let selection = Selection {
        variant: Some("field".into()),
        ..Selection::default()
    };
    assert_eq!(open(&root, &selection).unwrap().layers.len(), 1);
    fs::remove_dir_all(checkout_path(&root, &source.url, &source.commit)).unwrap();
    assert!(open(&root, &selection).is_err());
    assert!(open_for_edit(&root, &selection).is_ok());
    let before = fs::read(&file).unwrap();
    source.layers[0].variants = vec!["unknown".into()];
    assert!(save_managed_layers(&root, &before, &[source]).is_err());
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn malformed_sources_and_traversal_are_rejected_before_git() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    let commit = repository(&remote);
    create(&root, None, Template::Empty).unwrap();
    let valid = source(&remote, commit);
    for mutate in 0..6 {
        let mut source = valid.clone();
        match mutate {
            0 => source.url = "ext::bad".into(),
            1 => source.branch = "--upload-pack=bad".into(),
            2 => source.commit = "HEAD".into(),
            3 => source.layers[0].subdir = "../outside".into(),
            4 => source.layers[0].subdir = "/outside".into(),
            _ => source.layers.push(source.layers[0].clone()),
        }
        assert!(restore(&root, &[source], None, &|| false).is_err());
    }
    assert!(!root.join(".mosaic/layers").exists());
    assert!(
        checkout_path(&root, "anything", "../../escape").starts_with(root.join(".mosaic/layers"))
    );
}

#[cfg(unix)]
#[test]
fn refuses_cache_symlinks_without_writing_outside_project() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    let commit = repository(&remote);
    create(&root, None, Template::Empty).unwrap();
    let source = source(&remote, commit);
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::create_dir(root.join(".mosaic")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join(".mosaic/layers")).unwrap();
    assert!(restore(&root, &[source], None, &|| false).is_err());
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
}

#[test]
fn cached_sources_restore_offline_and_project_can_move() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    let commit = repository(&remote);
    create(&root, None, Template::Empty).unwrap();
    let source = source(&remote, commit);
    restore(&root, std::slice::from_ref(&source), None, &|| false).unwrap();
    fs::remove_dir_all(checkout_path(&root, &source.url, &source.commit)).unwrap();
    fs::rename(&remote, temp.path().join("offline")).unwrap();
    restore(&root, std::slice::from_ref(&source), None, &|| false).unwrap();
    let file = root.join("mosaic-project.json");
    save_managed_layers(
        &root,
        &fs::read(&file).unwrap(),
        std::slice::from_ref(&source),
    )
    .unwrap();
    let moved = temp.path().join("relocated-project");
    fs::rename(&root, &moved).unwrap();
    restore(&moved, std::slice::from_ref(&source), None, &|| false).unwrap();
    assert_eq!(open(&moved, &Selection::default()).unwrap().layers.len(), 1);
    let checkout = checkout_path(&moved, &source.url, &source.commit);
    assert!(checkout.join(".git").is_dir());
    assert!(!checkout.join(".git/objects/info/alternates").exists());
}

#[test]
fn editable_resolution_checks_custom_targets_when_pinned_checkouts_exist() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    repository(&remote);
    fs::create_dir_all(remote.join("meta-example/conf/machine")).unwrap();
    fs::write(
        remote.join("meta-example/conf/machine/board.conf"),
        "# machine\n",
    )
    .unwrap();
    git(&remote, &["add", "."]);
    git(&remote, &["commit", "-m", "board"]);
    let source = source(&remote, git(&remote, &["rev-parse", "HEAD"]));
    create(&root, None, Template::Empty).unwrap();
    let file = root.join("mosaic-project.json");
    let mut config = open(&root, &Selection::default()).unwrap().project;
    config.targets = vec!["board".into()];
    config.managed_layers = vec![source.clone()];
    fs::write(&file, serde_json::to_vec(&config).unwrap()).unwrap();
    // A missing pinned checkout permits editing before restoration.
    assert!(open_for_edit(&root, &Selection::default()).is_ok());
    restore(&root, std::slice::from_ref(&source), None, &|| false).unwrap();
    let resolved = open_for_edit(&root, &Selection::default()).unwrap();
    assert_eq!(resolved.targets, ["board"]);
    assert_eq!(resolved.layers.len(), 1);
    config.targets = vec!["typo".into()];
    fs::write(&file, serde_json::to_vec(&config).unwrap()).unwrap();
    assert!(
        open_for_edit(&root, &Selection::default())
            .unwrap_err()
            .to_string()
            .contains("unknown target")
    );
    let checkout = checkout_path(&root, &source.url, &source.commit);
    fs::write(checkout.join("local-change"), "dirty").unwrap();
    // Dirty content does not excuse an unrelated invalid target.
    assert!(open_for_edit(&root, &Selection::default()).is_err());
    config.targets = vec!["board".into()];
    fs::write(&file, serde_json::to_vec(&config).unwrap()).unwrap();
    assert!(open_for_edit(&root, &Selection::default()).is_ok());
    assert!(open(&root, &Selection::default()).is_err());
    fs::remove_file(checkout.join("local-change")).unwrap();
    git(&checkout, &["checkout", "HEAD~1"]);
    config.targets = vec!["qemu".into()];
    fs::write(&file, serde_json::to_vec(&config).unwrap()).unwrap();
    // A stale checkout remains editable; strict resolution reports its changed revision.
    assert!(open_for_edit(&root, &Selection::default()).is_ok());
    assert!(
        open(&root, &Selection::default())
            .unwrap_err()
            .to_string()
            .contains("revision changed")
    );
}

#[test]
fn remote_branches_are_sorted_and_listing_creates_no_cache() {
    let temp = tempfile::tempdir().unwrap();
    let remote = temp.path().join("remote");
    let root = temp.path().join("project");
    repository(&remote);
    git(&remote, &["branch", "release/stable"]);
    git(&remote, &["branch", "alpha"]);
    git(&remote, &["tag", "not-a-branch"]);
    create(&root, None, Template::Empty).unwrap();
    let url = remote.to_str().unwrap();
    assert_eq!(
        branches(&root, url, &|| false).unwrap(),
        ["alpha", "main", "release/stable"]
    );
    assert!(!root.join(".mosaic/layers").exists());
    assert!(branches(&root, "--upload-pack=invalid", &|| false).is_err());
    assert!(
        branches(&root, url, &|| true)
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert!(!root.join(".mosaic/layers").exists());
}
