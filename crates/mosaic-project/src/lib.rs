//! Portable Mosaic project configuration and resolution.

mod lifecycle;
pub mod managed_layers;
pub mod operations;
mod schema;

pub use lifecycle::{Template, create, upgrade, upgrade_from};
pub use schema::{project_schema, variant_schema};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    fmt, fs,
    path::{Component, Path, PathBuf},
    str::FromStr,
};

/// Framework release required by projects opened with this installation.
pub const RELEASE: &str = env!("CARGO_PKG_VERSION");

/// The project is pinned to a different Mosaic release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseMismatch {
    pub required: String,
    pub installed: String,
    /// The pin and schema are eligible for an upgrade, subject to project validation.
    pub can_upgrade: bool,
}

impl fmt::Display for ReleaseMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "This project requires Mosaic {}. This installation is Mosaic {}. Use Mosaic {}",
            self.required, self.installed, self.required
        )?;
        if self.can_upgrade {
            f.write_str(" or run `mosaic project upgrade <project-directory>`")?;
        }
        f.write_str(".")
    }
}

impl std::error::Error for ReleaseMismatch {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub schema_version: u32,
    pub name: String,
    pub version: String,
    pub mosaic_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub targets: Vec<String>,
    pub layers: Vec<String>,
    /// Pinned sources restored into local workspace storage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub managed_layers: Vec<managed_layers::ManagedSource>,
    /// Bundle IDs. Omission selects all enabled bundles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundles: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    #[default]
    Dev,
    Prod,
}

impl FromStr for Profile {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "dev" => Ok(Self::Dev),
            "prod" => Ok(Self::Prod),
            _ => bail!("unknown profile {value:?}; expected dev or prod"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub variant: Option<String>,
    pub profile: Profile,
    /// Empty selects all project targets.
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResolvedProject {
    pub project: Project,
    /// Effective project-relative layer paths, including selected managed checkouts.
    pub layers: Vec<String>,
    pub profile: Profile,
    pub targets: Vec<String>,
    pub bundles: Vec<String>,
}

/// Open a project using the installed release.
pub fn open(root: &Path, selection: &Selection) -> Result<ResolvedProject> {
    open_with_release(root, selection, RELEASE)
}

/// Open editable configuration even when managed sources have not been restored.
/// The returned project retains its portable layer configuration.
pub fn open_for_edit(root: &Path, selection: &Selection) -> Result<ResolvedProject> {
    open_for_edit_with_manifests(root, selection).map(|(project, _)| project)
}

/// Open editable configuration and return the manifests validated during resolution.
pub fn open_for_edit_with_manifests(
    root: &Path,
    selection: &Selection,
) -> Result<(ResolvedProject, Vec<mosaic_manifest::Manifest>)> {
    resolve(root, selection, RELEASE, false, None)
}

/// Strictly resolve a candidate set of managed sources without changing project files.
pub fn open_with_managed_layers(
    root: &Path,
    selection: &Selection,
    sources: &[managed_layers::ManagedSource],
) -> Result<(ResolvedProject, Vec<mosaic_manifest::Manifest>)> {
    resolve(root, selection, RELEASE, true, Some(sources))
}

/// Open a project and return every validated bundle manifest, including disabled bundles.
pub fn open_with_manifests(
    root: &Path,
    selection: &Selection,
) -> Result<(ResolvedProject, Vec<mosaic_manifest::Manifest>)> {
    resolve(root, selection, RELEASE, true, None)
}

pub(crate) fn open_with_release(
    root: &Path,
    selection: &Selection,
    release: &str,
) -> Result<ResolvedProject> {
    resolve(root, selection, release, true, None).map(|(project, _)| project)
}

fn resolve(
    root: &Path,
    selection: &Selection,
    release: &str,
    strict: bool,
    sources: Option<&[managed_layers::ManagedSource]>,
) -> Result<(ResolvedProject, Vec<mosaic_manifest::Manifest>)> {
    let root = root.canonicalize().context("locating project directory")?;
    let path = contained(&root, Path::new("mosaic-project.json"))?;
    let mut data = read_json(&path)?;
    let pin = data
        .get("mosaic_version")
        .and_then(Value::as_str)
        .context("mosaic_version must be a string")?;
    if pin != release {
        return Err(ReleaseMismatch {
            required: pin.to_owned(),
            installed: release.to_owned(),
            can_upgrade: lifecycle::can_upgrade(pin, release, &data["schema_version"])
                .unwrap_or(false),
        }
        .into());
    }
    let base: Project = Project::deserialize(&data).context("invalid project configuration")?;
    validate_shape(&base)?;
    let mut project = if let Some(name) = &selection.variant {
        ensure!(valid_name(name), "invalid variant name {name:?}");
        let path = contained(&root, &Path::new("variants").join(format!("{name}.json")))?;
        let variant = read_json(&path)?;
        let object = variant.as_object().context("variant must be an object")?;
        ensure!(
            object.get("schema_version").and_then(Value::as_u64) == Some(1),
            "variant requires schema_version 1"
        );
        let base = data.as_object_mut().context("project must be an object")?;
        for (key, value) in object {
            match key.as_str() {
                "schema_version" => {}
                "mosaic_version" => bail!("variant cannot change mosaic_version"),
                "managed_layers" => bail!(
                    "managed_layers belongs in the base project; use layer variants for scope"
                ),
                _ => {
                    base.insert(key.clone(), value.clone());
                }
            }
        }
        let project = serde_json::from_value(data).context("invalid variant configuration")?;
        validate_shape(&project)?;
        project
    } else {
        base
    };
    if let Some(sources) = sources {
        project.managed_layers = sources.to_vec();
        managed_layers::validate(&project.managed_layers)?;
    }
    managed_layers::validate_scopes(&root, &project.managed_layers)?;
    let mut layers = project.layers.clone();
    if strict {
        layers.extend(managed_layers::resolve_layers(
            &root,
            &project.managed_layers,
            selection.variant.as_deref(),
        )?);
        unique(&layers, "layers")?;
        let mut effective = project.clone();
        effective.layers.clone_from(&layers);
        validate_project(&root, &effective)?;
    } else {
        let (available, missing) = managed_layers::editable_layers(
            &root,
            &project.managed_layers,
            selection.variant.as_deref(),
        )?;
        layers.extend(available);
        unique(&layers, "layers")?;
        let mut editable = project.clone();
        editable.layers.clone_from(&layers);
        if missing {
            // Only an absent pinned checkout can explain an unavailable custom target.
            editable
                .targets
                .retain(|target| BUILTIN_TARGETS.contains(&target.as_str()));
        }
        validate_project(&root, &editable)?;
    }
    let targets = if selection.targets.is_empty() {
        project.targets.clone()
    } else {
        unique(&selection.targets, "selected targets")?;
        for target in &selection.targets {
            ensure!(
                project.targets.contains(target),
                "target {target:?} is not in the project"
            );
        }
        selection.targets.clone()
    };
    let manifests = project_manifests(&root)?;
    let bundles = selected_bundles(&manifests, &project, selection.profile)?;
    Ok((
        ResolvedProject {
            project,
            layers,
            profile: selection.profile,
            targets,
            bundles,
        },
        manifests,
    ))
}

fn read_json(path: &Path) -> Result<Value> {
    ensure!(path.is_file(), "expected a file: {}", path.display());
    let contents =
        fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    mosaic_manifest::parse_json(&contents)
        .with_context(|| format!("invalid JSON in {}", path.display()))
}

fn valid_name(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
}

fn unique(values: &[String], field: &str) -> Result<()> {
    let mut seen = HashSet::new();
    for value in values {
        ensure!(seen.insert(value), "duplicate {field} entry {value:?}");
    }
    Ok(())
}

// Require lexical containment as well as canonical containment through symlinks.
fn contained(root: &Path, relative: &Path) -> Result<PathBuf> {
    ensure!(
        !relative.as_os_str().is_empty()
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "expected a project-relative path without traversal: {}",
        relative.display()
    );
    let path = root
        .join(relative)
        .canonicalize()
        .with_context(|| format!("locating {}", relative.display()))?;
    ensure!(
        path.starts_with(root),
        "path escapes project: {}",
        relative.display()
    );
    Ok(path)
}

/// Targets with development and production multiconfigs in the framework.
pub const BUILTIN_TARGETS: &[&str] = &[
    "osd32mp1-red",
    "qemu",
    "raspberrypi",
    "raspberrypi-armv7",
    "raspberrypi-armv8",
    "raspberrypi-cm",
    "raspberrypi-cm3",
    "raspberrypi-cm5-io-board",
    "raspberrypi0",
    "raspberrypi0-2w",
    "raspberrypi0-2w-64",
    "raspberrypi0-wifi",
    "raspberrypi2",
    "raspberrypi2-64",
    "raspberrypi3",
    "raspberrypi3-64",
    "raspberrypi4",
    "raspberrypi4-64",
    "raspberrypi5",
    "stm32mp135f-dk",
];

fn validate_shape(project: &Project) -> Result<()> {
    managed_layers::validate(&project.managed_layers)?;
    ensure!(
        project.schema_version == 1,
        "unsupported project schema version {}",
        project.schema_version
    );
    for (field, value) in [("name", &project.name), ("version", &project.version)] {
        ensure!(!value.trim().is_empty(), "{field} must not be empty");
    }
    ensure!(
        project
            .version
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_digit)
            && project
                .version
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'~' | b'-')),
        "invalid project version {:?}",
        project.version
    );
    ensure!(
        !project.targets.is_empty(),
        "at least one target is required"
    );
    unique(&project.targets, "targets")?;
    unique(&project.layers, "layers")?;
    if let Some(bundles) = &project.bundles {
        unique(bundles, "bundles")?;
    }
    for target in &project.targets {
        ensure!(valid_name(target), "invalid target name {target:?}");
    }
    Ok(())
}

fn validate_project(root: &Path, project: &Project) -> Result<()> {
    for layer in &project.layers {
        let path = contained(root, Path::new(layer))?;
        ensure!(path.is_dir(), "layer {layer:?} must be a directory");
        let conf = contained(root, &Path::new(layer).join("conf/layer.conf"))?;
        ensure!(
            conf.is_file(),
            "layer {layer:?} must contain conf/layer.conf"
        );
    }
    for target in &project.targets {
        if !BUILTIN_TARGETS.contains(&target.as_str()) {
            let found = project.layers.iter().any(|layer| {
                ["machine", "multiconfig"].iter().any(|kind| {
                    let path = Path::new(layer).join(format!("conf/{kind}/{target}.conf"));
                    contained(root, &path).is_ok_and(|p| p.is_file())
                })
            });
            ensure!(
                found,
                "unknown target {target:?}; register its machine or multiconfig in a project layer"
            );
        }
    }
    Ok(())
}

fn selected_bundles(
    manifests: &[mosaic_manifest::Manifest],
    project: &Project,
    profile: Profile,
) -> Result<Vec<String>> {
    if let Some(ids) = &project.bundles {
        for id in ids {
            ensure!(
                manifests.iter().any(|m| m.id() == id),
                "unknown bundle {id:?}"
            );
        }
    }
    Ok(manifests
        .iter()
        .filter(|m| {
            m.enabled()
                && (profile == Profile::Dev || m.include_in_prod())
                && project
                    .bundles
                    .as_ref()
                    .is_none_or(|ids| ids.iter().any(|id| id == m.id()))
        })
        .map(|m| m.id().to_owned())
        .collect())
}

fn project_manifests(root: &Path) -> Result<Vec<mosaic_manifest::Manifest>> {
    let apps = root.join("apps");
    match fs::symlink_metadata(&apps) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    }
    let apps = contained(root, Path::new("apps"))?;
    ensure!(apps.is_dir(), "apps must be a directory");
    Ok(mosaic_manifest::load_manifests(&apps)?)
}
