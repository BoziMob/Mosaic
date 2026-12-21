use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::Result;
use mosaic_manifest::{Manifest, load_manifest};
use serde_json::{Value, json};

pub fn write(root: &Path, name: &str, data: impl AsRef<[u8]>) -> Result<PathBuf> {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, data)?;
    Ok(path)
}

pub fn fixture(bundle: &Path, configure: impl FnOnce(&mut Value)) -> Result<Manifest> {
    write(bundle, "LICENSE", "Test license\r\n")?;
    write(bundle, "app/CMakeLists.txt", "")?;
    let mut manifest = json!({
        "schema_version": 1, "id": "example", "version": "1.2.3", "name": "Example",
        "enabled": true, "include_in_prod": true, "license": "MIT", "license_file": "LICENSE",
        "app": { "ui_toolkit": "widgets", "source_dir": "app", "executable": "visible-app" }
    });
    configure(&mut manifest);
    let path = write(bundle, "mosaic-app.json", serde_json::to_vec(&manifest)?)?;
    Ok(load_manifest(&path)?)
}
