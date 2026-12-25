use anyhow::{Context, Result, ensure};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const RELEASE_FILE: &str = "MOSAIC_RELEASE";

/// Find the framework for the current executable. A checkout may lack a release marker.
pub fn framework_root() -> Result<Option<PathBuf>> {
    if let Some(root) = env::var_os("MOSAIC_ROOT") {
        return check_release(root.into(), false).map(Some);
    }
    let executable = env::current_exe().ok().map(|path| {
        // macOS can report the path used to invoke a symlinked CLI.
        path.canonicalize().unwrap_or(path)
    });
    let cwd = env::current_dir().ok();
    find_framework(executable.as_deref(), cwd.as_deref())
}

fn find_framework(executable: Option<&Path>, cwd: Option<&Path>) -> Result<Option<PathBuf>> {
    if let Some(bin) = executable.and_then(Path::parent)
        && let Some(parent) = bin.parent()
    {
        if bin.ends_with("Contents/MacOS") {
            return check_release(parent.join("Resources"), true).map(Some);
        }
        if bin.ends_with("bin")
            && (parent.join(RELEASE_FILE).is_file() || parent.join("setup-build-env").is_file())
        {
            return check_release(parent.to_path_buf(), true).map(Some);
        }
    }

    cwd.into_iter()
        .chain(executable)
        .flat_map(Path::ancestors)
        .find(|path| path.join("setup-build-env").is_file())
        .map(|path| check_release(path.to_path_buf(), false))
        .transpose()
}

fn check_release(root: PathBuf, required: bool) -> Result<PathBuf> {
    let path = root.join(RELEASE_FILE);
    let marker = match fs::read_to_string(&path) {
        Err(error) if !required && error.kind() == io::ErrorKind::NotFound => return Ok(root),
        result => {
            result.with_context(|| format!("reading framework release {}", path.display()))?
        }
    };
    let installed = marker.trim();
    let expected = mosaic_project::RELEASE;
    ensure!(
        installed == expected,
        "framework at {} is Mosaic {installed:?}. This executable requires Mosaic {expected}",
        root.display()
    );
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_builder_uses_the_framework_release() {
        assert_eq!(
            crate::DEFAULT_IMAGE,
            format!("ghcr.io/bozimob/mosaic-builder:{}", mosaic_project::RELEASE)
        );
    }

    #[test]
    fn packaged_framework_wins_over_checkout_and_requires_matching_release() {
        let temp = tempfile::tempdir().unwrap();
        let checkout = temp.path().join("checkout");
        fs::create_dir(&checkout).unwrap();
        fs::write(checkout.join("setup-build-env"), "").unwrap();
        let from_source = checkout.join("target/debug/mosaic");
        assert_eq!(
            find_framework(Some(&from_source), Some(temp.path())).unwrap(),
            Some(checkout.clone())
        );
        for (root, executable) in [
            ("linux", "linux/bin/mosaic"),
            (
                "Mosaic Studio.app/Contents/Resources",
                "Mosaic Studio.app/Contents/MacOS/mosaic-studio",
            ),
        ] {
            let root = temp.path().join(root);
            let executable = temp.path().join(executable);
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join("setup-build-env"), "").unwrap();
            let find = || find_framework(Some(&executable), Some(&checkout));
            let error = find().unwrap_err();
            assert!(error.to_string().contains(RELEASE_FILE), "{error:#}");

            let marker = root.join(RELEASE_FILE);
            fs::write(&marker, format!("{}\n", mosaic_project::RELEASE)).unwrap();
            assert_eq!(find().unwrap(), Some(root));

            fs::write(&marker, "99.0.0\n").unwrap();
            let error = find().unwrap_err();
            assert!(error.to_string().contains("99.0.0"), "{error:#}");
            assert!(error.to_string().contains(mosaic_project::RELEASE));
        }
    }
}
