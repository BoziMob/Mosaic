use super::*;
use std::os::unix::fs::symlink;

fn add_disk(sys: &Path, bus_path: &str, name: &str, device: &str) -> PathBuf {
    let disk = sys.join("devices").join(bus_path).join(name);
    fs::create_dir_all(disk.join("device")).unwrap();
    fs::create_dir_all(disk.join("queue")).unwrap();
    fs::create_dir_all(disk.join("slaves")).unwrap();
    fs::create_dir_all(sys.join("block")).unwrap();
    fs::create_dir_all(sys.join("dev/block")).unwrap();
    symlink(&disk, sys.join("block").join(name)).unwrap();
    symlink(&disk, sys.join("dev/block").join(device)).unwrap();
    for (key, value) in [
        ("ro", "0"),
        ("dev", device),
        ("removable", "1"),
        ("size", "1024"),
        ("diskseq", "17"),
        ("device/model", "Fixture card reader"),
        ("queue/logical_block_size", "512"),
    ] {
        fs::write(disk.join(key), value).unwrap();
    }
    disk
}

fn add_partition(sys: &Path, disk: &Path, name: &str, device: &str) -> PathBuf {
    let partition = disk.join(name);
    fs::create_dir(&partition).unwrap();
    fs::write(partition.join("partition"), "1").unwrap();
    symlink(&partition, sys.join("dev/block").join(device)).unwrap();
    partition
}

#[test]
fn filters_internal_fixed_and_read_only_media_and_detects_reconnection() {
    let fixture = tempfile::tempdir().unwrap();
    let sys = fixture.path();
    let card = add_disk(sys, "pci/usb1/1-2/a/block", "sda", "8:0");
    let fixed = add_disk(sys, "pci/usb1/1-3/a/block", "sdb", "8:16");
    fs::write(fixed.join("removable"), "0").unwrap();
    add_disk(sys, "pci/ata/a/block", "sdc", "8:32");
    let emmc = add_disk(sys, "platform/mmc_host/mmc0/block", "mmcblk0", "179:0");
    fs::write(emmc.join("device/type"), "MMC").unwrap();
    let native_sd = add_disk(sys, "platform/mmc_host/mmc1/block", "mmcblk1", "179:8");
    fs::write(native_sd.join("device/type"), "SD").unwrap();
    fs::write(native_sd.join("device/name"), "SD16G").unwrap();

    let no_system_disks = BTreeSet::new();
    let selected = inspect(sys, "sda", &no_system_disks).unwrap();
    assert_eq!(selected.identifier, "/dev/sda");
    assert_eq!(selected.model, "Fixture card reader");
    assert_eq!(selected.capacity, 524_288);
    assert!(inspect(sys, "sdb", &no_system_disks).is_none());
    assert!(inspect(sys, "sdc", &no_system_disks).is_none());
    assert!(inspect(sys, "mmcblk0", &no_system_disks).is_none());
    assert_eq!(
        inspect(sys, "mmcblk1", &no_system_disks).unwrap().model,
        "SD16G"
    );
    fs::write(native_sd.join("ro"), "1").unwrap();
    assert!(inspect(sys, "mmcblk1", &no_system_disks).is_none());

    fs::write(card.join("diskseq"), "18").unwrap();
    let replacement = inspect(sys, "sda", &no_system_disks).unwrap();
    assert_eq!(replacement.identifier, selected.identifier);
    assert_ne!(replacement, selected);
    fs::write(card.join("queue/logical_block_size"), "4096").unwrap();
    assert!(inspect(sys, "sda", &no_system_disks).is_none());
    fs::write(card.join("queue/logical_block_size"), "512").unwrap();
    fs::remove_file(card.join("diskseq")).unwrap();
    assert!(inspect(sys, "sda", &no_system_disks).is_none());
}

#[test]
fn excludes_usb_disks_behind_system_partitions_and_device_mapper() {
    let fixture = tempfile::tempdir().unwrap();
    let sys = fixture.path();
    let root = add_disk(sys, "pci/usb1/1-2/a/block", "sda", "8:0");
    let root_part = add_partition(sys, &root, "sda2", "8:2");
    let boot = add_disk(sys, "pci/usb1/1-3/a/block", "sdb", "8:16");
    add_partition(sys, &boot, "sdb1", "8:17");
    let spare = add_disk(sys, "pci/usb1/1-4/a/block", "sdc", "8:32");
    let mapper = add_disk(sys, "virtual/block", "dm-0", "253:0");
    symlink(root_part, mapper.join("slaves/sda2")).unwrap();

    let protected = system_disks_from_mountinfo(
        sys,
        concat!(
            "41 25 253:0 / / rw - ext4 /dev/mapper/root rw\n",
            "42 41 8:17 / /boot/efi rw - vfat /dev/sdb1 rw\n",
            "43 41 8:32 / /media/card rw - exfat /dev/sdc rw\n",
        ),
    )
    .unwrap();
    assert!(protected.contains(&root));
    assert!(protected.contains(&boot));
    assert!(!protected.contains(&spare));
    assert!(inspect(sys, "sda", &protected).is_none());
    assert!(inspect(sys, "sdb", &protected).is_none());
    assert!(inspect(sys, "sdc", &protected).is_some());
}

#[test]
fn protects_btrfs_members_and_rejects_an_unresolved_root() {
    let fixture = tempfile::tempdir().unwrap();
    let sys = fixture.path();
    let first = add_disk(sys, "pci/usb1/1-2/a/block", "sda", "8:0");
    let second = add_disk(sys, "pci/usb1/1-3/a/block", "sdb", "8:16");
    let first_part = add_partition(sys, &first, "sda1", "8:1");
    let devices = sys.join("fs/btrfs/fixture-uuid/devices");
    fs::create_dir_all(&devices).unwrap();
    symlink(&first_part, devices.join("sda1")).unwrap();
    symlink(&second, devices.join("sdb")).unwrap();
    let protected =
        system_disks_from_mountinfo(sys, "41 25 0:24 / / rw - btrfs /dev/sda1 rw").unwrap();
    assert!(protected.contains(&first));
    assert!(protected.contains(&second));

    assert!(system_disks_from_mountinfo(sys, "41 25 0:24 / / rw - overlay overlay rw").is_err());
    assert!(
        system_disks_from_mountinfo(sys, "41 25 8:1 / /media/card rw - ext4 /dev/sda1 rw").is_err()
    );
}
