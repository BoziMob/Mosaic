use super::*;
use crate::Profile;
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

const TARGET: &str = "stm32mp135f-dk";
const RAW: &str = "mosaic-image-dev-stm32mp135f-dk.rootfs.wic";

fn export(root: &Path, variant: Option<&str>, target: &str, profile: Profile) -> PathBuf {
    let path = crate::build::artifact_directory(
        root,
        variant,
        target,
        crate::build::profile_name(profile),
    );
    fs::create_dir_all(&path).unwrap();
    path
}

fn wic() -> Vec<u8> {
    let mut image = vec![0xa5; 8 * 512];
    image[446..510].fill(0);
    image[450] = 0x83;
    image[454..458].copy_from_slice(&1_u32.to_le_bytes());
    image[458..462].copy_from_slice(&7_u32.to_le_bytes());
    image[510..512].copy_from_slice(&[0x55, 0xaa]);
    image
}

fn image_data(bytes: &[u8]) -> ImageData {
    ImageData {
        size: bytes.len() as u64,
        digest: Sha256::digest(bytes).into(),
    }
}

#[test]
fn selects_local_hardware_exports_for_one_variant_and_profile() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let selected = export(root, Some("demo"), TARGET, Profile::Dev);
    fs::write(selected.join(RAW), wic()).unwrap();
    for name in [
        "mosaic-image-dev-stm32mp135f-dk.rootfs.ext4",
        "mosaic-image-dev-stm32mp135f-dk.rootfs.wic.bmap",
        "mosaic-image-prod-stm32mp135f-dk.rootfs.wic",
    ] {
        fs::write(selected.join(name), wic()).unwrap();
    }
    fs::write(
        export(root, Some("demo"), TARGET, Profile::Prod).join("mosaic-image-prod-target.wic"),
        wic(),
    )
    .unwrap();
    fs::write(
        export(root, None, TARGET, Profile::Dev).join("mosaic-image-dev-other.wic"),
        wic(),
    )
    .unwrap();
    fs::write(
        export(root, Some("demo"), "qemu", Profile::Dev).join("mosaic-image-dev-qemu.wic"),
        wic(),
    )
    .unwrap();
    let images = list_flash_images(root, TARGET, Profile::Dev, Some("demo")).unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].path(), selected.join(RAW));
    assert!(list_flash_images(root, "qemu", Profile::Dev, Some("demo")).is_err());
    assert!(list_flash_images(root, "../qemu", Profile::Dev, Some("demo")).is_err());
    let missing = list_flash_images(root, TARGET, Profile::Dev, Some("other")).unwrap_err();
    assert!(
        missing
            .to_string()
            .contains("download its artifacts from Build History")
    );
}

#[test]
fn checks_all_exported_wic_formats_against_the_uncompressed_size() {
    let root = tempfile::tempdir().unwrap();
    let directory = export(root.path(), None, TARGET, Profile::Dev);
    let bytes = wic();
    fs::write(directory.join(RAW), &bytes).unwrap();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(&bytes).unwrap();
    fs::write(directory.join(format!("{RAW}.gz")), gzip.finish().unwrap()).unwrap();
    let mut bzip2 = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    bzip2.write_all(&bytes).unwrap();
    fs::write(
        directory.join(format!("{RAW}.bz2")),
        bzip2.finish().unwrap(),
    )
    .unwrap();
    let zstd = zstd::stream::encode_all(&bytes[..], 0).unwrap();
    fs::write(directory.join(format!("{RAW}.zst")), zstd).unwrap();
    let images = list_flash_images(root.path(), TARGET, Profile::Dev, None).unwrap();
    assert_eq!(images.len(), 4);
    let expected = image_data(&bytes);
    for image in images {
        let token = FlashCancellation::default();
        let inspected = image.inspect(expected.size, &token).unwrap();
        assert_eq!(inspected.size, expected.size);
        assert_eq!(inspected.digest, expected.digest);
        let error = image.inspect(expected.size - 1, &token).unwrap_err();
        assert!(error.to_string().contains("selected device capacity"));
    }
}

#[test]
fn rejects_corrupt_truncated_and_changed_exports() {
    let root = tempfile::tempdir().unwrap();
    let directory = export(root.path(), None, TARGET, Profile::Dev);
    let path = directory.join(RAW);
    let token = FlashCancellation::default();
    fs::write(&path, [0; 8 * 512]).unwrap();
    let [image] = list_flash_images(root.path(), TARGET, Profile::Dev, None)
        .unwrap()
        .try_into()
        .unwrap();
    let error = image.inspect(u64::MAX, &token).unwrap_err();
    assert!(error.to_string().contains("no WIC partition table"));

    fs::write(&path, &wic()[..7 * 512]).unwrap();
    let changed = image.inspect(u64::MAX, &token).unwrap_err();
    assert!(changed.to_string().contains("exported image changed"));
    let [image] = list_flash_images(root.path(), TARGET, Profile::Dev, None)
        .unwrap()
        .try_into()
        .unwrap();
    let error = image.inspect(u64::MAX, &token).unwrap_err();
    assert!(error.to_string().contains("truncated"));

    fs::remove_file(&path).unwrap();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(&wic()).unwrap();
    let mut bytes = gzip.finish().unwrap();
    let index = bytes.len() - 1;
    bytes[index] ^= 0xff;
    fs::write(path.with_extension("wic.gz"), bytes).unwrap();
    let [image] = list_flash_images(root.path(), TARGET, Profile::Dev, None)
        .unwrap()
        .try_into()
        .unwrap();
    assert!(image.inspect(u64::MAX, &token).is_err());
}

#[test]
fn recognizes_gpt_wic_images() {
    let root = tempfile::tempdir().unwrap();
    let path = export(root.path(), None, TARGET, Profile::Dev).join(format!("{RAW}.gz"));
    let token = FlashCancellation::default();
    let bytes = gpt_wic();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(&bytes).unwrap();
    fs::write(&path, gzip.finish().unwrap()).unwrap();

    let [image] = list_flash_images(root.path(), TARGET, Profile::Dev, None)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(
        image.inspect(u64::MAX, &token).unwrap().size,
        bytes.len() as u64
    );
}

const BACKUP_GPT: usize = 127 * SECTOR;

fn gpt_wic() -> Vec<u8> {
    let mut image = vec![0; BACKUP_GPT + SECTOR];
    image[450] = 0xee;
    image[454..458].copy_from_slice(&1_u32.to_le_bytes());
    image[458..462].copy_from_slice(&127_u32.to_le_bytes());
    image[510..512].copy_from_slice(&[0x55, 0xaa]);
    let mut entries = [0_u8; 128 * 128];
    entries[..16].copy_from_slice(&[0xaf; 16]);
    entries[16..32].copy_from_slice(&[0xaa; 16]);
    entries[32..40].copy_from_slice(&34_u64.to_le_bytes());
    entries[40..48].copy_from_slice(&94_u64.to_le_bytes());
    let mut checksum = flate2::Crc::new();
    checksum.update(&entries);
    for (current, alternate, entries_lba) in [(1_u64, 127_u64, 2_u64), (127, 1, 95)] {
        let start = entries_lba as usize * SECTOR;
        image[start..start + entries.len()].copy_from_slice(&entries);
        let start = current as usize * SECTOR;
        let header = &mut image[start..start + SECTOR];
        header[..8].copy_from_slice(b"EFI PART");
        header[8..12].copy_from_slice(&0x0001_0000_u32.to_le_bytes());
        header[12..16].copy_from_slice(&92_u32.to_le_bytes());
        header[24..32].copy_from_slice(&current.to_le_bytes());
        header[32..40].copy_from_slice(&alternate.to_le_bytes());
        header[40..48].copy_from_slice(&34_u64.to_le_bytes());
        header[48..56].copy_from_slice(&94_u64.to_le_bytes());
        header[56..72].copy_from_slice(&[0x55; 16]);
        header[72..80].copy_from_slice(&entries_lba.to_le_bytes());
        header[80..84].copy_from_slice(&128_u32.to_le_bytes());
        header[84..88].copy_from_slice(&128_u32.to_le_bytes());
        header[88..92].copy_from_slice(&checksum.sum().to_le_bytes());
        seal_gpt_header(header);
    }
    image
}

fn seal_gpt_header(header: &mut [u8]) {
    header[16..20].fill(0);
    let mut checksum = flate2::Crc::new();
    checksum.update(&header[..92]);
    header[16..20].copy_from_slice(&checksum.sum().to_le_bytes());
}

#[test]
fn rejects_invalid_gpt_headers_and_partition_arrays() {
    let root = tempfile::tempdir().unwrap();
    let path = export(root.path(), None, TARGET, Profile::Dev).join(RAW);
    let token = FlashCancellation::default();
    let inspect_error = |bytes: &[u8]| {
        fs::write(&path, bytes).unwrap();
        let [image] = list_flash_images(root.path(), TARGET, Profile::Dev, None)
            .unwrap()
            .try_into()
            .unwrap();
        format!("{:#}", image.inspect(u64::MAX, &token).unwrap_err())
    };

    let mut bytes = gpt_wic();
    bytes[SECTOR + 12] = 1;
    assert!(inspect_error(&bytes).contains("invalid primary GPT header"));

    let mut bytes = gpt_wic();
    bytes[SECTOR + 16] ^= 1;
    assert!(inspect_error(&bytes).contains("Invalid GPT header checksum"));

    let mut bytes = gpt_wic();
    bytes[SECTOR + 72] = 4;
    seal_gpt_header(&mut bytes[SECTOR..2 * SECTOR]);
    assert!(inspect_error(&bytes).contains("inconsistent primary GPT sector locations"));

    let mut bytes = gpt_wic();
    bytes[2 * SECTOR] ^= 1;
    assert!(inspect_error(&bytes).contains("corrupt GPT partition entry array"));

    let mut bytes = gpt_wic();
    bytes[BACKUP_GPT] ^= 1;
    assert!(inspect_error(&bytes).contains("invalid backup GPT header"));

    let mut bytes = gpt_wic();
    bytes[BACKUP_GPT + 24] = 126;
    seal_gpt_header(&mut bytes[BACKUP_GPT..]);
    assert!(inspect_error(&bytes).contains("inconsistent primary and backup GPT metadata"));

    let mut bytes = gpt_wic();
    bytes.extend([0; SECTOR]);
    assert!(inspect_error(&bytes).contains("GPT disk size does not match"));
}

#[cfg(unix)]
#[test]
fn links_cannot_supply_an_exported_image() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let directory = export(root.path(), None, TARGET, Profile::Dev);
    let path = directory.join(RAW);
    fs::write(&path, wic()).unwrap();
    let [image] = list_flash_images(root.path(), TARGET, Profile::Dev, None)
        .unwrap()
        .try_into()
        .unwrap();
    fs::rename(&directory, outside.path().join("alias")).unwrap();
    symlink(outside.path().join("alias"), &directory).unwrap();
    assert!(
        image
            .inspect(u64::MAX, &FlashCancellation::default())
            .is_err()
    );
    assert!(list_flash_images(root.path(), TARGET, Profile::Dev, None).is_err());
}

#[test]
fn writes_verifies_and_detects_changed_media() {
    let bytes = wic();
    let data = image_data(&bytes);
    let mut source = Cursor::new(&bytes);
    let mut fixture = tempfile::tempfile().unwrap();
    let mut modified = false;
    let mut buffer = [0; 2048];
    let cancel = FlashCancellation::default();
    let mut progress = vec![];
    write_image(
        &mut source,
        &mut buffer,
        &data,
        &cancel,
        |chunk| {
            modified = true;
            fixture.write_all(chunk)?;
            Ok(())
        },
        |count| progress.push(count),
    )
    .unwrap();
    assert!(modified);
    assert_eq!(progress, [2048, 4096]);
    fixture.sync_all().unwrap();
    fixture.rewind().unwrap();
    verify_image(&mut fixture, &mut buffer, &data, &cancel, |_| {}).unwrap();
    fixture.rewind().unwrap();
    fixture.write_all(&[0]).unwrap();
    fixture.rewind().unwrap();
    let error = verify_image(&mut fixture, &mut buffer, &data, &cancel, |_| {}).unwrap_err();
    assert!(error.to_string().contains("verification failed"));
}

#[test]
fn interrupted_write_reports_when_the_medium_may_have_changed() {
    let bytes = wic();
    let data = image_data(&bytes);
    let mut buffer = [0; 2048];
    let mut target = Vec::new();
    let mut modified = false;
    let cancel = FlashCancellation::default();
    let error = write_image(
        &mut Cursor::new(&bytes),
        &mut buffer,
        &data,
        &cancel,
        |chunk| {
            modified = true;
            target.extend_from_slice(chunk);
            Ok(())
        },
        |_| cancel.cancel(),
    )
    .unwrap_err();
    assert!(error.is::<Cancelled>());
    assert!(modified);
    assert_eq!(target, &bytes[..2048]);

    target.clear();
    modified = false;
    let error = write_image(
        &mut Cursor::new(&bytes),
        &mut buffer,
        &data,
        &cancel,
        |chunk| {
            modified = true;
            target.extend_from_slice(chunk);
            Ok(())
        },
        |_| {},
    )
    .unwrap_err();
    assert!(error.is::<Cancelled>());
    assert!(!modified);
    assert!(target.is_empty());
}

#[test]
fn transfers_aligned_chunks_even_when_the_decoder_returns_fragments() {
    struct Fragmented<R>(R);
    impl<R: Read> Read for Fragmented<R> {
        fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
            let count = output.len().min(73);
            self.0.read(&mut output[..count])
        }
    }

    let bytes = wic();
    let data = image_data(&bytes);
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(&bytes).unwrap();
    let compressed = gzip.finish().unwrap();
    let mut source = Fragmented(flate2::read::GzDecoder::new(compressed.as_slice()));
    let alignment = 4096;
    let chunk_size = 3 * SECTOR;
    let mut storage = vec![0; chunk_size + alignment - 1];
    let buffer = aligned_chunk(&mut storage, chunk_size, alignment);
    let mut written = Vec::new();
    let mut sizes = Vec::new();
    write_image(
        &mut source,
        buffer,
        &data,
        &FlashCancellation::default(),
        |chunk| {
            assert_eq!(chunk.as_ptr().addr() % alignment, 0);
            assert!(chunk.len().is_multiple_of(SECTOR));
            sizes.push(chunk.len());
            written.extend_from_slice(chunk);
            Ok(())
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(written, bytes);
    assert_eq!(sizes, [3 * SECTOR, 3 * SECTOR, 2 * SECTOR]);
}

#[test]
fn transfer_stops_when_the_media_check_or_verification_read_fails() {
    let bytes = wic();
    let data = image_data(&bytes);
    let mut storage = [0; 2 * SECTOR];
    let mut written = Vec::new();
    let cancel = FlashCancellation::default();
    let error = write_image(
        &mut Cursor::new(&bytes),
        &mut storage,
        &data,
        &cancel,
        |chunk| {
            ensure!(written.is_empty(), "The selected SD card changed");
            written.extend_from_slice(chunk);
            Ok(())
        },
        |_| {},
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("The selected SD card changed"));
    assert_eq!(written, &bytes[..2 * SECTOR]);

    let mut short_read = Cursor::new(&bytes[..SECTOR]);
    let error = verify_image(&mut short_read, &mut storage, &data, &cancel, |_| {}).unwrap_err();
    assert!(error.to_string().contains("short verification read"));
}

#[test]
fn confirmation_binds_the_prepared_image_and_card() {
    let root = tempfile::tempdir().unwrap();
    let path = export(root.path(), None, TARGET, Profile::Dev).join(RAW);
    let bytes = wic();
    fs::write(&path, &bytes).unwrap();
    let [image] = list_flash_images(root.path(), TARGET, Profile::Dev, None)
        .unwrap()
        .try_into()
        .unwrap();
    let card = RemovableMedia::fixture(bytes.len() as u64);
    let cancel = FlashCancellation::default();
    let plan = prepare_flash(image.clone(), card.clone(), &cancel).unwrap();
    assert_eq!(plan.image(), &image);
    assert_eq!(plan.media(), &card);
    assert_eq!(plan.image_size(), bytes.len() as u64);
    let confirmed = plan.confirm();

    fs::write(&path, [0; 5]).unwrap();
    let failure = flash(confirmed, &cancel, |_| {}).unwrap_err();
    assert!(failure.message.contains("exported image changed"));
    assert!(!failure.media_may_be_modified);
}
