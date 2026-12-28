use mosaic_project::{
    Selection, Template, create, open,
    operations::{
        BundleTemplate, GitBundleCancelled, GitBundleImport, create_bundle, git_bundle_source,
        import_git_bundle, save_manifest,
    },
};
use serde_json::json;
use std::{cell::RefCell, fs, path::Path, process::Command};

fn git(directory: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .args([
            "-c",
            "user.name=Bundle Test",
            "-c",
            "user.email=bundle@example.test",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn repository(path: &Path) {
    fs::create_dir(path).unwrap();
    git(
        path,
        &["init", "--initial-branch=main", "--object-format=sha1"],
    );
}

fn commit(path: &Path) -> String {
    git(path, &["add", "-f", "--", "."]);
    git(path, &["commit", "-m", "Update fixture"]);
    git(path, &["rev-parse", "HEAD"])
}

fn write(root: &Path, path: &str, content: impl AsRef<[u8]>) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn bundle(directory: &Path, id: &str) {
    write(directory, "LICENSE", "A test fixture license\n");
    write(
        directory,
        "app/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.19)\n",
    );
    write(directory, "app/source.cpp", "int main() { return 0; }\n");
    write(
        directory,
        "services/collector/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.19)\n",
    );
    write(
        directory,
        "services/collector/collector.service",
        "[Service]\nExecStart=/usr/bin/collector\n",
    );
    write(
        directory,
        "mosaic-app.json",
        serde_json::to_vec_pretty(&json!({
            "schema_version": 2,
            "id": id,
            "name": "Example",
            "version": "0.1",
            "enabled": true,
            "include_in_prod": true,
            "license": "MIT",
            "license_file": "LICENSE",
            "app": {
                "ui_toolkit": "widgets",
                "source_dir": "app",
                "executable": id,
                "arguments": []
            },
            "services": [{
                "id": "collector",
                "source_dir": "services/collector",
                "unit": "services/collector/collector.service",
                "start": "boot",
                "build_system": "cmake"
            }]
        }))
        .unwrap(),
    );
}

fn request(repo: &Path, revision: &str) -> GitBundleImport {
    GitBundleImport {
        url: repo.to_str().unwrap().into(),
        revision: revision.into(),
        path: None,
        update: None,
    }
}

#[test]
fn vendors_the_selected_tree_at_an_exact_revision_without_checkout_filters() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let repo = temp.path().join("source");
    repository(&repo);
    let upstream = repo.join("examples/telemetry");
    bundle(&upstream, "telemetry");
    write(&repo, "other/source", "outside selected bundle");
    write(
        &upstream,
        ".gitattributes",
        "app/source.cpp export-ignore\nlabel export-subst\n",
    );
    write(&upstream, "label", "$Format:%H$\n");
    write(&upstream, ".gitignore", "local-only\nlabel\n");
    write(&upstream, "app/tool.sh", "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            upstream.join("app/tool.sh"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    let hash = commit(&repo);
    write(&upstream, "local-only", "untracked source checkout content");
    git(&repo, &["tag", "-a", "release", "-m", "Example release"]);
    create(&root, None, Template::Empty).unwrap();
    let original_config = fs::read(root.join("mosaic-project.json")).unwrap();

    let progress = RefCell::new(Vec::new());
    let undo = import_git_bundle(&root, &request(&repo, "release"), &|| false, &|message| {
        progress.borrow_mut().push(message.to_owned());
    })
    .unwrap();
    let imported = root.join("apps/telemetry");
    let source = git_bundle_source(&root, "telemetry").unwrap().unwrap();
    assert_eq!(source.commit, hash);
    assert_eq!(source.revision, "release");
    assert_eq!(source.path, "examples/telemetry");
    assert_eq!(source.url, repo.canonicalize().unwrap().to_str().unwrap());
    assert_eq!(
        fs::read_to_string(imported.join("label")).unwrap(),
        "$Format:%H$\n"
    );
    assert_eq!(
        fs::read(imported.join("app/source.cpp")).unwrap(),
        fs::read(upstream.join("app/source.cpp")).unwrap()
    );
    assert!(
        imported
            .join("services/collector/collector.service")
            .is_file()
    );
    for nonexistent in [".git", "local-only", "other"] {
        assert!(!imported.join(nonexistent).exists());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(
            fs::metadata(imported.join("app/tool.sh"))
                .unwrap()
                .permissions()
                .mode()
                & 0o111,
            0
        );
    }
    assert!(progress.borrow().last().unwrap().contains(&hash));

    fs::remove_dir_all(&repo).unwrap();
    assert_eq!(
        fs::read(root.join("mosaic-project.json")).unwrap(),
        original_config
    );
    assert_eq!(
        open(&root, &Selection::default()).unwrap().bundles,
        ["telemetry"]
    );
    let redo = undo.undo(&root).unwrap();
    assert!(!imported.exists());
    let undo = redo.undo(&root).unwrap();
    undo.discard(&root).unwrap();
    assert_eq!(git_bundle_source(&root, "telemetry").unwrap(), Some(source));
}

#[test]
fn chooses_an_explicit_repository_path_when_several_bundles_exist() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let repo = temp.path().join("source");
    repository(&repo);
    bundle(&repo, "top");
    bundle(&repo.join("more/nested"), "nested");
    let hash = commit(&repo);
    create(&root, None, Template::Empty).unwrap();
    let mut import = request(&repo, &hash);

    let error = import_git_bundle(&root, &import, &|| false, &|_| {}).unwrap_err();
    assert!(error.to_string().contains("more/nested"), "{error:#}");
    assert!(!root.join("apps").exists());
    assert!(!root.join(".mosaic").exists());

    import.path = Some("more/nested".into());
    import_git_bundle(&root, &import, &|| false, &|_| {}).unwrap();
    assert_eq!(
        open(&root, &Selection::default()).unwrap().bundles,
        ["nested"]
    );
}

#[test]
fn clean_updates_reuse_the_source_path_and_refuse_local_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let repo = temp.path().join("source");
    repository(&repo);
    let upstream = repo.join("monorepo/telemetry");
    bundle(&upstream, "telemetry");
    write(&upstream, ".gitignore", "*.ignored\n");
    let original_hash = commit(&repo);
    create(&root, None, Template::Empty).unwrap();
    import_git_bundle(&root, &request(&repo, "HEAD"), &|| false, &|_| {})
        .unwrap()
        .discard(&root)
        .unwrap();

    bundle(&repo.join("monorepo/unrelated"), "unrelated");
    write(&upstream, "app/new.cpp", "new source");
    fs::remove_file(upstream.join("app/source.cpp")).unwrap();
    let updated_hash = commit(&repo);
    let mut update = request(&repo, "refs/heads/main");
    update.update = Some("telemetry".into());
    let path = root.join("apps/telemetry");
    let old_source = fs::read(path.join("app/source.cpp")).unwrap();
    let original_provenance = fs::read(path.join("mosaic-git.json")).unwrap();
    let provenance = std::str::from_utf8(&original_provenance).unwrap();
    let canonical_repo = repo.canonicalize().unwrap();
    let repo_path = canonical_repo.to_str().unwrap();
    for edited in [
        provenance.replace(repo_path, &format!("file://{repo_path}")),
        provenance.replace("monorepo/telemetry", "monorepo/unrelated"),
        provenance.replace(&original_hash, &updated_hash),
        provenance.replace("\"HEAD\"", "\"main\""),
        format!("{provenance}\n"),
    ] {
        assert_ne!(edited, provenance);
        write(&path, "mosaic-git.json", &edited);
        let error = import_git_bundle(&root, &update, &|| false, &|message| {
            panic!("update made progress with edited provenance: {message}");
        })
        .unwrap_err();
        assert!(format!("{error:#}").contains("local changes"), "{error:#}");
        assert_eq!(
            fs::read_to_string(path.join("mosaic-git.json")).unwrap(),
            edited
        );
    }
    write(&path, "mosaic-git.json", &original_provenance);
    let check_dirty = || {
        let error = import_git_bundle(&root, &update, &|| false, &|_| {}).unwrap_err();
        assert!(format!("{error:#}").contains("local changes"), "{error:#}");
        assert_eq!(
            fs::read(path.join("mosaic-git.json")).unwrap(),
            original_provenance
        );
        assert!(!path.join("app/new.cpp").exists());
    };

    write(&path, "scratch.ignored", "ignored local addition");
    check_dirty();
    assert_eq!(
        fs::read_to_string(path.join("scratch.ignored")).unwrap(),
        "ignored local addition"
    );
    fs::remove_file(path.join("scratch.ignored")).unwrap();
    fs::create_dir(path.join("empty")).unwrap();
    check_dirty();
    fs::remove_dir(path.join("empty")).unwrap();
    fs::remove_file(path.join("app/source.cpp")).unwrap();
    check_dirty();
    assert!(!path.join("app/source.cpp").exists());
    write(&path, "app/source.cpp", "locally edited");
    check_dirty();
    assert_eq!(
        fs::read_to_string(path.join("app/source.cpp")).unwrap(),
        "locally edited"
    );
    write(&path, "app/source.cpp", &old_source);

    let error = import_git_bundle(&root, &update, &|| false, &|message| {
        if message.starts_with("Installing") {
            write(&path, "late.txt", "external edit during fetch");
        }
    })
    .unwrap_err();
    assert!(format!("{error:#}").contains("local changes"), "{error:#}");
    assert!(path.join("late.txt").is_file());
    fs::remove_file(path.join("late.txt")).unwrap();

    let error = import_git_bundle(&root, &update, &|| !path.exists(), &|_| {}).unwrap_err();
    assert!(
        error.downcast_ref::<GitBundleCancelled>().is_some(),
        "{error:#}"
    );
    assert_eq!(fs::read(path.join("app/source.cpp")).unwrap(), old_source);
    assert_eq!(
        fs::read(path.join("mosaic-git.json")).unwrap(),
        original_provenance
    );

    let undo = import_git_bundle(&root, &update, &|| false, &|_| {}).unwrap();
    assert!(!path.join("app/source.cpp").exists());
    assert!(path.join("app/new.cpp").is_file());
    let source = git_bundle_source(&root, "telemetry").unwrap().unwrap();
    assert_eq!(source.commit, updated_hash);
    assert_eq!(source.path, "monorepo/telemetry");
    assert_eq!(
        open(&root, &Selection::default()).unwrap().bundles,
        ["telemetry"]
    );
    let redo = undo.undo(&root).unwrap();
    assert_eq!(fs::read(path.join("app/source.cpp")).unwrap(), old_source);
    assert_eq!(
        git_bundle_source(&root, "telemetry")
            .unwrap()
            .unwrap()
            .commit,
        original_hash
    );
    redo.undo(&root).unwrap();
    assert_eq!(git_bundle_source(&root, "telemetry").unwrap(), Some(source));
}

#[test]
fn invalid_material_and_conflicts_leave_the_project_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let repo = temp.path().join("source");
    repository(&repo);
    bundle(&repo, "telemetry");
    let valid = commit(&repo);
    fs::remove_file(repo.join("services/collector/CMakeLists.txt")).unwrap();
    let missing_service = commit(&repo);
    fs::remove_file(repo.join("app/CMakeLists.txt")).unwrap();
    let missing_app = commit(&repo);
    create(&root, None, Template::Empty).unwrap();
    let config = fs::read(root.join("mosaic-project.json")).unwrap();

    for (revision, reason) in [
        (&missing_service, "services[0].source_dir"),
        (&missing_app, "CMakeLists.txt"),
    ] {
        let error =
            import_git_bundle(&root, &request(&repo, revision), &|| false, &|_| {}).unwrap_err();
        assert!(format!("{error:#}").contains(reason), "{error:#}");
        assert!(!root.join(".mosaic").exists());
        assert!(!root.join("apps").exists());
    }

    create_bundle(&root, "telemetry", BundleTemplate::Widgets).unwrap();
    let existing = root.join("apps/existing");
    fs::rename(root.join("apps/telemetry"), &existing).unwrap();
    let original = fs::read(existing.join("mosaic-app.json")).unwrap();
    let error = import_git_bundle(&root, &request(&repo, &valid), &|| false, &|_| {}).unwrap_err();
    assert!(
        format!("{error:#}").contains("already declared"),
        "{error:#}"
    );
    assert_eq!(
        fs::read(existing.join("mosaic-app.json")).unwrap(),
        original
    );
    assert_eq!(fs::read(root.join("mosaic-project.json")).unwrap(), config);
    assert!(!root.join("apps/telemetry").exists());
}

#[test]
fn failed_update_restores_the_bundle_required_by_another_bundle() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let repo = temp.path().join("source");
    repository(&repo);
    bundle(&repo, "telemetry");
    let original = commit(&repo);
    create(&root, None, Template::Empty).unwrap();
    import_git_bundle(&root, &request(&repo, &original), &|| false, &|_| {})
        .unwrap()
        .discard(&root)
        .unwrap();
    create_bundle(&root, "consumer", BundleTemplate::Widgets).unwrap();
    let consumer = fs::read(root.join("apps/consumer/mosaic-app.json")).unwrap();
    let mut revised: serde_json::Value = serde_json::from_slice(&consumer).unwrap();
    revised["schema_version"] = 2.into();
    revised["service_refs"] = json!([{"bundle":"telemetry", "service":"collector"}]);
    save_manifest(&root, "consumer", &consumer, &revised).unwrap();
    let confirmed = fs::read(root.join("apps/consumer/mosaic-app.json")).unwrap();
    let installed = root.join("apps/telemetry");
    let before = fs::read(installed.join("mosaic-app.json")).unwrap();
    let mut broken: serde_json::Value = serde_json::from_slice(&before).unwrap();
    broken["services"][0]["id"] = "worker".into();
    write(
        &repo,
        "mosaic-app.json",
        serde_json::to_vec(&broken).unwrap(),
    );
    let bad_revision = commit(&repo);
    let mut update = request(&repo, &bad_revision);
    update.update = Some("telemetry".into());

    let error = import_git_bundle(&root, &update, &|| false, &|_| {}).unwrap_err();
    assert!(
        format!("{error:#}").contains("unknown service telemetry/collector"),
        "{error:#}"
    );
    assert_eq!(fs::read(installed.join("mosaic-app.json")).unwrap(), before);
    assert_eq!(
        fs::read(root.join("apps/consumer/mosaic-app.json")).unwrap(),
        confirmed
    );
    assert_eq!(
        git_bundle_source(&root, "telemetry")
            .unwrap()
            .unwrap()
            .commit,
        original
    );
    assert_eq!(
        open(&root, &Selection::default()).unwrap().bundles,
        ["consumer", "telemetry"]
    );
}

#[test]
fn discard_preserves_recovery_content_that_changed_after_an_update() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let repo = temp.path().join("source");
    repository(&repo);
    bundle(&repo, "telemetry");
    commit(&repo);
    create(&root, None, Template::Empty).unwrap();
    import_git_bundle(&root, &request(&repo, "HEAD"), &|| false, &|_| {})
        .unwrap()
        .discard(&root)
        .unwrap();
    write(&repo, "app/source.cpp", "new source");
    commit(&repo);
    let mut update = request(&repo, "HEAD");
    update.update = Some("telemetry".into());
    let undo = import_git_bundle(&root, &update, &|| false, &|_| {}).unwrap();
    let backup = fs::read_dir(root.join(".mosaic/trash"))
        .unwrap()
        .map(|entry| entry.unwrap().path().join("content"))
        .find(|directory| directory.is_dir())
        .unwrap();
    write(
        &backup,
        "app/source.cpp",
        "external write to the previous source",
    );
    assert!(format!("{:#}", undo.discard(&root).unwrap_err()).contains("local changes"));
    assert_eq!(
        fs::read_to_string(backup.join("app/source.cpp")).unwrap(),
        "external write to the previous source"
    );
    assert_eq!(
        fs::read_to_string(root.join("apps/telemetry/app/source.cpp")).unwrap(),
        "new source"
    );
}

#[test]
fn cancellation_before_install_is_typed_and_cleans_task_state() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let repo = temp.path().join("source");
    repository(&repo);
    bundle(&repo, "telemetry");
    commit(&repo);
    create(&root, None, Template::Empty).unwrap();
    let cancelled = std::cell::Cell::new(false);
    let error = import_git_bundle(
        &root,
        &request(&repo, "HEAD"),
        &|| cancelled.get(),
        &|message| {
            if message.starts_with("Installing") {
                cancelled.set(true);
            }
        },
    )
    .unwrap_err();
    assert!(
        error.downcast_ref::<GitBundleCancelled>().is_some(),
        "{error:#}"
    );
    assert!(!root.join("apps").exists());
    assert!(!root.join(".mosaic").exists());
}

#[test]
fn rejects_unsafe_sources_without_vendoring_them() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let repo = temp.path().join("source");
    repository(&repo);
    bundle(&repo, "telemetry");
    write(
        &repo,
        "app/data",
        "version https://git-lfs.github.com/spec/v1\noid sha256:0123456789\nsize 123\n",
    );
    let lfs = commit(&repo);
    #[cfg(unix)]
    let linked = {
        fs::remove_file(repo.join("app/data")).unwrap();
        std::os::unix::fs::symlink("../../outside", repo.join("app/link")).unwrap();
        commit(&repo)
    };
    #[cfg(unix)]
    fs::remove_file(repo.join("app/link")).unwrap();
    #[cfg(not(unix))]
    fs::remove_file(repo.join("app/data")).unwrap();
    git(&repo, &["add", "-u"]);
    git(
        &repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{lfs},app/submodule"),
        ],
    );
    git(&repo, &["commit", "-m", "Add embedded repository link"]);
    let nested = git(&repo, &["rev-parse", "HEAD"]);
    create(&root, None, Template::Empty).unwrap();

    let import = |request| import_git_bundle(&root, &request, &|| false, &|_| {}).unwrap_err();
    assert!(format!("{:#}", import(request(&repo, &lfs))).contains("Git LFS"));
    #[cfg(unix)]
    assert!(format!("{:#}", import(request(&repo, &linked))).contains("symlinks"));
    assert!(format!("{:#}", import(request(&repo, &nested))).contains("submodules"));
    let mut unsafe_request = request(&repo, "HEAD");
    unsafe_request.url = "ext::unsafe".into();
    assert!(
        import(unsafe_request)
            .to_string()
            .contains("invalid Git SSH")
    );
    let mut unsafe_request = request(&repo, "HEAD");
    unsafe_request.path = Some("../elsewhere".into());
    assert!(
        import(unsafe_request)
            .to_string()
            .contains("repository-relative")
    );
    let unsafe_request = request(&repo, "+refs/heads/main");
    assert!(import(unsafe_request).to_string().contains("Git branch"));
    assert!(
        import(request(&repo, "missing-ref"))
            .to_string()
            .contains("Git fetch failed")
    );
    assert!(!root.join("apps").exists());
    assert!(!root.join(".mosaic").exists());
}

#[test]
fn imports_a_full_sha256_revision_from_a_file_url() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let repo = temp.path().join("source");
    fs::create_dir(&repo).unwrap();
    git(
        &repo,
        &["init", "--initial-branch=main", "--object-format=sha256"],
    );
    bundle(&repo, "telemetry");
    let hash = commit(&repo);
    assert_eq!(hash.len(), 64);
    create(&root, None, Template::Empty).unwrap();
    let mut import = request(&repo, &hash);
    import.url = format!("file://{}", repo.canonicalize().unwrap().display());
    import_git_bundle(&root, &import, &|| false, &|_| {}).unwrap();
    assert_eq!(
        git_bundle_source(&root, "telemetry")
            .unwrap()
            .unwrap()
            .commit,
        hash
    );
}
