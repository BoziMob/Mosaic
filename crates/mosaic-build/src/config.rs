use anyhow::{Context, Result, ensure};
use mosaic_project::Selection;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::{
    fs::{self, File, OpenOptions},
    path::PathBuf,
    process::Command,
};

pub(crate) fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))[..24].to_owned()
}

pub(crate) fn project_id(root: &Path) -> String {
    digest(root.as_os_str().as_encoded_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_named_projects_have_distinct_storage() {
        assert_ne!(
            project_id(Path::new("/one/demo")),
            project_id(Path::new("/two/demo"))
        );
        assert_eq!(
            project_id(Path::new("/one/demo")),
            project_id(Path::new("/one/demo"))
        );
    }
}

/// BitBake numbers tasks across the complete multiconfig run.
pub(crate) fn task_progress(line: &str) -> Option<u8> {
    let rest = line.strip_prefix("NOTE: Running task ")?;
    let (current, rest) = rest.split_once(" of ")?;
    let total = rest.split_whitespace().next()?.parse::<u64>().ok()?;
    let current = current.parse::<u64>().ok()?;
    if total == 0 || current > total {
        return None;
    }
    Some(((current as u128 * 100) / total as u128) as u8)
}

#[cfg(test)]
mod progress_tests {
    use super::*;
    #[test]
    fn parses_multiconfig_task_numbers() {
        assert_eq!(
            task_progress("NOTE: Running task 30 of 120 (mc:qemu:foo)"),
            Some(25)
        );
        assert_eq!(task_progress("NOTE: Running task 1 of 0"), None);
        assert_eq!(task_progress("NOTE: Running task 9 of 3"), None);
        assert_eq!(task_progress("ERROR: failed"), None);
    }
}

pub(crate) const MIN_FREE_KIB: u64 = 10 * 1024 * 1024;

pub(crate) struct Lock(File);
impl Lock {
    pub(crate) fn acquire(root: &Path) -> Result<Self> {
        let dir = root.join(".mosaic");
        fs::create_dir_all(&dir)?;
        ensure!(
            !fs::symlink_metadata(&dir)?.file_type().is_symlink(),
            ".mosaic must not be a symlink"
        );
        let path = dir.join("build.lock");
        if let Ok(meta) = fs::symlink_metadata(&path) {
            ensure!(
                !meta.file_type().is_symlink(),
                "build lock must not be a symlink"
            );
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        file.try_lock()
            .map_err(|_| anyhow::anyhow!("project is already being built or cleaned"))?;
        Ok(Self(file))
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(crate) struct Storage {
    pub(crate) framework: PathBuf,
    pub(crate) workspace: String,
    pub(crate) downloads: String,
    pub(crate) sstate: String,
}

pub(crate) enum BuildFiles<'a> {
    Artifacts(Option<&'a Path>),
    Validation(&'a Path),
}

impl Storage {
    pub(crate) fn new(
        framework: &Path,
        root: &Path,
        selection: &Selection,
        project: &mosaic_project::ResolvedProject,
    ) -> Result<Storage> {
        let framework = framework
            .canonicalize()
            .context("locating Mosaic framework")?;
        let platform = std::env::var("BUILD_PLATFORM").unwrap_or_else(|_| "linux/amd64".into());
        let project_id = project_id(root);
        let (uid, gid) = host_ids()?;
        let configuration = serde_json::to_vec(&(
            &project.project,
            &selection.variant,
            selection.profile,
            &framework,
            &platform,
            uid,
            gid,
            mosaic_project::RELEASE,
        ))?;
        let cache =
            digest(format!("{}:{platform}:{uid}:{gid}", mosaic_project::RELEASE).as_bytes());
        Ok(Storage {
            framework,
            workspace: format!("mosaic-build-{project_id}-{}", digest(&configuration)),
            downloads: format!("mosaic-downloads-{cache}"),
            sstate: format!("mosaic-sstate-{cache}"),
        })
    }
}
pub(crate) fn host_ids() -> Result<(u32, u32)> {
    fn id(flag: &str) -> Result<u32> {
        let output = Command::new("id").arg(flag).output()?;
        ensure!(output.status.success(), "cannot determine host ownership");
        Ok(std::str::from_utf8(&output.stdout)?.trim().parse()?)
    }
    Ok((id("-u")?, id("-g")?))
}

pub(crate) fn check_disk(root: &Path) -> Result<()> {
    let output = Command::new("df")
        .args(["-Pk"])
        .arg(root)
        .output()
        .context("checking free disk space")?;
    ensure!(output.status.success(), "cannot check free disk space");
    let text = String::from_utf8(output.stdout)?;
    let available = text
        .lines()
        .last()
        .and_then(|line| line.split_whitespace().nth(3))
        .and_then(|value| value.parse::<u64>().ok())
        .context("cannot read free disk space")?;
    ensure!(
        available >= MIN_FREE_KIB,
        "at least 10 GiB of free disk space is required"
    );
    Ok(())
}

pub(crate) fn require_sources(framework: &Path) -> Result<()> {
    ensure!(
        framework
            .join("yocto/sources/openembedded-core/oe-init-build-env")
            .is_file()
            && framework
                .join("yocto/sources/bitbake/bin/bitbake")
                .is_file(),
        "framework sources are not prepared; initialize the pinned Yocto submodules in the framework installation"
    );
    Ok(())
}

impl Storage {
    pub(crate) fn require_sources(&self) -> Result<()> {
        require_sources(&self.framework)
    }

    pub(crate) fn compose_file(
        &self,
        root: &Path,
        files: BuildFiles<'_>,
        image: &str,
        uid: u32,
        gid: u32,
    ) -> Result<tempfile::NamedTempFile> {
        use serde_json::json;
        fn compose_path(path: &Path) -> Result<String> {
            Ok(path
                .to_str()
                .context("Docker bind paths must be UTF-8")?
                .replace('$', "$$"))
        }
        let platform = std::env::var("BUILD_PLATFORM").unwrap_or_else(|_| "linux/amd64".into());
        let mut mounts = vec![
            json!({"type":"bind","source":compose_path(&self.framework)?,"target":"/workspace","read_only":true}),
            json!({"type":"bind","source":compose_path(root)?,"target":"/project","read_only":true}),
        ];
        let volumes = match files {
            BuildFiles::Artifacts(stage) => {
                mounts.extend([
                    json!({"type":"volume","source":"project-build","target":"/build"}),
                    json!({"type":"volume","source":"downloads","target":"/downloads"}),
                    json!({"type":"volume","source":"sstate","target":"/sstate"}),
                ]);
                if let Some(stage) = stage {
                    mounts.push(
                        json!({"type":"bind","source":compose_path(stage)?,"target":"/export"}),
                    );
                }
                json!({
                    "project-build":{"external":true,"name":self.workspace},
                    "downloads":{"external":true,"name":self.downloads},
                    "sstate":{"external":true,"name":self.sstate},
                })
            }
            BuildFiles::Validation(scratch) => {
                for directory in ["build", "downloads", "sstate"] {
                    let path = scratch.join(directory);
                    fs::create_dir_all(&path)?;
                    mounts.push(json!({"type":"bind","source":compose_path(&path)?,"target":format!("/{directory}")}));
                }
                let candidate = compose_path(&scratch.join("managed-layers.json"))?;
                mounts.push(json!({"type":"bind","source":candidate,"target":"/mosaic-managed-layers.json","read_only":true}));
                json!({})
            }
        };
        let value = json!({
            "services": {"builder": {
                "image": image,
                "platform": platform,
                "environment": {"MOSAIC_HOST_UID": uid.to_string(), "MOSAIC_HOST_GID": gid.to_string(), "MOSAIC_BUILD_DIR": "/build"},
                "volumes": mounts
            }},
            "volumes": volumes,
        });
        let mut file = tempfile::Builder::new().suffix(".json").tempfile()?;
        serde_json::to_writer(&mut file, &value)?;
        Ok(file)
    }
}

pub(crate) fn init_script(uid: u32, gid: u32) -> String {
    format!(
        r#"
set -e
df -Pk /build /downloads /sstate | awk '
    NR > 1 && $4 < {MIN_FREE_KIB} {{ bad = 1 }}
    END {{
        if (bad) print "At least 10 GiB of free Docker volume space is required" > "/dev/stderr"
        exit bad
    }}
'
chown {uid}:{gid} /build /downloads /sstate
"#
    )
}
