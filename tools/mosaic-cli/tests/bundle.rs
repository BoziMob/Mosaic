use std::{
    fs::{self, OpenOptions},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const BUNDLE_ID: &str = "hello-application";
const VENDORED_BUNDLE: &str = "apps/hello-application";
const NESTED_BUNDLE: &str = "apps/hello-world";
const FIXTURE_SOURCE: &str = "app/src/main.cpp";

fn mosaic(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mosaic"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "{}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Mosaic Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert_success(&output);
    String::from_utf8(output.stdout).unwrap().trim().into()
}

#[test]
fn imported_bundle_supplies_local_and_remote_build_inputs_from_a_clean_clone() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    assert_success(&mosaic(
        &root,
        &["project", "new", "upstream", "--hello-world"],
    ));
    assert_success(&mosaic(&root, &["project", "new", "product"]));

    let upstream = root.join("upstream");
    let source_bundle = upstream.join(NESTED_BUNDLE);
    let source = source_bundle.join(FIXTURE_SOURCE);
    let original = fs::read_to_string(&source).unwrap();
    git(&upstream, &["init", "-q", "-b", "stable"]);
    git(&upstream, &["add", "."]);
    git(&upstream, &["commit", "-qm", "Original bundle"]);
    let original_commit = git(&upstream, &["rev-parse", "HEAD"]);
    let updated = format!("{original}\n// Updated source from the stable branch\n");
    fs::write(&source, &updated).unwrap();
    git(&upstream, &["commit", "-qam", "Update source"]);
    let updated_commit = git(&upstream, &["rev-parse", "HEAD"]);
    fs::write(&source, "uncommitted content").unwrap();
    fs::write(source_bundle.join("untracked.txt"), "untracked content").unwrap();

    let import_args = [
        "bundle",
        "import",
        "product",
        "./upstream",
        "--revision",
        &original_commit,
        "--path",
        NESTED_BUNDLE,
    ];
    let product = root.join("product");
    fs::create_dir(product.join(".mosaic")).unwrap();
    let lock = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(product.join(".mosaic/build.lock"))
        .unwrap();
    lock.lock().unwrap();
    let blocked = mosaic(&root, &import_args);
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("already being built"));
    drop(lock);

    let imported = mosaic(&root, &import_args);
    assert_success(&imported);
    assert!(String::from_utf8_lossy(&imported.stderr).contains(&original_commit));
    let vendored = product.join(VENDORED_BUNDLE);
    assert_eq!(
        fs::read_to_string(vendored.join(FIXTURE_SOURCE)).unwrap(),
        original
    );
    let update = mosaic(
        &root,
        &[
            "bundle",
            "update",
            "product",
            BUNDLE_ID,
            "--revision",
            "stable",
        ],
    );
    assert_success(&update);
    assert!(String::from_utf8_lossy(&update.stderr).contains(&updated_commit));
    assert_eq!(
        fs::read_to_string(vendored.join(FIXTURE_SOURCE)).unwrap(),
        updated
    );
    assert!(!vendored.join("untracked.txt").exists());
    assert!(!vendored.join(".git").exists());
    assert_eq!(
        fs::read_dir(product.join(".mosaic/trash")).unwrap().count(),
        0
    );

    git(&product, &["init", "-q"]);
    git(&product, &["add", "."]);
    git(&product, &["commit", "-qm", "Share imported bundle"]);
    fs::rename(&upstream, root.join("offline-upstream")).unwrap();
    git(&root, &["clone", "-q", "product", "clone"]);

    let validated = mosaic(&root, &["project", "validate", "clone"]);
    assert_success(&validated);
    let resolved: serde_json::Value = serde_json::from_slice(&validated.stdout).unwrap();
    assert_eq!(resolved["bundles"], serde_json::json!([BUNDLE_ID]));
    let clone = root.join("clone");
    let clone_bundle = clone.join(VENDORED_BUNDLE);
    assert_eq!(
        fs::read_to_string(clone_bundle.join(FIXTURE_SOURCE)).unwrap(),
        updated
    );

    let remote = mosaic_build::remote::input_manifest(&clone).unwrap();
    for file in [
        "mosaic-app.json",
        "mosaic-git.json",
        "LICENSE",
        "app/CMakeLists.txt",
        FIXTURE_SOURCE,
    ] {
        let path = format!("{VENDORED_BUNDLE}/{file}");
        let input = remote
            .entries
            .iter()
            .find(|entry| entry.path == path)
            .unwrap();
        assert_eq!(input.size, fs::metadata(clone.join(path)).unwrap().len());
    }

    let bitbake = root.join("bitbake");
    fs::write(
        &bitbake,
        "#!/bin/sh\nset -eu\ntest \"$*\" = mc:qemu-dev:mosaic-image\ndir=tmp-qemu-dev/deploy/images/test-machine\nmkdir -p \"$dir\"\nprintf image > \"$dir/mosaic-image-dev-test-machine.wic\"\n",
    )
    .unwrap();
    fs::set_permissions(&bitbake, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(root.clone())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let build_dir = root.join("build");
    let output = Command::new(env!("CARGO_BIN_EXE_mosaic"))
        .args(["project", "build-internal", "--profile", "dev"])
        .env("MOSAIC_INDEPENDENT", "1")
        .env(
            "MOSAIC_ROOT",
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .canonicalize()
                .unwrap(),
        )
        .env("MOSAIC_PROJECT_DIR", &clone)
        .env("MOSAIC_BUILD_DIR", &build_dir)
        .env("MOSAIC_EXPORT_DIR", root.join("export"))
        .env("PATH", path)
        .output()
        .unwrap();
    assert_success(&output);
    let recipe = fs::read_to_string(build_dir.join(
        "generated/meta-mosaic-apps/recipes-apps/mosaic-app-hello-application/mosaic-app-hello-application_0.1.0.bb",
    ))
    .unwrap();
    assert!(recipe.contains(&format!(
        "FILESEXTRAPATHS:prepend := \"{}:\"",
        clone.join("apps").display()
    )));
    assert!(recipe.contains("SRC_URI = \"file://hello-application;unpack=0\""));
    assert!(recipe.contains("S = \"${UNPACKDIR}/hello-application/app\""));
}

#[test]
fn ctrl_c_cancels_a_git_import() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    assert_success(&mosaic(root, &["project", "new", "product"]));

    let git = root.join("git");
    fs::write(
        &git,
        "#!/bin/sh\n: > \"$GIT_STARTED\"\nexec /bin/sleep 15\n",
    )
    .unwrap();
    fs::set_permissions(git, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(root.to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let started = root.join("git-started");
    let mut child = Command::new(env!("CARGO_BIN_EXE_mosaic"))
        .current_dir(root)
        .args([
            "bundle",
            "import",
            "product",
            "https://example.invalid/bundle.git",
            "--revision",
            "HEAD",
        ])
        .env("PATH", path)
        .env("GIT_STARTED", &started)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !started.exists() && child.try_wait().unwrap().is_none() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    if !started.exists() {
        let _ = child.kill();
        panic!("Git did not start: {:?}", child.wait_with_output().unwrap());
    }
    assert_success(
        &Command::new("/bin/kill")
            .args(["-s", "INT", &child.id().to_string()])
            .output()
            .unwrap(),
    );
    let interrupted = child.wait_with_output().unwrap();
    assert!(!interrupted.status.success());
    assert!(String::from_utf8_lossy(&interrupted.stderr).contains("cancelled"));
    assert!(!root.join("product/apps").exists());
}
