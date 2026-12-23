use crate::{
    Bundle, BundleSource, ProjectFiles, Workspace,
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
    pub manifest_text: BTreeMap<PathBuf, String>,
    pub bundles: Vec<Bundle>,
    pub workspace: Workspace,
    files: ProjectFiles,
    pub(crate) _lock: ProjectLock,
}

impl ProjectSession {
    pub fn file_policy(&self) -> &ProjectFiles {
        &self.files
    }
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
    let mut references = Vec::new();
    let mut protect = |path: &Path| -> Result<PathBuf> {
        let relative = path.strip_prefix(&root)?.to_owned();
        references.push(relative.clone());
        // Referenced build files can be symlinks within a bundle.
        if let Ok(canonical) = path.canonicalize()
            && let Ok(relative) = canonical.strip_prefix(&root)
        {
            references.push(relative.to_owned());
        }
        Ok(relative)
    };
    for layer in &resolved.project.layers {
        protect(&root.join(layer).join("conf/layer.conf"))?;
    }
    let project_configuration = root.join("mosaic-project.json").canonicalize()?;
    let project_configuration = protect(&project_configuration)?;
    let mut bundles = Vec::new();
    let mut manifest_text = BTreeMap::new();
    // The resolver returns all validated manifests independently of image selection.
    for manifest in manifests {
        let path = protect(manifest.manifest_path())?;
        protect(manifest.license_file())?;
        let application = manifest.app();
        let directory = protect(application.source_dir())?;
        protect(&application.source_dir().join("CMakeLists.txt"))?;
        let application = BundleSource {
            name: application.executable().into(),
            directory,
            units: Vec::new(),
        };
        let mut services = Vec::new();
        for service in manifest.services() {
            let directory = protect(service.source_dir())?;
            for file in match service.build_system().as_str() {
                "cmake" => ["CMakeLists.txt"].as_slice(),
                _ => ["Cargo.toml", "Cargo.lock"].as_slice(),
            } {
                protect(&service.source_dir().join(file))?;
            }
            let units = service
                .unit()
                .iter()
                .map(|path| protect(path))
                .collect::<Result<_>>()?;
            services.push(BundleSource {
                name: service.id().into(),
                directory,
                units,
            });
        }
        let text = format!("{:#}", manifest.raw());
        let preview = if text.len() > 64 * 1024 {
            "This manifest exceeds the 64 KiB preview limit.".into()
        } else {
            text
        };
        manifest_text.insert(path.clone(), preview);
        bundles.push(Bundle {
            name: manifest.name().into(),
            manifest: path,
            application,
            services,
            include_in_prod: manifest.include_in_prod(),
            selected: resolved.bundles.iter().any(|id| id == manifest.id()),
        });
    }
    let framework = mosaic_build::Backend::discover()
        .ok()
        .and_then(|backend| backend.framework().canonicalize().ok());
    let configurations = manifest_text
        .keys()
        .cloned()
        .chain([project_configuration])
        .collect();
    let files = ProjectFiles::new(root.clone(), framework, configurations, references);
    workspace.tabs.retain(|path| !files.is_internal(path));
    workspace.sanitize(&root, &resolved.targets);
    workspace.sanitize_framework(files.framework_root());
    Ok((
        ProjectSession {
            root,
            name: resolved.project.name,
            version: resolved.project.version,
            mosaic_version: resolved.project.mosaic_version,
            targets: resolved.targets,
            manifest_text,
            bundles,
            workspace,
            files,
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
    FilesChanged,
}
