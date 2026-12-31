//! Read and export Yocto SPDX documents without starting a build.

use crate::{Core, build};
use anyhow::{Context, Result, ensure};
use mosaic_build::CancellationToken;
use serde::Deserialize;
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Component {
    pub name: String,
    pub version: Option<String>,
    pub purpose: Option<String>,
}

pub struct Sbom {
    pub path: PathBuf,
    pub components: Vec<Component>,
    // Keep the same file open if a new build replaces the published artifact.
    source: Mutex<File>,
}

#[derive(Deserialize)]
struct Document {
    #[serde(rename = "@graph")]
    graph: Vec<Element>,
}

#[derive(Deserialize)]
struct Element {
    #[serde(rename = "type", alias = "@type")]
    kind: String,
    name: Option<String>,
    #[serde(rename = "software_packageVersion")]
    version: Option<String>,
    #[serde(rename = "software_primaryPurpose")]
    purpose: Option<String>,
}

fn image_sbom(directory: &Path, profile: &str) -> Result<Option<PathBuf>> {
    let entries = match directory.read_dir() {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("Reading {}", directory.display()));
        }
    };
    let prefix = format!("mosaic-image-{profile}-");
    let mut published = None;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(image_name) = name
            .to_str()
            .and_then(|name| name.strip_prefix(&prefix)?.strip_suffix(".spdx.json"))
        else {
            continue;
        };
        // The exporter materializes Yocto's stable link alongside its timestamped file.
        if image_name.rsplit_once('-').is_some_and(|(_, suffix)| {
            suffix.len() == 14 && suffix.bytes().all(|byte| byte.is_ascii_digit())
        }) || !entry.file_type()?.is_file()
        {
            continue;
        }
        ensure!(
            published.is_none(),
            "Multiple image SBOMs found. Use Open SPDX File to choose one."
        );
        published = Some(entry.path());
    }
    Ok(published)
}

impl Sbom {
    fn read(path: PathBuf, cancel: &CancellationToken) -> Result<Self> {
        let metadata = path
            .metadata()
            .with_context(|| format!("Opening {}", path.display()))?;
        ensure!(metadata.is_file(), "Choose a regular SPDX JSON file");
        let mut source =
            File::open(&path).with_context(|| format!("Opening {}", path.display()))?;
        let reader = BufReader::new(CancellableRead(&mut source, cancel));
        let document: Document = serde_json::from_reader(reader)
            .with_context(|| format!("Reading Yocto SPDX 3 JSON from {}", path.display()))?;
        ensure!(
            document
                .graph
                .iter()
                .any(|item| item.kind == "software_Sbom"),
            "No SPDX 3 software bill of materials found in {}",
            path.display()
        );
        let mut components: Vec<_> = document
            .graph
            .into_iter()
            .filter(|item| item.kind == "software_Package")
            .filter_map(|item| {
                Some(Component {
                    name: item.name?,
                    version: item.version,
                    purpose: item.purpose,
                })
            })
            .collect();
        components.sort_unstable();
        components.dedup();
        Ok(Self {
            path,
            components,
            source: Mutex::new(source),
        })
    }

    fn export(&self, destination: &Path, cancel: &CancellationToken) -> Result<()> {
        let mut source = self
            .source
            .lock()
            .map_err(|_| io::Error::other("SBOM file is unavailable"))?;
        source.rewind()?;
        let parent = destination
            .parent()
            .context("Choose an export destination")?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        io::copy(&mut CancellableRead(&mut *source, cancel), &mut temporary)?;
        ensure!(!cancel.is_cancelled(), "SBOM export cancelled");
        temporary.persist(destination)?;
        Ok(())
    }
}

struct CancellableRead<'a>(&'a mut File, &'a CancellationToken);

impl Read for CancellableRead<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if self.1.is_cancelled() {
            return Err(io::Error::other("SBOM operation cancelled"));
        }
        self.0.read(bytes)
    }
}

pub struct SbomJob<T> {
    result: mpsc::Receiver<Result<T, String>>,
    cancel: CancellationToken,
}

impl<T> SbomJob<T> {
    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("The SBOM worker stopped".into())),
        }
    }
}

impl<T> Drop for SbomJob<T> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Core {
    pub fn load_image_sbom(&self, target: &str) -> Result<SbomJob<Option<Sbom>>, String> {
        let project = self.state.project.as_ref().ok_or("Open a Mosaic project")?;
        let variant = project.workspace.variant.as_deref();
        if !project
            .targets_for_variant(variant)
            .iter()
            .any(|name| name == target)
        {
            return Err("Choose a target for the active variant".into());
        }
        let profile = build::profile_name(project.workspace.profile);
        let directory = build::artifact_directory(&project.root, variant, target, profile);
        self.sbom_job(move |cancel| {
            image_sbom(&directory, profile)?
                .map(|path| Sbom::read(path, cancel))
                .transpose()
        })
    }

    pub fn open_sbom(&self, path: PathBuf) -> Result<SbomJob<Option<Sbom>>, String> {
        self.sbom_job(move |cancel| Sbom::read(path, cancel).map(Some))
    }

    pub fn export_sbom(
        &self,
        report: Arc<Sbom>,
        destination: PathBuf,
    ) -> Result<SbomJob<()>, String> {
        self.sbom_job(move |cancel| {
            report
                .export(&destination, cancel)
                .with_context(|| format!("Saving {}", destination.display()))
        })
    }

    fn sbom_job<T: Send + 'static>(
        &self,
        run: impl FnOnce(&CancellationToken) -> Result<T> + Send + 'static,
    ) -> Result<SbomJob<T>, String> {
        let (sender, result) = mpsc::channel();
        let cancel = CancellationToken::default();
        let worker_cancel = cancel.clone();
        let wake = self.wake.clone();
        self.tasks
            .run_workflow(
                move || run(&worker_cancel),
                move |result| {
                    let _ = sender.send(result.map_err(|error| format!("{error:#}")));
                    wake();
                },
            )
            .map_err(|error| format!("{error:#}"))?;
        Ok(SbomJob { result, cancel })
    }
}

#[cfg(test)]
mod tests;
