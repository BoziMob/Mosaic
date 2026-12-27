use super::{InputEntry, InputManifest, MAX_RPC_BYTES, client::command};
use crate::{CancellationToken, process::Cancelled};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, Metadata},
    io::{BufRead, ErrorKind},
    os::unix::fs::MetadataExt,
    path::Path,
    process::Command,
    time::Duration,
};

pub fn input_manifest(root: &Path) -> Result<InputManifest> {
    input_manifest_with_cancel(root, &CancellationToken::default())
}

pub(super) fn input_manifest_with_cancel(
    root: &Path,
    cancel: &CancellationToken,
) -> Result<InputManifest> {
    let root = root.canonicalize().context("locating project directory")?;
    let mut paths = BTreeSet::new();
    if root.ancestors().any(|parent| parent.join(".git").exists()) {
        git_paths(&root, &root, &mut paths, cancel)?;
    } else {
        walk_paths(&root, Path::new(""), &mut paths, true, cancel)?;
    }
    collect(&root, paths, true, cancel)
}

pub fn artifact_manifest(root: &Path) -> Result<InputManifest> {
    let root = root.canonicalize().context("locating artifact directory")?;
    let mut paths = BTreeSet::new();
    let cancel = CancellationToken::default();
    walk_paths(&root, Path::new(""), &mut paths, false, &cancel)?;
    collect(&root, paths, false, &cancel)
}

pub fn verify_manifest(root: &Path, manifest: &InputManifest) -> Result<()> {
    verify(root, manifest, true)
}

pub fn verify_artifacts(root: &Path, manifest: &InputManifest) -> Result<()> {
    verify(root, manifest, false)
}

pub(crate) fn validate_manifest(manifest: &InputManifest) -> Result<()> {
    validate_entries(manifest, true)
}

pub(super) fn validate_artifact_manifest(manifest: &InputManifest) -> Result<()> {
    validate_entries(manifest, false)
}

fn verify(root: &Path, manifest: &InputManifest, inputs: bool) -> Result<()> {
    validate_entries(manifest, inputs)?;
    let root = root.canonicalize().context("locating transfer directory")?;
    let mut paths = BTreeSet::new();
    let cancel = CancellationToken::default();
    walk_paths(&root, Path::new(""), &mut paths, false, &cancel)?;
    let actual = collect(&root, paths, inputs, &cancel)?;
    let actual_entries = actual
        .entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect::<BTreeMap<_, _>>();
    for entry in &manifest.entries {
        ensure!(
            actual_entries.get(entry.path.as_str()) == Some(&entry),
            "transferred file does not match manifest: {}",
            entry.path
        );
    }
    ensure!(
        actual.entries.len() == manifest.entries.len(),
        "unexpected files in transferred payload"
    );
    Ok(())
}

fn validate_entries(manifest: &InputManifest, inputs: bool) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut previous = None;
    for entry in &manifest.entries {
        validate_path(&entry.path)?;
        ensure!(
            previous.is_none_or(|path: &str| path < entry.path.as_str()),
            "manifest paths must be sorted and unique"
        );
        previous = Some(entry.path.as_str());
        ensure!(
            entry.sha256.len() == 64
                && entry
                    .sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')),
            "invalid SHA-256 digest for {}",
            entry.path
        );
        ensure!(entry.mode <= 0o777, "invalid mode for {}", entry.path);
        let path = Path::new(&entry.path);
        if inputs {
            ensure!(!excluded(path), "excluded project input {}", entry.path);
        }
        for parent in path.ancestors().skip(1) {
            ensure!(
                !seen.contains(parent),
                "manifest path has a file or symlink ancestor: {}",
                entry.path
            );
        }
        if let Some(link) = &entry.link {
            ensure!(
                inputs && entry.mode == 0o777,
                "unexpected symlink {}",
                entry.path
            );
            validate_link(path, link)?;
            ensure!(
                entry.size == link.len() as u64
                    && entry.sha256 == format!("{:x}", Sha256::digest(link.as_bytes())),
                "invalid symlink metadata for {}",
                entry.path
            );
        }
        seen.insert(path);
    }
    Ok(())
}

fn validate_path(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty()
            && path.len() <= 4096
            && !path
                .chars()
                .any(|character| character.is_control() || character == '\\')
            && path
                .split('/')
                .all(|component| !matches!(component, "" | "." | "..")),
        "unsafe path {path:?}"
    );
    Ok(())
}

fn validate_link(path: &Path, link: &str) -> Result<()> {
    ensure!(
        !link.is_empty()
            && link.len() <= 4096
            && !link.starts_with('/')
            && !link
                .chars()
                .any(|character| character.is_control() || character == '\\'),
        "unsafe symlink {} -> {link:?}",
        path.display()
    );
    let mut target = path
        .parent()
        .expect("relative file has a parent")
        .to_owned();
    for component in link.split('/') {
        match component {
            "" | "." => {}
            ".." => ensure!(
                target.pop(),
                "symlink escapes project: {} -> {link:?}",
                path.display()
            ),
            name => target.push(name),
        }
        ensure!(
            !excluded(&target),
            "symlink references an excluded input: {} -> {link:?}",
            path.display()
        );
    }
    Ok(())
}

fn excluded(path: &Path) -> bool {
    path.iter().enumerate().any(|(index, part)| {
        let part = part.to_string_lossy().to_ascii_lowercase();
        matches!(
            part.as_str(),
            ".mosaic"
                | ".git"
                | ".hg"
                | ".svn"
                | ".ssh"
                | ".aws"
                | ".gnupg"
                | ".docker"
                | ".netrc"
                | ".npmrc"
                | ".pypirc"
                | "credentials"
                | "credentials.json"
                | "id_rsa"
                | "id_dsa"
                | "id_ecdsa"
                | "id_ed25519"
                | ".ds_store"
        ) || (index == 0 && matches!(part.as_str(), "build" | "target"))
            || part == ".env"
            || part.starts_with(".env.")
            || [".pem", ".key", ".p12", ".pfx", ".ppk"]
                .iter()
                .any(|extension| part.ends_with(extension))
    })
}

fn git_paths(
    root: &Path,
    directory: &Path,
    paths: &mut BTreeSet<String>,
    cancel: &CancellationToken,
) -> Result<()> {
    let listed = command::run(
        Command::new("git").current_dir(directory).args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
        ]),
        None,
        Duration::from_secs(30),
        MAX_RPC_BYTES,
        cancel,
        "listing Git working-tree files",
    )?;
    for bytes in listed
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
    {
        let path = std::str::from_utf8(bytes).context("project paths must be UTF-8")?;
        let path = path.trim_end_matches('/');
        validate_path(path)?;
        let path = directory.join(path);
        let relative = path.strip_prefix(root)?;
        if excluded(relative) {
            continue;
        }
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => {
                ensure!(
                    path.join(".git").exists(),
                    "initialize the Git submodule at {} before building remotely",
                    relative.display()
                );
                ensure_plain_parents(root, relative)?;
                git_paths(root, &path, paths, cancel)?;
            }
            Ok(_) => {
                paths.insert(
                    relative
                        .to_str()
                        .context("project paths must be UTF-8")?
                        .to_owned(),
                );
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("inspecting {}", path.display()));
            }
        }
    }
    Ok(())
}

fn walk_paths(
    root: &Path,
    directory: &Path,
    paths: &mut BTreeSet<String>,
    exclude_inputs: bool,
    cancel: &CancellationToken,
) -> Result<()> {
    for entry in fs::read_dir(root.join(directory))? {
        if cancel.is_cancelled() {
            return Err(Cancelled.into());
        }
        let entry = entry?;
        let path = directory.join(entry.file_name());
        if exclude_inputs && excluded(&path) {
            continue;
        }
        let relative = path.to_str().context("transfer paths must be UTF-8")?;
        validate_path(relative)?;
        if entry.file_type()?.is_dir() {
            walk_paths(root, &path, paths, exclude_inputs, cancel)?;
        } else {
            paths.insert(relative.to_owned());
        }
    }
    Ok(())
}

fn collect(
    root: &Path,
    paths: BTreeSet<String>,
    inputs: bool,
    cancel: &CancellationToken,
) -> Result<InputManifest> {
    let entries = paths
        .iter()
        .map(|path| input_entry(root, path, inputs, cancel))
        .collect::<Result<Vec<_>>>()?;
    let manifest = InputManifest { entries };
    validate_entries(&manifest, inputs)?;
    for entry in &manifest.entries {
        if entry.link.is_some() {
            let target = root
                .join(&entry.path)
                .canonicalize()
                .with_context(|| format!("resolving symlink {}", entry.path))?;
            let target = target
                .strip_prefix(root)
                .with_context(|| format!("symlink escapes project: {}", entry.path))?;
            let target = target.to_str().context("symlink target must be UTF-8")?;
            ensure!(
                contains_path(&paths, target),
                "symlink target is excluded or missing from transfer: {} -> {target}",
                entry.path
            );
        }
    }
    Ok(manifest)
}

fn contains_path(paths: &BTreeSet<String>, target: &str) -> bool {
    target.is_empty() || paths.contains(target) || {
        let prefix = format!("{target}/");
        paths
            .range(prefix.clone()..)
            .next()
            .is_some_and(|path| path.starts_with(&prefix))
    }
}

fn ensure_plain_parents(root: &Path, path: &Path) -> Result<()> {
    let mut parent = root.to_owned();
    for component in path
        .parent()
        .expect("relative file has a parent")
        .components()
    {
        parent.push(component);
        ensure!(
            parent.symlink_metadata()?.is_dir(),
            "path has a non-directory ancestor: {}",
            path.display()
        );
    }
    Ok(())
}

fn input_entry(
    root: &Path,
    relative: &str,
    inputs: bool,
    cancel: &CancellationToken,
) -> Result<InputEntry> {
    if cancel.is_cancelled() {
        return Err(Cancelled.into());
    }
    let path = root.join(relative);
    ensure_plain_parents(root, Path::new(relative))?;
    let metadata = path
        .symlink_metadata()
        .with_context(|| format!("reading {relative}"))?;
    let (sha256, size, mode, link) = if metadata.is_symlink() {
        ensure!(inputs, "symlink in artifacts: {relative}");
        let target = fs::read_link(&path)?;
        let target = target.to_str().context("symlink target must be UTF-8")?;
        validate_link(Path::new(relative), target)?;
        (
            Sha256::digest(target.as_bytes()),
            target.len() as u64,
            0o777,
            Some(target.to_owned()),
        )
    } else {
        ensure!(metadata.is_file(), "unsupported file type: {relative}");
        ensure!(
            metadata.mode() & 0o7000 == 0,
            "unsupported permission bits: {relative}"
        );
        let file = File::open(&path).with_context(|| format!("opening {relative}"))?;
        ensure!(
            same_file(&metadata, &file.metadata()?),
            "file changed while collecting inputs: {relative}"
        );
        let mut reader = std::io::BufReader::with_capacity(64 * 1024, file);
        if inputs {
            let start = reader.fill_buf()?;
            ensure!(
                !looks_like_private_key(start),
                "private key cannot be transferred: {relative}"
            );
        }
        let mut digest = Sha256::new();
        let mut size = 0_u64;
        loop {
            if cancel.is_cancelled() {
                return Err(Cancelled.into());
            }
            let bytes = reader.fill_buf()?;
            if bytes.is_empty() {
                break;
            }
            digest.update(bytes);
            let consumed = bytes.len();
            size += consumed as u64;
            reader.consume(consumed);
        }
        ensure!(
            size == metadata.len(),
            "file changed while collecting inputs: {relative}"
        );
        (digest.finalize(), size, metadata.mode() & 0o777, None)
    };
    ensure!(
        same_file(&metadata, &path.symlink_metadata()?),
        "file changed while collecting inputs: {relative}"
    );
    Ok(InputEntry {
        path: relative.to_owned(),
        sha256: format!("{sha256:x}"),
        size,
        mode,
        link,
    })
}

fn looks_like_private_key(bytes: &[u8]) -> bool {
    let bytes = bytes.trim_ascii_start();
    let first_line = bytes
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    (first_line.starts_with(b"-----BEGIN ")
        && first_line
            .windows(b"PRIVATE KEY".len())
            .any(|part| part == b"PRIVATE KEY"))
        || first_line.starts_with(b"PuTTY-User-Key-File-")
}

fn same_file(first: &Metadata, second: &Metadata) -> bool {
    first.dev() == second.dev()
        && first.ino() == second.ino()
        && first.mode() == second.mode()
        && first.len() == second.len()
        && first.mtime() == second.mtime()
        && first.mtime_nsec() == second.mtime_nsec()
        && first.ctime() == second.ctime()
        && first.ctime_nsec() == second.ctime_nsec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn write(root: &Path, name: &str, body: &str) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn non_git_inputs_exclude_local_state_outputs_and_credentials() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        write(root, "scripts/build.sh", "#!/bin/sh\n");
        for excluded in [
            ".mosaic/managed-layer/index",
            "build/artifacts/image",
            "apps/test/.env.local",
            "apps/test/id_ed25519",
            ".gitignore-copy.key",
            ".hg/config",
        ] {
            write(root, excluded, "local only");
        }
        fs::set_permissions(
            root.join("scripts/build.sh"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        symlink("scripts/build.sh", root.join("build-link")).unwrap();
        let manifest = input_manifest(root).unwrap();
        assert_eq!(manifest.entries.len(), 2);
        assert_eq!(
            manifest.entries[0].link.as_deref(),
            Some("scripts/build.sh")
        );
        assert_eq!(manifest.entries[1].mode, 0o755);

        write(
            root,
            "renamed-private-key",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nsample",
        );
        assert!(
            input_manifest(root)
                .unwrap_err()
                .to_string()
                .contains("private key")
        );
    }

    #[test]
    fn git_inputs_include_dirty_and_untracked_files_and_initialized_layers() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        git(root, &["init", "--quiet"]);
        write(root, ".gitignore", "*.ignored\n");
        write(root, "dirty.txt", "indexed");
        write(root, "deleted.txt", "indexed");
        write(root, "tracked.ignored", "indexed despite ignore rule");
        git(
            root,
            &["add", "-f", "dirty.txt", "deleted.txt", "tracked.ignored"],
        );
        let layer = tempfile::tempdir().unwrap();
        git(layer.path(), &["init", "--quiet"]);
        write(layer.path(), "conf/layer.conf", "layer");
        git(layer.path(), &["add", "."]);
        git(
            layer.path(),
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "-m",
                "fixture",
            ],
        );
        git(
            root,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "--quiet",
                layer.path().to_str().unwrap(),
                "layers/local",
            ],
        );
        write(root, "dirty.txt", "working tree");
        fs::remove_file(root.join("deleted.txt")).unwrap();
        write(root, "fresh source.txt", "untracked");
        write(root, "fresh.ignored", "ignored");
        write(root, "layers/local/untracked.txt", "new layer source");
        let manifest = input_manifest(root).unwrap();
        let files = manifest
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            files,
            [
                ".gitignore",
                ".gitmodules",
                "dirty.txt",
                "fresh source.txt",
                "layers/local/conf/layer.conf",
                "layers/local/untracked.txt",
                "tracked.ignored"
            ]
        );
        let dirty = manifest
            .entries
            .iter()
            .find(|entry| entry.path == "dirty.txt")
            .unwrap();
        assert_eq!(
            dirty.sha256,
            format!("{:x}", Sha256::digest(b"working tree"))
        );
    }

    #[test]
    fn rejects_escaping_links_and_corrupted_or_extra_payload() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        write(root, "layers/source", "original");
        symlink("../layers/source", root.join("layers/link")).unwrap();
        let manifest = input_manifest(root).unwrap();
        verify_manifest(root, &manifest).unwrap();
        assert!(artifact_manifest(root).is_err());
        write(root, "layers/source", "tampered");
        assert!(verify_manifest(root, &manifest).is_err());
        write(root, "layers/source", "original");
        write(root, "extra.txt", "unexpected");
        assert!(verify_manifest(root, &manifest).is_err());
        symlink("../../outside", root.join("layers/escape")).unwrap();
        assert!(
            input_manifest(root)
                .unwrap_err()
                .to_string()
                .contains("escapes project")
        );
    }

    #[test]
    fn rejects_unsafe_manifest_paths_and_link_ancestors() {
        let temp = tempfile::tempdir().unwrap();
        write(temp.path(), "target-file", "sample");
        symlink("target-file", temp.path().join("link")).unwrap();
        let manifest = input_manifest(temp.path()).unwrap();
        for path in [
            "../outside",
            "a/../target-file",
            "/absolute",
            "a//b",
            ".mosaic/workspace",
        ] {
            let mut broken = manifest.clone();
            broken.entries[0].path = path.to_owned();
            assert!(validate_manifest(&broken).is_err(), "{path}");
        }
        let mut broken = manifest.clone();
        broken.entries[1].path = "link/child".into();
        assert!(
            validate_manifest(&broken)
                .unwrap_err()
                .to_string()
                .contains("ancestor")
        );
    }
}
