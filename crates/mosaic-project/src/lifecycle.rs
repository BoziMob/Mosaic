use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::json;

use crate::{RELEASE, Selection, open};

/// The optional starter content for a new project.
#[derive(Clone, Copy, Debug)]
pub enum Template {
    Empty,
    HelloWorld,
}

const HELLO_WORLD: &[(&str, &[u8])] = &[
    (
        "LICENSE",
        include_bytes!("../../../apps/hello-world/LICENSE"),
    ),
    (
        "mosaic-app.json",
        include_bytes!("../../../apps/hello-world/mosaic-app.json"),
    ),
    (
        "app/CMakeLists.txt",
        include_bytes!("../../../apps/hello-world/app/CMakeLists.txt"),
    ),
    (
        "app/src/main.cpp",
        include_bytes!("../../../apps/hello-world/app/src/main.cpp"),
    ),
    (
        "app/src/mainwindow.cpp",
        include_bytes!("../../../apps/hello-world/app/src/mainwindow.cpp"),
    ),
    (
        "app/src/mainwindow.h",
        include_bytes!("../../../apps/hello-world/app/src/mainwindow.h"),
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
        .any(|p| p.join("setup-build-env").is_file() && p.join("apps").is_dir())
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
