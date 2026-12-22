use std::path::PathBuf;

use anyhow::Result;
use clap::Args;
use mosaic_build::{Backend, BuildOptions, DEFAULT_IMAGE};
use mosaic_project::{Profile, Selection};

#[derive(Args)]
pub(super) struct Build {
    dir: PathBuf,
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
    pub(super) fn run(self) -> Result<()> {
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
        Backend::discover()?.build(&options, |event| {
            // Each line is an independent event for Studio and other callers.
            if let Ok(json) = serde_json::to_string(&event) {
                println!("{json}");
            }
        })
    }
}

#[derive(Args)]
pub(super) struct Clean {
    dir: PathBuf,
    #[arg(long)]
    variant: Option<String>,
    #[arg(long, default_value = "dev")]
    profile: Profile,
    /// Also remove compatible caches shared with other projects.
    #[arg(long)]
    shared_cache: bool,
}

impl Clean {
    pub(super) fn run(self) -> Result<()> {
        let selection = Selection {
            variant: self.variant,
            profile: self.profile,
            targets: vec![],
        };
        Backend::discover()?.clean(&self.dir, &selection, self.shared_cache)
    }
}
