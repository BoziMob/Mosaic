//! Portable Git layer sources and their local, pinned checkouts.

mod git;
pub mod index;

pub use git::{
    branches, checkout_branch, checkout_path, is_ancestor, prune_unused_checkouts, restore,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
    sync::LazyLock,
};

use crate::valid_name;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedSource {
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub branch: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub commit: String,
    pub layers: Vec<ManagedLayer>,
}

impl ManagedSource {
    pub fn is_bundled(&self) -> bool {
        self.url.starts_with("framework://")
    }
}

#[derive(Deserialize)]
struct BundledRepositories {
    repositories: Vec<BundledRepository>,
}

#[derive(Deserialize)]
struct BundledRepository {
    url: String,
    path: String,
    aliases: Vec<String>,
}

static BUNDLED: LazyLock<BundledRepositories> = LazyLock::new(|| {
    toml::from_str(include_str!("../../../yocto/bundled-repositories.toml"))
        .expect("valid bundled repository table")
});

pub(crate) fn bundled_urls() -> impl Iterator<Item = &'static str> {
    BUNDLED
        .repositories
        .iter()
        .map(|repository| repository.url.as_str())
}

/// Resolve a known framework URL or upstream Git alias to its portable identity.
pub fn bundled_url(url: &str) -> Option<&'static str> {
    let remote = url.trim_end_matches('/').trim_end_matches(".git");
    let authority = remote.split_once("://").and_then(|(scheme, rest)| {
        matches!(scheme, "http" | "https" | "git" | "ssh")
            .then(|| rest.strip_prefix("git@").unwrap_or(rest))
    });
    BUNDLED
        .repositories
        .iter()
        .find(|repository| {
            repository.url == url
                || repository.aliases.iter().any(|alias| {
                    let (_, alias) = alias
                        .split_once("://")
                        .expect("bundled alias with a scheme");
                    authority == Some(alias)
                        || remote
                            .strip_prefix("git@")
                            .and_then(|ssh| ssh.split_once(':'))
                            .is_some_and(|(host, path)| alias.split_once('/') == Some((host, path)))
                })
        })
        .map(|repository| repository.url.as_str())
}

fn bundled_checkout(framework: &Path, source: &ManagedSource) -> Result<PathBuf> {
    let repository = BUNDLED
        .repositories
        .iter()
        .find(|repository| repository.url == source.url)
        .with_context(|| format!("unknown framework repository {:?}", source.url))?;
    let framework = framework
        .canonicalize()
        .context("locating Mosaic framework")?;
    let path = framework.join(&repository.path);
    let checkout = path.canonicalize().with_context(|| {
        format!(
            "framework repository {} is missing at {}",
            source.url,
            path.display()
        )
    })?;
    ensure!(
        checkout.is_dir() && checkout.starts_with(&framework),
        "framework repository {} escapes the framework",
        source.url
    );
    Ok(checkout)
}

/// Locate the framework repository and validate every layer selected in this source.
pub fn bundled_path(framework: &Path, source: &ManagedSource) -> Result<PathBuf> {
    let checkout = bundled_checkout(framework, source)?;
    for layer in &source.layers {
        ensure!(
            valid_subdir(&layer.subdir),
            "invalid repository-relative layer directory"
        );
        let directory = checkout.join(&layer.subdir);
        let conf = directory.join("conf/layer.conf");
        let conf = conf.canonicalize().with_context(|| {
            format!(
                "framework layer {} in {} is missing at {}",
                layer.name,
                source.url,
                conf.display()
            )
        })?;
        ensure!(
            conf.is_file()
                && conf.starts_with(directory.canonicalize()?)
                && conf.starts_with(&checkout),
            "invalid conf/layer.conf for framework layer {}",
            layer.name
        );
    }
    Ok(checkout)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedLayer {
    pub name: String,
    /// Repository-relative directory, or "." for the repository root.
    pub subdir: String,
    /// Empty applies to the base project and every variant.
    pub variants: Vec<String>,
}

fn valid_commit(commit: &str) -> bool {
    commit.len() == 40
        && commit
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        && commit.bytes().any(|c| c != b'0')
}

fn valid_branch(branch: &str) -> bool {
    !branch.is_empty()
        && branch != "HEAD"
        && branch != "@"
        && !branch.starts_with('-')
        && !branch.ends_with('.')
        && !branch.contains("..")
        && !branch.contains("@{")
        && !branch
            .bytes()
            .any(|c| c <= b' ' || c == 127 || b"~^:?*[\\".contains(&c))
        && branch
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

fn valid_url(url: &str) -> bool {
    if url.is_empty() || url.bytes().any(|c| c <= b' ' || c == 127) || url.starts_with('-') {
        return false;
    }
    if Path::new(url).is_absolute() {
        return true;
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        return matches!(scheme, "https" | "http" | "ssh" | "git" | "file")
            && !rest.is_empty()
            && !rest.starts_with('-');
    }
    // Git's SSH shorthand, such as git@example.org:team/layers.git.
    url.split_once(':').is_some_and(|(host, path)| {
        !host.is_empty()
            && !path.is_empty()
            && !path.starts_with(':')
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-@".contains(&c))
    })
}

fn valid_subdir(subdir: &str) -> bool {
    subdir == "."
        || (!subdir.is_empty()
            && Path::new(subdir)
                .components()
                .all(|c| matches!(c, Component::Normal(p) if p != ".git"))
            && !subdir.contains('\\'))
}

fn overlaps(a: &[String], b: &[String]) -> bool {
    a.is_empty() || b.is_empty() || a.iter().any(|name| b.contains(name))
}

pub(crate) fn validate(sources: &[ManagedSource]) -> Result<()> {
    let mut urls = HashSet::new();
    let mut layers: Vec<&ManagedLayer> = Vec::new();
    for source in sources {
        if source.is_bundled() {
            ensure!(
                bundled_url(&source.url) == Some(source.url.as_str()),
                "unknown framework repository {:?}",
                source.url
            );
            ensure!(
                source.branch.is_empty() && source.commit.is_empty(),
                "framework repository {:?} cannot specify a Git branch or commit",
                source.url
            );
        } else {
            ensure!(
                valid_url(&source.url),
                "invalid managed Git URL {:?}",
                source.url
            );
            ensure!(
                bundled_url(&source.url).is_none(),
                "use {} for bundled source {:?}",
                bundled_url(&source.url).unwrap_or_default(),
                source.url
            );
            ensure!(
                valid_branch(&source.branch),
                "invalid Git branch {:?}",
                source.branch
            );
            ensure!(
                valid_commit(&source.commit),
                "invalid Git commit {:?}",
                source.commit
            );
        }
        ensure!(
            urls.insert(&source.url),
            "duplicate managed source {:?}",
            source.url
        );
        ensure!(
            !source.layers.is_empty(),
            "managed source must contain layers"
        );
        let mut dirs: Vec<&ManagedLayer> = Vec::new();
        for layer in &source.layers {
            ensure!(
                valid_name(&layer.name),
                "invalid managed layer name {:?}",
                layer.name
            );
            ensure!(
                valid_subdir(&layer.subdir),
                "invalid managed layer directory {:?}",
                layer.subdir
            );
            let mut variants = HashSet::new();
            for variant in &layer.variants {
                ensure!(
                    valid_name(variant) && variants.insert(variant),
                    "invalid or duplicate variant {variant:?}"
                );
            }
            ensure!(
                !layers
                    .iter()
                    .any(|other| other.name == layer.name
                        && overlaps(&other.variants, &layer.variants)),
                "duplicate managed layer name {:?}",
                layer.name
            );
            ensure!(
                !dirs.iter().any(|other| other.subdir == layer.subdir
                    && overlaps(&other.variants, &layer.variants)),
                "duplicate managed layer directory {:?}",
                layer.subdir
            );
            layers.push(layer);
            dirs.push(layer);
        }
    }
    Ok(())
}

pub(crate) fn validate_scopes(root: &Path, sources: &[ManagedSource]) -> Result<()> {
    for layer in sources.iter().flat_map(|s| &s.layers) {
        for variant in &layer.variants {
            let path =
                crate::contained(root, &Path::new("variants").join(format!("{variant}.json")))
                    .with_context(|| format!("unknown managed layer variant {variant:?}"))?;
            ensure!(path.is_file(), "variant {variant:?} must be a file");
        }
    }
    Ok(())
}

fn selected(layer: &ManagedLayer, variant: Option<&str>) -> bool {
    layer.variants.is_empty() || variant.is_some_and(|v| layer.variants.iter().any(|s| s == v))
}

/// Resolve the active framework layer paths for the base project or a variant.
pub fn bundled_layers(
    framework: &Path,
    sources: &[ManagedSource],
    variant: Option<&str>,
) -> Result<Vec<PathBuf>> {
    let mut layers = Vec::new();
    for source in sources.iter().filter(|source| source.is_bundled()) {
        let selected_layers: Vec<_> = source
            .layers
            .iter()
            .filter(|layer| selected(layer, variant))
            .cloned()
            .collect();
        if selected_layers.is_empty() {
            continue;
        }
        let active = ManagedSource {
            layers: selected_layers,
            ..source.clone()
        };
        let checkout = bundled_path(framework, &active)?;
        layers.extend(
            active
                .layers
                .iter()
                .map(|layer| checkout.join(&layer.subdir)),
        );
    }
    Ok(layers)
}

// Editor resolution uses filesystem checks only. Git integrity remains a build/operation check.
pub(crate) fn editable_layers(
    root: &Path,
    sources: &[ManagedSource],
    variant: Option<&str>,
) -> Result<(Vec<String>, bool)> {
    let mut layers = Vec::new();
    let mut missing = false;
    for source in sources.iter().filter(|source| !source.is_bundled()) {
        if !source.layers.iter().any(|layer| selected(layer, variant)) {
            continue;
        }
        let checkout = checkout_path(root, &source.url, &source.commit);
        git::safe_cache_path(root, checkout.strip_prefix(root)?)?;
        if !checkout.try_exists()? {
            missing = true;
            continue;
        }
        for layer in source
            .layers
            .iter()
            .filter(|layer| selected(layer, variant))
        {
            let relative = layer_path(root, &checkout, layer)?;
            if root.join(&relative).join("conf/layer.conf").is_file() {
                layers.push(relative);
            }
        }
    }
    Ok((layers, missing))
}

fn layer_path(root: &Path, checkout: &Path, layer: &ManagedLayer) -> Result<String> {
    let path = if layer.subdir == "." {
        checkout.to_owned()
    } else {
        checkout.join(&layer.subdir)
    };
    let relative = path
        .strip_prefix(root)
        .context("managed checkout escapes project")?;
    git::safe_cache_path(root, relative)?;
    git::safe_cache_path(root, &relative.join("conf/layer.conf"))?;
    Ok(relative
        .to_str()
        .context("non-UTF-8 managed layer path")?
        .to_owned())
}

pub(crate) fn resolve_layers(
    root: &Path,
    sources: &[ManagedSource],
    variant: Option<&str>,
) -> Result<Vec<String>> {
    let mut result = Vec::new();
    for source in sources.iter().filter(|source| !source.is_bundled()) {
        if !source.layers.iter().any(|l| selected(l, variant)) {
            continue;
        }
        let checkout = git::verified_checkout(root, &source.url, &source.commit)?;
        for layer in source.layers.iter().filter(|l| selected(l, variant)) {
            let relative = layer_path(root, &checkout, layer)?;
            ensure!(
                root.join(&relative).join("conf/layer.conf").is_file(),
                "managed layer {:?} lacks conf/layer.conf",
                layer.name
            );
            result.push(relative);
        }
    }
    Ok(result)
}
