FILESEXTRAPATHS:prepend:osd32mp15x := "${MOSAIC_OCTAVO_BSP}/recipes-bsp/trusted-firmware-a/${BPN}:"

SRC_URI:append:osd32mp15x = " \
    file://0002-Add-OSD32MP1-DDR-paramters.patch \
"

SRC_URI:append:osd32mp1-red = " \
    file://0004-Add-support-for-OSD32MP1-RED.patch \
"
