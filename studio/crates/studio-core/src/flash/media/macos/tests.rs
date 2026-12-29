use super::*;

#[test]
fn selects_removable_usb_and_builtin_sd_media_only() {
    let mut usb = Dictionary::from_iter([
        ("DeviceIdentifier", Value::from("disk6")),
        ("MediaName", "Fixture Card Reader".into()),
        ("BusProtocol", "USB".into()),
        ("WholeDisk", true.into()),
        ("Internal", false.into()),
        ("RemovableMedia", true.into()),
        ("WritableMedia", true.into()),
        ("DeviceBlockSize", 512_u64.into()),
        ("VirtualOrPhysical", "Physical".into()),
        ("TotalSize", 32_000_000_000_u64.into()),
    ]);
    assert_eq!(
        disk_details("disk6", &usb),
        Some(("Fixture Card Reader".into(), 32_000_000_000))
    );
    assert!(disk_details("disk5", &usb).is_none());
    for (key, value) in [
        ("WholeDisk", false.into()),
        ("Internal", true.into()),
        ("RemovableMedia", false.into()),
        ("WritableMedia", false.into()),
        ("DeviceBlockSize", 4096_u64.into()),
        ("VirtualOrPhysical", "Virtual".into()),
        ("BusProtocol", "Disk Image".into()),
        ("SystemImage", true.into()),
    ] {
        let mut rejected = usb.clone();
        rejected.insert(key.into(), value);
        assert!(
            disk_details("disk6", &rejected).is_none(),
            "accepted invalid {key}"
        );
    }
    usb.insert("Internal".into(), true.into());
    usb.insert("BusProtocol".into(), "Secure Digital".into());
    assert!(disk_details("disk6", &usb).is_some());
    usb.remove("Internal");
    assert!(disk_details("disk6", &usb).is_none());
}

#[test]
fn resolves_snapshot_and_data_mounts_to_their_physical_disks() {
    let listing: Dictionary = plist::from_bytes(
        br#"<?xml version="1.0" encoding="UTF-8"?>
    <plist version="1.0"><dict><key>AllDisksAndPartitions</key><array>
    <dict><key>DeviceIdentifier</key><string>disk0</string></dict>
    <dict><key>DeviceIdentifier</key><string>disk3</string><key>APFSPhysicalStores</key><array>
        <dict><key>DeviceIdentifier</key><string>disk0s2</string></dict>
        <dict><key>APFSPhysicalStore</key><string>disk4s3</string></dict>
    </array></dict>
    <dict><key>DeviceIdentifier</key><string>disk4</string></dict>
    <dict><key>DeviceIdentifier</key><string>disk7</string></dict>
    </array></dict></plist>"#,
    )
    .unwrap();
    let topology = Topology::from_listing(&listing).unwrap();
    let mut mounts = vec![
        Mount {
            source: "/dev/disk3s2s1".into(),
            target: "/".into(),
            filesystem: "apfs".into(),
        },
        Mount {
            source: "/dev/disk3s4".into(),
            target: "/System/Volumes/Data".into(),
            filesystem: "apfs".into(),
        },
        Mount {
            source: "/dev/disk7s1".into(),
            target: "/Volumes/Card".into(),
            filesystem: "exfat".into(),
        },
    ];
    assert_eq!(
        topology.system_disks(&mounts).unwrap(),
        BTreeSet::from(["disk0".into(), "disk4".into()])
    );
    assert_eq!(
        topology.aliases_for("disk4"),
        BTreeSet::from(["disk3".into(), "disk4".into()])
    );
    mounts[0].source = "/dev/disk5s1".into();
    assert!(topology.system_disks(&mounts).is_err());
    assert!(topology.system_disks(&mounts[1..]).is_err());
}
