//! Validated project edits and reversible managed filesystem operations.

mod bundles;
mod files;
mod git_bundle;
mod hardware;

pub use bundles::{
    BundleTemplate, ServiceTemplate, add_service, adopt_manifest, create_bundle, remove_bundle,
    remove_service, rename_bundle, rename_service, save_manifest,
};
pub use files::Undo;
pub use git_bundle::{
    GitBundleCancelled, GitBundleImport, GitBundleSource, git_bundle_source, import_git_bundle,
};
pub use hardware::{add_target, create_layer, custom_layer_path};

use crate::{Project, Selection, project_manifests, selected_bundles, validate_shape};
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};

/// Save a project form only if its original bytes still match the file.
pub fn save_project(root: &Path, expected: &[u8], project: &Project) -> Result<Undo> {
    let root = root.canonicalize()?;
    validate_shape(project)?;
    ensure!(
        project.mosaic_version == crate::RELEASE,
        "cannot change the Mosaic release"
    );
    let manifests = project_manifests(&root)?;
    selected_bundles(&manifests, project, crate::Profile::Dev)?;
    let mut bytes = serde_json::to_vec_pretty(project)?;
    bytes.push(b'\n');
    files::apply(
        &root,
        vec![files::Edit::write("mosaic-project.json", expected, bytes)],
    )
}

/// Save managed sources as a reversible project edit.
pub fn save_managed_layers(
    root: &Path,
    expected: &[u8],
    sources: &[crate::managed_layers::ManagedSource],
) -> Result<Undo> {
    let mut project: Project =
        serde_json::from_slice(expected).context("invalid project configuration")?;
    let root = root.canonicalize()?;
    ensure!(
        fs::read(files::safe_path(&root, Path::new("mosaic-project.json"))?)? == expected,
        "project changed externally"
    );
    for selection in selections(&root)? {
        crate::open_with_managed_layers(&root, &selection, sources)?;
    }
    project.managed_layers = sources.to_vec();
    save_project(&root, expected, &project)
}

// Validate variants as well as the base project before accepting managed changes.
pub(crate) fn selections(root: &Path) -> Result<Vec<Selection>> {
    let mut selections = vec![Selection::default()];
    let variants = files::safe_path(root, Path::new("variants"))?;
    if variants.try_exists()? {
        ensure!(variants.is_dir(), "variants must be a directory");
        for entry in fs::read_dir(variants)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json") {
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .context("invalid variant name")?;
                selections.push(Selection {
                    variant: Some(name.into()),
                    ..Selection::default()
                });
            }
        }
    }
    Ok(selections)
}

fn validate(root: &Path) -> Result<()> {
    for selection in selections(root)? {
        crate::open_for_edit(root, &selection)?;
    }
    Ok(())
}
