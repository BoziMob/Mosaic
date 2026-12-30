use crate::{
    Bundle, BundleSource, ProjectFiles, Workspace,
    storage::{Preferences, RecentProject, Shortcut, UserStore},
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
    pub variants: Vec<String>,
    variant_targets: BTreeMap<String, Vec<String>>,
    pub project_text: String,
    pub manifest_text: BTreeMap<PathBuf, String>,
    pub bundles: Vec<Bundle>,
    pub layers: Vec<String>,
    /// Portable managed sources and their checkout availability
    pub managed_layers: Vec<mosaic_project::managed_layers::ManagedSource>,
    pub managed_ready: Vec<bool>,
    pub workspace: Workspace,
    files: ProjectFiles,
    pub(crate) _lock: Option<ProjectLock>,
}

impl ProjectSession {
    pub fn file_policy(&self) -> &ProjectFiles {
        &self.files
    }

    pub fn targets_for_variant(&self, variant: Option<&str>) -> &[String] {
        variant
            .and_then(|name| self.variant_targets.get(name))
            .map_or(&self.targets, Vec::as_slice)
    }
}

pub(crate) fn open_project(path: &Path) -> Result<(ProjectSession, Option<String>)> {
    let opened = load_project(project_root(path)?, true)?;
    prune_layer_cache(&opened.0.root);
    Ok(opened)
}

pub(crate) fn upgrade_project(
    path: &Path,
    expected_release: &str,
) -> Result<(ProjectSession, Option<String>)> {
    let root = project_root(path)?;
    let lock = ProjectLock::acquire(&root)?;
    mosaic_project::upgrade_from(&root, expected_release)?;
    let (mut project, warning) = load_project(root, false)?;
    project._lock = Some(lock);
    prune_layer_cache(&project.root);
    Ok((project, warning))
}

pub(crate) fn prune_layer_cache(root: &Path) {
    if root.join(".mosaic/layers").exists() {
        // Cache maintenance is best effort. Retry at the next session boundary
        // if another process is building or the cache cannot be cleaned.
        let _ = mosaic_build::with_project_build_lock(root, || {
            mosaic_project::managed_layers::prune_unused_checkouts(root)
        });
    }
}

// The caller retains the existing project lock while reloading.
pub(crate) fn reload_project(root: &Path) -> Result<ProjectSession> {
    load_project(project_root(&root.join("mosaic-project.json"))?, false)
        .map(|(project, _)| project)
}

fn project_root(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.file_name()
            .is_some_and(|name| name == "mosaic-project.json"),
        "Select a mosaic-project.json file"
    );
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .with_context(|| format!("Locating project at {}", path.display()))
}

fn load_project(root: PathBuf, acquire_lock: bool) -> Result<(ProjectSession, Option<String>)> {
    let (resolved, manifests) =
        mosaic_project::open_for_edit_with_manifests(&root, &mosaic_project::Selection::default())?;
    let lock = if acquire_lock {
        Some(ProjectLock::acquire(&root)?)
    } else {
        None
    };
    let (mut workspace, mut warning) = match Workspace::load(&root) {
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
        let application = if let Some(application) = manifest.application() {
            let directory = protect(application.source_dir())?;
            protect(&application.source_dir().join("CMakeLists.txt"))?;
            Some(BundleSource {
                name: application.executable().into(),
                directory,
                units: Vec::new(),
            })
        } else {
            None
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
        let text = std::fs::read_to_string(manifest.manifest_path())?;
        manifest_text.insert(path.clone(), text);
        let git_source = match mosaic_project::operations::git_bundle_source(&root, manifest.id()) {
            Ok(source) => source,
            Err(error) => {
                let warnings = warning.get_or_insert_with(String::new);
                if !warnings.is_empty() {
                    warnings.push('\n');
                }
                warnings.push_str(&format!(
                    "Reading Git provenance for {}: {error:#}",
                    manifest.id()
                ));
                None
            }
        };
        bundles.push(Bundle {
            id: manifest.id().into(),
            name: manifest.name().into(),
            manifest: path,
            application,
            services,
            include_in_prod: manifest.include_in_prod(),
            enabled: manifest.enabled(),
            selected: resolved.bundles.iter().any(|id| id == manifest.id()),
            git_source,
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
    workspace
        .tabs
        .retain(|path| path.is_absolute() || !files.is_internal(path));
    let variant_targets: BTreeMap<String, Vec<String>> = std::fs::read_dir(root.join("variants"))
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            let path = entry.path();
            if path.extension()? != "json" {
                return None;
            }
            let name = path.file_stem()?.to_str()?.to_owned();
            let selection = mosaic_project::Selection {
                variant: Some(name.clone()),
                ..Default::default()
            };
            let targets = mosaic_project::open_for_edit(&root, &selection)
                .ok()?
                .targets;
            Some((name, targets))
        })
        .collect();
    if workspace
        .variant
        .as_ref()
        .is_some_and(|name| !variant_targets.contains_key(name))
    {
        workspace.variant = None;
    }
    let targets = workspace
        .variant
        .as_ref()
        .and_then(|name| variant_targets.get(name))
        .unwrap_or(&resolved.targets);
    workspace.sanitize_with_framework(&root, targets, files.framework_root());
    workspace.sanitize_framework(files.framework_root());
    let managed_ready = resolved
        .project
        .managed_layers
        .iter()
        .map(|source| {
            use mosaic_project::managed_layers::{bundled_path, checkout_path};

            if source.is_bundled() {
                return files
                    .framework_root()
                    .is_some_and(|framework| bundled_path(framework, source).is_ok());
            }
            let checkout = checkout_path(&root, &source.url, &source.commit);
            source.layers.iter().all(|layer| {
                checkout
                    .join(&layer.subdir)
                    .join("conf/layer.conf")
                    .is_file()
            })
        })
        .collect();
    Ok((
        ProjectSession {
            root: root.clone(),
            name: resolved.project.name,
            version: resolved.project.version,
            mosaic_version: resolved.project.mosaic_version,
            targets: resolved.targets,
            variants: variant_targets.keys().cloned().collect(),
            variant_targets,
            project_text: std::fs::read_to_string(root.join("mosaic-project.json"))?,
            manifest_text,
            bundles,
            layers: resolved.project.layers,
            managed_layers: resolved.project.managed_layers,
            managed_ready,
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

pub(crate) enum Event {
    GitBundleProgress(String),
    Finished(Box<Result<Outcome>>),
}

pub(crate) enum Outcome {
    Loaded(
        Preferences,
        Vec<RecentProject>,
        crate::BuildSettings,
        BTreeMap<String, Vec<Shortcut>>,
        Option<String>,
    ),
    Opened(
        Box<ProjectSession>,
        Option<String>,
        Option<Vec<RecentProject>>,
        Vec<crate::BuildRecord>,
        Option<String>,
    ),
    OpenFailed {
        result: crate::ValidationResult,
        recents: Option<Vec<RecentProject>>,
        replaced: Option<PathBuf>,
    },
    Closed,
    Preferences(Preferences),
    PreferencesReset(Preferences),
    ShortcutOverrides(BTreeMap<String, Vec<Shortcut>>),
    ShortcutConflict(BTreeMap<String, Vec<Shortcut>>),
    BuildSettings(crate::BuildSettings),
    BuildLocation(Option<String>),
    RemoteArtifacts(Vec<crate::BuildRecord>),
    BuildLogsCleared {
        history: Vec<crate::BuildRecord>,
        error: Option<String>,
    },
    Recents(Vec<RecentProject>),
    FilesChanged,
    GitBundleCancelled,
    ConfigurationHistoryDiscarded,
    ManagedLayersValidated,
    ConfigurationChanged(
        Box<ProjectSession>,
        Option<mosaic_project::operations::Undo>,
    ),
}
