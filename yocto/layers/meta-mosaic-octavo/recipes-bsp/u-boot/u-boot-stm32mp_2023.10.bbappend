FILESEXTRAPATHS:prepend:osd32mp1-red := "${MOSAIC_OCTAVO_BSP}/recipes-bsp/u-boot/${BPN}:"

SRC_URI:append:osd32mp1-red = " \
    file://0002-Add-DT-support-for-OSD32MP1-BRK.patch \
    file://0003-Add-DT-support-for-OSD32MP1-RED.patch \
"
