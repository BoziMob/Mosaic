SRC_URI:append:osd32mp1-red = " \
    ${OCTAVO_PATCH_ROOT}/recipes-bsp/u-boot/u-boot-stm32mp/0002-Add-DT-support-for-OSD32MP1-BRK.patch;name=octavo0002;downloadfilename=${BPN}-octavo0002.patch \
    ${OCTAVO_PATCH_ROOT}/recipes-bsp/u-boot/u-boot-stm32mp/0003-Add-DT-support-for-OSD32MP1-RED.patch;name=octavo0003;downloadfilename=${BPN}-octavo0003.patch \
"
SRC_URI[octavo0002.sha256sum] = "25c2bc6071e37780969659e9bbabdd6f4da1c827960bb87b2a3f86e772d4cae0"
SRC_URI[octavo0003.sha256sum] = "7bb4c022588ea6d795b8e2c77948a71eb7324a9fcb768f1224cf581c184f0202"
