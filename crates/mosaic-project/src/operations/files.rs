use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Component, Path, PathBuf},
};

use super::validate;

mod tree;
pub(super) use tree::tree_digest;

#[derive(Debug, Clone)]
pub(super) enum Edit {
    Write {
        path: PathBuf,
        before: Vec<u8>,
        after: Vec<u8>,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    MoveTree {
        from: PathBuf,
        to: PathBuf,
        digest: [u8; 32],
    },
}

impl Edit {
    pub(super) fn write(path: impl Into<PathBuf>, before: &[u8], after: Vec<u8>) -> Self {
        Self::Write {
            path: path.into(),
            before: before.into(),
            after,
        }
    }

    fn inverse(self) -> Self {
        match self {
            Self::Write {
                path,
                before,
                after,
            } => Self::Write {
                path,
                before: after,
                after: before,
            },
            Self::Move { from, to } => Self::Move { from: to, to: from },
            Self::MoveTree { from, to, digest } => Self::MoveTree {
                from: to,
                to: from,
                digest,
            },
        }
    }
}

/// A reversible managed operation. Undo returns the corresponding redo operation.
#[derive(Debug, Clone)]
pub struct Undo(Vec<Edit>);

impl Undo {
    /// Reverse the operation, refusing to overwrite files changed externally.
    pub fn undo(self, root: &Path) -> Result<Self> {
        apply(root, self.0)
    }

    /// Permanently delete recovery content owned by this history entry.
    ///
    /// Call only after removing the entry and all its copies from undo and redo history.
    pub fn discard(self, root: &Path) -> Result<()> {
        let root = root.canonicalize()?;
        for edit in self.0 {
            let (from, to, digest) = match edit {
                Edit::Move { from, to } => (from, to, None),
                Edit::MoveTree { from, to, digest } => (from, to, Some(digest)),
                Edit::Write { .. } => continue,
            };
            for path in [from, to] {
                if path.starts_with(".mosaic/trash")
                    && path.file_name().is_some_and(|n| n == "content")
                {
                    let directory = path.parent().context("invalid recovery path")?;
                    ensure!(
                        directory.parent() == Some(Path::new(".mosaic/trash")),
                        "invalid recovery path"
                    );
                    let directory = safe_path(&root, directory)?;
                    if let Some(digest) = digest {
                        let recovery = safe_path(&root, &path)?;
                        if recovery.try_exists()? {
                            require_tree_digest(&recovery, digest, &|| Ok(()))?;
                        }
                    }
                    if directory.try_exists()? {
                        fs::remove_dir_all(directory)?;
                    }
                }
            }
        }
        Ok(())
    }
}

// Reject symlinks even within the project for mutations, including dangling links.
pub(super) fn safe_path(root: &Path, relative: &Path) -> Result<PathBuf> {
    ensure!(
        !relative.as_os_str().is_empty()
            && relative
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "expected a project-relative path: {}",
        relative.display()
    );
    let mut path = root.to_owned();
    for part in relative.components() {
        path.push(part.as_os_str());
        match fs::symlink_metadata(&path) {
            Ok(meta) => ensure!(
                !meta.file_type().is_symlink(),
                "refusing to modify symlink {}",
                path.display()
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(path)
}

fn execute(root: &Path, edit: &Edit, check: &dyn Fn() -> Result<()>) -> Result<()> {
    match edit {
        Edit::Write {
            path,
            before,
            after,
        } => {
            let path = safe_path(root, path)?;
            ensure!(
                fs::metadata(&path)?.is_file(),
                "expected a regular file: {}",
                path.display()
            );
            ensure!(
                fs::read(&path)? == *before,
                "file changed externally: {}",
                path.display()
            );
            let mut staged =
                tempfile::NamedTempFile::new_in(path.parent().context("missing parent")?)?;
            staged
                .as_file()
                .set_permissions(fs::metadata(&path)?.permissions())?;
            staged.write_all(after)?;
            staged.as_file().sync_all()?;
            ensure!(
                fs::read(&path)? == *before,
                "file changed externally: {}",
                path.display()
            );
            staged.persist(&path).map_err(|error| error.error)?;
        }
        Edit::Move { from, to } | Edit::MoveTree { from, to, .. } => {
            let from = safe_path(root, from)?;
            let to = safe_path(root, to)?;
            ensure!(from.try_exists()?, "missing source: {}", from.display());
            if let Edit::MoveTree { digest, .. } = edit {
                require_tree_digest(&from, *digest, check)?;
                check()?;
            }
            ensure!(
                !to.try_exists()?,
                "destination already exists: {}",
                to.display()
            );
            fs::rename(&from, &to)
                .with_context(|| format!("moving {} to {}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

fn require_tree_digest(
    path: &Path,
    digest: [u8; 32],
    check: &dyn Fn() -> Result<()>,
) -> Result<()> {
    let actual = tree_digest(path, None, check)
        .with_context(|| format!("checking for local changes in {}", path.display()))?;
    ensure!(
        actual == digest,
        "directory has local changes: {}",
        path.display()
    );
    Ok(())
}

pub(super) fn apply(root: &Path, edits: Vec<Edit>) -> Result<Undo> {
    apply_with_check(root, edits, &|| Ok(()))
}

pub(super) fn apply_with_check(
    root: &Path,
    edits: Vec<Edit>,
    check: &dyn Fn() -> Result<()>,
) -> Result<Undo> {
    let root = root.canonicalize()?;
    let mut completed = Vec::new();
    let result = (|| {
        for edit in edits {
            check()?;
            execute(&root, &edit, check)?;
            completed.push(edit.inverse());
        }
        validate(&root)
    })();
    completed.reverse();
    if let Err(error) = result {
        for edit in &completed {
            if let Err(rollback) = execute(&root, edit, &|| Ok(())) {
                bail!("{error:#}; rollback failed: {rollback:#}");
            }
        }
        return Err(error);
    }
    Ok(Undo(completed))
}

// Keep removed content in the project's local state so undo never destroys user files.
pub(super) fn slot(root: &Path) -> Result<PathBuf> {
    let root = root.canonicalize()?;
    let trash = safe_path(&root, Path::new(".mosaic/trash"))?;
    fs::create_dir_all(&trash)?;
    let directory = tempfile::tempdir_in(&trash)?.keep();
    Ok(directory.strip_prefix(root)?.join("content"))
}

pub(super) fn json_bytes(value: &impl serde::Serialize) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}
