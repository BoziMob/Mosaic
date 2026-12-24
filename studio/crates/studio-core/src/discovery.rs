//! Read-only discovery of mounted Mosaic root filesystems.

use crate::Core;
use std::{io, path::PathBuf, sync::mpsc};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use {
    rustix::fs::{self, AtFlags, FileType, Mode, OFlags},
    std::{ffi::OsString, fs::File, io::Read, os::unix::ffi::OsStringExt, path::Path},
};

/// A mounted filesystem with Mosaic's installed operating system and session markers.
#[derive(Debug, PartialEq, Eq)]
pub struct DiscoveredDevice {
    pub root: PathBuf,
    pub version: Option<String>,
}

impl Core {
    /// Refresh discovery on Studio's filesystem worker and repaint when it finishes.
    pub fn discover_devices(&self) -> mpsc::Receiver<Result<Vec<DiscoveredDevice>, String>> {
        let (sender, receiver) = mpsc::channel();
        let result_sender = sender.clone();
        let wake = self.wake.clone();
        if let Err(error) = self.tasks.run_workflow(
            || Ok(discover_devices()?),
            move |result| {
                let _ = result_sender.send(result.map_err(|error| format!("{error:#}")));
                wake();
            },
        ) {
            let _ = sender.send(Err(format!("{error:#}")));
        }
        receiver
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn discover_devices() -> io::Result<Vec<DiscoveredDevice>> {
    let mut mounts = local_mounts()?;
    mounts.sort_unstable();
    mounts.dedup();
    Ok(mounts
        .into_iter()
        .filter(|root| root != Path::new("/"))
        .filter_map(inspect_root)
        .collect())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn discover_devices() -> io::Result<Vec<DiscoveredDevice>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Device discovery is available on Linux and macOS",
    ))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn inspect_root(root: PathBuf) -> Option<DiscoveredDevice> {
    let directory = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let base = fs::open(&root, directory, Mode::empty()).ok()?;
    let etc = fs::openat(&base, "etc", directory, Mode::empty()).ok()?;
    let mosaic = fs::openat(&etc, "mosaic", directory, Mode::empty()).ok()?;
    let marker = fs::statat(&mosaic, "session.env", AtFlags::SYMLINK_NOFOLLOW).ok()?;
    if !FileType::from_raw_mode(marker.st_mode).is_file() {
        return None;
    }

    // Yocto installs this file directly and links to it from /etc/os-release.
    let usr = fs::openat(&base, "usr", directory, Mode::empty()).ok()?;
    let lib = fs::openat(&usr, "lib", directory, Mode::empty()).ok()?;
    let release = fs::statat(&lib, "os-release", AtFlags::SYMLINK_NOFOLLOW).ok()?;
    if !FileType::from_raw_mode(release.st_mode).is_file() {
        return None;
    }
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let file = File::from(fs::openat(&lib, "os-release", flags, Mode::empty()).ok()?);
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    const MAX_RELEASE_BYTES: u64 = 16 * 1024;
    let mut release = String::new();
    file.take(MAX_RELEASE_BYTES + 1)
        .read_to_string(&mut release)
        .ok()?;
    if release.len() as u64 > MAX_RELEASE_BYTES {
        return None;
    }
    let field = |key: &str| {
        release.lines().rev().find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name == key).then_some(value)
        })
    };
    if !matches!(field("ID"), Some("mosaic" | "\"mosaic\"" | "'mosaic'")) {
        return None;
    }
    let version = field("VERSION_ID")
        .map(|value| value.trim_matches(['\'', '"']))
        .filter(|value| {
            !value.is_empty()
                && value.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'.' | b'_' | b'-')
                })
        })
        .map(str::to_owned);
    Some(DiscoveredDevice { root, version })
}

#[cfg(target_os = "linux")]
fn local_mounts() -> io::Result<Vec<PathBuf>> {
    Ok(linux_mounts(&std::fs::read("/proc/self/mounts")?))
}

#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
fn linux_mounts(table: &[u8]) -> Vec<PathBuf> {
    table
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let mut fields = line.split(|byte| *byte == b' ');
            let source = fields.next()?;
            let target = fields.next()?;
            let kind = fields.next()?;
            // Probe only local block-backed ext filesystems used by Mosaic images.
            (source.starts_with(b"/dev/")
                && target.starts_with(b"/")
                && matches!(kind, b"ext2" | b"ext3" | b"ext4"))
            .then(|| PathBuf::from(OsString::from_vec(decode_mount_path(target))))
        })
        .collect()
}

#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
fn decode_mount_path(mut path: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(path.len());
    while let Some((&byte, rest)) = path.split_first() {
        let escape = match path.get(..4) {
            Some(b"\\040") => Some(b' '),
            Some(b"\\011") => Some(b'\t'),
            Some(b"\\012") => Some(b'\n'),
            Some(b"\\134") => Some(b'\\'),
            _ => None,
        };
        match escape {
            Some(escaped) => {
                decoded.push(escaped);
                path = &path[4..];
            }
            None => {
                decoded.push(byte);
                path = rest;
            }
        }
    }
    decoded
}

#[cfg(target_os = "macos")]
fn local_mounts() -> io::Result<Vec<PathBuf>> {
    use std::mem::{MaybeUninit, size_of_val};

    // A null buffer requests the count. NOWAIT requests cached kernel data.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut mounts = vec![MaybeUninit::<libc::statfs>::uninit(); count as usize];
    let size = size_of_val(mounts.as_slice())
        .try_into()
        .map_err(io::Error::other)?;
    // The kernel writes at most size bytes to the caller-owned buffer.
    let count = unsafe { libc::getfsstat(mounts.as_mut_ptr().cast(), size, libc::MNT_NOWAIT) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(mounts
        .into_iter()
        .take(count as usize)
        // The returned count identifies the entries initialized by getfsstat.
        .map(|entry| unsafe { entry.assume_init() })
        .filter(|entry| {
            entry.f_flags & libc::MNT_LOCAL as u32 != 0
                && entry.f_flags & libc::MNT_AUTOMOUNTED as u32 == 0
        })
        .map(|entry| {
            let path = entry
                .f_mntonname
                .iter()
                .take_while(|byte| **byte != 0)
                .map(|byte| *byte as u8)
                .collect();
            PathBuf::from(OsString::from_vec(path))
        })
        .filter(|root| root.is_absolute())
        .collect())
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn discovers_yocto_layout_with_both_markers() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::create_dir_all(path.join("etc/mosaic")).unwrap();
        fs::create_dir_all(path.join("usr/lib")).unwrap();
        fs::write(path.join("etc/mosaic/session.env"), "").unwrap();
        let release = path.join("usr/lib/os-release");
        fs::write(&release, "ID=mosaic\nVERSION_ID=0.1\n").unwrap();
        symlink("../usr/lib/os-release", path.join("etc/os-release")).unwrap();
        assert_eq!(
            inspect_root(path.into()),
            Some(DiscoveredDevice {
                root: path.into(),
                version: Some("0.1".into()),
            })
        );

        fs::write(&release, "ID=poky\nVERSION_ID=0.1\n").unwrap();
        assert_eq!(inspect_root(path.into()), None);
        fs::write(&release, "ID=mosaic\n").unwrap();
        assert_eq!(inspect_root(path.into()).unwrap().version, None);
        fs::remove_file(path.join("etc/mosaic/session.env")).unwrap();
        assert_eq!(inspect_root(path.into()), None);
    }

    #[test]
    fn skips_metadata_outside_the_mount() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("etc/mosaic")).unwrap();
        fs::write(root.path().join("etc/mosaic/session.env"), "").unwrap();
        fs::create_dir_all(outside.path().join("lib")).unwrap();
        fs::write(outside.path().join("lib/os-release"), "ID=mosaic\n").unwrap();
        symlink(outside.path(), root.path().join("usr")).unwrap();
        assert_eq!(inspect_root(root.path().into()), None);
    }

    #[test]
    fn linux_mount_table_skips_remote_and_decodes_paths() {
        let mounts = linux_mounts(
            b"/dev/loop0 /mnt/Mosaic\\040root ext4 ro 0 0\n\
              host:/tree /mnt/remote nfs ro 0 0\n\
              systemd-1 /mnt/auto autofs rw 0 0\n\
              /dev/sda1 /mnt/raw\\134path\xff ext4 ro 0 0\n",
        );
        assert_eq!(
            mounts,
            [
                PathBuf::from("/mnt/Mosaic root"),
                PathBuf::from(OsString::from_vec(b"/mnt/raw\\path\xff".to_vec())),
            ],
        );
    }
}
