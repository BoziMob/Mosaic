//! Run a resolved project in the Linux builder.
use anyhow::{Context, Result, ensure};
use clap::Args;
use mosaic_project::{Profile, Selection};
use std::{env, path::PathBuf, process::Command};

#[derive(Args)]
pub struct BuildInternal {
    #[arg(long)]
    variant: Option<String>,
    #[arg(long)]
    profile: Profile,
    #[arg(long = "target")]
    targets: Vec<String>,
    #[arg(long)]
    jobs: Option<usize>,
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
        let resolved = mosaic_project::open(&project, &selection)?;
        let profile = match resolved.profile {
            Profile::Dev => "dev",
            Profile::Prod => "prod",
        };
        let apps = project.join("apps");
        let manifests = if apps.exists() {
            mosaic_manifest::load_manifests(&apps)?
                .into_iter()
                .filter(|m| resolved.bundles.iter().any(|id| id == m.id()))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        mosaic_yocto::generate_layers(
            &manifests,
            &build.join("generated/meta-mosaic-apps"),
            &framework.join("shell/rust"),
        )?;
        let configs = mosaic_yocto::configure(
            &framework,
            &project,
            &build,
            &resolved.project.layers,
            &resolved.targets,
            profile,
            self.jobs,
        )?;
        let args: Vec<_> = configs
            .iter()
            .map(|config| format!("mc:{config}:mosaic-image"))
            .collect();
        let status = Command::new("bitbake")
            .current_dir(&build)
            .args(&args)
            .status()
            .context("starting BitBake; source setup-build-env first")?;
        ensure!(status.success(), "BitBake failed with {status}");
        for (target, config) in resolved.targets.iter().zip(configs) {
            mosaic_yocto::stage_images(
                &build.join(format!("tmp-{config}/deploy/images")),
                &export.join(target),
                profile,
            )
            .inspect_err(|_| {
                eprintln!("MOSAIC_EXPORT_FAILED");
            })
            .with_context(|| format!("exporting {target}"))?;
        }
        Ok(())
    }
}
