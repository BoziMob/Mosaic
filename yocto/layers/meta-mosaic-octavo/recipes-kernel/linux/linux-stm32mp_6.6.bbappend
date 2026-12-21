FILESEXTRAPATHS:prepend:osd32mp1-red := "${THISDIR}/files:${MOSAIC_OCTAVO_BSP}/recipes-kernel/linux/${BPN}:"

SRC_URI:append:osd32mp1-red = " \
    file://0002-Add-DT-support-for-OSD32MP1-BRK.patch \
    file://0003-Add-DT-support-for-OSD32MP1-RED.patch \
    file://osd32mp1-red.config \
"

KERNEL_CONFIG_FRAGMENTS:append:osd32mp1-red = " ${UNPACKDIR}/osd32mp1-red.config"
