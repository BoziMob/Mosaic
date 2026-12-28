use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use mosaic_project::operations::{GitBundleImport, git_bundle_source, import_git_bundle};
use signal_hook::{consts::SIGINT, flag};

#[derive(Args)]
pub(super) struct RevisionArgs {
    /// Branch, tag, HEAD or full commit ID
    #[arg(long)]
    revision: String,
    /// Repository-relative bundle directory (use . for the root)
    #[arg(long)]
    path: Option<String>,
}

#[derive(Subcommand)]
pub(super) enum BundleCommand {
    /// Vendor a compatible application or service bundle from Git
    Import {
        project_dir: PathBuf,
        repository: String,
        #[command(flatten)]
        source: RevisionArgs,
    },
    /// Replace a pristine imported bundle with an explicit Git revision
    Update {
        project_dir: PathBuf,
        bundle_id: String,
        #[command(flatten)]
        source: RevisionArgs,
    },
}

impl BundleCommand {
    pub(super) fn run(self) -> Result<()> {
        let project_dir = match &self {
            Self::Import { project_dir, .. } | Self::Update { project_dir, .. } => project_dir,
        };
        let root = project_dir
            .canonicalize()
            .context("locating project directory")?;
        ensure!(
            root.join("mosaic-project.json").is_file(),
            "expected a Mosaic project in {}",
            root.display()
        );
        let cancelled = Arc::new(AtomicBool::new(false));
        flag::register(SIGINT, Arc::clone(&cancelled)).context("handling Ctrl+C")?;
        mosaic_build::with_project_build_lock(&root, || {
            let (url, update, source) = match self {
                Self::Import {
                    repository, source, ..
                } => (repository, None, source),
                Self::Update {
                    bundle_id, source, ..
                } => {
                    let recorded = git_bundle_source(&root, &bundle_id)?.with_context(|| {
                        format!("bundle {bundle_id} has no recorded Git source")
                    })?;
                    (recorded.url, Some(bundle_id), source)
                }
            };
            let undo = import_git_bundle(
                &root,
                &GitBundleImport {
                    url,
                    revision: source.revision,
                    path: source.path,
                    update,
                },
                &|| cancelled.load(Ordering::Relaxed),
                &|message| eprintln!("{message}"),
            )?;
            if let Err(error) = undo.discard(&root) {
                eprintln!("warning: could not remove Git bundle recovery files: {error:#}");
            }
            Ok(())
        })
    }
}
