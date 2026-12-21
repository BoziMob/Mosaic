SRC_URI:append:osd32mp15x = " \
    ${OCTAVO_PATCH_ROOT}/recipes-bsp/trusted-firmware-a/tf-a-stm32mp/0002-Add-OSD32MP1-DDR-paramters.patch;name=octavo0002;downloadfilename=${BPN}-octavo0002.patch \
"

SRC_URI:append:osd32mp1-red = " \
    ${OCTAVO_PATCH_ROOT}/recipes-bsp/trusted-firmware-a/tf-a-stm32mp/0004-Add-support-for-OSD32MP1-RED.patch;name=octavo0004;downloadfilename=${BPN}-octavo0004.patch \
"
SRC_URI[octavo0002.sha256sum] = "34c438e122f5b99450c70460680ef38606f6a5b142fba22b24b0adbad85725e4"
SRC_URI[octavo0004.sha256sum] = "2a877cbcdc6a6b007d7baab08f0973d3f16135a8185fb8f419801daf1a3be5cf"
