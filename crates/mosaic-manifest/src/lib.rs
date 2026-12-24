//! Read and validate Mosaic application bundles without generating files.

mod cargo_lock;
mod infer;
mod json;
mod model;
mod schema;
mod validate;

pub use infer::infer_manifest;
pub use json::parse as parse_json;
pub use model::{
    Application, BuildSystem, Crate, Manifest, Profile, Service, ServiceRef, Start, UiToolkit,
};
pub use schema::{manifest_schema, manifest_v2_schema};

use std::{
    collections::BTreeMap,
    fmt, fs, io,
    path::{Path, PathBuf},
};

/// A manifest or bundle directory could not be read or validated.
#[derive(Debug)]
pub struct ManifestError {
    path: PathBuf,
    message: String,
}

impl ManifestError {
    fn new(path: &Path, message: impl Into<String>) -> Self {
        Self {
            path: path.to_owned(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.path.display(), self.message)
    }
}

impl std::error::Error for ManifestError {}

/// Validate proposed manifest data without changing the file
pub fn validate_manifest_data(
    path: &Path,
    data: &serde_json::Value,
) -> Result<Manifest, ManifestError> {
    let parent = path
        .parent()
        .ok_or_else(|| ManifestError::new(path, "manifest requires a bundle directory"))?;
    let parent = parent
        .canonicalize()
        .map_err(|e| ManifestError::new(path, e.to_string()))?;
    let path = parent.join(
        path.file_name()
            .ok_or_else(|| ManifestError::new(path, "manifest requires a filename"))?,
    );
    validate::manifest(&path, data).map_err(|error| ManifestError::new(&path, error))
}

/// Return a validated manifest with canonical absolute paths.
pub fn load_manifest(path: &Path) -> Result<Manifest, ManifestError> {
    let path =
        fs::canonicalize(path).map_err(|error| ManifestError::new(path, error.to_string()))?;
    if !path.is_file() {
        return Err(ManifestError::new(&path, "manifest must be a regular file"));
    }
    let contents =
        fs::read_to_string(&path).map_err(|error| ManifestError::new(&path, error.to_string()))?;
    let data = json::parse(&contents)
        .map_err(|error| ManifestError::new(&path, format!("invalid JSON value: {error}")))?;
    validate::manifest(&path, &data).map_err(|error| ManifestError::new(&path, error))
}

/// Load all manifests in bundle directory order, including disabled bundles.
pub fn load_manifests(apps_dir: &Path) -> Result<Vec<Manifest>, ManifestError> {
    let directory_error =
        |error: io::Error| ManifestError::new(apps_dir, format!("apps_dir: {error}"));
    let apps_dir = fs::canonicalize(apps_dir).map_err(directory_error)?;
    let mut paths = Vec::new();
    for entry in fs::read_dir(&apps_dir).map_err(directory_error)? {
        let entry = entry.map_err(directory_error)?.path();
        let bundle = fs::canonicalize(&entry)
            .map_err(|error| ManifestError::new(&entry, error.to_string()))?;
        if !bundle.starts_with(&apps_dir) {
            return Err(ManifestError::new(
                &entry,
                "bundle must stay inside apps directory",
            ));
        }
        if !bundle.is_dir() {
            continue;
        }
        let path = entry.join("mosaic-app.json");
        match path.symlink_metadata() {
            Ok(_) => {
                let resolved = fs::canonicalize(&path)
                    .map_err(|error| ManifestError::new(&path, error.to_string()))?;
                if !resolved.starts_with(&bundle) {
                    return Err(ManifestError::new(
                        &path,
                        "manifest must stay inside its bundle",
                    ));
                }
                if !resolved.is_file() {
                    return Err(ManifestError::new(&path, "manifest must be a regular file"));
                }
                paths.push(path);
            }
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    || error.kind() == io::ErrorKind::NotADirectory => {}
            Err(error) => return Err(ManifestError::new(&path, error.to_string())),
        }
    }
    paths.sort();

    let mut manifests = Vec::new();
    let mut app_ids = BTreeMap::new();
    let mut unit_names = BTreeMap::new();
    for path in &paths {
        let manifest = load_manifest(path)?;
        check_duplicate(&mut app_ids, manifest.id(), path, "id")?;
        for (index, service) in manifest.services().iter().enumerate() {
            for unit in service.unit() {
                check_duplicate(
                    &mut unit_names,
                    validate::unit_name(unit),
                    path,
                    &format!("services[{index}].unit"),
                )?;
            }
        }
        manifests.push(manifest);
    }
    for manifest in &manifests {
        for reference in manifest.service_refs() {
            if !manifests.iter().any(|owner| {
                owner.id() == reference.bundle()
                    && owner
                        .services()
                        .iter()
                        .any(|service| service.id() == reference.service())
            }) {
                return Err(ManifestError::new(
                    manifest.manifest_path(),
                    format!(
                        "service_refs: unknown service {}/{}",
                        reference.bundle(),
                        reference.service()
                    ),
                ));
            }
        }
    }
    Ok(manifests)
}

fn check_duplicate<'a>(
    names: &mut BTreeMap<String, &'a Path>,
    name: &str,
    path: &'a Path,
    field: &str,
) -> Result<(), ManifestError> {
    if let Some(previous) = names.insert(name.to_owned(), path) {
        return Err(ManifestError::new(
            path,
            format!(
                "{field}: {name:?} is already declared in {}",
                previous.display()
            ),
        ));
    }
    Ok(())
}
