use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use mosaic_manifest::Manifest;

use crate::render::{app_package, service_package};

// Resolve existing symlinks before processing '..', including when the
// final output path does not exist yet.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            _ => {
                resolved.push(component);
                match fs::canonicalize(&resolved) {
                    Ok(real_path) => resolved = real_path,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(resolved)
}

pub(super) fn validate(output: &Path, manifests: &[Manifest]) -> Result<()> {
    let destination = resolve(output).with_context(|| format!("resolving {}", output.display()))?;
    let mut seen = HashSet::new();
    for manifest in manifests {
        let manifest_path = manifest.manifest_path();
        let bundle = manifest_path.parent().unwrap();
        if destination.starts_with(bundle) || bundle.starts_with(&destination) {
            bail!(
                "{}: generated layer must not overlap application bundle {}",
                output.display(),
                bundle.display()
            );
        }
        if !manifest.enabled() {
            continue;
        }
        let packages = manifest
            .application()
            .map(|_| app_package(manifest))
            .into_iter()
            .chain(
                manifest
                    .services()
                    .iter()
                    .map(|service| service_package(manifest, service)),
            );
        for package in packages {
            if !seen.insert(package.clone()) {
                bail!(
                    "{}: duplicate generated package {package}",
                    manifest_path.display()
                );
            }
        }
    }
    Ok(())
}

pub(super) fn replace_layer(output: &Path, files: &[(PathBuf, String)]) -> Result<()> {
    replace_with(output, files, |from, to| fs::rename(from, to))
}

fn replace_with(
    output: &Path,
    files: &[(PathBuf, String)],
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
) -> Result<()> {
    let name = output
        .file_name()
        .with_context(|| format!("{}: expected a generated layer directory", output.display()))?;
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    for (relative, _) in files {
        if relative.as_os_str().is_empty()
            || !relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            bail!("{}: expected layer-relative path", relative.display());
        }
    }
    fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;

    // Lock the parent directory across the swap so a concurrent generator
    // cannot install between moving the previous layer and installing ours.
    let parent_lock =
        File::open(parent).with_context(|| format!("opening {}", parent.display()))?;
    parent_lock
        .lock()
        .with_context(|| format!("locking {}", parent.display()))?;
    let previous = match fs::symlink_metadata(output) {
        Ok(metadata) if metadata.is_dir() => true,
        Ok(_) => bail!("{}: expected a generated layer directory", output.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error).with_context(|| format!("reading {}", output.display())),
    };

    let workspace = tempfile::Builder::new()
        .prefix(&format!(".{}-", name.to_string_lossy()))
        .tempdir_in(parent)
        .with_context(|| format!("staging layer beside {}", output.display()))?;
    let staged = workspace.path().join("new");
    let backup = workspace.path().join("old");
    fs::create_dir(&staged)?;
    for (relative, content) in files {
        let destination = staged.join(relative);
        fs::create_dir_all(destination.parent().unwrap())?;
        File::create_new(&destination)
            .and_then(|mut file| file.write_all(content.as_bytes()))
            .with_context(|| format!("writing {}", destination.display()))?;
    }

    if previous {
        rename(output, &backup).with_context(|| format!("backing up {}", output.display()))?;
    }
    if let Err(error) = rename(&staged, output) {
        if previous && let Err(restore) = rename(&backup, output) {
            let retained = workspace.keep().join("old");
            return Err(anyhow!(
                "{}: installing generated layer failed ({error}); restoring previous layer failed ({restore}); backup retained at {}",
                output.display(),
                retained.display()
            ));
        }
        return Err(error)
            .with_context(|| format!("installing generated layer {}", output.display()));
    }
    workspace
        .close()
        .with_context(|| format!("cleaning temporary files for {}", output.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_during_swap_restores_old_layer_or_keeps_backup() -> Result<()> {
        for fail_restoration in [false, true] {
            let root = tempfile::tempdir()?;
            let output = root.path().join("output");
            fs::create_dir(&output)?;
            fs::write(output.join("previous"), "keep")?;
            let error = replace_with(&output, &[("recipe".into(), "new".into())], |from, to| {
                if to == output && (from.ends_with("new") || fail_restoration) {
                    Err(io::Error::other("injected failure"))
                } else {
                    fs::rename(from, to)
                }
            })
            .unwrap_err();
            if fail_restoration {
                let workspace = fs::read_dir(root.path())?.next().unwrap()?.path();
                assert_eq!(fs::read_to_string(workspace.join("old/previous"))?, "keep");
                assert!(error.to_string().contains("backup retained at"));
            } else {
                assert_eq!(fs::read_to_string(output.join("previous"))?, "keep");
                assert_eq!(fs::read_dir(root.path())?.count(), 1);
            }
        }
        Ok(())
    }

    #[test]
    fn invalid_staging_preserves_old_layer() -> Result<()> {
        let root = tempfile::tempdir()?;
        let output = root.path().join("output");
        fs::create_dir(&output)?;
        fs::write(output.join("previous"), "keep")?;
        for files in [
            vec![
                ("duplicate".into(), "first".into()),
                ("duplicate".into(), "second".into()),
            ],
            vec![("../escape".into(), "invalid".into())],
            vec![("/escape".into(), "invalid".into())],
        ] {
            assert!(replace_layer(&output, &files).is_err());
            assert_eq!(fs::read_to_string(output.join("previous"))?, "keep");
            assert_eq!(fs::read_dir(root.path())?.count(), 1);
        }
        Ok(())
    }

    #[test]
    fn rejects_non_directory_and_symlink_outputs() -> Result<()> {
        let root = tempfile::tempdir()?;
        let output = root.path().join("output");
        let link = root.path().join("alias");
        fs::write(&output, "keep")?;
        std::os::unix::fs::symlink(root.path(), &link)?;
        for invalid in [&output, &link] {
            assert!(
                replace_layer(invalid, &[])
                    .unwrap_err()
                    .to_string()
                    .contains("expected a generated layer directory")
            );
        }
        assert_eq!(fs::read_to_string(output)?, "keep");
        assert!(link.is_symlink());
        Ok(())
    }
}
