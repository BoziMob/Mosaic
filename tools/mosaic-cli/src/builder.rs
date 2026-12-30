//! Run a resolved project in the Linux builder.
use anyhow::{Context, Result, ensure};
use clap::Args;
use mosaic_project::{Profile, Selection};
use std::{collections::HashSet, env, path::PathBuf, process::Command};

#[derive(Args)]
pub struct BuildInternal {
    #[arg(long, value_enum, default_value = "image")]
    kind: crate::project_build::Kind,
    #[arg(long)]
    variant: Option<String>,
    #[arg(long)]
    profile: Profile,
    #[arg(long = "target")]
    targets: Vec<String>,
    #[arg(long)]
    jobs: Option<usize>,
    #[command(flatten)]
    mirrors: crate::project_build::MirrorArgs,
    /// Parse a candidate managed layer configuration without publishing build artifacts.
    #[arg(long, hide = true)]
    managed_layers: Option<PathBuf>,
}

impl BuildInternal {
    pub fn run(self) -> Result<()> {
        ensure!(
            env::var("MOSAIC_INDEPENDENT").as_deref() == Ok("1"),
            "build-internal requires the independent builder environment"
        );
        let framework =
            PathBuf::from(env::var_os("MOSAIC_ROOT").context("source setup-build-env first")?);
        let project =
            PathBuf::from(env::var_os("MOSAIC_PROJECT_DIR").unwrap_or_else(|| "/project".into()))
                .canonicalize()?;
        let build =
            PathBuf::from(env::var_os("MOSAIC_BUILD_DIR").unwrap_or_else(|| "/build".into()));
        let export =
            PathBuf::from(env::var_os("MOSAIC_EXPORT_DIR").unwrap_or_else(|| "/export".into()));
        let selection = Selection {
            variant: self.variant,
            profile: self.profile,
            targets: self.targets,
        };
        let (resolved, manifests) = if let Some(path) = &self.managed_layers {
            let sources = serde_json::from_reader::<_, Vec<_>>(std::fs::File::open(path)?)
                .context("reading candidate managed layers")?;
            mosaic_project::open_with_managed_layers(&project, &selection, &sources)?
        } else {
            mosaic_project::open_with_manifests(&project, &selection)?
        };
        let bundled_layers = mosaic_project::managed_layers::bundled_layers(
            &framework,
            &resolved.project.managed_layers,
            selection.variant.as_deref(),
        )?;
        let mut layers = resolved.layers;
        if !bundled_layers.is_empty() {
            let mut enabled: HashSet<_> = mosaic_build::framework_layer_paths(&framework)?
                .into_iter()
                .filter_map(|path| path.canonicalize().ok())
                .collect();
            for path in bundled_layers {
                if enabled.insert(path.canonicalize()?) {
                    layers.push(
                        path.to_str()
                            .context("BitBake paths must be UTF-8")?
                            .to_owned(),
                    );
                }
            }
        }
        let profile = match resolved.profile {
            Profile::Dev => "dev",
            Profile::Prod => "prod",
        };
        mosaic_yocto::generate_selected_layers(
            &manifests,
            &resolved.bundles,
            resolved.profile == Profile::Prod,
            &build.join("generated/meta-mosaic-apps"),
            &framework.join("shell/rust"),
        )?;
        let configs = mosaic_yocto::configure(
            &framework,
            &project,
            &build,
            &layers,
            &resolved.targets,
            mosaic_yocto::BuildConfiguration {
                profile,
                jobs: self.jobs,
                mirrors: &self.mirrors.into(),
            },
        )?;
        let parse_only = self.managed_layers.is_some();
        let kind: mosaic_build::BuildKind = self.kind.into();
        let mut args = Vec::new();
        for config in &configs {
            if kind != mosaic_build::BuildKind::Sdk {
                args.push(format!("mc:{config}:mosaic-image"));
            }
            if kind != mosaic_build::BuildKind::Image {
                args.push(format!("mc:{config}:mosaic-image:do_populate_sdk"));
            }
        }
        if parse_only {
            args.clear();
            args.push("-p".to_owned());
        }
        let status = Command::new("bitbake")
            .current_dir(&build)
            .args(&args)
            .status()
            .context("starting BitBake; source setup-build-env first")?;
        ensure!(status.success(), "BitBake failed with {status}");
        if parse_only {
            return Ok(());
        }
        for (target, config) in resolved.targets.iter().zip(configs) {
            let result = (|| -> Result<()> {
                if kind != mosaic_build::BuildKind::Sdk {
                    mosaic_yocto::stage_images(
                        &build.join(format!("tmp-{config}/deploy/images")),
                        &export.join(target),
                        profile,
                    )?;
                }
                if kind != mosaic_build::BuildKind::Image {
                    mosaic_yocto::stage_sdk(
                        &build.join(format!("tmp-{config}/deploy/sdk")),
                        &export.join(target).join("sdk"),
                    )?;
                }
                Ok(())
            })();
            result
                .inspect_err(|_| eprintln!("MOSAIC_EXPORT_FAILED"))
                .with_context(|| format!("exporting {target}"))?;
        }
        Ok(())
    }
}
