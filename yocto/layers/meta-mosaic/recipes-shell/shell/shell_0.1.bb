SUMMARY = "Mosaic embedded system shell"
DESCRIPTION = "Qt Quick system shell for embedded Linux devices."
HOMEPAGE = "https://git.ntnu.no/sindrelm/Mosaic"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../../:"
SRC_URI = " \
    file://shell \
    file://LICENSE \
"
S = "${UNPACKDIR}/shell"

inherit qt6-cmake

DEPENDS += "qtbase qtdeclarative qtdeclarative-native"

RDEPENDS:${PN} += "qtbase-plugins qtdeclarative-qmlplugins"

do_install() {
    install -d ${D}${bindir}
    install -m 0755 ${B}/app ${D}${bindir}/mosaic-shell
}

# Boot startup will be added with a systemd unit once the product has a defined
# graphical session and readiness dependencies. 
