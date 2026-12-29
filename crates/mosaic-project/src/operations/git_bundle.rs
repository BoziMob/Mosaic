use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fmt, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use super::{
    bundles::id_valid,
    files::{self, Edit, Undo, tree_digest},
};

mod git;

const MANIFEST: &str = "mosaic-app.json";
const SOURCE_FILE: &str = "mosaic-git.json";

/// Fetch one compatible bundle at an explicit Git branch, tag or commit.
#[derive(Debug, Clone)]
pub struct GitBundleImport {
    pub url: String,
    pub revision: String,
    /// Bundle directory within the repository. Omit to find the only manifest on
    /// import or to reuse the recorded directory on update.
    pub path: Option<String>,
    /// Existing imported bundle ID, if replacing a clean snapshot.
    pub update: Option<String>,
}

/// Portable provenance saved alongside an imported bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitBundleSource {
    schema_version: u32,
    pub url: String,
    pub revision: String,
    pub path: String,
    pub commit: String,
    snapshot_sha256: String,
}

/// The Git operation was cancelled before its project edit committed.
#[derive(Debug)]
pub struct GitBundleCancelled;

impl fmt::Display for GitBundleCancelled {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt.write_str("Git bundle operation cancelled")
    }
}

impl std::error::Error for GitBundleCancelled {}

/// Read the provenance for an imported bundle, even if its sources have local edits.
pub fn git_bundle_source(root: &Path, id: &str) -> Result<Option<GitBundleSource>> {
    let root = root.canonicalize()?;
    let destination = bundle_path(id)?;
    Ok(read_source(&root, &destination)?.map(|(source, _)| source))
}

/// Fetch, validate and vendor the tracked contents of a bundle from Git, or
/// update an existing imported bundle without replacing local changes.
pub fn import_git_bundle(
    root: &Path,
    request: &GitBundleImport,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(&str),
) -> Result<Undo> {
    let check = || {
        if cancelled() {
            Err(GitBundleCancelled.into())
        } else {
            Ok(())
        }
    };
    check()?;
    ensure!(
        git::valid_revision(&request.revision),
        "expected a Git branch, tag or full commit ID"
    );
    if let Some(path) = &request.path {
        ensure!(
            path == "." || git::valid_path(path),
            "invalid repository-relative bundle path"
        );
    }
    let allow_file = git::local_transport(&request.url)?;
    let url = canonical_url(&request.url, allow_file)?;
    let root = root.canonicalize().context("locating project directory")?;
    let previous = request
        .update
        .as_deref()
        .map(|id| prepare_update(&root, id, &url, &check))
        .transpose()?;
    super::validate(&root).context("validating the existing project")?;

    let requested_path = request.path.as_deref().or_else(|| {
        previous
            .as_ref()
            .map(|previous| previous.source.path.as_str())
    });
    let git_directory = tempfile::tempdir()?;
    let repository = git::Repository {
        directory: git_directory.path(),
        check: &check,
        allow_file,
    };
    progress("Fetching Git bundle revision");
    let commit = repository.fetch(&url, &request.revision)?;
    progress("Inspecting the Git bundle tree");
    let tree = repository.tree(&commit)?;

    let mut created = NewDirectories::default();
    let trash = Path::new(".mosaic/trash");
    for path in [Path::new(".mosaic"), trash] {
        created.ensure(files::safe_path(&root, path)?)?;
    }
    let slot = tempfile::tempdir_in(root.join(trash))?;
    let staged = slot.path().join("content");
    fs::create_dir(&staged)?;
    let path = repository.materialize(&staged, &tree, requested_path, &commit)?;
    progress("Validating the staged bundle");
    check()?;
    let manifest = mosaic_manifest::load_manifest(&staged.join(MANIFEST))
        .context("validating the staged Git bundle manifest")?;
    let id = manifest.id();
    ensure!(
        !manifest.is_draft(),
        "the Git bundle manifest describes an incomplete draft"
    );
    let destination = bundle_path(id)?;
    let target = files::safe_path(&root, &destination)?;
    match &previous {
        Some(previous) => {
            ensure!(
                previous.destination == destination,
                "the Git revision declares bundle {id:?} instead of the existing bundle"
            );
        }
        None => ensure!(
            !target.try_exists()?,
            "bundle destination already exists: apps/{id}"
        ),
    }
    let mut source = GitBundleSource {
        schema_version: 1,
        url,
        revision: request.revision.clone(),
        path,
        commit,
        snapshot_sha256: String::new(),
    };
    source.snapshot_sha256 = snapshot_checksum(&source, tree_digest(&staged, None, &check)?)?;
    fs::write(staged.join(SOURCE_FILE), files::json_bytes(&source)?)?;
    let staged_digest = tree_digest(&staged, None, &check)?;
    progress("Installing the validated Git bundle");
    check()?;
    created.ensure(files::safe_path(&root, Path::new("apps"))?)?;

    let mut edits = Vec::new();
    let recovery = if let Some(previous) = previous {
        let backup = files::slot(&root)?;
        edits.push(Edit::MoveTree {
            from: previous.destination,
            to: backup.clone(),
            digest: previous.digest,
        });
        Some(backup)
    } else {
        None
    };
    edits.push(Edit::MoveTree {
        from: staged.strip_prefix(&root)?.to_owned(),
        to: destination,
        digest: staged_digest,
    });
    let result = files::apply_with_check(&root, edits, &check);
    if result.is_ok() {
        let _ = slot.keep();
        let action = if request.update.is_some() {
            "Updated"
        } else {
            "Imported"
        };
        progress(&format!("{action} bundle {id} at {}", source.commit));
    } else if let Some(backup) = recovery {
        // Remove the empty slot after a normal rollback. A failed rollback keeps
        // the original bundle in recovery storage.
        let _ = fs::remove_dir(root.join(backup.parent().unwrap()));
    }
    result
}

fn bundle_path(id: &str) -> Result<PathBuf> {
    ensure!(id_valid(id), "invalid bundle identifier");
    Ok(Path::new("apps").join(id))
}

fn canonical_url(url: &str, allow_file: bool) -> Result<String> {
    if !allow_file || url.starts_with("file://") {
        return Ok(url.to_owned());
    }
    Ok(Path::new(url)
        .canonicalize()
        .context("locating local Git repository")?
        .to_str()
        .context("local Git repository path must be UTF-8")?
        .to_owned())
}

fn read_source(root: &Path, destination: &Path) -> Result<Option<(GitBundleSource, Vec<u8>)>> {
    let path = files::safe_path(root, &destination.join(SOURCE_FILE))?;
    match path.symlink_metadata() {
        Ok(metadata) => ensure!(
            metadata.is_file(),
            "expected Git provenance file: {}",
            path.display()
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let bytes = fs::read(&path)?;
    let source = serde_json::from_slice::<GitBundleSource>(&bytes)
        .with_context(|| format!("invalid Git provenance in {}", path.display()))?;
    let is_local = git::local_transport(&source.url).context("invalid Git provenance URL")?;
    ensure!(
        source.schema_version == 1
            && git::valid_revision(&source.revision)
            && (source.path == "." || git::valid_path(&source.path))
            && (git::valid_hash(&source.commit, 40) || git::valid_hash(&source.commit, 64))
            && git::valid_hash(&source.snapshot_sha256, 64)
            && (!is_local
                || source.url.starts_with("file://")
                || Path::new(&source.url).is_absolute()),
        "invalid Git provenance in {}",
        path.display()
    );
    Ok(Some((source, bytes)))
}

struct PreviousBundle {
    source: GitBundleSource,
    destination: PathBuf,
    digest: [u8; 32],
}

fn prepare_update(
    root: &Path,
    id: &str,
    url: &str,
    check: &dyn Fn() -> Result<()>,
) -> Result<PreviousBundle> {
    let destination = bundle_path(id)?;
    let (source, metadata) = read_source(root, &destination)?
        .with_context(|| format!("bundle {id:?} has no Git import provenance"))?;
    let path = files::safe_path(root, &destination)?;
    let dirty = || format!("bundle {id:?} has local changes");
    // Capture the full tree first so any changes after checking the pristine
    // snapshot are also detected when the transaction moves the old tree.
    let digest = tree_digest(&path, None, check).with_context(dirty)?;
    let snapshot = tree_digest(&path, Some(SOURCE_FILE), check).with_context(dirty)?;
    ensure!(
        snapshot_checksum(&source, snapshot)? == source.snapshot_sha256
            && files::json_bytes(&source)? == metadata
            && fs::read(path.join(SOURCE_FILE))? == metadata,
        "bundle {id:?} has local changes, restore the imported files before updating"
    );
    ensure!(
        source.url == url,
        "use the recorded Git repository URL to update bundle {id:?}"
    );
    Ok(PreviousBundle {
        source,
        destination,
        digest,
    })
}

fn snapshot_checksum(source: &GitBundleSource, tree: [u8; 32]) -> Result<String> {
    use std::fmt::Write;
    let mut provenance = source.clone();
    provenance.snapshot_sha256.clear();
    let mut hash = Sha256::new();
    hash.update(tree);
    hash.update(serde_json::to_vec(&provenance)?);
    let mut encoded = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(encoded, "{byte:02x}").unwrap();
    }
    Ok(encoded)
}

/// Tidy directories created for an unsuccessful import. Existing directories,
/// undo slots and anything else written to a directory are preserved.
#[derive(Default)]
struct NewDirectories(Vec<PathBuf>);

impl NewDirectories {
    fn ensure(&mut self, path: PathBuf) -> Result<()> {
        match fs::create_dir(&path) {
            Ok(()) => self.0.push(path),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => ensure!(
                path.symlink_metadata()?.is_dir(),
                "expected plain project directory: {}",
                path.display()
            ),
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }
}

impl Drop for NewDirectories {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }
}
