use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub(in crate::operations) fn tree_digest(
    root: &Path,
    skip: Option<&str>,
    check: &dyn Fn() -> Result<()>,
) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "expected a plain directory"
    );
    digest_directory(root, Path::new(""), skip, &mut hash, &mut buffer, check)?;
    Ok(hash.finalize().into())
}

// Record relative names, file kinds, executable bits and file contents. Directory
// entries also distinguish local additions such as an empty untracked directory.
fn digest_directory(
    root: &Path,
    directory: &Path,
    skip: Option<&str>,
    hash: &mut Sha256,
    buffer: &mut [u8],
    check: &dyn Fn() -> Result<()>,
) -> Result<()> {
    check()?;
    let mut entries: Vec<PathBuf> = fs::read_dir(root.join(directory))?
        .map(|entry| entry.map(|entry| directory.join(entry.file_name())))
        .collect::<std::io::Result<_>>()?;
    entries.sort_unstable();
    for entry in entries {
        check()?;
        if skip.is_some_and(|skip| entry == Path::new(skip)) {
            continue;
        }
        let path = root.join(&entry);
        let metadata = path.symlink_metadata()?;
        let name = entry.to_str().context("bundle path must be UTF-8")?;
        hash.update((name.len() as u64).to_be_bytes());
        hash.update(name.as_bytes());
        if metadata.is_dir() {
            hash.update([b'd']);
            digest_directory(root, &entry, skip, hash, buffer, check)?;
        } else {
            ensure!(metadata.is_file(), "unsupported bundle file: {name}");
            hash.update([if executable(&metadata) { b'x' } else { b'f' }]);
            hash.update(metadata.len().to_be_bytes());
            let mut file = fs::File::open(&path)?;
            let mut size = 0;
            loop {
                check()?;
                let read = file.read(buffer)?;
                if read == 0 {
                    break;
                }
                hash.update(&buffer[..read]);
                size += read as u64;
            }
            ensure!(size == metadata.len(), "file changed while reading: {name}");
        }
    }
    Ok(())
}

fn executable(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}
