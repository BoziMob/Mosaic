use super::{
    checkout_path, repository, run, safe_cache_path, valid_commit, valid_url, verified_checkout,
};
use anyhow::{Context, Result};
use std::{fs, path::Path};

/// Remove clean managed checkouts that the saved project no longer references.
///
/// The caller must hold the project build lock and ensure no pending layer
/// operation or usable Undo/Redo history can reference an unused checkout.
pub fn prune_unused_checkouts(root: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let cache = safe_cache_path(&root, Path::new(".mosaic/layers"))?;
    if !cache.try_exists()? {
        return Ok(());
    }

    let mut retained = Vec::new();
    for selection in crate::operations::selections(&root)? {
        let project = crate::open_for_edit(&root, &selection)?.project;
        if selection.variant.is_none() {
            retained.extend(
                project
                    .managed_layers
                    .iter()
                    .filter(|source| !source.is_bundled())
                    .map(|source| checkout_path(&root, &source.url, &source.commit)),
            );
        }
        // A manually registered layer can also point into a checkout.
        for layer in project.layers {
            let path = root.join(layer);
            retained.push(path.canonicalize()?);
            retained.push(path);
        }
    }

    let never = || false;
    for entry in fs::read_dir(cache)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let dir = entry.path();
        let bare_repo = dir.join("repository.git");
        if !fs::symlink_metadata(&bare_repo).is_ok_and(|info| info.is_dir()) {
            continue;
        }
        let Ok(url) = run(&bare_repo, &["remote", "get-url", "origin"], &never) else {
            continue;
        };
        if !valid_url(&url) || dir != repository(&root, &url) {
            continue;
        }

        for candidate in fs::read_dir(&dir)? {
            let candidate = candidate?;
            let path = candidate.path();
            if !candidate.file_type()?.is_dir()
                || retained
                    .iter()
                    .any(|reference| reference.starts_with(&path))
                || !fs::symlink_metadata(path.join(".git")).is_ok_and(|info| info.is_dir())
            {
                continue;
            }
            let Ok(commit) = run(&path, &["rev-parse", "HEAD"], &never) else {
                continue;
            };
            if valid_commit(&commit)
                && path == checkout_path(&root, &url, &commit)
                && verified_checkout(&root, &url, &commit).is_ok()
            {
                fs::remove_dir_all(&path).with_context(|| {
                    format!("removing unused managed checkout {}", path.display())
                })?;
            }
        }
    }
    Ok(())
}
