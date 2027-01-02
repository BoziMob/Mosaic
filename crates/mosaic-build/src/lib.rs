//! Local Docker builds for independent Mosaic projects.
pub mod analysis;
mod config;
mod export;
mod framework;
mod layer_validation;
mod process;
pub mod remote;
mod terminal;

use anyhow::{Context, Result, ensure};
use mosaic_project::{Profile, Selection};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};

pub const DEFAULT_IMAGE: &str =
    concat!("ghcr.io/bozimob/mosaic-builder:", env!("CARGO_PKG_VERSION"));
use config::{BuildFiles, Lock, Storage, check_disk, host_ids};
pub use framework::{framework_layer_paths, framework_root, yocto_series};
pub use mosaic_yocto::BuildMirrors;
pub use terminal::BuilderTerminal;

/// Keep configuration writes from changing the layer pins of a running build.
pub fn with_project_build_lock<T>(root: &Path, apply: impl FnOnce() -> Result<T>) -> Result<T> {
    let _lock = Lock::acquire(root)?;
    apply()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BuildEvent {
    Preparing { targets: Vec<String> },
    Progress { phase: String, percent: Option<u8> },
    Log { line: String, stderr: bool },
    Published { targets: Vec<String> },
    Cancelled,
    Failed { phase: String, message: String },
}

/// The artifacts requested in one multiconfig invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildKind {
    Image,
    Sdk,
    ImageAndSdk,
}

/// Cooperative cancellation for the owned local build.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicU8>);

impl CancellationToken {
    pub fn cancel(&self) {
        self.0.fetch_max(1, Ordering::Release);
    }

    pub fn force(&self) {
        self.0.store(2, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    pub(crate) fn forced(&self) -> bool {
        self.0.load(Ordering::Acquire) == 2
    }
}

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub project: PathBuf,
    pub selection: Selection,
    pub jobs: Option<usize>,
    pub mirrors: BuildMirrors,
    pub source: bool,
    pub image: String,
}

impl BuildKind {
    pub fn argument(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Sdk => "sdk",
            Self::ImageAndSdk => "both",
        }
    }
}

impl BuildOptions {
    /// Render an equivalent command for a POSIX shell.
    pub fn command(&self, kind: BuildKind, rebuild: bool) -> String {
        fn quote(value: &str) -> String {
            format!("'{}'", value.replace('\'', "'\\''"))
        }
        let mut args = vec![
            "mosaic project".to_owned(),
            if rebuild {
                "rebuild".into()
            } else {
                "build".into()
            },
            quote(&self.project.to_string_lossy()),
            "--profile".into(),
            match self.selection.profile {
                Profile::Dev => "dev",
                Profile::Prod => "prod",
            }
            .into(),
        ];
        if let Some(variant) = &self.selection.variant {
            args.extend(["--variant".into(), quote(variant)]);
        }
        for target in &self.selection.targets {
            args.extend(["--target".into(), quote(target)]);
        }
        if let Some(jobs) = self.jobs {
            args.extend(["--jobs".into(), jobs.to_string()]);
        }
        for (flag, value) in self.mirrors.cli_args() {
            args.extend([flag.into(), quote(value)]);
        }
        if self.source {
            args.push("--source".into());
        } else if self.image != DEFAULT_IMAGE {
            args.extend(["--image".into(), quote(&self.image)]);
        }
        if kind != BuildKind::Image {
            args.extend(["--kind".into(), kind.argument().into()]);
        }
        args.join(" ")
    }
}

#[derive(Debug, Clone)]
pub struct Backend {
    framework: PathBuf,
    docker: PathBuf,
    remote_job: Option<String>,
    build_label: Option<String>,
}

fn validate_build(root: &Path, selection: &Selection) -> Result<mosaic_project::ResolvedProject> {
    let (resolved, manifests) = mosaic_project::open_with_manifests(root, selection)?;
    for manifest in manifests
        .iter()
        .filter(|m| resolved.bundles.iter().any(|id| id == m.id()))
    {
        ensure!(
            !manifest.is_draft(),
            "bundle {} is an incomplete draft",
            manifest.id()
        );
        for reference in manifest.service_refs() {
            let owner = manifests
                .iter()
                .find(|m| m.id() == reference.bundle())
                .context("referenced service owner does not exist")?;
            ensure!(
                owner.enabled() && (resolved.profile != Profile::Prod || owner.include_in_prod()),
                "bundle {} references ineligible bundle {}",
                manifest.id(),
                owner.id()
            );
        }
    }
    Ok(resolved)
}

fn restore_build_layers(
    root: &Path,
    selection: &Selection,
    cancel: &CancellationToken,
) -> Result<()> {
    let project = mosaic_project::open_for_edit(root, selection)?.project;
    mosaic_project::managed_layers::restore(
        root,
        &project.managed_layers,
        selection.variant.as_deref(),
        &|| cancel.is_cancelled(),
    )
}

impl Backend {
    /// The framework directory must contain prepared Yocto sources.
    pub fn new(framework: PathBuf, docker: PathBuf) -> Self {
        Self {
            framework,
            docker,
            remote_job: None,
            build_label: None,
        }
    }

    /// Associate retained image reports with a caller's build history.
    pub fn with_build_label(mut self, label: String) -> Self {
        self.build_label = Some(label);
        self
    }

    pub fn discover() -> Result<Self> {
        let framework = framework_root()?
            .context("cannot locate framework. Set MOSAIC_ROOT to the Mosaic installation")?;
        Ok(Self::new(framework, "docker".into()))
    }

    pub fn framework(&self) -> &Path {
        &self.framework
    }

    fn docker(&self) -> Command {
        Command::new(&self.docker)
    }

    fn checked(&self, command: &mut Command) -> Result<String> {
        let output = command
            .output()
            .context("starting Docker CLI; install Docker with Compose")?;
        ensure!(
            output.status.success(),
            "Docker command failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    fn ready(&self) -> Result<()> {
        let endpoint = if std::env::var_os("DOCKER_CONTEXT").is_none() {
            std::env::var("DOCKER_HOST").ok()
        } else {
            None
        };
        let endpoint = match endpoint {
            Some(endpoint) => endpoint,
            None => self.checked(self.docker().args([
                "context",
                "inspect",
                "--format",
                "{{.Endpoints.docker.Host}}",
            ]))?,
        };
        ensure!(
            endpoint.starts_with("unix://") || endpoint.starts_with("npipe://"),
            "only local Docker endpoints are supported, got {endpoint:?}"
        );
        let output = self
            .docker()
            .args(["info", "--format", "{{.ServerVersion}}"])
            .output()
            .context(
                "Docker is unavailable; install Docker Desktop or Docker Engine with Compose",
            )?;
        ensure!(
            output.status.success(),
            "Docker is stopped or inaccessible. Start Docker and check permissions: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        self.checked(self.docker().args(["compose", "version"]))?;
        Ok(())
    }

    pub fn build(&self, options: &BuildOptions, emit: impl FnMut(BuildEvent)) -> Result<()> {
        self.execute(
            options,
            BuildKind::Image,
            &CancellationToken::default(),
            emit,
        )
    }

    /// Execute one local job, retaining prior exports on failure or cancellation.
    pub fn execute(
        &self,
        options: &BuildOptions,
        kind: BuildKind,
        cancel: &CancellationToken,
        emit: impl FnMut(BuildEvent),
    ) -> Result<()> {
        self.execute_using(options, kind, cancel, emit, false)
    }

    fn execute_using(
        &self,
        options: &BuildOptions,
        kind: BuildKind,
        cancel: &CancellationToken,
        mut emit: impl FnMut(BuildEvent),
        rebuild: bool,
    ) -> Result<()> {
        let mut phase = "build";
        let result = self.build_impl(options, kind, cancel, &mut emit, &mut phase, rebuild);
        if let Err(error) = &result {
            if error.is::<process::Cancelled>() || cancel.is_cancelled() {
                emit(BuildEvent::Cancelled);
            } else {
                emit(BuildEvent::Failed {
                    phase: phase.into(),
                    message: format!("{error:#}"),
                });
            }
        }
        result
    }

    pub fn rebuild(
        &self,
        options: &BuildOptions,
        kind: BuildKind,
        cancel: &CancellationToken,
        emit: impl FnMut(BuildEvent),
    ) -> Result<()> {
        self.execute_using(options, kind, cancel, emit, true)
    }

    fn build_impl(
        &self,
        options: &BuildOptions,
        kind: BuildKind,
        cancel: &CancellationToken,
        emit: &mut impl FnMut(BuildEvent),
        phase: &mut &str,
        rebuild: bool,
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Err(process::Cancelled.into());
        }
        let root = options.project.canonicalize().context("locating project")?;
        ensure!(
            options.jobs.is_none_or(|n| n > 0),
            "jobs must be greater than zero"
        );
        options.mirrors.validate()?;
        let _lock = Lock::acquire(&root)?;
        restore_build_layers(&root, &options.selection, cancel)?;
        let resolved = validate_build(&root, &options.selection)?;
        mosaic_project::managed_layers::bundled_layers(
            &self.framework,
            &resolved.project.managed_layers,
            options.selection.variant.as_deref(),
        )?;
        self.ready()?;
        if rebuild {
            self.clean_resolved(&root, &options.selection, &resolved, cancel, Some(options))?;
        }
        emit(BuildEvent::Preparing {
            targets: resolved.targets.clone(),
        });
        for source in &resolved.project.managed_layers {
            if source.layers.iter().any(|layer| {
                layer.variants.is_empty()
                    || options
                        .selection
                        .variant
                        .as_ref()
                        .is_some_and(|variant| layer.variants.contains(variant))
            }) {
                emit(BuildEvent::Log {
                    line: if source.is_bundled() {
                        format!("Using framework source {}", source.url)
                    } else {
                        format!("Using managed source {} at {}", source.url, source.commit)
                    },
                    stderr: false,
                });
            }
        }
        let storage = Storage::new(&self.framework, &root, &options.selection, &resolved)?;
        storage.require_sources()?;
        check_disk(&root)?;
        let stage = export::Stage::new(&root)?;
        let (uid, gid) = host_ids()?;
        ensure!(uid != 0, "run Mosaic as a non-root host user");
        let image = builder_image(options, &storage.framework);
        let compose = storage.compose_file(
            &root,
            BuildFiles::Artifacts(Some(stage.path())),
            &image,
            uid,
            gid,
        )?;
        self.ensure_builder_image(
            self.compose_command(&storage.framework, &compose, &root),
            &image,
            options.source,
            emit,
            cancel,
        )?;
        self.create_volumes(&storage)?;
        // Named volumes are initially root-owned. Set ownership using the builder image.
        let mut init = self.compose_command(&storage.framework, &compose, &root);
        let init_name = format!(
            "mosaic-init-{}",
            config::digest(stage.path().as_os_str().as_encoded_bytes())
        );
        init.args(["run", "-T", "--rm", "--no-deps", "--name", &init_name]);
        self.label_remote_container(&mut init);
        init.args(["--user", "0", "--entrypoint", "/bin/sh", "builder", "-c"])
            .arg(config::init_script(uid, gid));
        let initialized =
            process::stream(&mut init, emit, cancel, Some((&self.docker, &init_name)));
        if initialized.is_err() {
            let _ = self.docker().args(["rm", "-f", &init_name]).output();
        }
        initialized.context("initializing build volumes")?;
        let mut run = self.compose_command(&storage.framework, &compose, &root);
        let name = format!(
            "mosaic-job-{}",
            config::digest(stage.path().as_os_str().as_encoded_bytes())
        );
        run.args(["run", "-T", "--rm", "--no-deps", "--name", &name]);
        self.label_remote_container(&mut run);
        run.arg("builder");
        if kind != BuildKind::Image {
            run.args(["--kind", kind.argument()]);
        }
        if let Some(variant) = &options.selection.variant {
            run.args(["--variant", variant]);
        }
        run.args([
            "--profile",
            match options.selection.profile {
                Profile::Dev => "dev",
                Profile::Prod => "prod",
            },
        ]);
        for target in &resolved.targets {
            run.args(["--target", target]);
        }
        if let Some(jobs) = options.jobs {
            run.args(["--jobs", &jobs.to_string()]);
        }
        for (flag, value) in options.mirrors.cli_args() {
            run.args([flag, value]);
        }
        emit(BuildEvent::Progress {
            phase: "building".into(),
            percent: None,
        });
        let result = process::stream(&mut run, emit, cancel, Some((&self.docker, &name)));
        // A failed Docker client may leave its container running.
        if result.is_err() {
            let _ = self.docker().args(["rm", "-f", &name]).output();
        }
        if result
            .as_ref()
            .err()
            .is_some_and(|error| error.is::<process::ExportFailure>())
        {
            *phase = "export";
        }
        result.context("building project")?;
        *phase = "export";
        emit(BuildEvent::Progress {
            phase: "exporting".into(),
            percent: None,
        });
        if cancel.is_cancelled() {
            return Err(process::Cancelled.into());
        }
        stage
            .with_build(self.build_label.clone())
            .publish(
                options.selection.variant.as_deref(),
                options.selection.profile,
                &resolved.targets,
                kind,
            )
            .context("exporting build artifacts")?;
        emit(BuildEvent::Published {
            targets: resolved.targets,
        });
        Ok(())
    }

    fn label_remote_container(&self, command: &mut Command) {
        if let Some(label) = &self.remote_job {
            command.args(["--label", label]);
        }
    }

    fn compose_command(
        &self,
        framework: &Path,
        generated: &tempfile::NamedTempFile,
        root: &Path,
    ) -> Command {
        let mut cmd = self.docker();
        cmd.args([
            "compose",
            "--project-name",
            &format!("mosaic-{}", config::project_id(root)),
            "-f",
        ])
        .arg(framework.join("compose.project.yml"))
        .arg("-f")
        .arg(generated.path());
        let override_file = root.join(".mosaic/compose.override.yml");
        if override_file.is_file() {
            cmd.arg("-f").arg(override_file);
        }
        cmd
    }

    fn ensure_builder_image(
        &self,
        mut compose: Command,
        image: &str,
        from_source: bool,
        emit: &mut impl FnMut(BuildEvent),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let (command, phase) = if from_source {
            ("build", "building builder image")
        } else if self
            .docker()
            .args(["image", "inspect", image])
            .output()?
            .status
            .success()
        {
            return Ok(());
        } else {
            ("pull", "pulling builder image")
        };
        emit(BuildEvent::Progress {
            phase: phase.into(),
            percent: None,
        });
        process::stream(compose.args([command, "builder"]), emit, cancel, None)
            .with_context(|| phase.to_owned())
    }

    fn create_volumes(&self, storage: &Storage) -> Result<()> {
        for volume in [&storage.workspace, &storage.downloads, &storage.sstate] {
            self.checked(self.docker().args([
                "volume",
                "create",
                "--label",
                "org.bozimob.mosaic.managed=true",
                volume,
            ]))?;
        }
        Ok(())
    }

    /// Clear only selected target work directories, keeping exports and shared caches.
    pub fn clean_selected(&self, project: &Path, selection: &Selection) -> Result<()> {
        self.clean_selected_with_cancel(project, selection, &CancellationToken::default())
    }

    pub fn clean_selected_with_cancel(
        &self,
        project: &Path,
        selection: &Selection,
        cancel: &CancellationToken,
    ) -> Result<()> {
        self.clean_selected_using(project, selection, cancel, None)
    }

    /// Clean with the same builder image and source selection as a build.
    pub fn clean_selected_with_options(
        &self,
        options: &BuildOptions,
        cancel: &CancellationToken,
    ) -> Result<()> {
        self.clean_selected_using(&options.project, &options.selection, cancel, Some(options))
    }

    fn clean_selected_using(
        &self,
        project: &Path,
        selection: &Selection,
        cancel: &CancellationToken,
        options: Option<&BuildOptions>,
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Err(process::Cancelled.into());
        }
        let root = project.canonicalize()?;
        let _lock = Lock::acquire(&root)?;
        let resolved = mosaic_project::open_for_edit(&root, selection)?;
        self.ready()?;
        self.clean_resolved(&root, selection, &resolved, cancel, options)
    }

    fn clean_resolved(
        &self,
        root: &Path,
        selection: &Selection,
        resolved: &mosaic_project::ResolvedProject,
        cancel: &CancellationToken,
        options: Option<&BuildOptions>,
    ) -> Result<()> {
        let storage = Storage::new(&self.framework, root, selection, resolved)?;
        let names = self.checked(
            self.docker()
                .args(["volume", "ls", "--format", "{{.Name}}"]),
        )?;
        if !names.lines().any(|name| name == storage.workspace) {
            return Ok(());
        }
        if resolved.targets.len() == resolved.project.targets.len() {
            process::stream(
                self.docker().args(["volume", "rm", &storage.workspace]),
                &mut |_| {},
                cancel,
                None,
            )?;
            return Ok(());
        }
        let local_image = local_builder_image(&storage.framework);
        let image = match options {
            Some(options) if options.source => local_image,
            Some(options) => options.image.clone(),
            None if self
                .docker()
                .args(["image", "inspect", &local_image])
                .output()?
                .status
                .success() =>
            {
                local_image
            }
            None => std::env::var("MOSAIC_BUILDER_IMAGE").unwrap_or_else(|_| DEFAULT_IMAGE.into()),
        };
        let marker = tempfile::NamedTempFile::new()?;
        let name = format!(
            "mosaic-clean-{}",
            config::digest(marker.path().as_os_str().as_encoded_bytes())
        );
        let mut command = self.docker();
        command.args(["run", "--rm", "--name", &name]);
        self.label_remote_container(&mut command);
        command
            .args(["--pull", "never", "--user", "0", "-v"])
            .arg(format!("{}:/build", storage.workspace))
            .args(["--entrypoint", "/bin/rm", &image, "-rf", "--"]);
        let profile = match selection.profile {
            Profile::Dev => "dev",
            Profile::Prod => "prod",
        };
        for target in &resolved.targets {
            command.arg(format!("/build/tmp-{target}-{profile}"));
        }
        let result = process::stream(
            &mut command,
            &mut |_| {},
            cancel,
            Some((&self.docker, &name)),
        );
        if result.is_err() {
            let _ = self.docker().args(["rm", "-f", &name]).output();
        }
        result.context("cleaning selected targets using the local builder image")?;
        Ok(())
    }

    /// Remove every build workspace belonging to this project location.
    pub fn clean_project(&self, project: &Path) -> Result<()> {
        self.clean_project_with_cancel(project, &CancellationToken::default())
    }

    pub fn clean_project_with_cancel(
        &self,
        project: &Path,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Err(process::Cancelled.into());
        }
        let root = project.canonicalize()?;
        let _lock = Lock::acquire(&root)?;
        self.ready()?;
        let prefix = format!("mosaic-build-{}-", config::project_id(&root));
        let names = self.checked(self.docker().args([
            "volume",
            "ls",
            "--filter",
            "label=org.bozimob.mosaic.managed=true",
            "--format",
            "{{.Name}}",
        ]))?;
        for name in names.lines().filter(|name| {
            name.strip_prefix(&prefix).is_some_and(|suffix| {
                suffix.len() == 24
                    && suffix
                        .bytes()
                        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            })
        }) {
            process::stream(
                self.docker().args(["volume", "rm", name]),
                &mut |_| {},
                cancel,
                None,
            )?;
        }
        Ok(())
    }

    /// Remove this project's selected workspace. Shared caches require explicit opt-in.
    pub fn clean(&self, project: &Path, selection: &Selection, shared_cache: bool) -> Result<()> {
        let root = project.canonicalize()?;
        let _lock = Lock::acquire(&root)?;
        let resolved = mosaic_project::open_for_edit(&root, selection)?;
        self.ready()?;
        let storage = Storage::new(&self.framework, &root, selection, &resolved)?;
        let names = self.checked(
            self.docker()
                .args(["volume", "ls", "--format", "{{.Name}}"]),
        )?;
        for name in std::iter::once(&storage.workspace)
            .chain(shared_cache.then_some(&storage.downloads))
            .chain(shared_cache.then_some(&storage.sstate))
        {
            if names.lines().any(|existing| existing == name) {
                self.checked(self.docker().args(["volume", "rm", name]))?;
            }
        }
        Ok(())
    }
}

fn builder_image(options: &BuildOptions, framework: &Path) -> String {
    if options.source {
        local_builder_image(framework)
    } else {
        options.image.clone()
    }
}

fn local_builder_image(framework: &Path) -> String {
    format!(
        "mosaic-builder-local:{}-{}",
        mosaic_project::RELEASE,
        config::digest(framework.as_os_str().as_encoded_bytes())
    )
}
