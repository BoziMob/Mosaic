use super::{FlashCancellation, SECTOR, gpt::Gpt};
use crate::{Profile, build};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::{BufReader, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Raw,
    Gzip,
    Bzip2,
    Zstd,
}

impl Format {
    fn from_name(name: &str) -> Option<Self> {
        if name.ends_with(".wic") {
            Some(Self::Raw)
        } else if name.ends_with(".wic.gz") {
            Some(Self::Gzip)
        } else if name.ends_with(".wic.bz2") {
            Some(Self::Bzip2)
        } else if name.ends_with(".wic.zst") {
            Some(Self::Zstd)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileIdentity {
    length: u64,
    modified: SystemTime,
    #[cfg(unix)]
    unix: (u64, u64, i64, i64),
}

impl FileIdentity {
    fn read(metadata: Metadata) -> Result<Self> {
        ensure!(
            metadata.is_file() && metadata.len() > 0,
            "Expected a nonempty regular image file"
        );
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            unix: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
        })
    }
}

/// A disk image in the current hardware target's project export directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashImage {
    root: PathBuf,
    path: PathBuf,
    format: Format,
    identity: FileIdentity,
}

impl FlashImage {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn reader(&self) -> Result<ImageReader> {
        let file = open_export(&self.root, &self.path)
            .with_context(|| format!("Opening exported image {}", self.path.display()))?;
        self.check_identity(&file)?;
        let file = BufReader::new(file);
        let compressed = match self.format {
            Format::Raw => return Ok(ImageReader::Raw(file)),
            Format::Gzip => ImageReader::Gzip(flate2::bufread::MultiGzDecoder::new(file)),
            Format::Bzip2 => ImageReader::Bzip2(bzip2::bufread::MultiBzDecoder::new(file)),
            Format::Zstd => ImageReader::Zstd(zstd::stream::read::Decoder::with_buffer(file)?),
        };
        Ok(compressed)
    }

    pub(super) fn check_identity(&self, file: &File) -> Result<()> {
        ensure!(
            FileIdentity::read(file.metadata()?)? == self.identity,
            "The exported image changed. Refresh images and select it again"
        );
        Ok(())
    }

    pub(super) fn inspect(&self, capacity: u64, cancel: &FlashCancellation) -> Result<ImageData> {
        if self.format == Format::Raw {
            fits(self.identity.length, capacity)?;
        }
        cancel.check()?;
        let mut reader = self.reader()?;
        let mut header = [0; 2 * SECTOR];
        reader
            .read_exact(&mut header)
            .context("Reading WIC partition table")?;
        let (minimum_sectors, has_gpt) = mbr_geometry(&header[..SECTOR])?;
        let mut gpt = has_gpt.then(|| Gpt::new(&header[SECTOR..])).transpose()?;
        if let Some(gpt) = &gpt {
            fits(gpt.image_size(), capacity)?;
        }
        let mut digest = Sha256::new();
        digest.update(header);
        let mut size = header.len() as u64;
        let mut buffer = vec![0; super::CHUNK_SIZE];
        loop {
            cancel.check()?;
            let count = reader
                .read(&mut buffer)
                .context("Reading exported WIC image")?;
            if count == 0 {
                break;
            }
            let offset = size;
            size += count as u64;
            fits(size, capacity)?;
            if let Some(gpt) = &mut gpt {
                gpt.observe(offset, &buffer[..count]);
            }
            digest.update(&buffer[..count]);
        }
        self.check_identity(reader.file())?;
        fits(size, capacity)?;
        ensure!(
            size.is_multiple_of(SECTOR as u64) && size / SECTOR as u64 >= minimum_sectors,
            "The WIC image is truncated or does not contain complete sectors"
        );
        if let Some(gpt) = gpt {
            gpt.validate(size)?;
        }
        Ok(ImageData {
            size,
            digest: digest.finalize().into(),
        })
    }
}

/// List WIC exports for a single target, variant and build profile.
pub fn list_flash_images(
    root: &Path,
    target: &str,
    profile: Profile,
    variant: Option<&str>,
) -> Result<Vec<FlashImage>> {
    ensure!(
        target != "qemu",
        "Select a hardware target to flash an SD card"
    );
    let valid = |name: &str| {
        name.as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            && name.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
            })
    };
    ensure!(
        valid(target) && variant.is_none_or(valid),
        "Invalid image target or variant name"
    );
    let profile = build::profile_name(profile);
    let directory = build::artifact_directory(root, variant, target, profile);
    let missing = || {
        let scope = variant.map_or_else(
            || "base project".to_owned(),
            |name| format!("variant {name}"),
        );
        format!(
            "No local WIC image for {target}, {profile} profile, {scope}. Build this image or download its artifacts from Build History. Expected exports in {}",
            directory.display(),
        )
    };
    let mut current = root.to_owned();
    for component in directory.strip_prefix(root)?.components() {
        current.push(component.as_os_str());
        let metadata = fs::symlink_metadata(&current).with_context(missing)?;
        ensure!(
            metadata.is_dir(),
            "Expected a regular export directory at {}",
            current.display()
        );
    }
    let prefix = format!("mosaic-image-{profile}-");
    let mut images = Vec::new();
    for entry in fs::read_dir(&directory).with_context(missing)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(format) = name
            .to_str()
            .filter(|name| name.starts_with(&prefix))
            .and_then(Format::from_name)
        else {
            continue;
        };
        let path = entry.path();
        let Ok(identity) = fs::symlink_metadata(&path)
            .map_err(anyhow::Error::from)
            .and_then(FileIdentity::read)
        else {
            continue;
        };
        images.push(FlashImage {
            root: root.to_owned(),
            path,
            format,
            identity,
        });
    }
    ensure!(!images.is_empty(), "{}", missing());
    images.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(images)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn open_export(root: &Path, path: &Path) -> Result<File> {
    use rustix::fs::{self, AtFlags, FileType, Mode, OFlags};
    use std::path::Component;
    let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut directory = fs::open(root, dir_flags, Mode::empty())?;
    for component in path
        .parent()
        .context("Missing export directory")?
        .strip_prefix(root)?
        .components()
    {
        let Component::Normal(name) = component else {
            bail!("Invalid export directory");
        };
        directory = fs::openat(&directory, name, dir_flags, Mode::empty())?;
    }
    let name = path.file_name().context("Missing image filename")?;
    let stat = fs::statat(&directory, name, AtFlags::SYMLINK_NOFOLLOW)?;
    ensure!(
        FileType::from_raw_mode(stat.st_mode).is_file(),
        "Expected a regular image file"
    );
    let flags =
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY;
    let file = File::from(fs::openat(&directory, name, flags, Mode::empty())?);
    Ok(file)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn open_export(_root: &Path, _path: &Path) -> Result<File> {
    bail!("SD card flashing is available on macOS and Linux")
}

pub(super) enum ImageReader {
    Raw(BufReader<File>),
    Gzip(flate2::bufread::MultiGzDecoder<BufReader<File>>),
    Bzip2(bzip2::bufread::MultiBzDecoder<BufReader<File>>),
    Zstd(zstd::stream::read::Decoder<'static, BufReader<File>>),
}

impl ImageReader {
    pub(super) fn file(&self) -> &File {
        match self {
            Self::Raw(reader) => reader.get_ref(),
            Self::Gzip(reader) => reader.get_ref().get_ref(),
            Self::Bzip2(reader) => reader.get_ref().get_ref(),
            Self::Zstd(reader) => reader.get_ref().get_ref(),
        }
    }
}

impl Read for ImageReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Raw(reader) => reader.read(buffer),
            Self::Gzip(reader) => reader.read(buffer),
            Self::Bzip2(reader) => reader.read(buffer),
            Self::Zstd(reader) => reader.read(buffer),
        }
    }
}

#[derive(Debug)]
pub(super) struct ImageData {
    pub(super) size: u64,
    pub(super) digest: [u8; 32],
}

fn mbr_geometry(header: &[u8]) -> Result<(u64, bool)> {
    ensure!(
        header[510..512] == [0x55, 0xaa],
        "The image has no WIC partition table"
    );
    let mut minimum = 0;
    let mut has_gpt = false;
    for partition in header[446..510]
        .as_chunks::<16>()
        .0
        .iter()
        .filter(|entry| entry[4] != 0)
    {
        let start = u32::from_le_bytes(partition[8..12].try_into().unwrap());
        let length = u32::from_le_bytes(partition[12..16].try_into().unwrap());
        ensure!(
            start != 0 && length != 0,
            "The WIC partition table has an invalid partition"
        );
        if partition[4] == 0xee {
            ensure!(
                start == 1 && !has_gpt,
                "The WIC image has an invalid protective MBR"
            );
            has_gpt = true;
        }
        minimum = minimum.max(u64::from(start) + u64::from(length));
    }
    ensure!(minimum > 0, "The WIC image has no partitions");
    Ok((minimum, has_gpt))
}

fn fits(size: u64, capacity: u64) -> Result<()> {
    ensure!(
        size <= capacity,
        "The image exceeds the selected device capacity of {capacity} bytes"
    );
    Ok(())
}
