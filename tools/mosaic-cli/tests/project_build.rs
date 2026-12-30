#![cfg(unix)]

use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const DOCKER: &str = r#"#!/usr/bin/env python3
import json, os, pathlib, subprocess, sys
args = sys.argv[1:]
log = pathlib.Path(os.environ["FAKE_LOG"])
state = pathlib.Path(os.environ["FAKE_STATE"])
volumes = json.loads(state.read_text()) if state.exists() else []
record = {"args": args}
if args and args[0] == "compose":
    files = [args[i + 1] for i, arg in enumerate(args[:-1]) if arg == "-f"]
    if len(files) >= 2:
        record["compose"] = json.loads(pathlib.Path(files[1]).read_text())
with log.open("a") as out:
    out.write(json.dumps(record) + "\n")
if args[:2] == ["context", "inspect"]:
    print(os.environ.get("FAKE_ENDPOINT", "unix:///var/run/docker.sock"))
elif args[:1] == ["info"] and os.environ.get("FAKE_STOPPED"):
    print("daemon unavailable", file=sys.stderr)
    sys.exit(1)
elif args[:2] == ["image", "inspect"] and os.environ.get("FAKE_NO_IMAGE"):
    sys.exit(1)
elif args[:2] == ["volume", "create"]:
    if args[-1] not in volumes:
        volumes.append(args[-1])
    state.write_text(json.dumps(volumes))
elif args[:2] == ["volume", "ls"]:
    print("\n".join(volumes))
elif args[:2] == ["volume", "rm"]:
    volumes.remove(args[-1])
    state.write_text(json.dumps(volumes))
elif args and args[0] == "compose" and "--managed-layers" in args:
    mounts = {v["target"]: v["source"] for v in record["compose"]["services"]["builder"]["volumes"]}
    builder_args = args[args.index("--managed-layers"):]
    builder_args[1] = mounts[builder_args[1]]
    environment = dict(os.environ, MOSAIC_INDEPENDENT="1",
                       MOSAIC_PROJECT_DIR=mounts["/project"], MOSAIC_BUILD_DIR=mounts["/build"])
    sys.exit(subprocess.call([os.environ["FAKE_MOSAIC"], "project", "build-internal", *builder_args], env=environment))
elif args and args[0] == "compose" and "--name" in args:
    mount = next(v for v in record["compose"]["services"]["builder"]["volumes"] if v["target"] == "/export")
    for i, arg in enumerate(args):
        if arg == "--target" and args[i + 1] != os.environ.get("FAKE_SKIP_TARGET"):
            target = pathlib.Path(mount["source"]) / args[i + 1]
            target.mkdir(parents=True)
            kind = args[args.index("--kind") + 1] if "--kind" in args else "image"
            if kind != "sdk":
                (target / "image.wic").write_text(os.environ.get("FAKE_IMAGE", "first"))
            if kind != "image":
                (target / "sdk").mkdir()
                (target / "sdk" / "toolchain.sh").write_text(os.environ.get("FAKE_IMAGE", "first"))
    print("BitBake completed")
elif args[:1] == ["info"]:
    print("fake Docker")
"#;

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    bin: PathBuf,
    framework: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let bin = root.join("bin");
        let framework = root.join("framework");
        fs::create_dir_all(&bin).unwrap();
        for name in [
            "yocto/sources/openembedded-core/oe-init-build-env",
            "yocto/sources/bitbake/bin/bitbake",
            "compose.project.yml",
        ] {
            let path = framework.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        for (name, script) in [
            ("docker", DOCKER),
            ("id", "#!/bin/sh\nprintf '1000\\n'\n"),
            (
                "df",
                "#!/bin/sh\nprintf 'Filesystem 1024-blocks Used Available Capacity Mounted\n/test 999999999 0 %s 0%% /\n' \"${FAKE_FREE_KIB:-999999999}\"\n",
            ),
        ] {
            let path = bin.join(name);
            fs::write(&path, script).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self {
            _temp: temp,
            root,
            bin,
            framework,
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mosaic"));
        let path = std::env::join_paths(
            std::iter::once(self.bin.clone())
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        cmd.env("PATH", path)
            .env("MOSAIC_ROOT", &self.framework)
            .env("FAKE_LOG", self.root.join("calls"))
            .env("FAKE_STATE", self.root.join("volumes"))
            .env_remove("BUILD_PLATFORM")
            .env_remove("DOCKER_HOST")
            .env_remove("DOCKER_CONTEXT")
            .env_remove("DOCKER_TLS_VERIFY")
            .env_remove("DOCKER_CERT_PATH")
            .env_remove("FAKE_SKIP_TARGET")
            .env_remove("FAKE_IMAGE")
            .env_remove("FAKE_ENDPOINT")
            .env_remove("FAKE_STOPPED")
            .env_remove("FAKE_NO_IMAGE")
            .env_remove("FAKE_FREE_KIB");
        cmd
    }

    fn project(&self, parent: &str) -> PathBuf {
        let path = self.root.join(parent).join("demo");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let output = self
            .command()
            .args(["project", "new"])
            .arg(&path)
            .args(["--name", "Demo"])
            .output()
            .unwrap();
        assert_success(&output);
        let manifest = path.join("mosaic-project.json");
        let mut config: Value =
            serde_json::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
        config["targets"] = json!(["qemu", "raspberrypi"]);
        fs::write(manifest, serde_json::to_vec(&config).unwrap()).unwrap();
        path
    }

    fn calls(&self) -> Vec<Value> {
        fs::read_to_string(self.root.join("calls"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "stdout: {}\\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn artifact(project: &Path, target: &str) -> PathBuf {
    project.join(format!("build/artifacts/base/{target}/prod/image.wic"))
}

#[test]
fn builds_and_cleans_same_named_projects_independently() {
    let fixture = Fixture::new();
    let first = fixture.project("one");
    let second = fixture.project("two");
    for project in [&first, &second] {
        let output = fixture
            .command()
            .args(["project", "build"])
            .arg(project)
            .args([
                "--profile",
                "prod",
                "--target",
                "qemu",
                "--target",
                "raspberrypi",
                "--jobs",
                "2",
                "--sstate-mirror",
                "https://cache.example.com/sstate",
                "--sstate-mirror",
                "file:///mirrors/sstate",
                "--source-mirror",
                "https://cache.example.com/sources",
                "--hash-server-upstream",
                "hash.example.com:8686",
            ])
            .output()
            .unwrap();
        assert_success(&output);
        let events: Vec<Value> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events.last().unwrap()["type"], "published");
        assert_eq!(
            events.last().unwrap()["targets"],
            json!(["qemu", "raspberrypi"])
        );
        for target in ["qemu", "raspberrypi"] {
            assert_eq!(
                fs::read_to_string(artifact(project, target)).unwrap(),
                "first"
            );
        }
    }
    let calls = fixture.calls();
    let runs: Vec<_> = calls
        .iter()
        .filter(|call| {
            call["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|arg| arg.as_str().is_some_and(|s| s.starts_with("mosaic-job-")))
        })
        .collect();
    assert_eq!(runs.len(), 2);
    for run in &runs {
        let args = run["args"].as_array().unwrap();
        let strings: Vec<_> = args.iter().map(|arg| arg.as_str().unwrap()).collect();
        let builder = strings.iter().position(|arg| *arg == "builder").unwrap();
        assert_eq!(
            &strings[builder + 1..],
            [
                "--profile",
                "prod",
                "--target",
                "qemu",
                "--target",
                "raspberrypi",
                "--jobs",
                "2",
                "--sstate-mirror",
                "https://cache.example.com/sstate",
                "--sstate-mirror",
                "file:///mirrors/sstate",
                "--source-mirror",
                "https://cache.example.com/sources",
                "--hash-server-upstream",
                "hash.example.com:8686",
            ]
        );
    }
    let volumes = |run: &Value| {
        run["compose"]["volumes"]["project-build"]["name"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first_volume = volumes(runs[0]);
    let second_volume = volumes(runs[1]);
    assert_ne!(first_volume, second_volume);
    assert_eq!(
        runs[0]["compose"]["volumes"]["downloads"],
        runs[1]["compose"]["volumes"]["downloads"]
    );
    let output = fixture
        .command()
        .args(["project", "clean"])
        .arg(&first)
        .args(["--profile", "prod"])
        .output()
        .unwrap();
    assert_success(&output);
    let volumes: Vec<String> =
        serde_json::from_str(&fs::read_to_string(fixture.root.join("volumes")).unwrap()).unwrap();
    assert!(!volumes.contains(&first_volume));
    assert!(volumes.contains(&second_volume));
    assert!(artifact(&second, "qemu").is_file());
}

#[test]
fn failed_export_preserves_previous_images() {
    let fixture = Fixture::new();
    let project = fixture.project("one");
    let build = || {
        let mut cmd = fixture.command();
        cmd.args(["project", "build"])
            .arg(&project)
            .args(["--profile", "prod"]);
        cmd
    };
    assert_success(&build().output().unwrap());
    let output = build()
        .env("FAKE_SKIP_TARGET", "raspberrypi")
        .env("FAKE_IMAGE", "new")
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("export"));
    let events: Vec<Value> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events.last().unwrap()["type"], "failed");
    for target in ["qemu", "raspberrypi"] {
        assert_eq!(
            fs::read_to_string(artifact(&project, target)).unwrap(),
            "first"
        );
    }
}

fn build_command(fixture: &Fixture, project: &Path) -> Command {
    let mut cmd = fixture.command();
    cmd.args(["project", "build"]).arg(project);
    cmd
}

fn assert_failure(output: Output, message: &str) {
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(message), "{stderr}");
}

#[test]
fn rejects_unavailable_remote_and_underprovisioned_builds() {
    let fixture = Fixture::new();
    let project = fixture.project("one");
    let empty_path = fixture.root.join("empty-path");
    fs::create_dir(&empty_path).unwrap();
    assert_failure(
        build_command(&fixture, &project)
            .env("PATH", empty_path)
            .output()
            .unwrap(),
        "install Docker with Compose",
    );
    assert_failure(
        build_command(&fixture, &project)
            .env("FAKE_STOPPED", "1")
            .output()
            .unwrap(),
        "Docker is stopped",
    );
    assert_failure(
        build_command(&fixture, &project)
            .env("FAKE_ENDPOINT", "ssh://remote")
            .output()
            .unwrap(),
        "only local Docker",
    );
    assert_failure(
        build_command(&fixture, &project)
            .env("DOCKER_HOST", "tcp://remote:2375")
            .output()
            .unwrap(),
        "only local Docker",
    );
    assert_failure(
        build_command(&fixture, &project)
            .env("FAKE_FREE_KIB", "100")
            .output()
            .unwrap(),
        "10 GiB",
    );
    assert!(!fixture.calls().iter().any(|call| {
        call["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|arg| arg == "--name")
    }));
}

#[test]
fn validates_project_jobs_and_lock_before_docker() {
    let fixture = Fixture::new();
    let project = fixture.project("one");
    assert_failure(
        build_command(&fixture, &project)
            .args(["--jobs", "0"])
            .output()
            .unwrap(),
        "jobs must be greater",
    );
    fs::create_dir_all(project.join(".mosaic")).unwrap();
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(project.join(".mosaic/build.lock"))
        .unwrap();
    lock.lock().unwrap();
    assert_failure(
        build_command(&fixture, &project).output().unwrap(),
        "already being built",
    );
    drop(lock);
    fs::write(project.join("mosaic-project.json"), "{}").unwrap();
    assert_failure(
        build_command(&fixture, &project).output().unwrap(),
        "mosaic_version",
    );
    assert!(!fixture.root.join("calls").exists());
}

#[test]
fn build_restores_pinned_layers_and_rebuild_reuses_them_offline() {
    let fixture = Fixture::new();
    let project = fixture.project("fresh");
    let upstream = fixture.root.join("upstream");
    fs::create_dir_all(upstream.join("meta-test/conf")).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&upstream)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert_success(&output);
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-b", "wrynose"]);
    let conf = upstream.join("meta-test/conf/layer.conf");
    fs::write(&conf, "BBFILE_COLLECTIONS += \"test\"\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "pinned"]);
    let commit = git(&["rev-parse", "HEAD"]);
    fs::write(&conf, "BBFILE_COLLECTIONS += \"changed\"\n").unwrap();
    git(&["commit", "-am", "upstream moved"]);

    let manifest = project.join("mosaic-project.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    data["managed_layers"] = json!([{
        "url": upstream.to_str().unwrap(),
        "branch": "wrynose",
        "commit": commit,
        "layers": [{"name": "meta-test", "subdir": "meta-test", "variants": []}],
    }]);
    fs::write(&manifest, serde_json::to_vec(&data).unwrap()).unwrap();
    let checkout = mosaic_project::managed_layers::checkout_path(
        &project,
        upstream.to_str().unwrap(),
        &commit,
    );
    assert!(!checkout.exists());
    let output = build_command(&fixture, &project).output().unwrap();
    assert_success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains(&commit));
    assert_eq!(
        fs::read_to_string(checkout.join("meta-test/conf/layer.conf")).unwrap(),
        "BBFILE_COLLECTIONS += \"test\"\n"
    );

    fs::rename(&upstream, fixture.root.join("offline-upstream")).unwrap();
    let output = fixture
        .command()
        .args(["project", "rebuild"])
        .arg(&project)
        .output()
        .unwrap();
    assert_success(&output);
    let after: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    assert_eq!(after, data);

    let candidate = fixture.root.join("candidate.json");
    fs::write(
        &candidate,
        serde_json::to_vec(&data["managed_layers"]).unwrap(),
    )
    .unwrap();
    data.as_object_mut().unwrap().remove("managed_layers");
    let before_parse = serde_json::to_vec(&data).unwrap();
    fs::write(&manifest, &before_parse).unwrap();
    let bitbake = fixture.bin.join("bitbake");
    fs::write(&bitbake, "#!/bin/sh\n[ \"$#\" -eq 1 ] && [ \"$1\" = -p ]\n").unwrap();
    fs::set_permissions(&bitbake, fs::Permissions::from_mode(0o755)).unwrap();
    let build = fixture.root.join("parse-build");
    let export = fixture.root.join("parse-export");
    let framework = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let output = fixture
        .command()
        .args([
            "project",
            "build-internal",
            "--profile",
            "dev",
            "--managed-layers",
        ])
        .arg(&candidate)
        .env("MOSAIC_INDEPENDENT", "1")
        .env("MOSAIC_ROOT", framework)
        .env("MOSAIC_PROJECT_DIR", &project)
        .env("MOSAIC_BUILD_DIR", &build)
        .env("MOSAIC_EXPORT_DIR", &export)
        .output()
        .unwrap();
    assert_success(&output);
    let layers = fs::read_to_string(build.join("conf/bblayers.conf")).unwrap();
    assert!(layers.contains(checkout.join("meta-test").to_str().unwrap()));
    assert_eq!(fs::read(&manifest).unwrap(), before_parse);
    assert!(!export.exists());
}

#[test]
fn bundled_layers_use_the_framework_and_are_enabled_per_variant() {
    let fixture = Fixture::new();
    let project = fixture.project("bundled");
    fs::create_dir_all(project.join("variants")).unwrap();
    fs::write(
        project.join("variants/extra.json"),
        r#"{"schema_version":1}"#,
    )
    .unwrap();
    let sources = json!([{
        "url": "framework://meta-openembedded",
        "layers": [
            {"name": "meta-oe", "subdir": "meta-oe", "variants": []},
            {"name": "meta-networking", "subdir": "meta-networking", "variants": ["extra"]}
        ]
    }]);
    let manifest = project.join("mosaic-project.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    config["managed_layers"] = sources.clone();
    fs::write(&manifest, serde_json::to_vec(&config).unwrap()).unwrap();
    let checkout = fixture.framework.join("yocto/sources/meta-openembedded");
    fs::create_dir_all(checkout.join("meta-oe/conf")).unwrap();
    fs::write(checkout.join("meta-oe/conf/layer.conf"), "").unwrap();

    let git = fixture.bin.join("git");
    fs::write(&git, "#!/bin/sh\ntouch \"$FAKE_LOG.git\"\nexit 99\n").unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();

    let output = build_command(&fixture, &project).output().unwrap();
    assert_success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("framework://meta-openembedded"));
    assert_failure(
        build_command(&fixture, &project)
            .args(["--variant", "extra"])
            .output()
            .unwrap(),
        "framework layer meta-networking",
    );
    fs::create_dir_all(checkout.join("meta-networking/conf")).unwrap();
    fs::write(checkout.join("meta-networking/conf/layer.conf"), "").unwrap();
    let output = build_command(&fixture, &project)
        .args(["--variant", "extra"])
        .output()
        .unwrap();
    assert_success(&output);
    assert!(!fixture.root.join("calls.git").exists());

    let template = fixture
        .framework
        .join("yocto/layers/meta-mosaic-product/conf/templates/mosaic");
    fs::create_dir_all(&template).unwrap();
    fs::write(
        template.join("bblayers.conf.sample"),
        include_str!(
            "../../../yocto/layers/meta-mosaic-product/conf/templates/mosaic/bblayers.conf.sample"
        ),
    )
    .unwrap();
    fs::write(template.join("local.conf.sample"), "").unwrap();
    let bitbake = fixture.bin.join("bitbake");
    fs::write(&bitbake, "#!/bin/sh\n[ \"$#\" -eq 1 ] && [ \"$1\" = -p ]\n").unwrap();
    fs::set_permissions(&bitbake, fs::Permissions::from_mode(0o755)).unwrap();

    let candidate = fixture.root.join("candidate.json");
    fs::write(&candidate, serde_json::to_vec(&sources).unwrap()).unwrap();
    config.as_object_mut().unwrap().remove("managed_layers");
    fs::write(&manifest, serde_json::to_vec(&config).unwrap()).unwrap();
    for variant in [None, Some("extra")] {
        let build = fixture.root.join(variant.unwrap_or("base"));
        let mut command = fixture.command();
        command
            .args([
                "project",
                "build-internal",
                "--profile",
                "dev",
                "--managed-layers",
            ])
            .arg(&candidate)
            .env("MOSAIC_INDEPENDENT", "1")
            .env("MOSAIC_PROJECT_DIR", &project)
            .env("MOSAIC_BUILD_DIR", &build);
        if let Some(variant) = variant {
            command.args(["--variant", variant]);
        }
        assert_success(&command.output().unwrap());
        let layers = fs::read_to_string(build.join("conf/bblayers.conf")).unwrap();
        assert_eq!(layers.matches("meta-openembedded/meta-oe").count(), 1);
        let extra = format!(
            "BBLAYERS += \"{}\"",
            checkout.join("meta-networking").display()
        );
        assert_eq!(layers.contains(&extra), variant.is_some());
    }
}

#[test]
fn validates_saved_layers_and_last_removal_for_each_variant_and_profile() {
    use mosaic_build::{Backend, BuildEvent, BuildOptions, CancellationToken, DEFAULT_IMAGE};

    if let Some(project) = std::env::var_os("MOSAIC_VALIDATE_FIXTURE_PROJECT") {
        let project = PathBuf::from(project);
        let backend = Backend::discover().unwrap();
        let options = BuildOptions {
            project: project.clone(),
            selection: Default::default(),
            jobs: None,
            mirrors: Default::default(),
            source: false,
            image: DEFAULT_IMAGE.into(),
        };
        let sources = mosaic_project::open_for_edit(&project, &options.selection)
            .unwrap()
            .project
            .managed_layers;
        let result = backend.validate_managed_layers(
            &options,
            &sources,
            &CancellationToken::default(),
            |event| {
                if let BuildEvent::Progress { phase, .. } = event {
                    println!("{phase}");
                }
            },
        );
        match result {
            Ok(()) => assert!(std::env::var_os("FAKE_PARSE_FAIL").is_none()),
            Err(error) => {
                assert!(std::env::var_os("FAKE_PARSE_FAIL").is_some());
                assert!(
                    error
                        .to_string()
                        .contains("BitBake could not parse base project (dev)")
                );
            }
        }
        return;
    }

    let fixture = Fixture::new();
    let project = fixture.project("saved-layers");
    fs::create_dir_all(project.join("variants")).unwrap();
    fs::write(
        project.join("variants/extra.json"),
        r#"{"schema_version":1}"#,
    )
    .unwrap();
    let manifest = project.join("mosaic-project.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    config["managed_layers"] = json!([{
        "url": "framework://meta-openembedded",
        "layers": [{"name": "meta-networking", "subdir": "meta-networking", "variants": ["extra"]}]
    }]);
    let layer = fixture
        .framework
        .join("yocto/sources/meta-openembedded/meta-networking/conf");
    fs::create_dir_all(&layer).unwrap();
    fs::write(layer.join("layer.conf"), "").unwrap();
    let template = fixture
        .framework
        .join("yocto/layers/meta-mosaic-product/conf/templates/mosaic");
    fs::create_dir_all(&template).unwrap();
    fs::write(
        template.join("bblayers.conf.sample"),
        include_str!(
            "../../../yocto/layers/meta-mosaic-product/conf/templates/mosaic/bblayers.conf.sample"
        ),
    )
    .unwrap();
    fs::write(template.join("local.conf.sample"), "").unwrap();
    let bitbake = fixture.bin.join("bitbake");
    fs::write(&bitbake, r#"#!/bin/sh
set -e
test "$#" -eq 1
test "$1" = -p
if grep -Fq 'BBLAYERS += "' conf/bblayers.conf && grep -F 'BBLAYERS += "' conf/bblayers.conf | grep -q '/meta-networking"'; then
    echo present >> "$FAKE_PARSES"
else
    echo absent >> "$FAKE_PARSES"
fi
test -z "$FAKE_PARSE_FAIL"
"#).unwrap();
    fs::set_permissions(&bitbake, fs::Permissions::from_mode(0o755)).unwrap();

    let parses = fixture.root.join("parses");
    let run = |fail| {
        let mut command = Command::new(std::env::current_exe().unwrap());
        for (key, value) in fixture.command().get_envs() {
            if let Some(value) = value {
                command.env(key, value);
            } else {
                command.env_remove(key);
            }
        }
        command
            .args([
                "--exact",
                "validates_saved_layers_and_last_removal_for_each_variant_and_profile",
                "--nocapture",
            ])
            .env("MOSAIC_VALIDATE_FIXTURE_PROJECT", &project)
            .env("FAKE_MOSAIC", env!("CARGO_BIN_EXE_mosaic"))
            .env("FAKE_NO_IMAGE", "1")
            .env("FAKE_PARSES", &parses);
        if fail {
            command.env("FAKE_PARSE_FAIL", "1");
        }
        let output = command.output().unwrap();
        assert_success(&output);
        String::from_utf8(output.stdout).unwrap()
    };

    fs::write(&manifest, serde_json::to_vec(&config).unwrap()).unwrap();
    let output = run(false);
    assert_eq!(
        fs::read_to_string(&parses).unwrap(),
        "absent\nabsent\npresent\npresent\n"
    );
    assert!(output.contains("checking Docker readiness"));
    assert!(output.contains("pulling builder image"));
    assert!(output.contains("restoring managed layers for base project (dev) (1/4)"));
    assert!(output.contains("parsing BitBake configuration for base project (prod) (2/4)"));
    assert!(output.contains("parsing BitBake configuration for extra (dev) (3/4)"));
    assert!(output.contains("parsing BitBake configuration for extra (prod) (4/4)"));
    assert!(output.contains("parsed BitBake configuration for extra (prod) (4/4)"));

    config.as_object_mut().unwrap().remove("managed_layers");
    fs::write(&manifest, serde_json::to_vec(&config).unwrap()).unwrap();
    fs::remove_file(&parses).unwrap();
    run(false);
    assert_eq!(
        fs::read_to_string(&parses).unwrap(),
        "absent\nabsent\nabsent\nabsent\n"
    );
    fs::remove_file(&parses).unwrap();
    assert!(!run(true).contains("parsed BitBake configuration"));
    assert_eq!(fs::read_to_string(&parses).unwrap(), "absent\n");
}

#[test]
fn pulls_missing_image_or_builds_from_source_and_preserves_mounts() {
    let fixture = Fixture::new();
    let project = fixture.project("one");
    fs::create_dir_all(project.join(".mosaic")).unwrap();
    let override_file = project.join(".mosaic/compose.override.yml");
    fs::write(&override_file, "services: {}\n").unwrap();
    assert_success(
        &build_command(&fixture, &project)
            .args(["--image", "example:1"])
            .env("FAKE_NO_IMAGE", "1")
            .output()
            .unwrap(),
    );
    let calls = fixture.calls();
    let args = |call: &Value| {
        call["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg.as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(
        calls
            .iter()
            .any(|call| args(call) == ["image", "inspect", "example:1"])
    );
    assert!(
        calls
            .iter()
            .any(|call| args(call).ends_with(&["pull".into(), "builder".into()]))
    );
    let run = calls
        .iter()
        .find(|call| args(call).iter().any(|arg| arg == "--name"))
        .unwrap();
    let mounts = run["compose"]["services"]["builder"]["volumes"]
        .as_array()
        .unwrap();
    for (target, source) in [("/workspace", &fixture.framework), ("/project", &project)] {
        let mount = mounts
            .iter()
            .find(|mount| mount["target"] == target)
            .unwrap();
        assert_eq!(mount["source"], source.to_str().unwrap());
        assert_eq!(mount["read_only"], true);
    }
    assert_eq!(run["compose"]["services"]["builder"]["image"], "example:1");
    assert!(args(run).iter().any(|arg| Path::new(arg) == override_file));
    let previous_count = calls.len();
    assert_success(
        &build_command(&fixture, &project)
            .arg("--source")
            .output()
            .unwrap(),
    );
    let calls = fixture.calls();
    let source_calls = &calls[previous_count..];
    assert!(
        source_calls
            .iter()
            .any(|call| args(call).ends_with(&["build".into(), "builder".into()]))
    );
    assert!(
        !source_calls
            .iter()
            .any(|call| args(call).starts_with(&["image".into(), "inspect".into()]))
    );
    let run = source_calls
        .iter()
        .find(|call| args(call).iter().any(|arg| arg == "--name"))
        .unwrap();
    assert!(
        run["compose"]["services"]["builder"]["image"]
            .as_str()
            .unwrap()
            .starts_with("mosaic-builder-local:")
    );
}

#[test]
fn selected_draft_is_rejected_before_docker_but_can_be_opened() {
    let fixture = Fixture::new();
    let project = fixture.project("draft");
    let bundle = project.join("apps/draft");
    fs::create_dir_all(&bundle).unwrap();
    fs::write(bundle.join("LICENSE"), "MIT").unwrap();
    fs::write(
        bundle.join("mosaic-app.json"),
        r#"{
        "schema_version":2,"id":"draft","name":"Draft","version":"1.0.0",
        "enabled":true,"include_in_prod":true,"license":"MIT","license_file":"LICENSE","draft":true
    }"#,
    )
    .unwrap();
    let validate = fixture
        .command()
        .args(["project", "validate"])
        .arg(&project)
        .output()
        .unwrap();
    assert_success(&validate);
    let build = fixture
        .command()
        .args(["project", "build"])
        .arg(&project)
        .output()
        .unwrap();
    assert!(!build.status.success());
    assert!(String::from_utf8_lossy(&build.stdout).contains("incomplete draft"));
    assert!(!fixture.root.join("calls").exists());
}

#[test]
fn sdk_and_combined_builds_preserve_independent_exports() {
    let fixture = Fixture::new();
    let project = fixture.project("sdk");
    let build = |kind: &str, contents: &str| {
        build_command(&fixture, &project)
            .args(["--kind", kind, "--target", "qemu"])
            .env("FAKE_IMAGE", contents)
            .output()
            .unwrap()
    };
    assert_success(&build("image", "image"));
    assert_success(&build("sdk", "sdk"));
    let base = project.join("build/artifacts/base/qemu");
    assert_eq!(
        fs::read_to_string(base.join("dev/image.wic")).unwrap(),
        "image"
    );
    assert_eq!(
        fs::read_to_string(base.join("dev-sdk/toolchain.sh")).unwrap(),
        "sdk"
    );
    assert_success(&build("both", "combined"));
    assert_eq!(
        fs::read_to_string(base.join("dev/image.wic")).unwrap(),
        "combined"
    );
    assert_eq!(
        fs::read_to_string(base.join("dev-sdk/toolchain.sh")).unwrap(),
        "combined"
    );
}

#[test]
fn project_clean_removes_only_its_workspaces_and_keeps_exports() {
    let fixture = Fixture::new();
    let first = fixture.project("one");
    let second = fixture.project("two");
    for project in [&first, &second] {
        assert_success(&build_command(&fixture, project).output().unwrap());
    }
    assert_success(
        &fixture
            .command()
            .args(["project", "clean"])
            .arg(&first)
            .args(["--scope", "project"])
            .output()
            .unwrap(),
    );
    let volumes: Vec<String> =
        serde_json::from_str(&fs::read_to_string(fixture.root.join("volumes")).unwrap()).unwrap();
    assert_eq!(
        volumes
            .iter()
            .filter(|v| v.starts_with("mosaic-build-"))
            .count(),
        1
    );
    assert!(
        first
            .join("build/artifacts/base/qemu/dev/image.wic")
            .is_file()
    );
    assert!(
        second
            .join("build/artifacts/base/qemu/dev/image.wic")
            .is_file()
    );
}

#[test]
fn selected_clean_and_rebuild_only_clear_requested_target() {
    let fixture = Fixture::new();
    let project = fixture.project("selected");
    assert_success(&build_command(&fixture, &project).output().unwrap());
    assert_success(
        &fixture
            .command()
            .args(["project", "rebuild"])
            .arg(&project)
            .args(["--target", "qemu", "--image", "custom-builder:1"])
            .output()
            .unwrap(),
    );
    let calls = fixture.calls();
    let clean = calls
        .iter()
        .find(|call| {
            call["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|arg| arg.as_str().is_some_and(|s| s.starts_with("mosaic-clean-")))
        })
        .unwrap();
    let args = clean["args"].as_array().unwrap();
    assert!(args.iter().any(|arg| arg == "/build/tmp-qemu-dev"));
    assert!(args.iter().any(|arg| arg == "custom-builder:1"));
    assert!(!args.iter().any(|arg| arg == "/build/tmp-raspberrypi-dev"));
    assert!(
        project
            .join("build/artifacts/base/raspberrypi/dev/image.wic")
            .is_file()
    );
    assert_success(
        &fixture
            .command()
            .args(["project", "clean"])
            .arg(&project)
            .args(["--target", "qemu", "--image", "other-builder:2"])
            .output()
            .unwrap(),
    );
    assert!(fixture.calls().iter().any(|call| {
        call["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|arg| arg == "other-builder:2")
    }));
}
