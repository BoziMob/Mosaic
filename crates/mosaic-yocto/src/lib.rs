//! Generate the Yocto layer for validated Mosaic application bundles.

mod builder;
mod render;
mod replace;
pub use builder::{configure, stage_images};

use std::path::Path;

use anyhow::Result;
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
    let mut enabled: Vec<_> = manifests
        .iter()
        .filter(|manifest| manifest.enabled())
        .collect();
    enabled.sort_by_key(|manifest| manifest.id());

    let mut files = Vec::new();
    for manifest in &enabled {
        files.push(render::application(manifest)?);
        let mut services: Vec<_> = manifest.services().iter().collect();
        services.sort_by_key(|service| service.id());
        for service in services {
            files.push(render::service(manifest, service, rust_clients_dir)?);
        }
    }
    files.push(("conf/layer.conf".into(), render::config(&enabled)));

    replace::validate(output, manifests)?;
    replace::replace_layer(output, &files)
}
