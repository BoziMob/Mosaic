use crate::{Backend, DEFAULT_IMAGE, config};
use anyhow::{Context, Result, ensure};
use mosaic_project::Selection;
use std::{
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

/// Holds the Compose configuration and build lock for an interactive shell.
pub struct BuilderTerminal {
    backend: Backend,
    name: String,
    _compose: tempfile::NamedTempFile,
    _lock: config::Lock,
}

impl Backend {
    /// Prepare an interactive builder using a locally available image.
    pub fn terminal(
        &self,
        project: &Path,
        selection: &Selection,
        cancelled: &AtomicBool,
    ) -> Result<(BuilderTerminal, Command)> {
        ensure!(!cancelled.load(Ordering::Acquire), "shell cancelled");
        let root = project.canonicalize().context("locating project")?;
        let resolved = mosaic_project::open(&root, selection)?;
        let storage = config::Storage::new(&self.framework, &root, selection, &resolved)?;
        storage.require_sources()?;
        self.ready()?;
        ensure!(!cancelled.load(Ordering::Acquire), "shell cancelled");
        let (uid, gid) = config::host_ids()?;
        ensure!(uid != 0, "run Mosaic as a non-root host user");
        let image = std::env::var("MOSAIC_BUILDER_IMAGE").unwrap_or_else(|_| DEFAULT_IMAGE.into());
        let compose = storage.compose_file(
            &root,
            crate::config::BuildFiles::Artifacts(None),
            &image,
            uid,
            gid,
        )?;
        let image = self.checked(
            self.compose_command(&storage.framework, &compose, &root)
                .args(["config", "--images", "builder"]),
        )?;
        self.checked(self.docker().args(["image", "inspect", &image]))
            .with_context(|| format!("builder image {image:?} is unavailable locally"))?;
        ensure!(!cancelled.load(Ordering::Acquire), "shell cancelled");
        let lock = config::Lock::acquire(&root)?;
        self.create_volumes(&storage)?;

        let name = format!(
            "mosaic-terminal-{}",
            config::digest(compose.path().as_os_str().as_encoded_bytes())
        );
        let script = format!(
            r#"{}
usermod -o -u "$MOSAIC_HOST_UID" builder
exec setpriv --reuid "$MOSAIC_HOST_UID" --regid "$MOSAIC_HOST_GID" --clear-groups \
    env HOME=/home/builder TERM=xterm-256color COLORTERM=truecolor \
        MOSAIC_INDEPENDENT=1 MOSAIC_PREBUILT_CLI=/usr/local/bin/mosaic \
        MOSAIC_PROJECT_DIR=/project /bin/bash -c \
        'source /workspace/setup-build-env && exec /bin/bash --noprofile --norc -i'
"#,
            config::init_script(uid, gid),
        );
        let mut command = self.compose_command(&storage.framework, &compose, &root);
        command
            .args([
                "run",
                "--build=false",
                "--pull",
                "never",
                "--rm",
                "--no-deps",
                "--user",
                "0",
                "--entrypoint",
                "/bin/bash",
                "--name",
                &name,
                "builder",
                "-c",
            ])
            .arg(script);
        Ok((
            BuilderTerminal {
                backend: self.clone(),
                name,
                _compose: compose,
                _lock: lock,
            },
            command,
        ))
    }
}

impl BuilderTerminal {
    /// Remove the owned container if the Docker client was interrupted.
    pub fn cleanup_command(&self) -> Command {
        let mut command = self.backend.docker();
        command.args(["rm", "-f", &self.name]);
        command
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn shell_uses_the_resolved_local_image_and_releases_the_build_lock() {
        if config::host_ids().unwrap().0 == 0 {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        mosaic_project::create(
            &root,
            Some("Terminal test"),
            mosaic_project::Template::Empty,
        )
        .unwrap();
        for name in [
            "yocto/sources/openembedded-core/oe-init-build-env",
            "yocto/sources/bitbake/bin/bitbake",
            "compose.project.yml",
        ] {
            let path = temp.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let docker = temp.path().join("docker");
        fs::write(
            &docker,
            r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
printf '%s\n' "$*" >> calls
case "$1:$2" in
    context:inspect) printf 'unix:///var/run/docker.sock\n' ;;
    info:--format|compose:version|volume:create|rm:-f) ;;
    image:inspect) [ "$3" = example:cached ] && [ -f image ] ;;
    compose:--project-name)
        case " $* " in
            *' config --images builder ') printf 'example:cached\n' ;;
            *' run --build=false --pull never --rm --no-deps '*) printf 'fake shell\n' ;;
            *) exit 1 ;;
        esac ;;
    *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&docker, fs::Permissions::from_mode(0o755)).unwrap();
        let backend = Backend::new(temp.path().to_owned(), docker);
        let selection = Selection::default();
        let cancelled = AtomicBool::new(false);
        let error = backend
            .terminal(&root, &selection, &cancelled)
            .err()
            .unwrap();
        assert!(error.to_string().contains("unavailable locally"));
        assert!(
            !fs::read_to_string(temp.path().join("calls"))
                .unwrap()
                .contains("volume create")
        );

        fs::write(temp.path().join("image"), "").unwrap();
        let (terminal, mut run) = backend.terminal(&root, &selection, &cancelled).unwrap();
        let run_args: Vec<_> = run.get_args().collect();
        let shell = run_args.last().unwrap().to_string_lossy();
        assert!(shell.contains("source /workspace/setup-build-env"));
        assert!(shell.contains("TERM=xterm-256color COLORTERM=truecolor"));
        assert!(shell.contains("MOSAIC_PREBUILT_CLI=/usr/local/bin/mosaic"));
        assert!(!shell.contains("build-internal"));
        let error = backend
            .terminal(&root, &selection, &cancelled)
            .err()
            .unwrap();
        assert!(error.to_string().contains("already being built or cleaned"));
        assert_eq!(run.output().unwrap().stdout, b"fake shell\n");
        assert!(terminal.cleanup_command().status().unwrap().success());
        drop(terminal);
        assert!(backend.terminal(&root, &selection, &cancelled).is_ok());
    }
}
