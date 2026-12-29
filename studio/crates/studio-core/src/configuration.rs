//! Managed configuration changes run on the project worker.

use crate::{
    Core,
    workflows::{self, Event, Outcome},
};
use anyhow::{Context, Result};
use mosaic_build::CancellationToken;
use mosaic_project::{
    Project,
    operations::{
        self, BundleTemplate, GitBundleCancelled, GitBundleImport, ServiceTemplate, Undo,
    },
};
use serde_json::Value;
use std::path::PathBuf;

/// Changes that need project-wide validation or reference updates.
pub enum ConfigurationChange {
    SaveManagedLayers {
        expected: String,
        sources: Vec<mosaic_project::managed_layers::ManagedSource>,
        cancel: mosaic_build::CancellationToken,
        needs_bitbake: bool,
    },
    RestoreManagedLayers {
        cancel: mosaic_build::CancellationToken,
    },
    SaveProject {
        expected: String,
        json: String,
    },
    SaveManifest {
        bundle: String,
        expected: String,
        json: String,
    },
    CreateBundle {
        id: String,
        template: BundleTemplate,
    },
    AddService {
        bundle: String,
        id: String,
        template: ServiceTemplate,
        unit: PathBuf,
    },
    RenameBundle {
        old: String,
        new: String,
    },
    RenameService {
        bundle: String,
        old: String,
        new: String,
    },
    RemoveService {
        bundle: String,
        id: String,
    },
    RemoveBundle {
        id: String,
    },
    CreateLayer {
        name: String,
    },
    AddTarget {
        layer: String,
        name: String,
        machine: String,
    },
    Generate {
        bundle: String,
    },
    Adopt {
        folder: String,
        metadata: Option<String>,
    },
    Undo,
    Redo,
    DiscardHistory,
}

/// The current phase of an import or update and its cancellation request.
pub struct GitBundleJob {
    pub progress: String,
    token: CancellationToken,
}

impl GitBundleJob {
    pub fn cancelling(&self) -> bool {
        self.token.is_cancelled()
    }

    pub(crate) fn cancel(&self) {
        self.token.cancel();
    }
}

impl Drop for GitBundleJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Core {
    pub fn can_import_git_bundle(&self) -> bool {
        self.state.project.is_some()
            && !self.state.busy
            && !self.state.stopping
            && self.state.task.is_none()
            && self.state.build.active.is_none()
    }

    /// Vendor a Git snapshot on the project worker while Studio retains the project lock.
    pub fn import_git_bundle(&mut self, request: GitBundleImport) {
        if !self.can_import_git_bundle() {
            return;
        }
        let root = self
            .state
            .project
            .as_ref()
            .expect("open project")
            .root
            .clone();
        let token = CancellationToken::default();
        self.state.git_bundle = Some(GitBundleJob {
            progress: if request.update.is_some() {
                "Preparing bundle update".into()
            } else {
                "Preparing Git import".into()
            },
            token: token.clone(),
        });
        self.configuration_direction = None;
        let sender = self.workflow_sender.clone();
        let wake = self.wake.clone();
        self.run_workflow(move |_| {
            let undo = mosaic_build::with_project_build_lock(&root, || {
                operations::import_git_bundle(&root, &request, &|| token.is_cancelled(), &|phase| {
                    let _ = sender.send(Event::GitBundleProgress(phase.to_owned()));
                    wake();
                })
            });
            match undo {
                Ok(undo) => {
                    let project = workflows::reload_project(&root)?;
                    Ok(Outcome::ConfigurationChanged(Box::new(project), Some(undo)))
                }
                Err(error) if error.is::<GitBundleCancelled>() => Ok(Outcome::GitBundleCancelled),
                Err(error) => Err(error),
            }
        });
    }

    /// Apply a managed change while retaining the current project lock.
    pub fn change_configuration(&mut self, change: ConfigurationChange) {
        if self.state.busy || self.state.stopping {
            return;
        }
        let Some(project) = &self.state.project else {
            return;
        };
        let root = project.root.clone();
        if matches!(change, ConfigurationChange::DiscardHistory) {
            let entries: Vec<_> = self
                .configuration_undo
                .iter()
                .chain(&self.configuration_redo)
                .chain(&self.configuration_archive)
                .cloned()
                .collect();
            self.run_workflow(move |_| {
                for entry in entries {
                    entry.discard(&root)?;
                }
                Ok(Outcome::ConfigurationHistoryDiscarded)
            });
            return;
        }
        self.configuration_direction = match change {
            ConfigurationChange::Undo => Some(false),
            ConfigurationChange::Redo => Some(true),
            _ => None,
        };
        let undo = match change {
            ConfigurationChange::Undo => self.configuration_undo.last().cloned(),
            ConfigurationChange::Redo => self.configuration_redo.last().cloned(),
            _ => None,
        };
        if matches!(
            change,
            ConfigurationChange::Undo | ConfigurationChange::Redo
        ) && undo.is_none()
        {
            return;
        }
        let settings = self.state.build.settings.clone();
        let server = self.state.build.server.clone();
        self.run_workflow(move |_| {
            if let ConfigurationChange::SaveManagedLayers {
                sources,
                cancel,
                needs_bitbake,
                ..
            } = &change
            {
                let options = mosaic_build::BuildOptions {
                    project: root.clone(),
                    selection: Default::default(),
                    jobs: settings.jobs,
                    mirrors: settings.mirrors,
                    source: settings.source,
                    image: settings.image,
                };
                if *needs_bitbake {
                    let mut errors = std::collections::VecDeque::new();
                    let mut emit = |event| {
                        if let mosaic_build::BuildEvent::Log { line, stderr } = event
                            && (stderr || line.contains("ERROR:"))
                        {
                            if errors.len() == 20 {
                                errors.pop_front();
                            }
                            errors.push_back(line);
                        }
                    };
                    match &server {
                        Some(host) => mosaic_build::remote::RemoteClient::new(host)?
                            .validate_managed_layers(&options, sources, cancel, &mut emit),
                        None => mosaic_build::Backend::discover()?
                            .validate_managed_layers(&options, sources, cancel, emit),
                    }
                    .with_context(|| {
                        if errors.is_empty() {
                            "Validating managed layers".to_owned()
                        } else {
                            errors.into_iter().collect::<Vec<_>>().join("\n")
                        }
                    })?;
                }
                anyhow::ensure!(!cancel.is_cancelled(), "Layer operation cancelled");
            }
            let locked = matches!(
                change,
                ConfigurationChange::SaveManagedLayers { .. }
                    | ConfigurationChange::RestoreManagedLayers { .. }
                    | ConfigurationChange::Undo
                    | ConfigurationChange::Redo
            );
            let undo = if locked {
                mosaic_build::with_project_build_lock(&root, || apply(&root, change, undo))?
            } else {
                apply(&root, change, undo)?
            };
            let project = workflows::reload_project(&root)?;
            Ok(Outcome::ConfigurationChanged(Box::new(project), undo))
        });
    }

    pub fn can_undo_configuration(&self) -> bool {
        !self.state.busy && !self.configuration_undo.is_empty()
    }

    pub fn can_discard_configuration_history(&self) -> bool {
        !(self.state.busy
            || (self.configuration_undo.is_empty()
                && self.configuration_redo.is_empty()
                && self.configuration_archive.is_empty()))
    }

    pub fn can_redo_configuration(&self) -> bool {
        !self.state.busy && !self.configuration_redo.is_empty()
    }
}

fn apply(
    root: &std::path::Path,
    change: ConfigurationChange,
    previous: Option<Undo>,
) -> Result<Option<Undo>> {
    Ok(match change {
        ConfigurationChange::SaveManagedLayers {
            expected,
            sources,
            cancel,
            ..
        } => {
            anyhow::ensure!(!cancel.is_cancelled(), "Layer operation cancelled");
            if mosaic_project::open_for_edit(root, &Default::default())?
                .project
                .managed_layers
                == sources
            {
                return Ok(None);
            }
            Some(operations::save_managed_layers(
                root,
                expected.as_bytes(),
                &sources,
            )?)
        }
        ConfigurationChange::RestoreManagedLayers { cancel } => {
            let project = mosaic_project::open_for_edit(root, &Default::default())?;
            let sources = &project.project.managed_layers;
            let variants: std::collections::BTreeSet<_> = sources
                .iter()
                .flat_map(|source| &source.layers)
                .flat_map(|layer| &layer.variants)
                .collect();
            for variant in
                std::iter::once(None).chain(variants.into_iter().map(|name| Some(name.as_str())))
            {
                mosaic_project::managed_layers::restore(root, sources, variant, &|| {
                    cancel.is_cancelled()
                })?;
            }
            None
        }
        ConfigurationChange::SaveProject { expected, json } => {
            let project: Project = serde_json::from_str(&json).context("Invalid project JSON")?;
            Some(operations::save_project(
                root,
                expected.as_bytes(),
                &project,
            )?)
        }
        ConfigurationChange::SaveManifest {
            bundle,
            expected,
            json,
        } => {
            let value: Value =
                mosaic_manifest::parse_json(&json).context("Invalid manifest JSON")?;
            Some(operations::save_manifest(
                root,
                &bundle,
                expected.as_bytes(),
                &value,
            )?)
        }
        ConfigurationChange::CreateBundle { id, template } => {
            Some(operations::create_bundle(root, &id, template)?)
        }
        ConfigurationChange::AddService {
            bundle,
            id,
            template,
            unit,
        } => Some(operations::add_service(
            root, &bundle, &id, template, &unit,
        )?),
        ConfigurationChange::RenameBundle { old, new } => {
            Some(operations::rename_bundle(root, &old, &new)?)
        }
        ConfigurationChange::RenameService { bundle, old, new } => {
            Some(operations::rename_service(root, &bundle, &old, &new)?)
        }
        ConfigurationChange::RemoveService { bundle, id } => {
            Some(operations::remove_service(root, &bundle, &id)?)
        }
        ConfigurationChange::RemoveBundle { id } => Some(operations::remove_bundle(root, &id)?),
        ConfigurationChange::CreateLayer { name } => Some(operations::create_layer(root, &name)?),
        ConfigurationChange::AddTarget {
            layer,
            name,
            machine,
        } => Some(operations::add_target(root, &layer, &name, &machine)?),
        ConfigurationChange::Generate { bundle } => {
            let manifests = mosaic_manifest::load_manifests(&root.join("apps"))?;
            let manifest = manifests
                .iter()
                .find(|manifest| manifest.id() == bundle)
                .context("Bundle not found")?;
            let path = manifest.manifest_path();
            let expected = std::fs::read_to_string(path)?;
            let inferred = mosaic_manifest::infer_manifest(
                path.parent().context("Missing bundle directory")?,
                Some(manifest.raw()),
            )?;
            Some(operations::save_manifest(
                root,
                &bundle,
                expected.as_bytes(),
                &inferred,
            )?)
        }
        ConfigurationChange::Adopt { folder, metadata } => {
            anyhow::ensure!(
                !folder.is_empty()
                    && folder.bytes().all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || c == b'-'
                        || c == b'_'),
                "Invalid bundle folder"
            );
            let apps = root.join("apps").canonicalize()?;
            let directory = apps.join(&folder).canonicalize()?;
            anyhow::ensure!(
                apps.starts_with(root) && directory.starts_with(&apps) && directory != apps,
                "Bundle must stay inside the project"
            );
            let mut inferred = mosaic_manifest::infer_manifest(&directory, None)?;
            if let Some(metadata) = metadata {
                let overrides = mosaic_manifest::parse_json(&metadata)?;
                let overrides = overrides
                    .as_object()
                    .context("Metadata must be a JSON object")?;
                let data = inferred
                    .as_object_mut()
                    .context("Invalid inferred manifest")?;
                for (key, value) in overrides {
                    data.insert(key.clone(), value.clone());
                }
            }
            Some(operations::adopt_manifest(root, &folder, &inferred)?)
        }
        ConfigurationChange::DiscardHistory => unreachable!("history is discarded separately"),
        ConfigurationChange::Undo | ConfigurationChange::Redo => {
            Some(previous.context("No change to restore")?.undo(root)?)
        }
    })
}

// Keep restored tabs attached to their files after a managed move or removal.
pub(crate) fn reconcile_workspace(
    previous: &crate::ProjectSession,
    next: &mut crate::ProjectSession,
) {
    let removed: Vec<_> = previous
        .bundles
        .iter()
        .filter(|old| !next.bundles.iter().any(|new| new.id == old.id))
        .collect();
    let added: Vec<_> = next
        .bundles
        .iter()
        .filter(|new| !previous.bundles.iter().any(|old| old.id == new.id))
        .collect();
    let rename = if removed.len() == 1 && added.len() == 1 {
        Some((
            removed[0].manifest.parent().unwrap(),
            added[0].manifest.parent().unwrap(),
        ))
    } else {
        None
    };
    let map = |path: &std::path::Path| -> Option<PathBuf> {
        if let Some((from, to)) = rename
            && let Ok(suffix) = path.strip_prefix(from)
        {
            return Some(to.join(suffix));
        }
        if removed
            .iter()
            .any(|bundle| path.starts_with(bundle.manifest.parent().unwrap()))
        {
            return None;
        }
        for old in &previous.bundles {
            if let Some(new) = next.bundles.iter().find(|new| new.id == old.id) {
                for service in &old.services {
                    if !new
                        .services
                        .iter()
                        .any(|s| s.directory == service.directory)
                        && (path.starts_with(&service.directory)
                            || service.units.iter().any(|unit| path == unit))
                    {
                        return None;
                    }
                }
            }
        }
        Some(path.to_owned())
    };
    let mut workspace = previous.workspace.clone();
    workspace.tabs = workspace.tabs.iter().filter_map(|path| map(path)).collect();
    workspace.expanded = workspace
        .expanded
        .iter()
        .filter_map(|path| map(path))
        .collect();
    workspace.active_tab = workspace
        .active_tab
        .as_deref()
        .and_then(map)
        .filter(|path| workspace.tabs.contains(path))
        .or_else(|| workspace.tabs.first().cloned());
    if workspace
        .variant
        .as_ref()
        .is_some_and(|name| !next.variants.contains(name))
    {
        workspace.variant = None;
    }
    let targets = next.targets_for_variant(workspace.variant.as_deref());
    workspace.sanitize_with_framework(&next.root, targets, next.file_policy().framework_root());
    next.workspace = workspace;
}
