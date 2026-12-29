#[cfg(target_os = "linux")]
#[path = "media/linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "media/macos.rs"]
mod platform;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
compile_error!("Studio removable media access requires Linux or macOS");

use super::SECTOR;

/// A writable whole disk with a connection-specific identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovableMedia {
    pub model: String,
    /// Capacity in bytes.
    pub capacity: u64,
    /// Device path for display. The private identity detects a reused path.
    pub identifier: String,
    identity: platform::Identity,
}

/// Enumerate compatible media. The disk is checked again when it is opened.
pub fn list_removable_media() -> Result<Vec<RemovableMedia>, String> {
    let mut media = platform::list()?;
    media.sort_by(|left, right| left.identifier.cmp(&right.identifier));
    Ok(media)
}

pub(super) use platform::MediaHandle;

impl RemovableMedia {
    pub(super) fn open(&self, image_size: u64) -> Result<MediaHandle, String> {
        platform::open(self, image_size)
    }

    #[cfg(test)]
    pub(super) fn fixture(capacity: u64) -> Self {
        Self {
            model: "Fixture card".into(),
            capacity,
            identifier: "fixture-device".into(),
            identity: platform::Identity::fixture(),
        }
    }
}

fn validate_geometry(image_size: u64, capacity: u64, block_size: u32) -> Result<usize, String> {
    if block_size != SECTOR as u32 {
        return Err(format!(
            "The card has {block_size}-byte logical sectors. WIC images require {SECTOR}-byte logical sectors"
        ));
    }
    if image_size == 0 || !image_size.is_multiple_of(u64::from(block_size)) {
        return Err(format!(
            "The image size must be a positive multiple of the device block size ({block_size} bytes)"
        ));
    }
    if image_size > capacity {
        return Err(format!(
            "The image is {image_size} bytes and the card only holds {capacity} bytes"
        ));
    }
    Ok(block_size as usize)
}

#[cfg(test)]
mod tests {
    use super::validate_geometry;

    #[test]
    fn checks_image_capacity_and_device_alignment() {
        assert_eq!(validate_geometry(4096, 4096, 512).unwrap(), 512);
        assert!(validate_geometry(4096, 2048, 512).is_err());
        assert!(validate_geometry(4096, 8192, 4096).is_err());
        assert!(validate_geometry(4095, 8192, 512).is_err());
        assert!(validate_geometry(0, 4096, 512).is_err());
        assert!(validate_geometry(4096, 4096, 0).is_err());
    }
}
