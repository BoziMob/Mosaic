//! Project-local workspace state and exclusive Studio access.

use crate::{EntryKind, ExplorerView, explorer::inspect, is_finder_metadata};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use mosaic_project::Profile;
use serde::{Deserialize, Serialize};

/// Keep this guard alive for the whole editing session. The lock file stays in
/// place so competing instances always lock the same file.
#[derive(Debug)]
pub struct ProjectLock {
    file: File,
}

impl ProjectLock {
    pub fn acquire(root: &Path) -> Result<Self> {
        let dir = ensure_workspace_dir(root)?;
        let path = dir.join("studio.lock");
        ensure_regular_or_missing(&path)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .with_context(|| format!("open Studio lock {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => {
                bail!("project is already open in another Studio session")
            }
            Err(error) => Err(error).with_context(|| format!("lock project {}", root.display())),
        }
    }
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        // Explicitly release the lock even if another thread forked a child
        // that temporarily inherited this descriptor before exec.
        let _ = self.file.unlock();
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    /// Project-relative paths and absolute paths to read-only framework files.
    pub tabs: Vec<PathBuf>,
    pub active_tab: Option<PathBuf>,
    pub expanded: Vec<PathBuf>,
    pub framework_expanded: Vec<PathBuf>,
    pub explorer_view: ExplorerView,
    pub explorer_width: f32,
    pub details_height: f32,
    pub explorer_visible: bool,
    pub details_visible: bool,
    pub targets: Vec<String>,
    pub variant: Option<String>,
    pub profile: Profile,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active_tab: None,
            expanded: Vec::new(),
            framework_expanded: Vec::new(),
            explorer_view: ExplorerView::Project,
            explorer_width: 220.0,
            details_height: 170.0,
            explorer_visible: true,
            details_visible: true,
            targets: Vec::new(),
            variant: None,
            profile: Profile::Dev,
        }
    }
}

impl Workspace {
    pub fn load(root: &Path) -> Result<Self> {
        let dir = root.join(".mosaic");
        if !workspace_dir_exists(&dir)? {
            return Ok(Self::default());
        }
        let path = dir.join("workspace.json");
        if !ensure_regular_or_missing(&path)? {
            return Ok(Self::default());
        }
        let file = File::open(&path)
            .with_context(|| format!("read Studio workspace {}", path.display()))?;
        serde_json::from_reader(BufReader::new(file))
            .with_context(|| format!("parse Studio workspace {}", path.display()))
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let dir = ensure_workspace_dir(root)?;
        let mut temporary = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer_pretty(&mut temporary, self)?;
        temporary.write_all(b"\n")?;
        temporary.as_file().sync_all()?;
        let path = dir.join("workspace.json");
        temporary
            .persist(&path)
            .with_context(|| format!("replace Studio workspace {}", path.display()))?;
        Ok(())
    }

    /// Drop stale references and accept only relative paths within the project.
    pub fn sanitize(&mut self, root: &Path, targets: &[String]) {
        self.sanitize_with_framework(root, targets, None);
    }

    pub(crate) fn sanitize_with_framework(
        &mut self,
        root: &Path,
        targets: &[String],
        framework: Option<&Path>,
    ) {
        let canonical_root = root.canonicalize().ok();
        let valid = |path: &Path, kind| {
            canonical_root.as_ref().is_some_and(|root| {
                inspect(root, path, false).is_ok_and(|(_, actual)| actual == Some(kind))
            })
        };
        let mut seen = HashSet::new();
        self.tabs.retain(|path| {
            if is_finder_metadata(path) {
                return false;
            }
            let exists = if path.is_absolute() {
                framework.is_some_and(|root| {
                    path.strip_prefix(root).is_ok_and(|relative| {
                        inspect(root, relative, false)
                            .is_ok_and(|(_, kind)| kind == Some(EntryKind::File))
                    })
                })
            } else {
                valid(path, EntryKind::File)
            };
            exists && seen.insert(path.clone())
        });
        seen.clear();
        self.expanded
            .retain(|path| valid(path, EntryKind::Directory) && seen.insert(path.clone()));
        if self
            .active_tab
            .as_ref()
            .is_none_or(|path| !self.tabs.contains(path))
        {
            self.active_tab = self.tabs.first().cloned();
        }
        let mut seen = HashSet::new();
        self.targets
            .retain(|target| targets.contains(target) && seen.insert(target.clone()));
        self.explorer_width =
            panel_size(self.explorer_width, Self::default().explorer_width, 600.0);
        self.details_height =
            panel_size(self.details_height, Self::default().details_height, 500.0);
    }

    pub(crate) fn sanitize_framework(&mut self, root: Option<&Path>) {
        let mut seen = HashSet::new();
        self.framework_expanded.retain(|path| {
            root.is_some_and(|root| {
                (path.as_os_str().is_empty()
                    || inspect(root, path, false)
                        .is_ok_and(|(_, kind)| kind == Some(EntryKind::Directory)))
                    && seen.insert(path.clone())
            })
        });
    }
}

fn panel_size(size: f32, default: f32, max: f32) -> f32 {
    if size.is_finite() {
        size.clamp(80.0, max)
    } else {
        default
    }
}

fn ensure_workspace_dir(root: &Path) -> Result<PathBuf> {
    let dir = root.join(".mosaic");
    if !workspace_dir_exists(&dir)? {
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                ensure!(
                    workspace_dir_exists(&dir)?,
                    "workspace directory disappeared"
                );
            }
            Err(error) => return Err(error).with_context(|| format!("create {}", dir.display())),
        }
    }
    // Scaffolds already ignore .mosaic at the project level. This also keeps
    // Studio's files out of version control for projects created elsewhere.
    let ignore = dir.join(".gitignore");
    if !ensure_regular_or_missing(&ignore)? {
        let mut staged = tempfile::NamedTempFile::new_in(&dir)?;
        staged.write_all(b"*\n")?;
        match staged.persist_noclobber(&ignore) {
            Ok(_) => {}
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                ensure_regular_or_missing(&ignore)?;
            }
            Err(error) => {
                return Err(error).with_context(|| format!("create {}", ignore.display()));
            }
        }
    }
    Ok(dir)
}

fn workspace_dir_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(
                metadata.is_dir(),
                "{} must be a directory without symlinks",
                path.display()
            );
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

fn ensure_regular_or_missing(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(
                metadata.is_file(),
                "{} must be a regular file",
                path.display()
            );
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;

    #[test]
    fn dropping_project_lock_releases_inherited_descriptor() {
        let root = tempfile::tempdir().unwrap();
        let lock = ProjectLock::acquire(root.path()).unwrap();
        let inherited = lock.file.try_clone().unwrap();
        assert!(ProjectLock::acquire(root.path()).is_err());
        drop(lock);
        let reopened = ProjectLock::acquire(root.path()).unwrap();
        drop((reopened, inherited));
    }
}
