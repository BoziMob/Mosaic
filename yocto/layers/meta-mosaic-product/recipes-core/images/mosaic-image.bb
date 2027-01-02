require recipes-core/images/core-image-minimal.bb
inherit populate_sdk_qt6_base

SUMMARY = "Mosaic product image"
DESCRIPTION = "Machine-independent Mosaic image with development and production profiles."

# Include the profile in exported filenames as well as the multiconfig TMPDIR
IMAGE_BASENAME = "mosaic-image-${MOSAIC_BUILD_PROFILE}"

IMAGE_INSTALL:append = " packagegroup-mosaic packagegroup-mosaic-apps"

# Explicit opt-in. Production images never install the development endpoint.
MOSAIC_DEVICE_MANAGEMENT ?= "0"
IMAGE_INSTALL:append:mosaic-dev = "${@' mosaic-device' if d.getVar('MOSAIC_DEVICE_MANAGEMENT') == '1' else ''}"
# Supply the notification client and Qt development tools in the SDK only.
TOOLCHAIN_TARGET_TASK:append = " shell-dev qtbase-dev"
TOOLCHAIN_HOST_TASK:append = " nativesdk-qtbase-dev nativesdk-qtbase-tools"
# The minimal image omits the BSP's optional driver package group.
IMAGE_INSTALL:append:rpi = " kernel-modules"
SYSTEMD_DEFAULT_TARGET = "graphical.target"
IMAGE_FEATURES:append:mosaic-dev = " tools-debug dbg-pkgs"
IMAGE_FEATURES:append:mosaic-prod = " read-only-rootfs"
IMAGE_FEATURES:remove:mosaic-prod = "tools-debug dbg-pkgs \
    allow-empty-password empty-root-password allow-root-login serial-autologin-root"

# Allow console access for devolpment.
IMAGE_FEATURES:append:mosaic-dev = " empty-root-password serial-autologin-root"

# The STM32 BSP's WKS layout requires /usr/local as the userfs source,
# even when the image has no files to install there.
mosaic_prepare_userfs() {
    install -d -m 0755 ${IMAGE_ROOTFS}/usr/local
}

ROOTFS_POSTPROCESS_COMMAND:append:osd32mp15x = " mosaic_prepare_userfs;"
ROOTFS_POSTPROCESS_COMMAND:append:stm32mp13-disco = " mosaic_prepare_userfs;"

# WIC uses sfdisk, which requires the full GPT type GUID.
# While the upstream bsp uses an old version of WIC, where the full GUID wasn't necessary.
python do_write_wks_template:prepend:stm32mp13-disco() {
    template = d.getVar("_WKS_TEMPLATE")
    d.setVar("_WKS_TEMPLATE", template.replace(
        "--part-type 0x8301",
        "--part-type 8DA63339-0007-60C0-C436-083AC8230908"
    ))
}

# Join the final installed names to pkgdata before leaving the build host.
# Keep the standard manifest authoritative for membership and versions.
python write_image_manifest:append() {
    import json
    import oe.packagedata

    manifest = d.getVar("IMAGE_MANIFEST")
    if manifest and os.path.isfile(manifest):
        packages = {}
        with open(manifest) as installed:
            for line in installed:
                name = line.split()[0]
                reverse = os.path.join(d.getVar("PKGDATA_DIR"), "runtime-reverse", name)
                if not os.path.isfile(reverse):
                    continue
                pkg = os.path.basename(os.path.realpath(reverse))
                data = oe.packagedata.read_subpkgdata_dict(pkg, d)
                size = data.get("PKGSIZE")
                packages[name] = {
                    "installed_bytes": int(size) if size is not None else None,
                    "recipe": data.get("PN"),
                    "dependencies": data.get("RDEPENDS"),
                }

        path = os.path.join(d.getVar("IMGDEPLOYDIR"), "mosaic-packages.json")
        with open(path, "w") as report:
            json.dump({"image": d.getVar("IMAGE_NAME"), "packages": packages}, report, sort_keys=True)
}
