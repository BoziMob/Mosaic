SUMMARY = "Mosaic embedded system shell"
DESCRIPTION = "Qt Widgets system shell for embedded Linux devices."
HOMEPAGE = "https://git.ntnu.no/sindrelm/Mosaic"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../../:"
SRC_URI = " \
    file://shell/CMakeLists.txt \
    file://shell/src \
    file://LICENSE \
    file://mosaic-shell.pam \
"
S = "${UNPACKDIR}/shell"

inherit qt6-cmake features_check

REQUIRED_DISTRO_FEATURES = "pam"

EXTRA_OECMAKE += "-DBUILD_TESTING=OFF"

DEPENDS += "qtbase libpam"

RDEPENDS:${PN} += "qtbase-plugins libpam-runtime"

CONFFILES:${PN} += "${sysconfdir}/pam.d/mosaic-shell"

do_compile() {
    case "${MOSAIC_APP_LIFECYCLE}" in
        terminate)
            # TODO: Add compilation settings for terminating inactive applications
            :
            ;;
        background)
            # TODO: Add compilation settings for keeping inactive applications running
            :
            ;;
        *)
            bbfatal "Invalid MOSAIC_APP_LIFECYCLE '${MOSAIC_APP_LIFECYCLE}': expected terminate or background"
            ;;
    esac

    cmake_do_compile
}

do_install() {
    install -d ${D}${bindir} ${D}${sysconfdir}/pam.d
    install -m 0755 ${B}/app ${D}${bindir}/mosaic-shell
    install -m 0644 ${UNPACKDIR}/mosaic-shell.pam ${D}${sysconfdir}/pam.d/mosaic-shell
}
