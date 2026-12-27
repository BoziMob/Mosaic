use std::path::PathBuf;

use anyhow::Result;
use clap::{Args, ValueEnum};
use mosaic_build::{
    Backend, BuildKind, BuildMirrors, BuildOptions, CancellationToken, DEFAULT_IMAGE,
};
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
pub(super) struct MirrorArgs {
    /// Shared-state cache base URL (repeatable).
    #[arg(long = "sstate-mirror")]
    sstate: Vec<String>,
    /// Source download mirror base URL (repeatable).
    #[arg(long = "source-mirror")]
    sources: Vec<String>,
    /// Upstream hash equivalence server (host:port or WebSocket URL).
    #[arg(long)]
    hash_server_upstream: Option<String>,
}

impl From<MirrorArgs> for BuildMirrors {
    fn from(args: MirrorArgs) -> Self {
        Self {
            sstate: args.sstate,
            sources: args.sources,
            hash_server_upstream: args.hash_server_upstream,
        }
    }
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
    #[command(flatten)]
    mirrors: MirrorArgs,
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
            mirrors: self.mirrors.into(),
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
    /// Use this locally available builder image for target cleanup.
    #[arg(long, conflicts_with = "source")]
    image: Option<String>,
    /// Use the locally built framework image for target cleanup.
    #[arg(long)]
    source: bool,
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
        anyhow::ensure!(
            matches!(self.scope, Scope::Selected) || (self.image.is_none() && !self.source),
            "--image and --source require selected scope"
        );
        if self.shared_cache {
            anyhow::ensure!(
                matches!(self.scope, Scope::Selected)
                    && selection.targets.is_empty()
                    && self.image.is_none()
                    && !self.source,
                "--shared-cache requires selected scope without explicit targets or builder options"
            );
            backend.clean(&self.dir, &selection, true)
        } else {
            match self.scope {
                Scope::Selected => {
                    let options = BuildOptions {
                        project: self.dir,
                        selection,
                        jobs: None,
                        mirrors: BuildMirrors::default(),
                        source: self.source,
                        image: self.image.unwrap_or_else(|| DEFAULT_IMAGE.into()),
                    };
                    backend.clean_selected_with_options(&options, &CancellationToken::default())
                }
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
