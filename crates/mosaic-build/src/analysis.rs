//! Compact image reports retained independently of replaceable build outputs.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Package {
    pub version: String,
    pub architecture: String,
    #[serde(flatten)]
    pub details: Details,
}

#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Details {
    pub installed_bytes: Option<u64>,
    pub recipe: Option<String>,
    pub dependencies: Option<String>,
}

#[derive(Deserialize)]
struct Metadata {
    image: String,
    packages: BTreeMap<String, Details>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Report {
    pub publication: String,
    pub build: Option<String>,
    pub variant: Option<String>,
    pub target: String,
    pub profile: String,
    pub image: Option<String>,
    /// Logical file length in bytes, keyed by image format.
    pub images: BTreeMap<String, u64>,
    pub packages: Option<BTreeMap<String, Package>>,
    pub warnings: Vec<String>,
}

fn manifest(
    text: &str,
    mut details: BTreeMap<String, Details>,
) -> Result<BTreeMap<String, Package>> {
    let mut result = BTreeMap::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        let (Some(name), Some(architecture), Some(version), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            anyhow::bail!("Invalid package manifest row");
        };
        let package = Package {
            architecture: architecture.into(),
            version: version.into(),
            details: details.remove(name).unwrap_or_default(),
        };
        ensure!(
            result.insert(name.into(), package).is_none(),
            "Duplicate package in image manifest"
        );
    }
    ensure!(!result.is_empty(), "Empty image manifest");
    Ok(result)
}

impl Report {
    pub(crate) fn collect(
        dir: &Path,
        publication: &str,
        build: Option<&str>,
        variant: Option<&str>,
        target: &str,
        profile: &str,
    ) -> Result<Self> {
        let mut report = Self {
            publication: publication.into(),
            build: build.map(String::from),
            variant: variant.map(String::from),
            target: target.into(),
            profile: profile.into(),
            image: None,
            images: BTreeMap::new(),
            packages: None,
            warnings: vec![],
        };
        let mut files = BTreeMap::new();
        for entry in dir.read_dir()? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                files.insert(
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.metadata()?.len(),
                );
            }
        }
        let prefix = format!("mosaic-image-{profile}-");
        let mut candidates = BTreeMap::<&str, BTreeMap<String, u64>>::new();
        for (name, size) in &files {
            if name.starts_with(&prefix) && *size > 0 {
                for suffix in mosaic_yocto::IMAGE_FORMATS {
                    if let Some(base) = name.strip_suffix(suffix) {
                        candidates
                            .entry(base)
                            .or_default()
                            .insert(suffix[1..].into(), *size);
                        break;
                    }
                }
            }
        }
        let metadata = fs::read(dir.join("mosaic-packages.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Metadata>(&data).ok());
        let matched = metadata.filter(|m| candidates.contains_key(m.image.as_str()));
        // Stage materializes stable symlinks and timestamped originals. Prefer the
        // exact Yocto image name, otherwise require a unique stable basename.
        let mut stable = candidates.keys().copied().filter(|base| {
            !base
                .rsplit_once('-')
                .is_some_and(|(_, s)| s.len() == 14 && s.bytes().all(|b| b.is_ascii_digit()))
        });
        let base = matched.as_ref().map(|m| m.image.as_str()).or_else(|| {
            if candidates.len() == 1 {
                candidates.keys().next().copied()
            } else {
                stable.next().filter(|_| stable.next().is_none())
            }
        });
        let Some(base) = base else {
            report
                .warnings
                .push("No unique Mosaic image found for this profile".into());
            return Ok(report);
        };
        report.image = Some(base.into());
        report.images = candidates.remove(base).unwrap();
        let path = dir.join(format!("{base}.manifest"));
        let details = matched.map(|m| m.packages).unwrap_or_default();
        match fs::read_to_string(path)
            .context("Missing or unreadable image manifest")
            .and_then(|text| manifest(&text, details))
        {
            Ok(packages) => {
                let missing = packages
                    .values()
                    .filter(|p| p.details.installed_bytes.is_none())
                    .count();
                if missing > 0 {
                    report.warnings.push(format!(
                        "Installed size metadata unavailable for {missing} packages"
                    ));
                }
                report.packages = Some(packages);
            }
            Err(error) => report.warnings.push(error.to_string()),
        }
        Ok(report)
    }
}

/// Newest publications first, across targets, profiles and variants.
pub fn history(project: &Path) -> Result<Vec<Report>> {
    let root = project.join("build/artifacts/reports");
    if !root.try_exists()? {
        return Ok(vec![]);
    }
    let mut reports = Vec::<Report>::new();
    for build in root.read_dir()? {
        let build = build?;
        if !build.file_type()?.is_dir() {
            continue;
        }
        for file in build.path().read_dir()? {
            let file = file?;
            if file.file_type()?.is_file()
                && file.path().extension().is_some_and(|ext| ext == "json")
            {
                reports.push(
                    serde_json::from_slice(&fs::read(file.path())?)
                        .with_context(|| format!("Reading {}", file.path().display()))?,
                );
            }
        }
    }
    reports.sort_by(|a, b| {
        b.publication
            .cmp(&a.publication)
            .then(a.target.cmp(&b.target))
    });
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_metadata_never_becomes_a_zero_or_a_partial_inventory() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("mosaic-image-prod-board.ext4");
        fs::write(&image, "image").unwrap();
        let read = || Report::collect(dir.path(), "1", None, None, "board", "prod").unwrap();
        for text in [
            None,
            Some(""),
            Some("pkg arm 1\nbroken"),
            Some("pkg arm 1\npkg arm 2"),
        ] {
            if let Some(text) = text {
                fs::write(image.with_extension("manifest"), text).unwrap();
            }
            let report = read();
            assert!(report.packages.is_none());
            assert!(!report.warnings.is_empty());
            assert_eq!(report.images["ext4"], 5);
        }
        fs::write(image.with_extension("manifest"), "pkg arm 1").unwrap();
        for text in [
            "broken",
            r#"{"image":"other","packages":{"pkg":{"installed_bytes":0}}}"#,
        ] {
            fs::write(dir.path().join("mosaic-packages.json"), text).unwrap();
            let report = read();
            assert_eq!(
                report.packages.unwrap()["pkg"].details.installed_bytes,
                None
            );
            assert!(!report.warnings.is_empty());
        }
    }
}
