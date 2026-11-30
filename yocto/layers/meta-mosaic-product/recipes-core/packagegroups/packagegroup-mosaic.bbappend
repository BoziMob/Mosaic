PACKAGE_ARCH = "${MACHINE_ARCH}"

RDEPENDS:${PN}:append = " mosaic-session"
RDEPENDS:${PN}:append:mosaic-dev = " mosaic-weston-smoke"
