//! Configuration and artifact handling for an independent project build.
use crate::BuildMirrors;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct BuildConfiguration<'a> {
    pub profile: &'a str,
    pub jobs: Option<usize>,
    pub mirrors: &'a BuildMirrors,
}

/// Write build-only configuration without modifying the framework or project.
pub fn configure(
    framework: &Path,
    project: &Path,
    build: &Path,
    layers: &[String],
    targets: &[String],
    BuildConfiguration {
        profile,
        jobs,
        mirrors,
    }: BuildConfiguration<'_>,
) -> Result<Vec<String>> {
    ensure!(matches!(profile, "dev" | "prod"), "invalid build profile");
    ensure!(jobs != Some(0), "jobs must be positive");
    let mirror_config = mirrors.bitbake_config()?;
    for path in [
        framework.to_path_buf(),
        project.to_path_buf(),
        build.to_path_buf(),
    ]
    .into_iter()
    .chain(layers.iter().map(|layer| project.join(layer)))
    {
        let s = path.to_str().context("BitBake paths must be UTF-8")?;
        ensure!(
            s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/._+-".contains(&c)),
            "unsupported BitBake path {}",
            path.display()
        );
    }
    let template = framework.join("yocto/layers/meta-mosaic-product/conf/templates/mosaic");
    let layers_template = fs::read_to_string(template.join("bblayers.conf.sample"))?.replace(
        "##OEROOT##",
        framework
            .join("yocto/sources/openembedded-core")
            .to_str()
            .unwrap(),
    );
    let mut bblayers = layers_template;
    for layer in layers {
        bblayers.push_str(&format!(
            "\nBBLAYERS += \"{}/{}\"\n",
            project.display(),
            layer
        ));
    }
    let mut local = fs::read_to_string(template.join("local.conf.sample"))?;
    fs::create_dir_all(build.join("conf/multiconfig"))?;
    let mut configs = Vec::new();
    for target in targets {
        ensure!(
            !target.is_empty()
                && target
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_".contains(&c)),
            "invalid target"
        );
        let config = format!("{target}-{profile}");
        let builtin = framework
            .join(format!(
                "yocto/layers/meta-mosaic-product/conf/multiconfig/{config}.conf"
            ))
            .is_file();
        if !builtin {
            let machine = layers.iter().any(|layer| {
                project
                    .join(layer)
                    .join(format!("conf/machine/{target}.conf"))
                    .is_file()
            });
            let body = if machine {
                format!("MACHINE = \"{target}\"\n")
            } else {
                format!("require conf/multiconfig/{target}.conf\n")
            };
            fs::write(
                build.join(format!("conf/multiconfig/{config}.conf")),
                format!(
                    "{body}TMPDIR = \"${{TOPDIR}}/tmp-${{BB_CURRENT_MC}}\"\nMOSAIC_BUILD_PROFILE = \"{profile}\"\n"
                ),
            )?;
        }
        configs.push(config);
    }
    local.push_str(&format!("\nBBMULTICONFIG = \"{}\"\nMOSAIC_RPI_CONFIGS = \"\"\nDL_DIR = \"/downloads\"\nSSTATE_DIR = \"/sstate\"\n", configs.join(" ")));
    if let Some(jobs) = jobs {
        local.push_str(&format!(
            "BB_NUMBER_THREADS = \"{jobs}\"\nPARALLEL_MAKE = \"-j {jobs}\"\n"
        ));
    }
    local.push_str(&mirror_config);
    fs::create_dir_all(build.join("conf"))?;
    fs::write(build.join("conf/bblayers.conf"), bblayers)?;
    fs::write(build.join("conf/local.conf"), local)?;
    Ok(configs)
}

/// Copy the deploy files for a verified image, following only contained links.
pub fn stage_images(deploy: &Path, output: &Path, profile: &str) -> Result<()> {
    let root = deploy
        .canonicalize()
        .with_context(|| format!("locating deploy directory {}", deploy.display()))?;
    let mut files = Vec::<(PathBuf, PathBuf)>::new();
    let mut found_image = false;
    let mut machine_dir = None;
    for machine in fs::read_dir(&root)? {
        let machine = machine?;
        if !machine.file_type()?.is_dir() {
            continue;
        }
        ensure!(
            machine_dir.is_none(),
            "multiple machine directories in {}",
            deploy.display()
        );
        machine_dir = Some(machine.path());
        for entry in fs::read_dir(machine.path())? {
            let entry = entry?;
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            let image = name_str.starts_with(&format!("mosaic-image-{profile}-"))
                && [
                    ".wic",
                    ".wic.gz",
                    ".wic.bz2",
                    ".wic.zst",
                    ".ext4",
                    ".ext4.gz",
                    ".tar.gz",
                    ".tar.xz",
                    ".cpio",
                    ".cpio.gz",
                    ".cpio.gz.u-boot",
                ]
                .iter()
                .any(|ext| name_str.ends_with(ext));
            let resolved = entry
                .path()
                .canonicalize()
                .with_context(|| format!("resolving {}", entry.path().display()))?;
            ensure!(
                resolved.starts_with(&root),
                "artifact escapes deploy directory: {}",
                entry.path().display()
            );
            let metadata = fs::metadata(&resolved)?;
            if metadata.is_file() {
                found_image |= image && metadata.len() > 0;
                files.push((resolved, PathBuf::from(name)));
            }
        }
    }
    ensure!(
        found_image,
        "no nonempty image found in {}",
        deploy.display()
    );
    fs::create_dir_all(output)?;
    for (source, name) in files {
        fs::copy(&source, output.join(name))
            .with_context(|| format!("copying {}", source.display()))?;
    }
    Ok(())
}

/// Copy a generated SDK installer and its companion files into a staging directory.
pub fn stage_sdk(deploy: &Path, output: &Path) -> Result<()> {
    let root = deploy
        .canonicalize()
        .with_context(|| format!("locating SDK directory {}", deploy.display()))?;
    let mut files = Vec::new();
    let mut installer = false;
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let source = entry.path().canonicalize()?;
        ensure!(
            source.starts_with(&root),
            "SDK artifact escapes deploy directory"
        );
        let metadata = fs::metadata(&source)?;
        if metadata.is_file() {
            installer |= entry.file_name().to_string_lossy().ends_with(".sh") && metadata.len() > 0;
            files.push((source, entry.file_name()));
        }
    }
    ensure!(
        installer,
        "no nonempty SDK installer found in {}",
        deploy.display()
    );
    fs::create_dir_all(output)?;
    for (source, name) in files {
        fs::copy(&source, output.join(name))
            .with_context(|| format!("copying {}", source.display()))?;
    }
    Ok(())
}
