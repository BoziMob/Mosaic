use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use rustix::ioctl::{Getter, ioctl, opcode};

use super::{RemovableMedia, SECTOR, validate_geometry};

#[cfg(test)]
#[path = "linux/tests.rs"]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::flash) struct Identity {
    name: String,
    dev: libc::dev_t,
    sequence: u64,
}

pub(super) fn list() -> Result<Vec<RemovableMedia>, String> {
    let sys = Path::new("/sys");
    let protected = system_disks(sys)?;
    let entries = fs::read_dir(sys.join("block"))
        .map_err(|error| format!("Cannot enumerate Linux block devices: {error}"))?;
    Ok(entries
        .filter_map(Result::ok)
        .filter_map(|entry| inspect(sys, entry.file_name().to_str()?, &protected))
        .collect())
}

fn inspect(sys: &Path, name: &str, protected: &BTreeSet<PathBuf>) -> Option<RemovableMedia> {
    let disk = sys.join("block").join(name).canonicalize().ok()?;
    if !disk.starts_with(sys.join("devices")) || protected.contains(&disk) {
        return None;
    }
    let attr = |key| {
        fs::read_to_string(disk.join(key))
            .ok()
            .map(|s| s.trim().to_owned())
    };
    let sequence: u64 = attr("diskseq")?.parse().ok()?;
    if sequence == 0
        || attr("ro")?.as_str() != "0"
        || attr("queue/logical_block_size")?.parse::<usize>().ok()? != SECTOR
    {
        return None;
    }

    let usb_disk = name.strip_prefix("sd").is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_lowercase())
    }) && disk.iter().any(|component| {
        component
            .to_str()
            .and_then(|part| part.strip_prefix("usb"))
            .is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
    }) && attr("removable").as_deref() == Some("1");
    let sd_card = name
        .strip_prefix("mmcblk")
        .is_some_and(|unit| !unit.is_empty() && unit.bytes().all(|byte| byte.is_ascii_digit()))
        && attr("device/type").as_deref() == Some("SD");
    let model = if usb_disk {
        attr("device/model")
            .filter(|model| !model.is_empty())
            .unwrap_or_else(|| "USB removable media".into())
    } else if sd_card {
        attr("device/name")
            .filter(|model| !model.is_empty())
            .unwrap_or_else(|| "SD card".into())
    } else {
        return None;
    };

    // The sysfs size is always in 512-byte sectors, regardless of logical block size.
    let capacity = attr("size")?.parse::<u64>().ok()?.checked_mul(512)?;
    let dev = device_number(&attr("dev")?)?;
    let current_disk = sys
        .join("dev/block")
        .join(attr("dev")?)
        .canonicalize()
        .ok()?;
    if capacity == 0 || current_disk != disk || attr("diskseq")?.parse::<u64>().ok()? != sequence {
        return None;
    }
    Some(RemovableMedia {
        model,
        capacity,
        identifier: format!("/dev/{name}"),
        identity: Identity {
            name: name.into(),
            dev,
            sequence,
        },
    })
}

fn device_number(value: &str) -> Option<libc::dev_t> {
    let (major, minor) = value.split_once(':')?;
    Some(libc::makedev(major.parse().ok()?, minor.parse().ok()?))
}

fn system_disks(sys: &Path) -> Result<BTreeSet<PathBuf>, String> {
    let mounts = fs::read_to_string("/proc/self/mountinfo")
        .map_err(|error| format!("Cannot read Linux mount information: {error}"))?;
    system_disks_from_mountinfo(sys, &mounts)
        .map_err(|error| format!("Cannot verify Linux system disk protection: {error}"))
}

fn system_disks_from_mountinfo(sys: &Path, mounts: &str) -> io::Result<BTreeSet<PathBuf>> {
    let mut protected = BTreeSet::new();
    let mut root_found = false;
    for mount in mounts.lines() {
        let (fields, fs_info) = mount.split_once(" - ").ok_or_else(invalid_mountinfo)?;
        let mut fields = fields.split_whitespace().skip(2);
        let device = fields.next().ok_or_else(invalid_mountinfo)?;
        let target = fields.nth(1).ok_or_else(invalid_mountinfo)?;
        if !matches!(
            target,
            "/" | "/boot" | "/boot/efi" | "/efi" | "/usr" | "/var" | "/home"
        ) {
            continue;
        }
        root_found |= target == "/";
        let filesystem = fs_info
            .split_whitespace()
            .next()
            .ok_or_else(invalid_mountinfo)?;
        if filesystem == "btrfs" {
            // Btrfs mount IDs can be anonymous and one filesystem can span disks.
            // Protect every live Btrfs member rather than assuming a single source.
            let mut found = false;
            for btrfs in fs::read_dir(sys.join("fs/btrfs"))? {
                let btrfs = btrfs?;
                if !btrfs.file_type()?.is_dir() || btrfs.file_name() == "features" {
                    continue;
                }
                for member in fs::read_dir(btrfs.path().join("devices"))? {
                    protect_backing_disk(&member?.path(), &mut protected)?;
                    found = true;
                }
            }
            if !found {
                return Err(io::Error::other("Btrfs backing devices were not found"));
            }
        } else if matches!(filesystem, "nfs" | "nfs4" | "tmpfs" | "ramfs" | "autofs") {
            continue;
        } else {
            device_number(device).ok_or_else(invalid_mountinfo)?;
            protect_backing_disk(&sys.join("dev/block").join(device), &mut protected)?;
        }
    }
    if !root_found {
        return Err(io::Error::other("The root filesystem was not found"));
    }
    Ok(protected)
}

fn invalid_mountinfo() -> io::Error {
    io::Error::other("Unexpected Linux mount information")
}

fn protect_backing_disk(device: &Path, protected: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    let device = device.canonicalize()?;
    if device.join("loop").try_exists()? {
        return Err(io::Error::other(
            "Cannot identify the system disk behind a loop device",
        ));
    }
    if device.join("partition").try_exists()? {
        return protect_backing_disk(device.parent().ok_or_else(invalid_mountinfo)?, protected);
    }
    if !protected.insert(device.clone()) {
        return Ok(());
    }
    for slave in fs::read_dir(device.join("slaves"))? {
        protect_backing_disk(&slave?.path(), protected)?;
    }
    Ok(())
}

pub(in crate::flash) struct MediaHandle {
    file: File,
    identity: Identity,
    block_size: usize,
    buffer_alignment: usize,
}

pub(super) fn open(selected: &RemovableMedia, image_size: u64) -> Result<MediaHandle, String> {
    let sys = Path::new("/sys");
    let protected = system_disks(sys)?;
    let detected = inspect(sys, &selected.identity.name, &protected);
    if detected.as_ref() != Some(selected) {
        return Err(
            "The selected card changed or is unavailable. Refresh and select it again".into(),
        );
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_EXCL | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_DIRECT)
        .open(&selected.identifier)
        .map_err(|error| match error.kind() {
            io::ErrorKind::PermissionDenied => format!(
                "Cannot open {} for writing. Ask your administrator to grant write access to this removable device through a scoped udev rule ({error})",
                selected.identifier
            ),
            _ if error.raw_os_error() == Some(libc::EBUSY) => format!(
                "{} is in use. Unmount all volumes on the card without ejecting it, then retry",
                selected.identifier
            ),
            _ => format!("Cannot open {} for flashing: {error}", selected.identifier),
        })?;
    selected.identity.check(&file)?;

    // Linux's BLKGETSIZE64 opcode encodes size_t, but returns a u64.
    const BLKGETSIZE64: rustix::ioctl::Opcode = opcode::read::<usize>(0x12, 114);
    // SAFETY: BLKGETSIZE64 writes a u64 to the supplied pointer.
    let capacity = unsafe { ioctl(&file, Getter::<BLKGETSIZE64, u64>::new()) }
        .map_err(|error| format!("Cannot check card capacity: {error}"))?;
    const BLKROGET: rustix::ioctl::Opcode = opcode::none(0x12, 94);
    // SAFETY: BLKROGET writes a C int even though no payload size is encoded.
    let read_only = unsafe { ioctl(&file, Getter::<BLKROGET, libc::c_int>::new()) }
        .map_err(|error| format!("Cannot check card write protection: {error}"))?;
    if capacity != selected.capacity || read_only != 0 {
        return Err(
            "The card capacity or write protection changed. Refresh and select it again".into(),
        );
    }
    let block_size = rustix::fs::ioctl_blksszget(&file)
        .map_err(|error| format!("Cannot check the card's logical block size: {error}"))?;
    let block_size = validate_geometry(image_size, capacity, block_size)?;
    // SAFETY: sysconf with _SC_PAGESIZE has no pointer arguments.
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let page_size = usize::try_from(page_size)
        .ok()
        .filter(|size| size.is_power_of_two())
        .ok_or_else(|| "Cannot determine direct I/O buffer alignment".to_owned())?;
    let buffer_alignment = page_size.max(block_size);
    let dma_path = sys
        .join("block")
        .join(&selected.identity.name)
        .join("queue/dma_alignment");
    match fs::read_to_string(dma_path) {
        Ok(value) => {
            let mask = value
                .trim()
                .parse::<usize>()
                .map_err(|error| format!("Cannot check card DMA alignment: {error}"))?;
            if mask >= buffer_alignment {
                return Err("The reader requires a direct I/O buffer alignment greater than the system page size".into());
            }
        }
        // Older kernels do not expose the mask; use a page-aligned buffer.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Cannot check card DMA alignment: {error}")),
    }

    Ok(MediaHandle {
        file,
        identity: selected.identity.clone(),
        block_size,
        buffer_alignment,
    })
}

impl Identity {
    #[cfg(test)]
    pub(super) fn fixture() -> Self {
        Self {
            name: "fixture-device".into(),
            dev: 0,
            sequence: 0,
        }
    }

    fn check(&self, file: &File) -> Result<(), String> {
        let metadata = file
            .metadata()
            .map_err(|error| format!("Cannot inspect card handle: {error}"))?;
        if !metadata.file_type().is_block_device() || metadata.rdev() != self.dev {
            return Err(
                "The opened device differs from the selected card. Refresh and select it again"
                    .into(),
            );
        }
        const BLKGETDISKSEQ: rustix::ioctl::Opcode = opcode::read::<u64>(0x12, 128);
        // SAFETY: BLKGETDISKSEQ writes a u64 to the supplied pointer.
        let sequence = unsafe { ioctl(file, Getter::<BLKGETDISKSEQ, u64>::new()) }
            .map_err(|error| format!("Cannot verify the card's Linux disk sequence: {error}"))?;
        let sysfs_sequence =
            fs::read_to_string(Path::new("/sys/block").join(&self.name).join("diskseq"))
                .ok()
                .and_then(|value| value.trim().parse::<u64>().ok());
        if sequence != self.sequence || sysfs_sequence != Some(sequence) {
            return Err("The card was removed or replaced. Refresh and select it again".into());
        }
        Ok(())
    }
}

impl MediaHandle {
    pub(in crate::flash) fn file_mut(&mut self) -> &mut File {
        &mut self.file
    }

    pub(in crate::flash) fn block_size(&self) -> usize {
        self.block_size
    }

    pub(in crate::flash) fn buffer_alignment(&self) -> usize {
        self.buffer_alignment
    }

    pub(in crate::flash) fn check_current(&self) -> Result<(), String> {
        self.identity.check(&self.file)
    }

    pub(in crate::flash) fn prepare_verification(&mut self) -> Result<(), String> {
        self.flush_partial()
    }

    pub(in crate::flash) fn flush_partial(&self) -> Result<(), String> {
        self.check_current()?;
        self.file
            .sync_all()
            .map_err(|error| format!("Cannot flush the card: {error}"))
    }

    pub(in crate::flash) fn finish(self) -> Result<(), String> {
        self.flush_partial()?;
        // The exclusive descriptor keeps the card unmounted until it is flushed.
        // Linux has no universal eject command for every supported card reader.
        drop(self);
        Ok(())
    }
}
