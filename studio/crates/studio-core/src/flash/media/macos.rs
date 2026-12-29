#[path = "macos/arbitration.rs"]
mod arbitration;

#[cfg(test)]
#[path = "macos/tests.rs"]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Cursor};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::process::Command;
use std::ptr;

use plist::{Dictionary, Value};
use rustix::ioctl::{Getter, NoArg, ioctl, opcode};

use super::{RemovableMedia, SECTOR, validate_geometry};
use arbitration::{Claim, MediaService};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::flash) struct Identity {
    name: String,
    registry_id: u64,
    device_number: u64,
    node_inode: u64,
}

#[derive(Default)]
struct Topology {
    whole: BTreeSet<String>,
    apfs_backing: BTreeMap<String, BTreeSet<String>>,
}

impl Topology {
    fn from_listing(listing: &Dictionary) -> Result<Self, String> {
        let mut result = Self::default();
        let entries = listing
            .get("AllDisksAndPartitions")
            .and_then(Value::as_array)
            .ok_or_else(|| "diskutil did not return its disk topology".to_owned())?;
        for entry in entries {
            let disk = entry.as_dictionary().ok_or("Invalid diskutil disk entry")?;
            let name = disk_identifier(disk).ok_or("Missing diskutil disk identifier")?;
            if whole_disk_name(name) != Some(name) || !result.whole.insert(name.to_owned()) {
                return Err("Invalid diskutil whole disk identifier".into());
            }
            if let Some(stores) = disk.get("APFSPhysicalStores") {
                let stores = stores
                    .as_array()
                    .ok_or("Invalid APFS backing device list")?;
                let mut backing = BTreeSet::new();
                for store in stores {
                    let store = store.as_dictionary().ok_or("Invalid APFS backing device")?;
                    let name = disk_identifier(store)
                        .or_else(|| store.get("APFSPhysicalStore").and_then(Value::as_string))
                        .and_then(whole_disk_name)
                        .ok_or("Missing APFS backing disk identifier")?;
                    backing.insert(name.to_owned());
                }
                if backing.is_empty() {
                    return Err("No physical backing disks were found for an APFS container".into());
                }
                result.apfs_backing.insert(name.to_owned(), backing);
            }
        }
        Ok(result)
    }

    fn system_disks(&self, mounts: &[Mount]) -> Result<BTreeSet<String>, String> {
        let mut protected = BTreeSet::new();
        let mut root_found = false;
        for mount in mounts.iter().filter(|mount| mount.is_system()) {
            root_found |= mount.target == "/";
            let whole = mount
                .whole_disk()
                .ok_or("Cannot identify a macOS system disk")?;
            if mount.filesystem == "apfs" {
                protected.extend(
                    self.apfs_backing
                        .get(whole)
                        .ok_or(
                            "Cannot identify the physical disks behind a macOS system APFS volume",
                        )?
                        .iter()
                        .cloned(),
                );
            } else if self.whole.contains(whole) {
                protected.insert(whole.to_owned());
            } else {
                return Err("A macOS system disk is missing from the disk topology".into());
            }
        }
        if !root_found {
            return Err("Cannot identify the macOS startup volume".into());
        }
        Ok(protected)
    }

    fn aliases_for(&self, disk: &str) -> BTreeSet<String> {
        let mut aliases = BTreeSet::from([disk.to_owned()]);
        aliases.extend(self.apfs_backing.iter().filter_map(|(container, backing)| {
            backing.contains(disk).then_some(container.clone())
        }));
        aliases
    }
}

fn whole_disk_name(name: &str) -> Option<&str> {
    let suffix = name.strip_prefix("disk")?;
    let mut components = suffix.split('s');
    let unit = components.next()?;
    if unit.is_empty() || !unit.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if !components.all(|component| {
        !component.is_empty() && component.bytes().all(|byte| byte.is_ascii_digit())
    }) {
        return None;
    }
    Some(&name[..4 + unit.len()])
}

fn disk_identifier(info: &Dictionary) -> Option<&str> {
    info.get("DeviceIdentifier").and_then(Value::as_string)
}

fn diskutil(args: &[&str]) -> Result<Dictionary, String> {
    let output = Command::new("/usr/sbin/diskutil")
        .args(args)
        .output()
        .map_err(|error| format!("Cannot run macOS diskutil: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "macOS diskutil failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    plist::from_reader(Cursor::new(output.stdout))
        .map_err(|error| format!("Cannot parse macOS disk information: {error}"))
}

fn topology() -> Result<Topology, String> {
    Topology::from_listing(&diskutil(&["list", "-plist"])?)
}

fn disk_details(name: &str, info: &Dictionary) -> Option<(String, u64)> {
    let flag = |key| info.get(key).and_then(Value::as_boolean);
    let protocol = info.get("BusProtocol")?.as_string()?;
    let allowed_bus = match protocol {
        "USB" => flag("Internal") == Some(false),
        "Secure Digital" | "SDIO" => flag("Internal").is_some(),
        _ => false,
    };
    if !allowed_bus
        || disk_identifier(info)? != name
        || flag("WholeDisk") != Some(true)
        || flag("RemovableMedia") != Some(true)
        || flag("WritableMedia") != Some(true)
        || info.get("VirtualOrPhysical")?.as_string()? != "Physical"
        || info.get("DeviceBlockSize")?.as_unsigned_integer()? != SECTOR as u64
        || flag("OSInternalMedia") == Some(true)
        || flag("SystemImage") == Some(true)
    {
        return None;
    }
    let capacity = info.get("TotalSize")?.as_unsigned_integer()?;
    if capacity == 0 {
        return None;
    }
    let model = info
        .get("MediaName")
        .and_then(Value::as_string)
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .unwrap_or("Removable media")
        .to_owned();
    Some((model, capacity))
}

pub(super) fn list() -> Result<Vec<RemovableMedia>, String> {
    let topology = topology()?;
    let protected = topology.system_disks(&mounts()?)?;
    Ok(topology
        .whole
        .difference(&protected)
        .filter(|name| !topology.apfs_backing.contains_key(*name))
        .filter_map(|name| inspect(name))
        .collect())
}

fn inspect(name: &str) -> Option<RemovableMedia> {
    if whole_disk_name(name) != Some(name) {
        return None;
    }
    let registry_id = MediaService::lookup(name)?.id()?;
    let (model, capacity) = disk_details(name, &diskutil(&["info", "-plist", name]).ok()?)?;
    let metadata = fs::symlink_metadata(raw_path(name)).ok()?;
    if !metadata.file_type().is_char_device() || MediaService::lookup(name)?.id()? != registry_id {
        return None;
    }
    Some(RemovableMedia {
        model,
        capacity,
        identifier: format!("/dev/{name}"),
        identity: Identity {
            name: name.into(),
            registry_id,
            device_number: metadata.rdev(),
            node_inode: metadata.ino(),
        },
    })
}

fn raw_path(name: &str) -> String {
    format!("/dev/r{name}")
}

struct Mount {
    source: String,
    target: String,
    filesystem: String,
}

impl Mount {
    fn is_system(&self) -> bool {
        self.target == "/"
            || self
                .target
                .strip_prefix("/System/Volumes/")
                .is_some_and(|name| !name.contains('/'))
    }

    fn whole_disk(&self) -> Option<&str> {
        whole_disk_name(self.source.strip_prefix("/dev/")?)
    }
}

fn mounts() -> Result<Vec<Mount>, String> {
    // SAFETY: getfsstat accepts a null buffer to count the mounts.
    let count = unsafe { libc::getfsstat(ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count < 0 {
        return Err(format!(
            "Cannot count macOS mounts: {}",
            io::Error::last_os_error()
        ));
    }
    // SAFETY: zero is a valid representation of every field of statfs.
    let mut table = vec![unsafe { std::mem::zeroed::<libc::statfs>() }; count as usize + 16];
    let storage_bytes = i32::try_from(std::mem::size_of_val(table.as_slice()))
        .map_err(|_| "The macOS mount table is too large")?;
    // SAFETY: table is writable storage covering storage_bytes bytes.
    let count = unsafe { libc::getfsstat(table.as_mut_ptr(), storage_bytes, libc::MNT_NOWAIT) };
    if count < 0 {
        return Err(format!(
            "Cannot read macOS mounts: {}",
            io::Error::last_os_error()
        ));
    }
    if count as usize >= table.len() {
        return Err("The macOS mount table changed while it was read. Refresh and retry".into());
    }
    Ok(table
        .iter()
        .take(count as usize)
        .map(|entry| {
            let field = |chars: &[libc::c_char]| {
                // SAFETY: the C arrays are initialized by getfsstat and bounded by the slice.
                let bytes =
                    unsafe { std::slice::from_raw_parts(chars.as_ptr().cast::<u8>(), chars.len()) };
                let bytes = CStr::from_bytes_until_nul(bytes).map_or(bytes, CStr::to_bytes);
                String::from_utf8_lossy(bytes).into_owned()
            };
            Mount {
                source: field(&entry.f_mntfromname),
                target: field(&entry.f_mntonname),
                filesystem: field(&entry.f_fstypename),
            }
        })
        .collect())
}

pub(in crate::flash) struct MediaHandle {
    // Drop the raw descriptor before releasing the arbitration claim.
    file: File,
    _claim: Claim,
    identity: Identity,
    block_size: usize,
}

pub(super) fn open(selected: &RemovableMedia, image_size: u64) -> Result<MediaHandle, String> {
    let name = &selected.identity.name;
    let topology = topology()?;
    let protected = topology.system_disks(&mounts()?)?;
    if !topology.whole.contains(name)
        || protected.contains(name)
        || inspect(name).as_ref() != Some(selected)
    {
        return Err(
            "The selected card changed or is unavailable. Refresh and select it again".into(),
        );
    }
    let raw_path = raw_path(name);
    let raw_name = CString::new(raw_path.as_bytes()).map_err(|_| "Invalid raw card path")?;
    // SAFETY: the path is NUL-terminated. Check effective permissions without
    // opening the device, which may still have mounted descendants.
    let allowed = unsafe {
        libc::faccessat(
            libc::AT_FDCWD,
            raw_name.as_ptr(),
            libc::R_OK | libc::W_OK,
            libc::AT_EACCESS | libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if allowed != 0 {
        return Err(raw_access_error(&raw_path, io::Error::last_os_error()));
    }
    let aliases = topology.aliases_for(name);
    let claim = Claim::unmount(&selected.identity, &aliases)?;
    if mounts()?.iter().any(|mount| {
        mount
            .whole_disk()
            .is_some_and(|disk| aliases.contains(disk))
    }) {
        return Err(
            "Volumes on the card are still mounted. Close apps using the card and try again".into(),
        );
    }
    selected.identity.check_current()?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_EXLOCK)
        .open(&raw_path)
        .map_err(|error| raw_access_error(&raw_path, error))?;
    selected.identity.check(&file)?;

    const BLOCK_SIZE: rustix::ioctl::Opcode = opcode::read::<u32>(b'd', 24);
    const BLOCK_COUNT: rustix::ioctl::Opcode = opcode::read::<u64>(b'd', 25);
    const WRITABLE: rustix::ioctl::Opcode = opcode::read::<u32>(b'd', 29);
    // SAFETY: these Darwin disk getters write their documented corresponding types.
    let (block_size, block_count, writable) = unsafe {
        (
            ioctl(&file, Getter::<BLOCK_SIZE, u32>::new()),
            ioctl(&file, Getter::<BLOCK_COUNT, u64>::new()),
            ioctl(&file, Getter::<WRITABLE, u32>::new()),
        )
    };
    let block_size = block_size.map_err(|error| format!("Cannot read card block size: {error}"))?;
    let block_count =
        block_count.map_err(|error| format!("Cannot read card block count: {error}"))?;
    let writable =
        writable.map_err(|error| format!("Cannot check card write protection: {error}"))?;
    if writable != 1 || block_count.checked_mul(u64::from(block_size)) != Some(selected.capacity) {
        return Err(
            "The card capacity or write protection changed. Refresh and select it again".into(),
        );
    }
    let block_size = validate_geometry(image_size, selected.capacity, block_size)?;
    selected.identity.check(&file)?;
    Ok(MediaHandle {
        file,
        _claim: claim,
        identity: selected.identity.clone(),
        block_size,
    })
}

fn raw_access_error(path: &str, error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => format!(
            "Cannot access {path} for writing. Ask your administrator for read and write access to this card's raw device ({error})"
        ),
        _ if error.raw_os_error() == Some(libc::EBUSY) => {
            format!("{path} is in use. Close applications using the card and try again")
        }
        _ => format!("Cannot access {path} for flashing: {error}"),
    }
}

impl Identity {
    #[cfg(test)]
    pub(super) fn fixture() -> Self {
        Self {
            name: "fixture-device".into(),
            registry_id: 0,
            device_number: 0,
            node_inode: 0,
        }
    }

    fn node_matches(&self, metadata: &Metadata) -> bool {
        metadata.file_type().is_char_device()
            && metadata.rdev() == self.device_number
            && metadata.ino() == self.node_inode
    }

    fn check_current(&self) -> Result<(), String> {
        let node = fs::symlink_metadata(raw_path(&self.name))
            .map_err(|error| format!("Cannot inspect the selected card: {error}"))?;
        if !self.node_matches(&node)
            || MediaService::lookup(&self.name).and_then(|service| service.id())
                != Some(self.registry_id)
        {
            return Err("The card was removed or replaced. Refresh and select it again".into());
        }
        Ok(())
    }

    fn check(&self, file: &File) -> Result<(), String> {
        let device = file
            .metadata()
            .map_err(|error| format!("Cannot inspect the opened card: {error}"))?;
        if !self.node_matches(&device) {
            return Err("The card was removed or replaced. Refresh and select it again".into());
        }
        self.check_current()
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
        self.block_size
    }

    pub(in crate::flash) fn check_current(&self) -> Result<(), String> {
        self.identity.check(&self.file)
    }

    pub(in crate::flash) fn prepare_verification(&mut self) -> Result<(), String> {
        self.flush_partial()
    }

    pub(in crate::flash) fn flush_partial(&self) -> Result<(), String> {
        self.check_current()?;
        const SYNCHRONIZE_CACHE: rustix::ioctl::Opcode = opcode::none(b'd', 22);
        // SAFETY: DKIOCSYNCHRONIZECACHE flushes this disk and has no pointer argument.
        unsafe { ioctl(&self.file, NoArg::<SYNCHRONIZE_CACHE>::new()) }
            .map_err(|error| format!("Cannot flush the card: {error}"))?;
        Ok(())
    }

    pub(in crate::flash) fn finish(self) -> Result<(), String> {
        self.flush_partial()?;
        const EJECT: rustix::ioctl::Opcode = opcode::none(b'd', 21);
        // SAFETY: DKIOCEJECT operates on this held disk descriptor and takes no argument.
        unsafe { ioctl(&self.file, NoArg::<EJECT>::new()) }
            .map_err(|error| format!("The image was verified and flushed, but macOS could not eject the card. Eject it in Finder or Disk Utility: {error}"))?;
        Ok(())
    }
}
