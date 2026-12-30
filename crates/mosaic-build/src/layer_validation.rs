use crate::{
    Backend, BuildEvent, BuildFiles, BuildOptions, CancellationToken, Lock, Storage, builder_image,
    config, host_ids, process,
};
use anyhow::{Context, Result, ensure};
use mosaic_project::{
    Profile, Selection,
    managed_layers::{self, ManagedSource},
};
use std::{fs, io, path::Path};

impl Backend {
    /// Parse a proposed layer configuration in the matching builder before applying it.
    pub fn validate_managed_layers(
        &self,
        options: &BuildOptions,
        sources: &[ManagedSource],
        cancel: &CancellationToken,
        mut emit: impl FnMut(BuildEvent),
    ) -> Result<()> {
        options.mirrors.validate()?;
        let root = options.project.canonicalize().context("locating project")?;
        let _lock = Lock::acquire(&root)?;
        let current = mosaic_project::open_for_edit(&root, &Selection::default())?;
        let selections = changed_selections(&root, &current.project.managed_layers, sources)?;
        if selections.is_empty() {
            return Ok(());
        }

        self.ready()?;
        let framework = self
            .framework
            .canonicalize()
            .context("locating Mosaic framework")?;
        let image = builder_image(options, &framework);
        let (uid, gid) = host_ids()?;
        ensure!(uid != 0, "run Mosaic as a non-root host user");
        let scratch = tempfile::Builder::new()
            .prefix("layer-check-")
            .tempdir_in(root.join(".mosaic"))?;
        serde_json::to_writer(
            fs::File::create(scratch.path().join("managed-layers.json"))?,
            sources,
        )?;

        let mut image_ready = false;
        for selection in selections {
            if cancel.is_cancelled() {
                return Err(process::Cancelled.into());
            }
            let variant = selection.variant.as_deref();
            managed_layers::bundled_layers(&framework, sources, variant)?;
            managed_layers::restore(&root, sources, variant, &|| cancel.is_cancelled())?;
            let (project, _) =
                mosaic_project::open_with_managed_layers(&root, &selection, sources)?;
            let storage = Storage::new(&framework, &root, &selection, &project)?;
            storage.require_sources()?;
            let compose = storage.compose_file(
                &root,
                BuildFiles::Validation(scratch.path()),
                &image,
                uid,
                gid,
            )?;
            if !image_ready {
                self.ensure_builder_image(
                    self.compose_command(&framework, &compose, &root),
                    &image,
                    options.source,
                    &mut emit,
                    cancel,
                )?;
                image_ready = true;
            }
            let name = format!(
                "mosaic-layer-check-{}",
                config::digest(scratch.path().as_os_str().as_encoded_bytes())
            );
            let profile = match selection.profile {
                Profile::Dev => "dev",
                Profile::Prod => "prod",
            };
            let mut run = self.compose_command(&framework, &compose, &root);
            run.args(["run", "-T", "--rm", "--no-deps", "--name", &name]);
            self.label_remote_container(&mut run);
            run.args([
                "builder",
                "--managed-layers",
                "/mosaic-managed-layers.json",
                "--profile",
                profile,
            ]);
            if let Some(variant) = variant {
                run.args(["--variant", variant]);
            }
            for (flag, value) in options.mirrors.cli_args() {
                run.args([flag, value]);
            }
            let scope = variant.unwrap_or("base project");
            emit(BuildEvent::Progress {
                phase: format!("validating layers for {scope} ({profile})"),
                percent: None,
            });
            let result = process::stream(&mut run, &mut emit, cancel, Some((&self.docker, &name)));
            if result.is_err() {
                let _ = self.docker().args(["rm", "-f", &name]).output();
            }
            result.with_context(|| {
                format!("BitBake could not parse {scope} ({profile}) with the proposed layers")
            })?;
        }
        Ok(())
    }
}

fn changed_selections(
    root: &Path,
    current: &[ManagedSource],
    candidate: &[ManagedSource],
) -> Result<Vec<Selection>> {
    fn pins<'a>(
        sources: &'a [ManagedSource],
        variant: Option<&str>,
    ) -> Vec<(&'a str, &'a str, &'a str)> {
        sources
            .iter()
            .flat_map(|source| {
                source.layers.iter().filter_map(move |layer| {
                    let enabled = layer.variants.is_empty()
                        || variant
                            .is_some_and(|name| layer.variants.iter().any(|value| value == name));
                    enabled.then_some((
                        source.url.as_str(),
                        source.commit.as_str(),
                        layer.subdir.as_str(),
                    ))
                })
            })
            .collect()
    }

    let mut variants = vec![None];
    match fs::read_dir(root.join("variants")) {
        Ok(entries) => {
            for entry in entries {
                let path = entry?.path();
                if path
                    .extension()
                    .is_some_and(|extension| extension == "json")
                {
                    let name = path
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .context("invalid variant name")?;
                    variants.push(Some(name.to_owned()));
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("reading project variants"),
    }
    variants.sort();
    let mut selections = Vec::new();
    for variant in variants {
        if pins(current, variant.as_deref()) != pins(candidate, variant.as_deref()) {
            for profile in [Profile::Dev, Profile::Prod] {
                selections.push(Selection {
                    variant: variant.clone(),
                    profile,
                    targets: Vec::new(),
                });
            }
        }
    }
    Ok(selections)
}
