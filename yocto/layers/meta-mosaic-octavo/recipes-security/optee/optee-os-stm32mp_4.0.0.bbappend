FILESEXTRAPATHS:prepend:osd32mp1-red := "${MOSAIC_OCTAVO_BSP}/recipes-security/optee/${BPN}:"

SRC_URI:append:osd32mp1-red = " \
    file://0001-Add-support-for-OSD32MP1-BRK.patch \
    file://0002-Add-support-for-OSD32MP1-RED.patch \
"
