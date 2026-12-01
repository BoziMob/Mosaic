SUMMARY = "User applications and bundled services selected for Mosaic"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

# Application selection can depend on the machine.
PACKAGE_ARCH = "${MACHINE_ARCH}"

inherit packagegroup

# COMMON: enabled bundles with include_in_prod=true (included in both profiles).
# DEV_ONLY: enabled bundles with include_in_prod=false (included only in dev).
MOSAIC_APPS_COMMON ?= ""
MOSAIC_APPS_DEV_ONLY ?= ""
MOSAIC_APPS_SELECTED_DEV = "${MOSAIC_APPS_COMMON} ${MOSAIC_APPS_DEV_ONLY}"

RDEPENDS:${PN} = "${MOSAIC_APPS_COMMON}"
RDEPENDS:${PN}:append:mosaic-dev = " ${MOSAIC_APPS_DEV_ONLY} \
    ${@bb.utils.contains('MOSAIC_APPS_SELECTED_DEV', 'mosaic-app-example-application', 'mosaic-example-notification', '', d)} \
"
