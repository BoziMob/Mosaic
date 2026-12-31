use super::*;
use std::fs;

const SPDX: &str = r#"{
    "@context": "https://spdx.org/rdf/3.0.1/spdx-context.jsonld",
    "@graph": [
        {"type": "SpdxDocument", "name": "Mosaic image"},
        {"type": "software_Sbom", "name": "Mosaic image SBOM"},
        {"type": "software_File", "name": "bin/busybox"},
        {"type": "software_Package", "name": "shell", "software_primaryPurpose": "specification"},
        {"type": "software_Package", "name": "shell", "software_packageVersion": "0.1", "software_primaryPurpose": "install"},
        {"type": "software_Package", "name": "busybox", "software_packageVersion": "1.37", "software_primaryPurpose": "install"},
        {"type": "software_Package", "name": "busybox", "software_packageVersion": "1.37", "software_primaryPurpose": "install"}
    ]
}"#;

#[test]
fn uses_the_stable_image_file_for_the_requested_profile_and_target() {
    let root = tempfile::tempdir().unwrap();
    let directory = build::artifact_directory(root.path(), Some("kiosk"), "qemu", "dev");
    assert!(image_sbom(&directory, "dev").unwrap().is_none());
    fs::create_dir_all(&directory).unwrap();
    for name in [
        "mosaic-image-dev-qemuarm64.rootfs-20261231090000.spdx.json",
        "mosaic-image-prod-qemuarm64.rootfs.spdx.json",
        "mosaic-image-recipe-sbom.spdx.json",
        "mosaic-image-dev-qemuarm64.rootfs.wic",
    ] {
        fs::write(directory.join(name), "unrelated").unwrap();
    }
    assert!(image_sbom(&directory, "dev").unwrap().is_none());

    let stable = directory.join("mosaic-image-dev-qemuarm64.rootfs.spdx.json");
    fs::write(&stable, SPDX).unwrap();
    assert_eq!(image_sbom(&directory, "dev").unwrap(), Some(stable));

    fs::write(directory.join("mosaic-image-dev-custom.spdx.json"), SPDX).unwrap();
    assert!(image_sbom(&directory, "dev").is_err());
}

#[test]
fn reads_components_and_exports_the_viewed_document_after_artifact_replacement() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("image.spdx.json");
    fs::write(&path, SPDX).unwrap();
    let cancel = CancellationToken::default();
    let sbom = Sbom::read(path.clone(), &cancel).unwrap();
    let rows: Vec<_> = sbom
        .components
        .iter()
        .map(|entry| {
            (
                entry.name.as_str(),
                entry.version.as_deref(),
                entry.purpose.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("busybox", Some("1.37"), Some("install")),
            ("shell", None, Some("specification")),
            ("shell", Some("0.1"), Some("install")),
        ]
    );

    fs::rename(&path, root.path().join("previous.spdx.json")).unwrap();
    fs::write(&path, "new build").unwrap();
    let exported = root.path().join("exported.spdx.json");
    sbom.export(&exported, &cancel).unwrap();
    assert_eq!(fs::read_to_string(&exported).unwrap(), SPDX);

    fs::write(&exported, "previous export").unwrap();
    cancel.cancel();
    assert!(sbom.export(&exported, &cancel).is_err());
    assert_eq!(fs::read_to_string(exported).unwrap(), "previous export");
}

#[test]
fn rejects_malformed_or_non_sbom_documents() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("broken.spdx.json");
    for invalid in [
        "{",
        "{}",
        r#"{"@graph":[{"type":"software_Package","name":"busybox"}]}"#,
    ] {
        fs::write(&path, invalid).unwrap();
        assert!(Sbom::read(path.clone(), &CancellationToken::default()).is_err());
    }
}
