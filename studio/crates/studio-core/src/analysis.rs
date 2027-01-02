//! Compare retained images without reopening potentially replaced artifacts.
use crate::{ArtifactJob, Core};
use anyhow::{Context, Result, ensure};
pub use mosaic_build::analysis::{Package, Report};
use serde::Serialize;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Ord, PartialOrd)]
pub enum Change {
    Added,
    Removed,
    Changed,
    Unchanged,
}

#[derive(Serialize)]
pub struct Comparison {
    pub image_delta_bytes: BTreeMap<String, i128>,
    pub packages: Option<BTreeMap<String, Change>>,
}

impl Comparison {
    pub fn between(old: &Report, new: &Report) -> Self {
        let image_delta_bytes = new
            .images
            .iter()
            .filter_map(|(format, size)| {
                Some((
                    format.clone(),
                    i128::from(*size) - i128::from(*old.images.get(format)?),
                ))
            })
            .collect();
        let packages = old
            .packages
            .as_ref()
            .zip(new.packages.as_ref())
            .map(|(before, after)| {
                let mut changes = BTreeMap::new();
                for (name, package) in after {
                    let change = match before.get(name) {
                        None => Change::Added,
                        Some(previous) if previous == package => Change::Unchanged,
                        Some(_) => Change::Changed,
                    };
                    changes.insert(name.clone(), change);
                }
                for name in before.keys() {
                    if !after.contains_key(name) {
                        changes.insert(name.clone(), Change::Removed);
                    }
                }
                changes
            });
        Self {
            image_delta_bytes,
            packages,
        }
    }
}

#[derive(Serialize)]
struct Export<'a> {
    report: &'a Report,
    baseline: Option<&'a Report>,
    comparison: Option<Comparison>,
}

impl Core {
    pub fn image_reports(&self) -> Result<ArtifactJob<Vec<Arc<Report>>>, String> {
        let root = self
            .state
            .project
            .as_ref()
            .ok_or("Open a Mosaic project")?
            .root
            .clone();
        self.artifact_job(move |_| {
            Ok(mosaic_build::analysis::history(&root)?
                .into_iter()
                .map(Arc::new)
                .collect())
        })
    }

    pub fn export_analysis(
        &self,
        report: Arc<Report>,
        baseline: Option<Arc<Report>>,
        destination: PathBuf,
    ) -> Result<ArtifactJob<()>, String> {
        self.artifact_job(move |cancel| {
            let export = Export {
                report: &report,
                baseline: baseline.as_deref(),
                comparison: baseline
                    .as_ref()
                    .map(|old| Comparison::between(old, &report)),
            };
            let parent = destination
                .parent()
                .context("Choose an export destination")?;
            let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
            serde_json::to_writer_pretty(&mut temporary, &export)?;
            ensure!(!cancel.is_cancelled(), "Image report export cancelled");
            temporary
                .persist(&destination)
                .with_context(|| format!("Saving {}", destination.display()))?;
            Ok(())
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_only_available_measurements_and_inventories() {
        let mut old: Report = serde_json::from_value(serde_json::json!({
            "publication":"1","target":"qemu","profile":"dev","warnings":[],
            "images":{"wic":4096,"wic.gz":512},
            "packages":{"drop":{"version":"1","architecture":"all"},
            "keep":{"version":"1","architecture":"arm","installed_bytes":1024}}
        }))
        .unwrap();
        let mut new: Report = serde_json::from_value(serde_json::to_value(&old).unwrap()).unwrap();
        new.images.remove("wic.gz");
        new.images.insert("wic".into(), 1024);
        let packages = new.packages.as_mut().unwrap();
        packages.remove("drop");
        packages.insert("add".into(), Package::default());
        packages.get_mut("keep").unwrap().version = "2".into();
        let diff = Comparison::between(&old, &new);
        assert_eq!(
            diff.image_delta_bytes,
            BTreeMap::from([("wic".into(), -3072)])
        );
        let changes = diff.packages.unwrap();
        assert_eq!(changes["drop"], Change::Removed);
        assert_eq!(changes["add"], Change::Added);
        assert_eq!(changes["keep"], Change::Changed);
        old.packages = None;
        assert!(Comparison::between(&old, &new).packages.is_none());
    }
}
