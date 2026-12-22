use anyhow::{Context, Result, bail, ensure};
use mosaic_project::Profile;
use std::{
    collections::HashSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

/// Host-side staging area on the same filesystem as the exported artifacts.
pub(crate) struct Stage {
    artifacts: PathBuf,
    temporary: TempDir,
    payload: PathBuf,
}

fn name_is_valid(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
}

// Check every component before creating it. Export paths may be supplied by a
// project containing links, so following links here could write outside it.
fn ensure_directory(parent: &Path, name: &str) -> Result<PathBuf> {
    let path = parent.join(name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) => ensure!(
            metadata.is_dir() && !metadata.file_type().is_symlink(),
            "unsafe export directory {}",
            path.display()
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            fs::create_dir(&path).with_context(|| format!("creating {}", path.display()))?;
        }
        Err(error) => return Err(error).with_context(|| format!("checking {}", path.display())),
    }
    Ok(path)
}

fn validate_payload(path: &Path) -> Result<usize> {
    let metadata = fs::symlink_metadata(path)
        .with_context(|| format!("checking staged artifact {}", path.display()))?;
    ensure!(
        !metadata.file_type().is_symlink(),
        "symlink in staged artifacts: {}",
        path.display()
    );
    if metadata.is_file() {
        return Ok(usize::from(metadata.len() > 0));
    }
    ensure!(
        metadata.is_dir(),
        "unsupported staged artifact: {}",
        path.display()
    );
    let mut count = 0;
    for entry in fs::read_dir(path)? {
        count += validate_payload(&entry?.path())?;
    }
    Ok(count)
}

impl Stage {
    pub(crate) fn new(root: &Path) -> Result<Self> {
        let root = root.canonicalize().context("locating project directory")?;
        let build = ensure_directory(&root, "build")?;
        let artifacts = ensure_directory(&build, "artifacts")?;
        let temporary = tempfile::Builder::new()
            .prefix(".stage-")
            .tempdir_in(&artifacts)?;
        let payload = temporary.path().join("payload");
        fs::create_dir(&payload)?;
        Ok(Self {
            artifacts,
            temporary,
            payload,
        })
    }

    /// The builder writes one directory of regular files per target here.
    pub(crate) fn path(&self) -> &Path {
        &self.payload
    }

    pub(crate) fn publish(
        self,
        variant: Option<&str>,
        profile: Profile,
        targets: &[String],
    ) -> Result<()> {
        self.publish_with(variant, profile, targets, |from, to| fs::rename(from, to))
    }

    fn publish_with(
        self,
        variant: Option<&str>,
        profile: Profile,
        targets: &[String],
        mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
    ) -> Result<()> {
        ensure!(!targets.is_empty(), "no targets to export");
        if let Some(name) = variant {
            ensure!(name_is_valid(name), "invalid variant name {name:?}");
        }
        let mut unique = HashSet::new();
        for target in targets {
            ensure!(
                name_is_valid(target) && unique.insert(target),
                "invalid or duplicate target {target:?}"
            );
            let path = self.payload.join(target);
            let metadata = fs::symlink_metadata(&path)
                .with_context(|| format!("missing staged target {target}"))?;
            ensure!(
                metadata.is_dir() && !metadata.file_type().is_symlink(),
                "invalid staged target {target}"
            );
            ensure!(
                validate_payload(&path)? > 0,
                "no staged artifacts for {target}"
            );
        }
        let profile = match profile {
            Profile::Dev => "dev",
            Profile::Prod => "prod",
        };
        let namespace = match variant {
            None => ensure_directory(&self.artifacts, "base")?,
            Some(name) => ensure_directory(&ensure_directory(&self.artifacts, "variants")?, name)?,
        };
        let mut destinations = Vec::new();
        for target in targets {
            let parent = ensure_directory(&namespace, target)?;
            let destination = parent.join(profile);
            match fs::symlink_metadata(&destination) {
                Ok(metadata) => ensure!(
                    metadata.is_dir() && !metadata.file_type().is_symlink(),
                    "unsafe export destination {}",
                    destination.display()
                ),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            destinations.push(destination);
        }

        let backups = self.temporary.path().join("backups");
        fs::create_dir(&backups)?;
        let mut moved = Vec::new();
        let result = (|| -> Result<()> {
            for (index, destination) in destinations.iter().enumerate() {
                let backup = backups.join(index.to_string());
                let had_previous = destination.try_exists()?;
                if had_previous {
                    rename(destination, &backup)
                        .with_context(|| format!("backing up {}", destination.display()))?;
                }
                moved.push((index, had_previous, false));
                rename(&self.payload.join(&targets[index]), destination)
                    .with_context(|| format!("publishing {}", destination.display()))?;
                moved.last_mut().unwrap().2 = true;
            }
            Ok(())
        })();
        if let Err(error) = result {
            let mut failures = Vec::new();
            for (index, had_previous, published) in moved.into_iter().rev() {
                let destination = &destinations[index];
                if published
                    && let Err(e) = rename(destination, &self.payload.join(&targets[index]))
                {
                    failures.push(format!("retracting {}: {e}", destination.display()));
                }
                if had_previous
                    && let Err(e) = rename(&backups.join(index.to_string()), destination)
                {
                    failures.push(format!("restoring {}: {e}", destination.display()));
                }
            }
            if !failures.is_empty() {
                let recovery = self.temporary.keep();
                bail!(
                    "{error:#}; rollback failed: {}; recovery files retained at {}",
                    failures.join("; "),
                    recovery.display()
                );
            }
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
