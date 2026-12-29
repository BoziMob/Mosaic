//! Project explorer paths, directory reads, and ordinary file changes.

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplorerView {
    #[default]
    Project,
    UserFiles,
    FullFilesystem,
}

pub struct Bundle {
    pub id: String,
    pub name: String,
    pub manifest: PathBuf,
    pub application: Option<BundleSource>,
    pub services: Vec<BundleSource>,
    pub include_in_prod: bool,
    pub enabled: bool,
    pub selected: bool,
    pub git_source: Option<crate::GitBundleSource>,
}

pub struct BundleSource {
    pub name: String,
    pub directory: PathBuf,
    pub units: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    File,
    Other,
}

pub struct ExplorerEntry {
    pub name: OsString,
    pub kind: EntryKind,
}

pub enum FileChange {
    NewFile(PathBuf),
    NewDirectory(PathBuf),
    Rename { path: PathBuf, to: PathBuf },
    Delete(PathBuf),
}

#[derive(Clone)]
pub struct ProjectFiles {
    root: PathBuf,
    framework: Option<PathBuf>,
    configurations: Arc<[PathBuf]>,
    references: Arc<[PathBuf]>,
}

impl ProjectFiles {
    pub(crate) fn new(
        root: PathBuf,
        framework: Option<PathBuf>,
        configurations: Vec<PathBuf>,
        references: Vec<PathBuf>,
    ) -> Self {
        Self {
            root,
            framework,
            configurations: configurations.into(),
            references: references.into(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn framework_root(&self) -> Option<&Path> {
        self.framework.as_deref()
    }

    /// Workspace, Git metadata, exports, or a framework inside the project tree.
    pub fn is_internal(&self, path: &Path) -> bool {
        path.components().any(|part| {
            same_name(part.as_os_str(), OsStr::new(".git"))
                || same_name(part.as_os_str(), OsStr::new(".mosaic"))
        }) || starts_with(path, Path::new("build/artifacts"))
            || self
                .framework_inside_project()
                .is_some_and(|root| starts_with(path, root))
    }

    pub fn read_path(&self, path: &Path) -> Result<PathBuf> {
        ensure!(
            !self.is_internal(path),
            "{} is managed by Mosaic or Git",
            path.display()
        );
        let (resolved, kind) = inspect(&self.root, path, false)?;
        let relative = resolved.strip_prefix(&self.root)?;
        ensure!(
            !self.is_internal(relative),
            "{} is managed by Mosaic or Git",
            path.display()
        );
        ensure!(
            kind == Some(EntryKind::File),
            "{} must be a regular file",
            path.display()
        );
        Ok(resolved)
    }

    /// Resolve a source file safely. The file may have been removed since opening.
    pub fn edit_path(&self, path: &Path) -> Result<PathBuf> {
        self.check_source(path)?;
        let (resolved, kind) = inspect(&self.root, path, true)?;
        self.check_source(resolved.strip_prefix(&self.root)?)?;
        ensure!(
            kind.is_none() || kind == Some(EntryKind::File),
            "{} must be a regular file",
            path.display()
        );
        Ok(resolved)
    }

    fn check_source(&self, path: &Path) -> Result<()> {
        ensure!(
            !self.is_internal(path)
                && !project_configuration(path)
                && !self
                    .configurations
                    .iter()
                    .any(|configuration| starts_with(path, configuration)),
            "{} is managed by Mosaic or Git",
            path.display()
        );
        Ok(())
    }

    fn framework_inside_project(&self) -> Option<&Path> {
        self.framework.as_ref()?.strip_prefix(&self.root).ok()
    }

    pub fn can_create_in(&self, path: &Path) -> bool {
        !self.is_internal(path) && !same_name(path.as_os_str(), OsStr::new("apps"))
    }

    pub fn can_move(&self, path: &Path, tabs: &[PathBuf]) -> bool {
        self.move_restriction(path, tabs, false).is_ok()
    }

    pub fn can_delete_file(&self, path: &Path, tabs: &[PathBuf]) -> bool {
        self.move_restriction(path, tabs, true).is_ok()
    }

    fn move_restriction(&self, path: &Path, tabs: &[PathBuf], deleting: bool) -> Result<()> {
        self.check_source(path)?;
        ensure!(
            !path.as_os_str().is_empty()
                && (!bundle_boundary(path) || (deleting && is_finder_metadata(path)))
                && !starts_with(Path::new("build/artifacts"), path)
                && !starts_with(Path::new("variants"), path)
                && self
                    .framework_inside_project()
                    .is_none_or(|framework| !starts_with(framework, path))
                && !self
                    .references
                    .iter()
                    .any(|reference| starts_with(reference, path)),
            "Use the project or bundle controls to change {}",
            path.display()
        );
        ensure!(
            !tabs.iter().any(|tab| starts_with(tab, path)),
            "Close the open tabs under {} first",
            path.display()
        );
        Ok(())
    }

    fn destination(&self, path: &Path) -> Result<PathBuf> {
        self.check_source(path)?;
        ensure!(
            !bundle_boundary(path),
            "Use the bundle controls to change {}",
            path.display()
        );
        let (resolved, kind) = inspect(&self.root, path, true)?;
        self.check_source(resolved.strip_prefix(&self.root)?)?;
        ensure!(kind.is_none(), "{} already exists", path.display());
        Ok(resolved)
    }

    pub(crate) fn change(&self, change: FileChange, tabs: &[PathBuf]) -> Result<()> {
        let result = match change {
            FileChange::NewFile(path) => fs::File::create_new(self.destination(&path)?).map(drop),
            FileChange::NewDirectory(path) => fs::create_dir(self.destination(&path)?),
            FileChange::Rename { path, to } => {
                ensure!(
                    path.parent() == to.parent(),
                    "Rename within the same directory"
                );
                let (from, _) = self.movable_path(&path, tabs, false)?;
                let to = self.destination(&to)?;
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                {
                    use rustix::fs::{CWD, RenameFlags, renameat_with};
                    renameat_with(CWD, &from, CWD, &to, RenameFlags::NOREPLACE)
                        .map_err(std::io::Error::from)
                }
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                fs::rename(from, to)
            }
            FileChange::Delete(path) => {
                let (resolved, kind) = self.movable_path(&path, tabs, true)?;
                if kind == EntryKind::Directory {
                    fs::remove_dir(resolved).context("Only empty folders can be deleted")?;
                    Ok(())
                } else {
                    fs::remove_file(resolved)
                }
            }
        };
        result.context("Changing project files")
    }

    fn movable_path(
        &self,
        path: &Path,
        tabs: &[PathBuf],
        deleting: bool,
    ) -> Result<(PathBuf, EntryKind)> {
        self.move_restriction(path, tabs, deleting)?;
        let (resolved, kind) = inspect(&self.root, path, false)?;
        let relative = resolved.strip_prefix(&self.root)?;
        self.move_restriction(relative, tabs, deleting)?;
        let kind = kind.expect("inspection requires an existing path");
        ensure!(
            !bundle_boundary(relative) || kind == EntryKind::File,
            "{} must be a regular file",
            path.display()
        );
        ensure!(
            kind != EntryKind::Other,
            "{} is not a regular file or folder",
            path.display()
        );
        Ok((resolved, kind))
    }

    pub(crate) fn directory(&self, path: &Path, framework: bool) -> Result<Vec<ExplorerEntry>> {
        let root = self.explorer_root(framework)?;
        let directory = if path.as_os_str().is_empty() {
            root.to_owned()
        } else {
            let (directory, kind) = inspect(root, path, false)?;
            ensure!(
                kind == Some(EntryKind::Directory),
                "{} is not a folder",
                path.display()
            );
            directory
        };
        let mut entries = fs::read_dir(&directory)
            .with_context(|| format!("Reading {}", directory.display()))?
            .map(|entry| {
                let entry = entry?;
                Ok(ExplorerEntry {
                    name: entry.file_name(),
                    kind: entry_kind(entry.file_type()?),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        entries.sort_unstable_by(|first, second| {
            (first.kind != EntryKind::Directory, &first.name)
                .cmp(&(second.kind != EntryKind::Directory, &second.name))
        });
        Ok(entries)
    }

    /// Resolve an absolute editor tab within the current framework installation.
    pub fn framework_read_path(&self, path: &Path) -> Result<PathBuf> {
        let root = self.explorer_root(true)?;
        let relative = path
            .strip_prefix(root)
            .context("Path is outside the framework")?;
        let (path, kind) = inspect(root, relative, false)?;
        ensure!(
            kind == Some(EntryKind::File),
            "{} must be a regular file",
            path.display()
        );
        Ok(path)
    }

    fn explorer_root(&self, framework: bool) -> Result<&Path> {
        if framework {
            self.framework_root()
                .context("Framework installation unavailable")
        } else {
            Ok(&self.root)
        }
    }
}

fn project_configuration(path: &Path) -> bool {
    starts_with(path, Path::new("mosaic-project.json"))
        || path
            .components()
            .any(|part| same_name(part.as_os_str(), OsStr::new("mosaic-app.json")))
        || (starts_with(path, Path::new("variants"))
            && path
                .extension()
                .is_some_and(|ext| same_name(ext, OsStr::new("json"))))
}

fn bundle_boundary(path: &Path) -> bool {
    starts_with(path, Path::new("apps")) && path.components().count() <= 2
}

pub fn is_finder_metadata(path: &Path) -> bool {
    path.file_name() == Some(OsStr::new(".DS_Store"))
}

fn same_name(first: &OsStr, second: &OsStr) -> bool {
    first.eq_ignore_ascii_case(second)
}

fn starts_with(path: &Path, prefix: &Path) -> bool {
    let mut parts = path.components();
    prefix.components().all(|part| {
        parts
            .next()
            .is_some_and(|next| same_name(next.as_os_str(), part.as_os_str()))
    })
}

pub(crate) fn inspect(
    root: &Path,
    path: &Path,
    missing_leaf: bool,
) -> Result<(PathBuf, Option<EntryKind>)> {
    ensure!(
        !path.as_os_str().is_empty()
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "Expected a relative path without traversal: {}",
        path.display()
    );
    let mut current = root.to_owned();
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        let kind = match current.symlink_metadata() {
            Ok(metadata) => {
                ensure!(
                    !metadata.is_symlink(),
                    "Symbolic links are read-only: {}",
                    current.display()
                );
                entry_kind(metadata.file_type())
            }
            Err(error)
                if missing_leaf
                    && parts.peek().is_none()
                    && error.kind() == ErrorKind::NotFound =>
            {
                let parent = current
                    .parent()
                    .expect("file has a parent")
                    .canonicalize()?;
                ensure!(
                    parent.starts_with(root),
                    "Path escapes its root: {}",
                    path.display()
                );
                return Ok((parent.join(part), None));
            }
            Err(error) => {
                return Err(error).with_context(|| format!("Locating {}", current.display()));
            }
        };
        if parts.peek().is_none() {
            let canonical = current.canonicalize()?;
            ensure!(
                canonical.starts_with(root),
                "Path escapes its root: {}",
                path.display()
            );
            return Ok((canonical, Some(kind)));
        }
        ensure!(
            kind == EntryKind::Directory,
            "{} is not a folder",
            current.display()
        );
    }
    unreachable!("validated nonempty relative path")
}

fn entry_kind(kind: fs::FileType) -> EntryKind {
    if kind.is_dir() {
        EntryKind::Directory
    } else if kind.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn finder_metadata_can_be_deleted_without_relaxing_bundle_protection() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let metadata = Path::new("apps/.DS_Store");
        fs::create_dir_all(root.join(metadata)).unwrap();
        let files = ProjectFiles::new(root.clone(), None, vec![], vec![]);
        assert!(
            files
                .change(FileChange::Delete(metadata.into()), &[])
                .is_err()
        );
        fs::remove_dir(root.join(metadata)).unwrap();
        fs::write(root.join(metadata), b"finder metadata").unwrap();
        assert!(files.can_delete_file(metadata, &[]));
        assert!(!files.can_move(metadata, &[]));
        assert!(!files.can_delete_file(Path::new("apps/hello-world"), &[]));
        files
            .change(FileChange::Delete(metadata.into()), &[])
            .unwrap();
        assert!(!root.join(metadata).exists());
    }

    #[test]
    fn framework_reads_and_file_operations_stay_beneath_their_roots() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let framework = root.join("Framework");
        fs::create_dir(&framework).unwrap();
        fs::write(framework.join("README"), "Mosaic").unwrap();
        fs::write(root.join("README"), "Project").unwrap();
        std::os::unix::fs::symlink(&framework, root.join("alias")).unwrap();
        let files = ProjectFiles::new(root.clone(), Some(framework.clone()), vec![], vec![]);
        let framework_file = framework.join("README");
        assert_eq!(
            files.framework_read_path(&framework_file).unwrap(),
            framework_file
        );
        assert!(
            files
                .framework_read_path(&framework.join("../README"))
                .is_err()
        );
        assert!(files.framework_read_path(&root.join("README")).is_err());
        assert!(files.edit_path(&framework_file).is_err());
        assert!(files.edit_path(Path::new("Framework/README")).is_err());
        assert!(files.edit_path(Path::new("alias/README")).is_err());
        assert!(
            files
                .change(FileChange::NewFile("alias/elsewhere".into()), &[])
                .is_err()
        );
        fs::create_dir(root.join("notes")).unwrap();
        fs::write(root.join("notes/keep.txt"), "keep").unwrap();
        assert!(
            files
                .change(FileChange::Delete("notes".into()), &[])
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(root.join("notes/keep.txt")).unwrap(),
            "keep"
        );
    }
}
