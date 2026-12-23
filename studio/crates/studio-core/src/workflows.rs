use crate::{
    Workspace,
    storage::{Preferences, RecentProject, UserStore},
    workspace::ProjectLock,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Project information and local workspace for the current window.
pub struct ProjectSession {
    pub root: PathBuf,
    pub name: String,
    pub version: String,
    pub mosaic_version: String,
    pub targets: Vec<String>,
    pub manifests: Vec<PathBuf>,
    pub manifest_text: BTreeMap<PathBuf, String>,
    pub workspace: Workspace,
    pub(crate) _lock: ProjectLock,
}

pub(crate) fn open_project(path: &Path) -> Result<(ProjectSession, Option<String>)> {
    ensure!(
        path.file_name()
            .is_some_and(|name| name == "mosaic-project.json"),
        "Select a mosaic-project.json file"
    );
    let root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .with_context(|| format!("Locating project at {}", path.display()))?;
    let (resolved, manifests) =
        mosaic_project::open_with_manifests(&root, &mosaic_project::Selection::default())?;
    let lock = ProjectLock::acquire(&root)?;
    let (mut workspace, warning) = match Workspace::load(&root) {
        Ok(workspace) => (workspace, None),
        Err(error) => (
            Workspace::default(),
            Some(format!("Loading workspace: {error:#}")),
        ),
    };
    workspace.sanitize(&root, &resolved.targets);
    let manifest_text = manifests
        .into_iter()
        .map(|manifest| {
            let path = manifest.manifest_path().strip_prefix(&root)?.to_owned();
            let text = format!("{:#}", manifest.raw());
            let preview = if text.len() > 64 * 1024 {
                "This manifest exceeds the 64 KiB preview limit.".into()
            } else {
                text
            };
            Ok((path, preview))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let manifests = manifest_text.keys().cloned().collect();
    Ok((
        ProjectSession {
            root,
            name: resolved.project.name,
            version: resolved.project.version,
            mosaic_version: resolved.project.mosaic_version,
            targets: resolved.targets,
            manifests,
            manifest_text,
            workspace,
            _lock: lock,
        },
        warning,
    ))
}

#[derive(Clone)]
pub(crate) enum StorePath {
    Default,
    Explicit(PathBuf),
}

impl StorePath {
    pub(crate) fn open(&self) -> Result<UserStore> {
        match self {
            Self::Default => UserStore::open_default(),
            Self::Explicit(path) => UserStore::open(path),
        }
    }
}

pub(crate) enum Outcome {
    Loaded(Preferences, Vec<RecentProject>),
    Opened(
        Box<ProjectSession>,
        Option<String>,
        Option<Vec<RecentProject>>,
    ),
    OpenFailed(String, Option<Vec<RecentProject>>),
    Closed,
    Preferences(Preferences),
    Recents(Vec<RecentProject>),
}
