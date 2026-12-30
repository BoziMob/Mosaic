//! Select, confirm, write and verify local SD card images.

mod gpt;
mod image;
mod media;

use anyhow::{Context, Result, ensure};
use image::ImageData;
use sha2::{Digest, Sha256};
use std::{
    fmt,
    io::{Read, Seek, SeekFrom, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub use image::{FlashImage, list_flash_images};
pub use media::{RemovableMedia, list_removable_media};

const CHUNK_SIZE: usize = 1024 * 1024;
const SECTOR: usize = 512;

/// A cooperative cancellation token for preflight and flashing.
#[derive(Debug, Clone, Default)]
pub struct FlashCancellation(Arc<AtomicBool>);

#[derive(Debug)]
struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SD card flashing cancelled")
    }
}

impl std::error::Error for Cancelled {}

impl FlashCancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            return Err(Cancelled.into());
        }
        Ok(())
    }
}

/// An inspected image and the selected removable medium, before confirmation.
pub struct FlashPlan {
    image: FlashImage,
    media: RemovableMedia,
    data: ImageData,
}

impl FlashPlan {
    pub fn image(&self) -> &FlashImage {
        &self.image
    }

    pub fn media(&self) -> &RemovableMedia {
        &self.media
    }

    pub fn image_size(&self) -> u64 {
        self.data.size
    }

    /// Consume this plan following explicit user approval of its image and disk.
    pub fn confirm(self) -> ConfirmedFlash {
        ConfirmedFlash(self)
    }
}

/// A one-use confirmation for the exact image and disk captured by a plan.
pub struct ConfirmedFlash(FlashPlan);

/// Inspect and size the image without opening the device. Run on a worker.
pub fn prepare_flash(
    image: FlashImage,
    media: RemovableMedia,
    cancel: &FlashCancellation,
) -> Result<FlashPlan> {
    let data = image.inspect(media.capacity, cancel)?;
    Ok(FlashPlan { image, media, data })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashPhase {
    Preparing,
    Writing,
    Flushing,
    Verifying,
    Ejecting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlashProgress {
    pub phase: FlashPhase,
    pub processed: u64,
    pub total: u64,
}

#[derive(Debug)]
pub struct FlashFailure {
    pub message: String,
    pub cancelled: bool,
    pub media_may_be_modified: bool,
}

impl fmt::Display for FlashFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for FlashFailure {}

/// Revalidate and open the selected disk, write and verify the image, then release it.
/// Call on a blocking worker. Cancellation is checked between device operations.
pub fn flash(
    confirmed: ConfirmedFlash,
    cancel: &FlashCancellation,
    mut progress: impl FnMut(FlashProgress),
) -> std::result::Result<(), FlashFailure> {
    let FlashPlan { image, media, data } = confirmed.0;
    let mut modified = false;
    let mut report = |phase, processed| {
        progress(FlashProgress {
            phase,
            processed,
            total: data.size,
        })
    };
    let result = (|| -> Result<()> {
        report(FlashPhase::Preparing, 0);
        cancel.check()?;
        let mut reader = image.reader()?;
        cancel.check()?;
        let mut device = media.open(data.size).map_err(anyhow::Error::msg)?;
        let block_size = device.block_size();
        let alignment = device.buffer_alignment();
        ensure!(
            block_size != 0 && alignment != 0 && data.size.is_multiple_of(block_size as u64),
            "The image size is incompatible with the device sector size"
        );
        let chunk_size = (CHUNK_SIZE / block_size).max(1) * block_size;
        let mut storage = vec![0; chunk_size + alignment - 1];
        let buffer = aligned_chunk(&mut storage, chunk_size, alignment);
        let result = (|| -> Result<()> {
            cancel.check()?;
            image.check_identity(reader.file())?;
            report(FlashPhase::Writing, 0);
            write_image(
                &mut reader,
                buffer,
                &data,
                cancel,
                |chunk| {
                    device.check_current().map_err(anyhow::Error::msg)?;
                    modified = true;
                    let written = device.file_mut().write(chunk)?;
                    ensure!(written == chunk.len(), "The SD card returned a short write");
                    Ok(())
                },
                |processed| report(FlashPhase::Writing, processed),
            )?;
            image.check_identity(reader.file())?;
            cancel.check()?;
            report(FlashPhase::Flushing, data.size);
            device.prepare_verification().map_err(anyhow::Error::msg)?;
            device
                .file_mut()
                .seek(SeekFrom::Start(0))
                .context("Rewinding SD card for verification")?;
            report(FlashPhase::Verifying, 0);
            verify_image(device.file_mut(), buffer, &data, cancel, |processed| {
                report(FlashPhase::Verifying, processed)
            })?;
            cancel.check()?;
            Ok(())
        })();
        if let Err(error) = result {
            if modified && let Err(flush) = device.flush_partial() {
                return Err(error.context(format!(
                    "Flushing SD card after interruption failed: {flush}"
                )));
            }
            return Err(error);
        }
        report(FlashPhase::Ejecting, data.size);
        device.finish().map_err(anyhow::Error::msg)?;
        Ok(())
    })();
    result.map_err(|error| FlashFailure {
        message: format!("{error:#}"),
        cancelled: error.is::<Cancelled>(),
        media_may_be_modified: modified,
    })
}

fn aligned_chunk(storage: &mut [u8], size: usize, alignment: usize) -> &mut [u8] {
    let offset = (alignment - storage.as_ptr().addr() % alignment) % alignment;
    &mut storage[offset..offset + size]
}

fn write_image(
    image: &mut impl Read,
    buffer: &mut [u8],
    data: &ImageData,
    cancel: &FlashCancellation,
    mut write: impl FnMut(&[u8]) -> Result<()>,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let mut digest = Sha256::new();
    let mut written = 0;
    while written < data.size {
        cancel.check()?;
        let count = (data.size - written).min(buffer.len() as u64) as usize;
        let chunk = &mut buffer[..count];
        image
            .read_exact(chunk)
            .context("Reading exported WIC image")?;
        cancel.check()?;
        write(chunk).with_context(|| format!("Writing SD card at byte {written}"))?;
        digest.update(chunk);
        written += count as u64;
        progress(written);
    }
    cancel.check()?;
    let mut extra = [0];
    let ended = image
        .read(&mut extra)
        .context("Checking the end of the WIC image")?
        == 0;
    ensure!(
        ended && <[u8; 32]>::from(digest.finalize()) == data.digest,
        "The exported image changed during flashing"
    );
    Ok(())
}

fn verify_image(
    device: &mut impl Read,
    buffer: &mut [u8],
    data: &ImageData,
    cancel: &FlashCancellation,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let mut digest = Sha256::new();
    let mut checked = 0;
    while checked < data.size {
        cancel.check()?;
        let count = (data.size - checked).min(buffer.len() as u64) as usize;
        let chunk = &mut buffer[..count];
        let read = device
            .read(chunk)
            .with_context(|| format!("Reading SD card for verification at byte {checked}"))?;
        ensure!(
            read == count,
            "The SD card returned a short verification read at byte {checked}"
        );
        digest.update(chunk);
        checked += count as u64;
        progress(checked);
    }
    ensure!(
        <[u8; 32]>::from(digest.finalize()) == data.digest,
        "SD card verification failed. The written bytes differ from the selected image"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
