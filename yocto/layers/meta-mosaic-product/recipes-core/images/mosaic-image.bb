require recipes-core/images/core-image-minimal.bb

SUMMARY = "Mosaic product image"
DESCRIPTION = "Machine-independent Mosaic image with development and production profiles."

# Include the profile in exported filenames as well as the multiconfig TMPDIR
IMAGE_BASENAME = "mosaic-image-${MOSAIC_BUILD_PROFILE}"

IMAGE_INSTALL:append = " packagegroup-mosaic packagegroup-mosaic-apps"
SYSTEMD_DEFAULT_TARGET:qemuarm64 = "graphical.target"
IMAGE_FEATURES:append:mosaic-dev = " tools-debug dbg-pkgs"
IMAGE_FEATURES:remove:mosaic-prod = " tools-debug dbg-pkgs"

# The STM32 BSP's WKS layout requires /usr/local as the userfs source,
# even when the image has no files to install there.
mosaic_prepare_userfs() {
    install -d -m 0755 ${IMAGE_ROOTFS}/usr/local
}

ROOTFS_POSTPROCESS_COMMAND:append:stm32mp13-disco = " mosaic_prepare_userfs;"
