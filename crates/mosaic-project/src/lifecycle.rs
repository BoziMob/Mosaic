use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::{RELEASE, Selection, open, open_with_release};

/// The optional starter content for a new project.
#[derive(Clone, Copy, Debug)]
pub enum Template {
    Empty,
    HelloWorld,
}

const HELLO_WORLD: &[(&str, &[u8])] = &[
    (
        "LICENSE",
        include_bytes!("../templates/hello-world/LICENSE"),
    ),
    (
        "mosaic-app.json",
        include_bytes!("../templates/hello-world/mosaic-app.json"),
    ),
    (
        "app/CMakeLists.txt",
        include_bytes!("../templates/hello-world/app/CMakeLists.txt"),
    ),
    (
        "app/src/main.cpp",
        include_bytes!("../templates/hello-world/app/src/main.cpp"),
    ),
    (
        "app/src/mainwindow.cpp",
        include_bytes!("../templates/hello-world/app/src/mainwindow.cpp"),
    ),
    (
        "app/src/mainwindow.h",
        include_bytes!("../templates/hello-world/app/src/mainwindow.h"),
    ),
];

/// Create a portable project in a new or empty directory.
pub fn create(root: &Path, name: Option<&str>, template: Template) -> Result<()> {
    let root = std::path::absolute(root).context("resolving project directory")?;
    let parent = root
        .parent()
        .context("project directory must have a parent")?;
    let parent = parent.canonicalize().context("project parent must exist")?;
    let filename = root
        .file_name()
        .context("project directory must have a name")?;
    let root = parent.join(filename);
    if parent
        .ancestors()
        .any(|p| p.join("setup-build-env").is_file() && p.join("Cargo.toml").is_file())
    {
        bail!("create the project outside the Mosaic installation");
    }
    match fs::symlink_metadata(&root) {
        Ok(meta) if !meta.is_dir() => bail!("project destination must be a directory"),
        Ok(_) if fs::read_dir(&root)?.next().is_some() => bail!("project destination is not empty"),
        Ok(_) => (),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    let name = name
        .map(str::to_owned)
        .or_else(|| filename.to_str().map(str::to_owned))
        .context("project directory name must be UTF-8 or supply --name")?;
    let staging = tempfile::tempdir_in(&parent)?;
    let project = staging.path().join("project");
    fs::create_dir(&project)?;
    let value = json!({
        "schema_version": 1, "name": name, "version": "0.1.0",
        "mosaic_version": RELEASE, "targets": ["qemu"], "layers": []
    });
    fs::write(
        project.join("mosaic-project.json"),
        format!("{}\n", serde_json::to_string_pretty(&value)?),
    )?;
    fs::write(project.join(".gitignore"), ".mosaic/\nbuild/artifacts/\n")?;
    if matches!(template, Template::HelloWorld) {
        for (path, contents) in HELLO_WORLD {
            let dest = project.join("apps/hello-world").join(path);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::write(dest, contents)?;
        }
    }
    open(&project, &Selection::default()).context("validating new project")?;
    fs::rename(&project, &root).with_context(|| format!("publishing {}", root.display()))?;
    Ok(())
}

/// Upgrade a project from a supported release pin to the current release.
pub fn upgrade(root: &Path) -> Result<()> {
    upgrade_project(root, None)
}

/// Upgrade only if the project still has the release pin the caller confirmed.
pub fn upgrade_from(root: &Path, expected_release: &str) -> Result<()> {
    upgrade_project(root, Some(expected_release))
}

pub(super) fn can_upgrade(previous: &str, current: &str, schema_version: &Value) -> Result<bool> {
    let current = semver::Version::parse(current).context("invalid Mosaic release version")?;
    let previous = semver::Version::parse(previous).context("invalid project release pin")?;
    // Schema 1 projects support forward upgrades within the same major series.
    Ok(previous.major == current.major && previous < current && schema_version == &1)
}

fn upgrade_project(root: &Path, expected_release: Option<&str>) -> Result<()> {
    let path = root.join("mosaic-project.json");
    if !fs::symlink_metadata(&path)?.is_file() {
        bail!("project file must be a regular file");
    }
    let original = fs::read(&path)?;
    let mut value: serde_json::Value =
        serde_json::from_slice(&original).context("reading project JSON")?;
    let release = value
        .get("mosaic_version")
        .and_then(|v| v.as_str())
        .context("missing mosaic_version")?
        .to_owned();
    if let Some(expected_release) = expected_release
        && release != expected_release
    {
        bail!(
            "The project now requires Mosaic {release}. You confirmed an upgrade from Mosaic {expected_release}. Open the project again to review its current release."
        );
    }
    if release != RELEASE && !can_upgrade(&release, RELEASE, &value["schema_version"])? {
        bail!("No supported upgrade from Mosaic {release} to {RELEASE}. Use Mosaic {release}.");
    }
    open_with_release(root, &Selection::default(), &release)?;
    let variants = root.join("variants");
    let variants_present = match fs::symlink_metadata(&variants) {
        Ok(metadata) if metadata.is_dir() => true,
        Ok(_) => bail!("variants must be a directory and cannot be a symlink"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    if variants_present {
        for entry in fs::read_dir(&variants)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "json") {
                if !fs::symlink_metadata(&path)?.is_file() {
                    bail!("variant must be a regular file: {}", path.display());
                }
                let variant = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .context("invalid variant name")?;
                open_with_release(
                    root,
                    &Selection {
                        variant: Some(variant.into()),
                        ..Selection::default()
                    },
                    &release,
                )?;
            }
        }
    }
    if release == RELEASE {
        return Ok(());
    }
    value["mosaic_version"] = RELEASE.into();
    let mut staged = tempfile::NamedTempFile::new_in(root)?;
    staged
        .as_file()
        .set_permissions(fs::metadata(&path)?.permissions())?;
    writeln!(staged, "{}", serde_json::to_string_pretty(&value)?)?;
    staged.as_file().sync_all()?;
    if fs::read(&path)? != original {
        bail!("project changed during upgrade");
    }
    staged
        .persist(&path)
        .map_err(|error| error.error)
        .context("replacing project file")?;
    Ok(())
}
