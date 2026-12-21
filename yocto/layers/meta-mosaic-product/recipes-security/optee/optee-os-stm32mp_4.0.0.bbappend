SRC_URI:append:osd32mp1-red = " \
    ${OCTAVO_PATCH_ROOT}/recipes-security/optee/optee-os-stm32mp/0001-Add-support-for-OSD32MP1-BRK.patch;name=octavo0001;downloadfilename=${BPN}-octavo0001.patch \
    ${OCTAVO_PATCH_ROOT}/recipes-security/optee/optee-os-stm32mp/0002-Add-support-for-OSD32MP1-RED.patch;name=octavo0002;downloadfilename=${BPN}-octavo0002.patch \
"
SRC_URI[octavo0001.sha256sum] = "62b3f81fba042803ec9f10f5445c858df87a8814377f9ff66b50e2f91e754b49"
SRC_URI[octavo0002.sha256sum] = "5b9bcdb5181ec094c450e07d9f56ee047370e27252cebcc6a592a0d230611852"
