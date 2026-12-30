//! Release-scoped Layer Index catalog and HTTP access.

use super::subdir;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

mod cache;

const API: &str = "https://layers.openembedded.org/layerindex/api/";

#[derive(Debug, Clone)]
pub struct Candidate {
    pub name: String,
    pub summary: String,
    pub url: String,
    pub branch: Option<String>,
    pub subdir: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct Item {
    pub(super) id: u64,
    pub(super) name: String,
    #[serde(default)]
    pub(super) summary: String,
    #[serde(default)]
    pub(super) description: Option<String>,
    pub(super) vcs_url: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct Branch {
    pub(super) id: u64,
    pub(super) layer: u64,
    #[serde(default)]
    pub(super) actual_branch: String,
    #[serde(default)]
    pub(super) vcs_subdir: String,
    #[serde(default)]
    pub(super) collection: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct Dependency {
    pub(super) layerbranch: u64,
    pub(super) dependency: u64,
    pub(super) required: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Catalog {
    pub(super) release: String,
    pub(super) items: Vec<Item>,
    pub(super) branches: Vec<Branch>,
    pub(super) dependencies: Vec<Dependency>,
}

impl Catalog {
    /// Load a recent release catalog, fetching it when the cache is unavailable or stale.
    pub fn load(release: &str, cancel: &dyn Fn() -> bool) -> Result<Self> {
        Self::load_cached(release, false, cancel)
    }

    /// Fetch fresh catalog metadata, replacing the cache on success.
    pub fn refresh(release: &str, cancel: &dyn Fn() -> bool) -> Result<Self> {
        Self::load_cached(release, true, cancel)
    }

    fn load_cached(release: &str, refresh: bool, cancel: &dyn Fn() -> bool) -> Result<Self> {
        ensure!(
            !release.is_empty()
                && release
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c)),
            "invalid Yocto release"
        );
        cache::load(release, refresh, cancel, || Self::fetch(release, cancel))
    }

    fn fetch(release: &str, cancel: &dyn Fn() -> bool) -> Result<Self> {
        Ok(Self {
            release: release.to_owned(),
            items: fetch("layerItems/", cancel)?,
            branches: fetch(
                &format!("layerBranches/?filter=branch__name%3A{release}"),
                cancel,
            )?,
            dependencies: fetch(
                &format!("layerDependencies/?filter=layerbranch__branch__name%3A{release}"),
                cancel,
            )?,
        })
    }

    /// Return the full description when available, falling back to the summary.
    pub fn description(&self, name: &str) -> Option<&str> {
        let item = self.items.iter().find(|item| item.name == name)?;
        item.description
            .as_deref()
            .filter(|description| !description.trim().is_empty())
            .or_else(|| (!item.summary.trim().is_empty()).then_some(item.summary.as_str()))
    }

    pub fn search(&self, query: &str) -> Vec<Candidate> {
        let query = query.to_lowercase();
        let mut branches = HashMap::new();
        for branch in &self.branches {
            branches.entry(branch.layer).or_insert(branch);
        }
        let mut result: Vec<_> = self
            .items
            .iter()
            .filter(|item| {
                item.name.to_lowercase().contains(&query)
                    || item.summary.to_lowercase().contains(&query)
            })
            .map(|item| {
                let branch = branches.get(&item.id).copied();
                Candidate {
                    name: item.name.clone(),
                    summary: item.summary.clone(),
                    url: item.vcs_url.clone(),
                    branch: branch.map(|b| {
                        if b.actual_branch.is_empty() {
                            self.release.clone()
                        } else {
                            b.actual_branch.clone()
                        }
                    }),
                    subdir: branch.map_or_else(|| ".".into(), |b| subdir(&b.vcs_subdir)),
                }
            })
            .collect();
        result.sort_by(|a, b| {
            b.branch
                .is_some()
                .cmp(&a.branch.is_some())
                .then_with(|| a.name.cmp(&b.name))
        });
        result
    }
}

fn fetch<T: serde::de::DeserializeOwned>(
    endpoint: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<T>> {
    // Files avoid pipe backpressure while polling the network process for cancellation.
    let output = tempfile::tempfile()?;
    let errors = tempfile::tempfile()?;
    let mut child = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--connect-timeout",
            "15",
            "--max-time",
            "90",
            "--max-filesize",
            "16777216",
            &format!("{API}{endpoint}"),
        ])
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?)
        .spawn()
        .context("starting curl for the OpenEmbedded Layer Index")?;
    let status = loop {
        if cancel() {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Layer Index request cancelled");
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        thread::sleep(Duration::from_millis(40));
    };
    use std::io::{Read, Seek};
    let mut errors = errors;
    errors.rewind()?;
    let mut message = String::new();
    errors.read_to_string(&mut message)?;
    ensure!(
        status.success(),
        "Layer Index request failed: {}",
        message.trim()
    );
    let mut output = output;
    output.rewind()?;
    let data: serde_json::Value =
        serde_json::from_reader(output).context("invalid Layer Index response")?;
    // The public API is unpaginated; refuse pagination rather than silently omit dependencies.
    ensure!(
        data.is_array(),
        "unexpected or paginated Layer Index response"
    );
    serde_json::from_value(data).context("invalid Layer Index records")
}
