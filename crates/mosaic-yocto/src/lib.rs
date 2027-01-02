//! Generate the Yocto layer for validated Mosaic application bundles.

mod builder;
mod mirrors;
mod render;
mod replace;
pub use builder::{BuildConfiguration, IMAGE_FORMATS, configure, stage_images, stage_sdk};
pub use mirrors::BuildMirrors;

use std::path::Path;

use anyhow::{Result, bail};
use mosaic_manifest::Manifest;

/// Render and replace a generated-only layer directory.
///
/// `rust_clients_dir` is the absolute path to the framework's `shell/rust`
/// directory, used when a Cargo service opts into notifications.
pub fn generate_layers(
    manifests: &[Manifest],
    output: &Path,
    rust_clients_dir: &Path,
) -> Result<()> {
    let selected = manifests
        .iter()
        .filter(|m| m.enabled())
        .map(|m| m.id().to_owned())
        .collect::<Vec<_>>();
    generate_selected_layers(manifests, &selected, false, output, rust_clients_dir)
}

/// Generate only selected bundles and the services they reference
pub fn generate_selected_layers(
    manifests: &[Manifest],
    selected: &[String],
    production: bool,
    output: &Path,
    rust_clients_dir: &Path,
) -> Result<()> {
    let mut enabled: Vec<_> = manifests
        .iter()
        .filter(|m| selected.iter().any(|id| id == m.id()))
        .collect();
    enabled.sort_by_key(|m| m.id());
    let mut needed = std::collections::BTreeSet::new();
    for manifest in &enabled {
        if !manifest.enabled() || (production && !manifest.include_in_prod()) {
            bail!("bundle {} is not eligible for this build", manifest.id());
        }
        if manifest.is_draft() {
            bail!("bundle {} is an incomplete draft", manifest.id());
        }
        for reference in manifest.service_refs() {
            let Some(owner) = manifests.iter().find(|m| m.id() == reference.bundle()) else {
                bail!(
                    "bundle {} references unknown bundle {}",
                    manifest.id(),
                    reference.bundle()
                );
            };
            if !owner.enabled() || (production && !owner.include_in_prod()) {
                bail!(
                    "bundle {} references ineligible bundle {}",
                    manifest.id(),
                    owner.id()
                );
            }
            if !owner
                .services()
                .iter()
                .any(|s| s.id() == reference.service())
            {
                bail!(
                    "bundle {} references unknown service {}/{}",
                    manifest.id(),
                    owner.id(),
                    reference.service()
                );
            }
            needed.insert((owner.id(), reference.service()));
        }
    }
    let mut files = Vec::new();
    let mut owners: Vec<_> = manifests.iter().collect();
    owners.sort_by_key(|m| m.id());
    for manifest in owners {
        let selected = enabled.iter().any(|m| m.id() == manifest.id());
        if selected && manifest.application().is_some() {
            files.push(render::application(manifest)?);
        }
        let mut services: Vec<_> = manifest
            .services()
            .iter()
            .filter(|s| selected || needed.contains(&(manifest.id(), s.id())))
            .collect();
        services.sort_by_key(|s| s.id());
        for service in services {
            files.push(render::service(manifest, service, rust_clients_dir)?);
        }
    }
    files.push((
        "conf/layer.conf".into(),
        render::config(
            &enabled,
            manifests.iter().any(|m| {
                m.services().iter().any(|s| {
                    s.notifications()
                        && (enabled.iter().any(|e| e.id() == m.id())
                            || needed.contains(&(m.id(), s.id())))
                })
            }),
        ),
    ));

    replace::validate(output, manifests)?;
    replace::replace_layer(output, &files)
}
