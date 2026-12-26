use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};

use crate::{Selection, open_for_edit, valid_name};

use super::files::{self, Edit, Undo};

/// Resolve the project-relative directory for a new custom layer name.
pub fn custom_layer_path(name: &str) -> Result<String> {
    ensure!(valid_name(name), "invalid layer name");
    Ok(format!("layers/meta-{name}"))
}

/// Create and register a project-owned Yocto layer named meta-<name>.
pub fn create_layer(root: &Path, name: &str) -> Result<Undo> {
    let layer = custom_layer_path(name)?;
    let root = root.canonicalize()?;
    let mut project = open_for_edit(&root, &Selection::default())?.project;
    let project_path = files::safe_path(&root, Path::new("mosaic-project.json"))?;
    let before = fs::read(project_path)?;
    ensure!(
        !project.layers.contains(&layer),
        "layer is already registered"
    );
    let layers = files::safe_path(&root, Path::new("layers"))?;
    fs::create_dir_all(layers)?;
    let slot = files::slot(&root)?;
    let staged = files::safe_path(&root, &slot)?;
    fs::create_dir_all(staged.join("conf"))?;
    fs::write(
        staged.join("conf/layer.conf"),
        format!(
            r#"BBPATH .= ":${{LAYERDIR}}"
BBFILES += "${{LAYERDIR}}/recipes-*/*/*.bb ${{LAYERDIR}}/recipes-*/*/*.bbappend"
BBFILE_COLLECTIONS += "{name}"
BBFILE_PATTERN_{name} := "^${{LAYERDIR}}/"
BBFILE_PRIORITY_{name} = "6"
LAYERDEPENDS_{name} = "core"
LAYERSERIES_COMPAT_{name} = "wrynose"
"#
        ),
    )?;
    project.layers.push(layer.clone());
    files::apply(
        &root,
        vec![
            Edit::Move {
                from: slot,
                to: layer.into(),
            },
            Edit::write("mosaic-project.json", &before, files::json_bytes(&project)?),
        ],
    )
}

/// Create a multiconfig for a machine in a registered local layer and select it.
pub fn add_target(root: &Path, layer: &str, name: &str, machine: &str) -> Result<Undo> {
    ensure!(
        valid_name(name) && valid_name(machine),
        "invalid target or machine name"
    );
    let root = root.canonicalize()?;
    let mut project = open_for_edit(&root, &Selection::default())?.project;
    ensure!(
        project.layers.iter().any(|entry| entry == layer),
        "layer is not registered"
    );
    ensure!(
        !project.targets.iter().any(|entry| entry == name),
        "target is already registered"
    );
    let directory = files::safe_path(&root, &Path::new(layer).join("conf/multiconfig"))?;
    fs::create_dir_all(directory)?;
    let destination = Path::new(layer).join(format!("conf/multiconfig/{name}.conf"));
    ensure!(
        !files::safe_path(&root, &destination)?.try_exists()?,
        "target configuration already exists"
    );
    let slot = files::slot(&root)?;
    fs::write(
        files::safe_path(&root, &slot)?,
        format!("MACHINE = \"{machine}\"\n"),
    )?;
    let before = fs::read(files::safe_path(&root, Path::new("mosaic-project.json"))?)
        .context("reading project configuration")?;
    project.targets.push(name.into());
    files::apply(
        &root,
        vec![
            Edit::Move {
                from: slot,
                to: destination,
            },
            Edit::write("mosaic-project.json", &before, files::json_bytes(&project)?),
        ],
    )
}
