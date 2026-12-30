use super::SECTOR;
use anyhow::{Context, Result, ensure};
use flate2::Crc;
use std::ops::Range;

const SECTOR_BYTES: u64 = SECTOR as u64;

struct Header {
    current: u64,
    alternate: u64,
    first_usable: u64,
    last_usable: u64,
    disk_guid: [u8; 16],
    entries_start: u64,
    entry_count: u32,
    entry_size: u32,
    entries_crc: u32,
}

impl Header {
    fn parse(sector: &[u8]) -> Result<Self> {
        let u32_at = |offset| u32::from_le_bytes(sector[offset..offset + 4].try_into().unwrap());
        let u64_at = |offset| u64::from_le_bytes(sector[offset..offset + 8].try_into().unwrap());
        let header_size = u32_at(12) as usize;
        ensure!(
            &sector[..8] == b"EFI PART"
                && u32_at(8) == 0x0001_0000
                && (92..=SECTOR).contains(&header_size)
                && u32_at(20) == 0,
            "Invalid GPT signature, revision, or header size"
        );
        let mut checksum = Crc::new();
        checksum.update(&sector[..16]);
        checksum.update(&[0; 4]);
        checksum.update(&sector[20..header_size]);
        ensure!(checksum.sum() == u32_at(16), "Invalid GPT header checksum");
        let header = Self {
            current: u64_at(24),
            alternate: u64_at(32),
            first_usable: u64_at(40),
            last_usable: u64_at(48),
            disk_guid: sector[56..72].try_into().unwrap(),
            entries_start: u64_at(72),
            entry_count: u32_at(80),
            entry_size: u32_at(84),
            entries_crc: u32_at(88),
        };
        ensure!(
            header.entry_count > 0
                && header.entry_size >= 128
                && header.entry_size.is_power_of_two(),
            "Invalid GPT partition entry count or size"
        );
        Ok(header)
    }

    fn entries_size(&self) -> u64 {
        u64::from(self.entry_count) * u64::from(self.entry_size)
    }

    fn entries_end(&self) -> Option<u64> {
        self.entries_start
            .checked_add(self.entries_size().div_ceil(SECTOR_BYTES))
    }
}

/// Inspect GPT metadata during the sequential WIC scan, including compressed exports.
pub(super) struct Gpt {
    primary: Header,
    image_size: u64,
    entries_crc: Crc,
    backup_sector: [u8; SECTOR],
}

impl Gpt {
    pub(super) fn new(sector: &[u8]) -> Result<Self> {
        let primary =
            Header::parse(sector).context("The WIC image has an invalid primary GPT header")?;
        ensure!(
            primary.current == 1
                && primary.entries_start > primary.current
                && primary
                    .entries_end()
                    .is_some_and(|end| end <= primary.first_usable)
                && primary.first_usable >= 34
                && primary.first_usable <= primary.last_usable
                && primary.last_usable < primary.alternate,
            "The WIC image has inconsistent primary GPT sector locations"
        );
        let image_size = primary
            .alternate
            .checked_add(1)
            .and_then(|sectors| sectors.checked_mul(SECTOR_BYTES))
            .context("The WIC image declares an invalid GPT disk size")?;
        Ok(Self {
            primary,
            image_size,
            entries_crc: Crc::new(),
            backup_sector: [0; SECTOR],
        })
    }

    pub(super) fn image_size(&self) -> u64 {
        self.image_size
    }

    pub(super) fn observe(&mut self, offset: u64, bytes: &[u8]) {
        let entries_start = self.primary.entries_start * SECTOR_BYTES;
        let entries_end = entries_start + self.primary.entries_size();
        let end = offset + bytes.len() as u64;
        let table = entries_start.max(offset)..entries_end.min(end);
        if !table.is_empty() {
            self.entries_crc.update(chunk(bytes, offset, &table));
        }
        let backup_start = self.image_size - SECTOR_BYTES;
        let backup = backup_start.max(offset)..self.image_size.min(end);
        if !backup.is_empty() {
            let start = (backup.start - backup_start) as usize;
            let data = chunk(bytes, offset, &backup);
            self.backup_sector[start..start + data.len()].copy_from_slice(data);
        }
    }

    pub(super) fn validate(self, size: u64) -> Result<()> {
        ensure!(
            size == self.image_size,
            "The GPT disk size does not match the WIC image size"
        );
        ensure!(
            self.entries_crc.sum() == self.primary.entries_crc,
            "The WIC image has a corrupt GPT partition entry array"
        );
        let backup = Header::parse(&self.backup_sector)
            .context("The WIC image has an invalid backup GPT header")?;
        ensure!(
            backup.current == self.primary.alternate
                && backup.alternate == self.primary.current
                && backup.first_usable == self.primary.first_usable
                && backup.last_usable == self.primary.last_usable
                && backup.disk_guid == self.primary.disk_guid
                && backup.entry_count == self.primary.entry_count
                && backup.entry_size == self.primary.entry_size
                && backup.entries_crc == self.primary.entries_crc
                && backup.entries_start > backup.last_usable
                && backup
                    .entries_end()
                    .is_some_and(|end| end <= backup.current),
            "The WIC image has inconsistent primary and backup GPT metadata"
        );
        Ok(())
    }
}

fn chunk<'a>(bytes: &'a [u8], offset: u64, range: &Range<u64>) -> &'a [u8] {
    &bytes[(range.start - offset) as usize..(range.end - offset) as usize]
}
