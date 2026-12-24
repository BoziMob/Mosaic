use std::path::PathBuf;

use anyhow::Result;
use clap::{Args, ValueEnum};
use mosaic_build::{Backend, BuildKind, BuildOptions, CancellationToken, DEFAULT_IMAGE};
use mosaic_project::{Profile, Selection};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum Kind {
    Image,
    Sdk,
    Both,
}

impl From<Kind> for BuildKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Image => Self::Image,
            Kind::Sdk => Self::Sdk,
            Kind::Both => Self::ImageAndSdk,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum Scope {
    Selected,
    Project,
}

#[derive(Args)]
pub(super) struct Build {
    dir: PathBuf,
    #[arg(long, value_enum, default_value = "image")]
    kind: Kind,
    #[arg(long)]
    variant: Option<String>,
    #[arg(long, default_value = "dev")]
    profile: Profile,
    #[arg(long = "target")]
    targets: Vec<String>,
    #[arg(long)]
    jobs: Option<usize>,
    /// Build the builder image from the local framework source.
    #[arg(long)]
    source: bool,
    /// Published builder image to use.
    #[arg(long, default_value = DEFAULT_IMAGE)]
    image: String,
}

impl Build {
    pub(super) fn run(self, rebuild: bool) -> Result<()> {
        let kind = self.kind.into();
        let options = BuildOptions {
            project: self.dir,
            selection: Selection {
                variant: self.variant,
                profile: self.profile,
                targets: self.targets,
            },
            jobs: self.jobs,
            source: self.source,
            image: self.image,
        };
        let backend = Backend::discover()?;
        let cancel = CancellationToken::default();
        let emit = |event| {
            // Each line is an independent event for Studio and other callers.
            if let Ok(json) = serde_json::to_string(&event) {
                println!("{json}");
            }
        };
        if rebuild {
            backend.rebuild(&options, kind, &cancel, emit)
        } else {
            backend.execute(&options, kind, &cancel, emit)
        }
    }
}

#[derive(Args)]
pub(super) struct Clean {
    dir: PathBuf,
    #[arg(long)]
    variant: Option<String>,
    #[arg(long, default_value = "dev")]
    profile: Profile,
    #[arg(long = "target")]
    targets: Vec<String>,
    #[arg(long, value_enum, default_value = "selected")]
    scope: Scope,
    /// Also remove compatible caches shared with other projects.
    #[arg(long)]
    shared_cache: bool,
}

impl Clean {
    pub(super) fn run(self) -> Result<()> {
        let selection = Selection {
            variant: self.variant,
            profile: self.profile,
            targets: self.targets,
        };
        let backend = Backend::discover()?;
        if self.shared_cache {
            anyhow::ensure!(
                matches!(self.scope, Scope::Selected) && selection.targets.is_empty(),
                "--shared-cache requires selected scope without explicit targets"
            );
            backend.clean(&self.dir, &selection, true)
        } else {
            match self.scope {
                Scope::Selected => backend.clean_selected(&self.dir, &selection),
                Scope::Project => {
                    anyhow::ensure!(
                        selection.targets.is_empty(),
                        "--target requires selected scope"
                    );
                    backend.clean_project(&self.dir)
                }
            }
        }
    }
}
