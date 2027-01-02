use super::{
    InputManifest, JobId, JobRequest, JobSnapshot, JobState, MAX_RPC_BYTES, RemoteAction, Request,
    Response, RpcRequest,
    manifest::{input_manifest_with_cancel, validate_artifact_manifest, verify_artifacts},
    validate_id,
};
use crate::{
    BuildEvent, BuildKind, BuildOptions, CancellationToken, DEFAULT_IMAGE, export::Stage,
    process::Cancelled,
};
use anyhow::{Context, Result, bail, ensure};
use mosaic_manifest::BuildSystem;
use mosaic_project::{Profile, RELEASE, managed_layers::ManagedSource};
use std::{
    collections::BTreeSet,
    fmt,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    net::Ipv6Addr,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

pub(super) mod command;

const SSH_OPTIONS: &[&str] = &[
    "-T",
    "-o",
    "BatchMode=yes",
    "-o",
    "StrictHostKeyChecking=yes",
    "-o",
    "ConnectTimeout=10",
    "-o",
    "ServerAliveInterval=15",
    "-o",
    "ServerAliveCountMax=2",
    "-o",
    "ClearAllForwardings=yes",
];
const RPC_TIMEOUT: Duration = Duration::from_secs(45);
const SYNC_RPC_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(4 * 60 * 60);
const PROJECT_ID: &str = "remote-project-id";

#[derive(Debug, Clone)]
pub struct RemoteClient {
    host: String,
    rsync_host: String,
    ssh: PathBuf,
}

/// A definitive failure response from the server. Transport failures may be ambiguous.
#[derive(Debug)]
pub struct RemoteServerError {
    pub message: String,
}

impl fmt::Display for RemoteServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RemoteServerError {}

impl RemoteClient {
    pub fn new(host: &str) -> Result<Self> {
        let (user, address) = match host.split_once('@') {
            Some((user, address)) => {
                ensure!(valid_host_word(user), "invalid SSH login name");
                (Some(user), address)
            }
            None => (None, host),
        };
        let address = address
            .strip_prefix('[')
            .and_then(|address| address.strip_suffix(']'))
            .unwrap_or(address);
        let ipv6 = address.parse::<Ipv6Addr>().is_ok();
        ensure!(
            ipv6 || valid_host_word(address),
            "invalid SSH server; use an SSH config alias or [user@]hostname"
        );
        let prefix = user.map(|user| format!("{user}@")).unwrap_or_default();
        let rsync_host = if ipv6 {
            format!("{prefix}[{address}]")
        } else {
            format!("{prefix}{address}")
        };
        Ok(Self {
            host: format!("{prefix}{address}"),
            rsync_host,
            ssh: PathBuf::from("ssh"),
        })
    }

    pub fn preflight(&self) -> Result<()> {
        self.preflight_with_cancel(&CancellationToken::default())
    }

    pub fn preflight_with_cancel(&self, cancel: &CancellationToken) -> Result<()> {
        let Response::Ready { release } = self.rpc(&Request::Preflight, cancel)? else {
            bail!("unexpected response to remote preflight");
        };
        ensure!(
            release == RELEASE,
            "remote server runs Mosaic {release}; install Mosaic {RELEASE} on the server"
        );
        Ok(())
    }

    pub fn start(
        &self,
        root: &Path,
        request: &JobRequest,
        cancel: &CancellationToken,
        emit: &mut dyn FnMut(BuildEvent),
    ) -> Result<()> {
        self.start_with_sources(root, request, None, cancel, emit)
    }

    pub fn validate_managed_layers(
        &self,
        options: &BuildOptions,
        sources: &[ManagedSource],
        cancel: &CancellationToken,
        emit: &mut dyn FnMut(BuildEvent),
    ) -> Result<()> {
        check_cancelled(cancel)?;
        ensure!(
            !options.source && options.image == DEFAULT_IMAGE,
            "remote validation uses the builder image configured on the server"
        );
        validate_source_urls(sources)?;
        let job = JobId {
            project: project_id(&options.project)?,
            job: new_id()?,
        };
        let request = JobRequest {
            id: job.clone(),
            action: RemoteAction::ValidateLayers,
            selection: options.selection.clone(),
            jobs: options.jobs,
            mirrors: options.mirrors.clone(),
        };
        let context = || {
            format!(
                "remote managed-layer validation job {} was not verified",
                job.job
            )
        };
        if let Err(error) =
            self.start_with_sources(&options.project, &request, Some(sources), cancel, emit)
        {
            if error.is::<Cancelled>() {
                // The Submit response may have been lost after the server accepted the job.
                let outcome = self.cancel(&job, cancel.forced());
                if outcome
                    .as_ref()
                    .is_err_and(|error| !error.is::<RemoteServerError>())
                {
                    return outcome.with_context(context);
                }
            }
            return Err(error).with_context(context);
        }
        let mut cursor = 0;
        let mut cancellation = 0;
        let mut completed_parse = false;
        loop {
            let requested = if cancel.forced() {
                2
            } else {
                u8::from(cancel.is_cancelled())
            };
            if requested > cancellation {
                self.cancel(&job, requested == 2).with_context(context)?;
                cancellation = requested;
            }
            let snapshot = self.status(&job, cursor).with_context(context)?;
            let advanced = snapshot.next_cursor > cursor;
            cursor = snapshot.next_cursor;
            for event in snapshot.events {
                if let BuildEvent::Progress { phase, .. } = &event {
                    completed_parse |=
                        phase.starts_with(crate::layer_validation::PARSE_COMPLETE_PHASE);
                }
                emit(event);
            }
            if snapshot.state.terminal() && !advanced {
                check_cancelled(cancel)?;
                match snapshot.state {
                    JobState::Success => {
                        ensure!(
                            completed_parse,
                            "remote validation job {} reported success without a BitBake parse completion event. Update Mosaic on the server",
                            job.job
                        );
                        return Ok(());
                    }
                    JobState::Cancelled => return Err(Cancelled.into()),
                    state => bail!(
                        "remote managed-layer validation job {} ended in {state:?}: {}",
                        job.job,
                        snapshot
                            .message
                            .as_deref()
                            .unwrap_or("no further details from the server")
                    ),
                }
            }
            if !advanced {
                thread::sleep(Duration::from_millis(500));
            }
        }
    }

    fn start_with_sources(
        &self,
        root: &Path,
        request: &JobRequest,
        sources: Option<&[ManagedSource]>,
        cancel: &CancellationToken,
        emit: &mut dyn FnMut(BuildEvent),
    ) -> Result<()> {
        check_cancelled(cancel)?;
        let root = root.canonicalize().context("locating project directory")?;
        request.id.validate()?;
        request.mirrors.validate()?;
        ensure!(
            request.id.project == project_id(&root)?,
            "remote request belongs to a different local project"
        );
        match root.join(".mosaic/compose.override.yml").symlink_metadata() {
            Ok(_) => bail!(
                "remote builds cannot use .mosaic/compose.override.yml; use Local or ask the server operator about supported configuration"
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("checking the local Compose override"),
        }
        emit(BuildEvent::Progress {
            phase: "checking remote server".into(),
            percent: None,
        });
        self.preflight_with_cancel(cancel)?;
        emit(BuildEvent::Progress {
            phase: "collecting project inputs".into(),
            percent: None,
        });
        let manifest = input_manifest_with_cancel(&root, cancel)?;
        validate_references(&root, request, &manifest)?;
        check_cancelled(cancel)?;
        let files = transfer_files(&manifest);
        let count = manifest.entries.len();
        let size = manifest.entries.iter().try_fold(0_u64, |sum, file| {
            sum.checked_add(file.size).context("transfer size overflow")
        })?;
        let prepare = match sources {
            Some(sources) => Request::PrepareValidation {
                request: request.clone(),
                manifest: manifest.clone(),
                sources: sources.to_vec(),
            },
            None => Request::Prepare {
                request: request.clone(),
                manifest: manifest.clone(),
            },
        };
        let response = self.rpc(&prepare, cancel)?;
        let remote = match response {
            Response::Accepted => return Ok(()),
            Response::Prepared { path } => self.transfer_path(&path)?,
            _ => bail!("unexpected response while preparing remote build"),
        };
        emit(BuildEvent::Log {
            line: format!(
                "Remote input manifest contains {count} files ({size} bytes before incremental transfer)."
            ),
            stderr: false,
        });
        emit(BuildEvent::Progress {
            phase: "synchronizing project inputs".into(),
            percent: None,
        });
        self.transfer(directory_operand(&root), remote, &files, cancel, true)?;
        check_cancelled(cancel)?;
        ensure!(
            input_manifest_with_cancel(&root, cancel)? == manifest,
            "project inputs changed during transfer; create a new remote build request after saving"
        );
        let response = self.rpc(
            &Request::Submit {
                job: request.id.clone(),
            },
            cancel,
        )?;
        ensure!(
            matches!(response, Response::Accepted),
            "unexpected response while submitting remote build"
        );
        Ok(())
    }

    pub fn status(&self, job: &JobId, cursor: u64) -> Result<JobSnapshot> {
        job.validate()?;
        let response = self.rpc(
            &Request::Status {
                job: job.clone(),
                cursor,
            },
            &CancellationToken::default(),
        )?;
        let Response::Status { snapshot } = response else {
            bail!("unexpected response to remote build status");
        };
        ensure!(
            snapshot.next_cursor >= cursor,
            "remote log cursor moved backwards"
        );
        Ok(snapshot)
    }

    pub fn cancel(&self, job: &JobId, force: bool) -> Result<()> {
        job.validate()?;
        let response = self.rpc(
            &Request::Cancel {
                job: job.clone(),
                force,
            },
            &CancellationToken::default(),
        )?;
        ensure!(
            matches!(response, Response::Ok),
            "unexpected response to remote cancellation"
        );
        Ok(())
    }

    pub fn fetch(
        &self,
        root: &Path,
        job: &JobId,
        cancel: &CancellationToken,
    ) -> Result<Vec<PathBuf>> {
        check_cancelled(cancel)?;
        job.validate()?;
        let root = root.canonicalize().context("locating project directory")?;
        ensure!(
            job.project == project_id(&root)?,
            "remote job belongs to a different local project"
        );
        let response = self.rpc(&Request::Artifacts { job: job.clone() }, cancel)?;
        let Response::Artifacts {
            path,
            manifest,
            request,
            targets,
        } = response
        else {
            bail!("unexpected response to remote artifact request");
        };
        ensure!(
            request.id == *job
                && !request.action.is_cleanup()
                && request.action != RemoteAction::ValidateLayers,
            "remote artifact metadata does not match the requested build"
        );
        validate_artifact_manifest(&manifest)?;
        validate_artifact_layout(&request, &targets, &manifest)?;
        let remote = self.transfer_path(&path)?;
        let stage = Stage::new(&root)?;
        self.transfer(
            remote,
            directory_operand(stage.path()),
            &transfer_files(&manifest),
            cancel,
            false,
        )?;
        verify_artifacts(stage.path(), &manifest)?;
        check_cancelled(cancel)?;
        let kind = request.action.kind();
        crate::with_project_build_lock(&root, || {
            stage
                .with_build(Some(format!("Remote {}", request.id.job)))
                .publish(
                    request.selection.variant.as_deref(),
                    request.selection.profile,
                    &targets,
                    kind,
                )
        })?;
        Ok(exported_paths(&root, &request, &targets))
    }

    pub fn delete_artifacts(&self, job: &JobId) -> Result<()> {
        job.validate()?;
        let response = self.rpc(
            &Request::DeleteArtifacts { job: job.clone() },
            &CancellationToken::default(),
        )?;
        ensure!(
            matches!(response, Response::Ok),
            "unexpected response to remote artifact deletion"
        );
        Ok(())
    }

    fn rpc(&self, request: &Request, cancel: &CancellationToken) -> Result<Response> {
        let input = serde_json::to_vec(&RpcRequest {
            release: RELEASE.into(),
            request: request.clone(),
        })?;
        ensure!(
            input.len() <= MAX_RPC_BYTES,
            "remote request exceeds {MAX_RPC_BYTES} bytes"
        );
        let timeout = match request {
            Request::Prepare { .. }
            | Request::PrepareValidation { .. }
            | Request::Submit { .. } => SYNC_RPC_TIMEOUT,
            _ => RPC_TIMEOUT,
        };
        let result = command::run(
            Command::new(&self.ssh)
                .args(SSH_OPTIONS)
                .args(["--", &self.host, "mosaic remote rpc"]),
            Some(&input),
            timeout,
            MAX_RPC_BYTES,
            cancel,
            "remote SSH request",
        )?;
        let response =
            serde_json::from_slice(&result).context("invalid response from remote Mosaic CLI")?;
        match response {
            Response::Error { message } => Err(RemoteServerError { message }.into()),
            response => Ok(response),
        }
    }

    fn transfer_path(&self, path: &str) -> Result<PathBuf> {
        // A portable rsync remote path must remain a single argument in the remote shell.
        ensure!(
            path.starts_with('/')
                && path.len() <= 4096
                && path[1..]
                    .split('/')
                    .all(|part| !matches!(part, "" | "." | "..")
                        && part.bytes().all(|byte| byte.is_ascii_alphanumeric()
                            || matches!(byte, b'.' | b'_' | b'-'))),
            "unsupported remote transfer path; use a Mosaic server directory with ASCII letters, digits, dots, underscores or hyphens in each component"
        );
        Ok(PathBuf::from(format!("{}:{path}/", self.rsync_host)))
    }

    fn transfer(
        &self,
        from: PathBuf,
        to: PathBuf,
        files: &[u8],
        cancel: &CancellationToken,
        upload: bool,
    ) -> Result<()> {
        let shell = format!("ssh {}", SSH_OPTIONS.join(" "));
        let mut process = Command::new("rsync");
        process.args([
            "--checksum",
            "--perms",
            "--times",
            "--dirs",
            "--files-from=-",
            "--from0",
            "--timeout=60",
            "-e",
            &shell,
        ]);
        if upload {
            process.args(["--links", "--safe-links"]);
        }
        process.arg("--").arg(from).arg(to);
        command::run(
            &mut process,
            Some(files),
            TRANSFER_TIMEOUT,
            MAX_RPC_BYTES,
            cancel,
            "remote rsync transfer",
        )?;
        Ok(())
    }
}

fn valid_host_word(value: &str) -> bool {
    value.len() <= 255
        && value
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn check_cancelled(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(Cancelled.into());
    }
    Ok(())
}

fn directory_operand(path: &Path) -> PathBuf {
    path.join("")
}

fn transfer_files(manifest: &InputManifest) -> Vec<u8> {
    let mut files = Vec::new();
    for entry in &manifest.entries {
        files.extend_from_slice(entry.path.as_bytes());
        files.push(0);
    }
    files
}

fn validate_references(root: &Path, request: &JobRequest, manifest: &InputManifest) -> Result<()> {
    let included = manifest
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect::<BTreeSet<_>>();
    let require = |path: &Path| -> Result<()> {
        let absolute = root.join(path);
        let relative = absolute
            .strip_prefix(root)
            .with_context(|| format!("referenced input {} escapes the project", path.display()))?;
        for prefix in relative.ancestors() {
            if root
                .join(prefix)
                .symlink_metadata()
                .is_ok_and(|metadata| metadata.is_symlink())
            {
                let link = prefix.to_str().context("input paths must be UTF-8")?;
                ensure!(
                    included.contains(link),
                    "referenced input symlink is excluded or ignored: {}",
                    prefix.display()
                );
            }
        }
        let resolved = absolute
            .canonicalize()
            .with_context(|| format!("referenced input {} is missing", path.display()))?;
        let relative = resolved
            .strip_prefix(root)
            .with_context(|| format!("referenced input {} escapes the project", path.display()))?;
        let relative = relative.to_str().context("input paths must be UTF-8")?;
        ensure!(
            included.contains(relative),
            "referenced input is excluded or ignored: {}",
            path.display()
        );
        Ok(())
    };
    require(Path::new("mosaic-project.json"))?;
    let validate_selection = |selection: &mosaic_project::Selection| {
        let mut editable_selection = selection.clone();
        editable_selection.targets.clear();
        let (resolved, manifests) =
            mosaic_project::open_for_edit_with_manifests(root, &editable_selection)?;
        if let Some(variant) = &selection.variant {
            require(&Path::new("variants").join(format!("{variant}.json")))?;
        }
        validate_source_urls(&resolved.project.managed_layers)?;
        for target in &selection.targets {
            ensure!(
                resolved.project.targets.contains(target),
                "target {target:?} is not in the project"
            );
        }
        for layer in &resolved.project.layers {
            require(&Path::new(layer).join("conf/layer.conf"))?;
        }
        for target in &resolved.project.targets {
            if !mosaic_project::BUILTIN_TARGETS.contains(&target.as_str()) {
                let definitions = resolved
                    .project
                    .layers
                    .iter()
                    .flat_map(|layer| {
                        ["machine", "multiconfig"]
                            .map(|kind| Path::new(layer).join(format!("conf/{kind}/{target}.conf")))
                    })
                    .filter(|path| root.join(path).is_file())
                    .collect::<Vec<_>>();
                if let Some(definition) = definitions.first()
                    && !definitions.iter().any(|path| require(path).is_ok())
                {
                    require(definition)?;
                }
            }
        }
        Ok(manifests)
    };
    let manifests = validate_selection(&request.selection)?;
    if request.action == RemoteAction::ValidateLayers {
        if request.selection.variant.is_some() {
            validate_selection(&mosaic_project::Selection::default())?;
        }
        let variants = root.join("variants");
        if variants.try_exists()? {
            for entry in fs::read_dir(variants)? {
                let path = entry?.path();
                if path
                    .extension()
                    .is_some_and(|extension| extension == "json")
                {
                    let variant = path
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .context("invalid layer validation variant name")?;
                    if Some(variant) != request.selection.variant.as_deref() {
                        validate_selection(&mosaic_project::Selection {
                            variant: Some(variant.to_owned()),
                            ..Default::default()
                        })?;
                    }
                }
            }
        }
    }
    for bundle in manifests {
        require(bundle.manifest_path())?;
        require(bundle.license_file())?;
        if let Some(app) = bundle.application() {
            require(&app.source_dir().join("CMakeLists.txt"))?;
        }
        for service in bundle.services() {
            for unit in service.unit() {
                require(unit)?;
            }
            match service.build_system() {
                BuildSystem::Cmake => require(&service.source_dir().join("CMakeLists.txt"))?,
                BuildSystem::Cargo => {
                    require(&service.source_dir().join("Cargo.toml"))?;
                    require(&service.source_dir().join("Cargo.lock"))?;
                }
                BuildSystem::Python => require(&service.source_dir().join("pyproject.toml"))?,
            }
        }
    }
    Ok(())
}

fn validate_source_urls(sources: &[ManagedSource]) -> Result<()> {
    for source in sources {
        if let Some((scheme, path)) = source.url.split_once("://") {
            ensure!(
                !matches!(scheme, "http" | "https") || !path.contains(['?', '#']),
                "managed Git URLs for remote builds cannot contain credentials"
            );
            let authority = path.split('/').next().unwrap_or_default();
            if let Some((user, _)) = authority.rsplit_once('@') {
                ensure!(
                    scheme == "ssh" && valid_host_word(user),
                    "managed Git URLs for remote builds cannot contain credentials"
                );
            }
        }
    }
    Ok(())
}

fn validate_artifact_layout(
    request: &JobRequest,
    targets: &[String],
    manifest: &InputManifest,
) -> Result<()> {
    let valid_name = |name: &str| {
        name.as_bytes()
            .first()
            .is_some_and(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
            && name.bytes().all(|character| {
                character.is_ascii_lowercase()
                    || character.is_ascii_digit()
                    || matches!(character, b'_' | b'-')
            })
    };
    let declared = targets.iter().collect::<BTreeSet<_>>();
    ensure!(
        !targets.is_empty()
            && targets.len() == declared.len()
            && targets.iter().all(|name| valid_name(name))
            && request.selection.variant.as_deref().is_none_or(valid_name)
            && (request.selection.targets.is_empty() || request.selection.targets == targets),
        "invalid target or variant in remote artifact metadata"
    );
    let kind = request.action.kind();
    for entry in &manifest.entries {
        let (target, name) = entry
            .path
            .split_once('/')
            .context("remote artifact must belong to a target")?;
        ensure!(
            targets.iter().any(|declared| declared == target),
            "unexpected artifact target {target}"
        );
        ensure!(name != "sdk", "invalid SDK artifact path");
        let sdk = name.starts_with("sdk/");
        ensure!(
            (kind != BuildKind::Image || !sdk) && (kind != BuildKind::Sdk || sdk),
            "unexpected artifact kind for {}",
            entry.path
        );
    }
    Ok(())
}

fn exported_paths(root: &Path, request: &JobRequest, targets: &[String]) -> Vec<PathBuf> {
    let artifacts = root.join("build/artifacts");
    let base = match &request.selection.variant {
        Some(variant) => artifacts.join("variants").join(variant),
        None => artifacts.join("base"),
    };
    let profile = match request.selection.profile {
        Profile::Dev => "dev",
        Profile::Prod => "prod",
    };
    let mut paths = Vec::new();
    for target in targets {
        let directory = base.join(target);
        if request.action.kind() != BuildKind::Sdk {
            paths.push(directory.join(profile));
        }
        if request.action.kind() != BuildKind::Image {
            paths.push(directory.join(format!("{profile}-sdk")));
        }
    }
    paths
}

pub fn new_id() -> Result<String> {
    let mut bytes = [0_u8; 16];
    File::open("/dev/urandom")
        .context("opening the operating system random source")?
        .read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn project_id(root: &Path) -> Result<String> {
    let root = root.canonicalize().context("locating project directory")?;
    let state = root.join(".mosaic");
    match fs::create_dir(&state) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error).context("creating local Mosaic state"),
    }
    ensure!(
        state.symlink_metadata()?.is_dir(),
        "unsafe local Mosaic state directory"
    );
    let path = state.join(PROJECT_ID);
    match path.symlink_metadata() {
        Ok(_) => return read_id(&path),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("checking the remote project ID"),
    }
    let id = new_id()?;
    let mut temporary = tempfile::NamedTempFile::new_in(&state)?;
    writeln!(temporary, "{id}")?;
    temporary.as_file().sync_all()?;
    match temporary.persist_noclobber(&path) {
        Ok(_) => Ok(id),
        Err(error) if error.error.kind() == ErrorKind::AlreadyExists => read_id(&path),
        Err(error) => Err(error).context("saving the remote project ID"),
    }
}

fn read_id(path: &Path) -> Result<String> {
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= 33,
        "invalid local remote project ID file"
    );
    let mut id = String::new();
    File::open(path)?
        .take(34)
        .read_to_string(&mut id)
        .context("reading the persisted remote project ID")?;
    let id = id.strip_suffix('\n').unwrap_or(&id);
    validate_id(id)?;
    Ok(id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::manifest::artifact_manifest;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn install_script(client: &mut RemoteClient, directory: &Path, script: &str) {
        client.ssh = directory.join("ssh-fixture");
        fs::write(&client.ssh, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&client.ssh, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn preflight_uses_fixed_rpc_and_distinguishes_errors() {
        let temp = tempfile::tempdir().unwrap();
        let mut client = RemoteClient::new("builder@example.test").unwrap();
        let reply = serde_json::to_string(&Response::Ready {
            release: RELEASE.into(),
        })
        .unwrap();
        install_script(
            &mut client,
            temp.path(),
            &format!(
                "for arg do last=$arg; done\ntest \"$last\" = 'mosaic remote rpc' || exit 2\ntest \"$(cat)\" = '{{\"release\":\"{RELEASE}\",\"type\":\"preflight\"}}' || exit 3\nprintf '%s' '{reply}'"
            ),
        );
        client.preflight().unwrap();
        install_script(
            &mut client,
            temp.path(),
            "printf '%s' '{\"type\":\"ready\",\"release\":\"0.0.0\"}'",
        );
        assert!(
            client
                .preflight()
                .unwrap_err()
                .to_string()
                .contains("install Mosaic")
        );
        install_script(
            &mut client,
            temp.path(),
            "printf '%s' '{\"type\":\"error\",\"message\":\"server unavailable\"}'",
        );
        assert!(client.preflight().unwrap_err().is::<RemoteServerError>());
        install_script(
            &mut client,
            temp.path(),
            "echo 'Host key verification failed.' >&2; exit 255",
        );
        let error = client.preflight().unwrap_err();
        assert!(!error.is::<RemoteServerError>());
        assert!(error.to_string().contains("Host key verification failed"));
    }

    #[test]
    fn validation_relays_parse_progress_and_rejects_success_without_it() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("project");
        mosaic_project::create(&root, None, mosaic_project::Template::Empty).unwrap();
        let options = BuildOptions {
            project: root,
            selection: Default::default(),
            jobs: None,
            mirrors: Default::default(),
            source: false,
            image: DEFAULT_IMAGE.into(),
        };
        let mut client = RemoteClient::new("builder").unwrap();
        let ready = serde_json::to_string(&Response::Ready {
            release: RELEASE.into(),
        })
        .unwrap();
        let phase = format!(
            "{} base project (prod) (2/2)",
            crate::layer_validation::PARSE_COMPLETE_PHASE
        );
        for includes_parse in [false, true] {
            let status_response = |events, next_cursor| {
                serde_json::to_string(&Response::Status {
                    snapshot: JobSnapshot {
                        state: JobState::Success,
                        next_cursor,
                        events,
                        message: None,
                    },
                })
                .unwrap()
            };
            let first = if includes_parse {
                status_response(
                    vec![BuildEvent::Progress {
                        phase: phase.clone(),
                        percent: None,
                    }],
                    1,
                )
            } else {
                status_response(Vec::new(), 0)
            };
            let last = status_response(Vec::new(), 1);
            install_script(
                &mut client,
                fixture.path(),
                &format!(
                    r#"case $(cat) in
 *'"type":"preflight"'*) printf '%s' '{ready}' ;;
 *'"type":"prepare_validation"'*) printf '%s' '{{"type":"accepted"}}' ;;
 *'"cursor":0'*) printf '%s' '{first}' ;;
 *'"cursor":1'*) printf '%s' '{last}' ;;
 *) exit 19;;
esac"#
                ),
            );
            let mut phases = Vec::new();
            let result = client.validate_managed_layers(
                &options,
                &[],
                &CancellationToken::default(),
                &mut |event| {
                    if let BuildEvent::Progress { phase, .. } = event {
                        phases.push(phase);
                    }
                },
            );
            assert_eq!(phases.contains(&phase), includes_parse);
            if includes_parse {
                result.unwrap();
            } else {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("without a BitBake parse completion event")
                );
            }
        }
    }

    #[test]
    fn accepted_submission_skips_upload_and_ignored_layer_inputs_fail_locally() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("project");
        mosaic_project::create(&root, None, mosaic_project::Template::Empty).unwrap();
        let configuration = root.join("mosaic-project.json");
        let mut project: serde_json::Value =
            serde_json::from_slice(&fs::read(&configuration).unwrap()).unwrap();
        project["managed_layers"] = serde_json::json!([{
            "url": "framework://meta-openembedded",
            "layers": [{"name": "meta-networking", "subdir": "meta-networking", "variants": []}],
        }]);
        fs::write(&configuration, serde_json::to_vec(&project).unwrap()).unwrap();
        let request = JobRequest {
            id: JobId {
                project: project_id(&root).unwrap(),
                job: new_id().unwrap(),
            },
            action: RemoteAction::Image,
            selection: mosaic_project::Selection::default(),
            jobs: None,
            mirrors: Default::default(),
        };
        let reply = serde_json::to_string(&Response::Ready {
            release: RELEASE.into(),
        })
        .unwrap();
        let mut client = RemoteClient::new("builder").unwrap();
        install_script(
            &mut client,
            fixture.path(),
            &format!(
                "case $(cat) in\n *'\"type\":\"preflight\"'*) printf '%s' '{reply}' ;;\n *'\"type\":\"prepare\"'*) printf '%s' '{{\"type\":\"accepted\"}}' ;;\n *) exit 19;;\nesac"
            ),
        );
        client
            .start(&root, &request, &CancellationToken::default(), &mut |_| {})
            .unwrap();

        let output = Command::new("git")
            .current_dir(&root)
            .args(["init", "--quiet"])
            .output()
            .unwrap();
        assert!(output.status.success());
        fs::write(root.join(".gitignore"), "local-layer/conf/layer.conf\n").unwrap();
        project["layers"] = serde_json::json!(["local-layer"]);
        fs::write(configuration, serde_json::to_vec(&project).unwrap()).unwrap();
        fs::create_dir_all(root.join("local-layer/conf")).unwrap();
        fs::write(root.join("local-layer/conf/layer.conf"), "layer").unwrap();
        let error = client
            .start(&root, &request, &CancellationToken::default(), &mut |_| {})
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("excluded or ignored: local-layer/conf/layer.conf")
        );
    }

    #[test]
    fn rsync_upload_preserves_relative_links_and_file_permissions() {
        if Command::new("rsync").arg("--version").output().is_err() {
            return;
        }
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        fs::create_dir(source.path().join("links")).unwrap();
        let script = source.path().join("script file.sh");
        fs::write(&script, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(script, fs::Permissions::from_mode(0o755)).unwrap();
        symlink("../script file.sh", source.path().join("links/run")).unwrap();
        let cancel = CancellationToken::default();
        let manifest = input_manifest_with_cancel(source.path(), &cancel).unwrap();
        let client = RemoteClient::new("builder").unwrap();
        client
            .transfer(
                directory_operand(source.path()),
                directory_operand(destination.path()),
                &transfer_files(&manifest),
                &cancel,
                true,
            )
            .unwrap();
        crate::remote::manifest::verify_manifest(destination.path(), &manifest).unwrap();
    }

    #[test]
    fn validates_hosts_and_rsync_operands() {
        for host in [
            "-oProxyCommand=evil",
            "bad host",
            "user@-host",
            "a@b@c",
            "host:123",
            "",
        ] {
            assert!(RemoteClient::new(host).is_err(), "{host}");
        }
        let client = RemoteClient::new("mosaic@[2001:db8::1]").unwrap();
        assert_eq!(client.host, "mosaic@2001:db8::1");
        assert_eq!(
            client.transfer_path("/var/lib/mosaic/job").unwrap(),
            Path::new("mosaic@[2001:db8::1]:/var/lib/mosaic/job/")
        );
        for path in [
            "relative",
            "/tmp/../secret",
            "/tmp/path with spaces",
            "/tmp/$HOST",
            "/tmp//job",
            "/tmp/job;",
        ] {
            assert!(client.transfer_path(path).is_err(), "{path}");
        }
    }

    #[test]
    fn project_ids_stay_stable_and_do_not_follow_metadata_symlinks() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let threads = (0..4)
            .map(|_| {
                let root = first.path().to_owned();
                thread::spawn(move || project_id(&root).unwrap())
            })
            .collect::<Vec<_>>();
        let id = project_id(first.path()).unwrap();
        for handle in threads {
            assert_eq!(handle.join().unwrap(), id);
        }
        assert_ne!(id, project_id(second.path()).unwrap());
        fs::remove_file(second.path().join(".mosaic").join(PROJECT_ID)).unwrap();
        symlink(
            first.path().join(".mosaic").join(PROJECT_ID),
            second.path().join(".mosaic").join(PROJECT_ID),
        )
        .unwrap();
        assert!(project_id(second.path()).is_err());
    }

    #[test]
    fn verifies_multi_target_artifacts_and_preserves_prior_exports_on_corruption() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("retained");
        let project = temp.path().join("project");
        fs::create_dir(&project).unwrap();
        let request = JobRequest {
            id: JobId {
                project: project_id(&project).unwrap(),
                job: new_id().unwrap(),
            },
            action: RemoteAction::ImageAndSdk,
            selection: mosaic_project::Selection {
                variant: Some("test".into()),
                profile: Profile::Prod,
                targets: vec!["qemu".into(), "raspberrypi".into()],
            },
            jobs: None,
            mirrors: Default::default(),
        };
        let targets = &request.selection.targets;
        for target in targets {
            let path = source.join(target);
            fs::create_dir_all(path.join("sdk")).unwrap();
            fs::write(path.join("image file.wic"), b"image").unwrap();
            fs::write(path.join("sdk/install.sh"), b"sdk").unwrap();
        }
        let manifest = artifact_manifest(&source).unwrap();
        validate_artifact_layout(&request, targets, &manifest).unwrap();
        let client = RemoteClient::new("builder").unwrap();
        let cancel = CancellationToken::default();
        let expected = exported_paths(&project, &request, targets);
        if Command::new("rsync").arg("--version").output().is_err() {
            return;
        }
        for corrupted in [false, true] {
            if corrupted {
                fs::write(source.join("qemu/image file.wic"), b"corrupt transfer").unwrap();
            }
            let stage = Stage::new(&project).unwrap();
            client
                .transfer(
                    directory_operand(&source),
                    directory_operand(stage.path()),
                    &transfer_files(&manifest),
                    &cancel,
                    false,
                )
                .unwrap();
            let result = verify_artifacts(stage.path(), &manifest).and_then(|()| {
                stage
                    .with_build(Some(format!("Remote {}", request.id.job)))
                    .publish(
                        request.selection.variant.as_deref(),
                        request.selection.profile,
                        targets,
                        request.action.kind(),
                    )
            });
            assert_eq!(result.is_err(), corrupted);
            let reports = crate::analysis::history(&project).unwrap();
            assert_eq!(reports.len(), 2);
            assert_eq!(reports[0].build, Some(format!("Remote {}", request.id.job)));
            assert_eq!(
                fs::read(expected[0].join("image file.wic")).unwrap(),
                b"image"
            );
            assert_eq!(fs::read(expected[1].join("install.sh")).unwrap(), b"sdk");
            assert_eq!(
                fs::read(expected[2].join("image file.wic")).unwrap(),
                b"image"
            );
            assert_eq!(fs::read(expected[3].join("install.sh")).unwrap(), b"sdk");
        }
    }
}
