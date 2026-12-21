FILESEXTRAPATHS:prepend:osd32mp1-red := "${THISDIR}/files:"

SRC_URI:append:osd32mp1-red = " \
    ${OCTAVO_PATCH_ROOT}/recipes-kernel/linux/linux-stm32mp/0002-Add-DT-support-for-OSD32MP1-BRK.patch;name=octavo0002;downloadfilename=${BPN}-octavo0002.patch \
    ${OCTAVO_PATCH_ROOT}/recipes-kernel/linux/linux-stm32mp/0003-Add-DT-support-for-OSD32MP1-RED.patch;name=octavo0003;downloadfilename=${BPN}-octavo0003.patch \
    file://osd32mp1-red.config \
"
SRC_URI[octavo0002.sha256sum] = "48f51ea474d47856702cb8f1a13de16af25133a985bdd04d12d403c862a59df1"
SRC_URI[octavo0003.sha256sum] = "117d1d16342b1aa1812b767f3bae109435dfc0526fe26c3c5da080391e6ee527"

KERNEL_CONFIG_FRAGMENTS:append:osd32mp1-red = " ${UNPACKDIR}/osd32mp1-red.config"
