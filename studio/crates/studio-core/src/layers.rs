//! Background catalog and managed layer planning for Studio.
use crate::Core;
use anyhow::{Context, Result};
pub use mosaic_build::CancellationToken;
pub use mosaic_project::managed_layers::{
    ManagedSource, bundled_url,
    index::{Candidate, Catalog, Plan},
};
use mosaic_project::{
    Selection,
    managed_layers::{bundled_layers, checkout_path, index},
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};

pub enum LayerRequest {
    Add {
        name: String,
        branch: Option<String>,
        subdir: Option<String>,
        variants: Vec<String>,
        dependencies: bool,
    },
    Update {
        url: String,
        dependencies: bool,
    },
}

impl Core {
    pub fn layer_branches(
        &self,
        url: String,
        cancel: CancellationToken,
    ) -> Receiver<Result<Vec<String>, String>> {
        self.run_file_task(move |files| {
            anyhow::ensure!(
                bundled_url(&url).is_none(),
                "Bundled layers use the Mosaic framework revision"
            );
            mosaic_project::managed_layers::branches(files.root(), &url, &|| cancel.is_cancelled())
        })
    }

    pub fn layer_catalog(
        &self,
        cancel: CancellationToken,
    ) -> Receiver<Result<Arc<Catalog>, String>> {
        self.load_layer_catalog(cancel, false)
    }

    pub fn refresh_layer_catalog(
        &self,
        cancel: CancellationToken,
    ) -> Receiver<Result<Arc<Catalog>, String>> {
        self.load_layer_catalog(cancel, true)
    }

    fn load_layer_catalog(
        &self,
        cancel: CancellationToken,
        refresh: bool,
    ) -> Receiver<Result<Arc<Catalog>, String>> {
        self.run_file_task(move |_| {
            let backend = mosaic_build::Backend::discover()?;
            let release = mosaic_build::yocto_series(backend.framework())?;
            let cancelled = || cancel.is_cancelled();
            let catalog = if refresh {
                Catalog::refresh(&release, &cancelled)?
            } else {
                Catalog::load(&release, &cancelled)?
            };
            Ok(Arc::new(catalog))
        })
    }

    /// Run BitBake against the saved managed layers without changing project configuration.
    pub fn validate_managed_layers(
        &mut self,
        progress: impl Fn(String) + Send + 'static,
        cancel: CancellationToken,
    ) -> Receiver<Result<(), String>> {
        let (send, receive) = mpsc::channel();
        let Some(project) = &self.state.project else {
            let _ = send.send(Err("No project is open".into()));
            return receive;
        };
        if self.state.busy || self.state.stopping || self.state.build.active.is_some() {
            let _ = send.send(Err("Studio is busy".into()));
            return receive;
        }

        let settings = self.state.build.settings.clone();
        let options = mosaic_build::BuildOptions {
            project: project.root.clone(),
            selection: Selection::default(),
            jobs: settings.jobs,
            mirrors: settings.mirrors,
            source: settings.source,
            image: settings.image,
        };
        let server = self.state.build.server.clone();
        let wake = self.wake.clone();
        let workflow = self.workflow_sender.clone();
        let finished = send.clone();
        let validation = cancel.clone();
        let started = self.tasks.run_workflow(
            move || {
                anyhow::ensure!(!cancel.is_cancelled(), "Layer validation cancelled");
                let progress = |phase| {
                    progress(phase);
                    wake();
                };
                progress("Reading saved managed layers".into());
                let project = mosaic_project::open_for_edit(&options.project, &options.selection)?;
                let sources = &project.project.managed_layers;

                let mut errors = VecDeque::new();
                let mut emit = |event| match event {
                    mosaic_build::BuildEvent::Progress { phase, .. } => progress(phase),
                    mosaic_build::BuildEvent::Log { line, stderr }
                        if stderr || line.contains("ERROR:") =>
                    {
                        if errors.len() == 20 {
                            errors.pop_front();
                        }
                        errors.push_back(line);
                    }
                    _ => {}
                };
                let result = match &server {
                    Some(host) => mosaic_build::remote::RemoteClient::new(host)?
                        .validate_managed_layers(&options, sources, &cancel, &mut emit),
                    None => mosaic_build::Backend::discover()?
                        .validate_managed_layers(&options, sources, &cancel, emit),
                };
                result.with_context(|| {
                    if errors.is_empty() {
                        "Validating managed layers".to_owned()
                    } else {
                        errors.into_iter().collect::<Vec<_>>().join("\n")
                    }
                })
            },
            {
                let wake = self.wake.clone();
                move |result| {
                    let _ = workflow.send(crate::workflows::Event::Finished(Box::new(Ok(
                        crate::workflows::Outcome::ManagedLayersValidated,
                    ))));
                    let _ = finished.send(result.map_err(|error| format!("{error:#}")));
                    wake();
                }
            },
        );
        match started {
            Ok(()) => {
                self.state.busy = true;
                self.layer_validation = Some(validation);
            }
            Err(error) => {
                let _ = send.send(Err(format!("{error:#}")));
            }
        }
        receive
    }

    pub fn preview_layer(
        &self,
        catalog: Arc<Catalog>,
        request: LayerRequest,
        progress: impl Fn(String) + Send + 'static,
        cancel: CancellationToken,
    ) -> Receiver<Result<Plan, String>> {
        let sources = self
            .state
            .project
            .as_ref()
            .map(|p| p.managed_layers.clone())
            .unwrap_or_default();
        let variants = self
            .state
            .project
            .as_ref()
            .map(|p| p.variants.clone())
            .unwrap_or_default();
        self.run_file_task(move |files| {
            let root = files.root();
            let framework = files.framework_root();
            let updating = match &request {
                LayerRequest::Update { url, .. } => Some(url.as_str()),
                _ => None,
            };
            let mut providers = BTreeMap::new();
            for variant in std::iter::once(String::new()).chain(variants) {
                let selection = Selection {
                    variant: (!variant.is_empty()).then_some(variant.clone()),
                    ..Default::default()
                };
                let resolved = mosaic_project::open_for_edit(root, &selection)?;
                let mut collections = Vec::new();
                for layer in &resolved.project.layers {
                    collections.extend(index::collections(&root.join(layer))?);
                }
                for source in &sources {
                    if source.is_bundled() || updating == Some(source.url.as_str()) {
                        continue;
                    }
                    let checkout = checkout_path(root, &source.url, &source.commit);
                    for layer in &source.layers {
                        if layer.variants.is_empty() || layer.variants.contains(&variant) {
                            let path = checkout.join(&layer.subdir);
                            if path.join("conf/layer.conf").is_file() {
                                collections.extend(index::collections(&path)?);
                            }
                        }
                    }
                }
                if let Some(framework) = framework {
                    for path in bundled_layers(framework, &sources, selection.variant.as_deref())? {
                        collections.extend(index::collections(&path)?);
                    }
                    for path in mosaic_build::framework_layer_paths(framework)? {
                        if path.join("conf/layer.conf").is_file() {
                            collections.extend(index::collections(&path)?);
                        }
                    }
                }
                providers.insert(variant, collections);
            }
            match request {
                LayerRequest::Add {
                    name,
                    branch,
                    subdir,
                    variants,
                    dependencies,
                } => index::prepare_add_with_subdir(
                    root,
                    &catalog,
                    &sources,
                    &providers,
                    &name,
                    branch.as_deref(),
                    subdir.as_deref(),
                    &variants,
                    dependencies,
                    &progress,
                    &|| cancel.is_cancelled(),
                    framework,
                ),
                LayerRequest::Update { url, dependencies } => index::prepare_update(
                    root,
                    &catalog,
                    &sources,
                    &providers,
                    &url,
                    dependencies,
                    &|| cancel.is_cancelled(),
                    framework,
                ),
            }
        })
    }
}
