SUMMARY = "Development target management for Mosaic Studio"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

SRC_URI = "file://mosaic-device file://50-mosaic-device.conf"
inherit features_check
REQUIRED_DISTRO_FEATURES = "systemd"

RDEPENDS:${PN} = "python3-core python3-json python3-crypt python3-io python3-shell systemd openssh-sshd"

do_install() {
    install -d ${D}${bindir} ${D}${sysconfdir}/ssh/sshd_config.d \
        ${D}${sysconfdir}/mosaic/device.d
    install -m 0755 ${UNPACKDIR}/mosaic-device ${D}${bindir}/mosaic-device
    install -m 0644 ${UNPACKDIR}/50-mosaic-device.conf ${D}${sysconfdir}/ssh/sshd_config.d/50-mosaic-device.conf
}

FILES:${PN} += "${sysconfdir}/mosaic/device.d"
CONFFILES:${PN} += "${sysconfdir}/ssh/sshd_config.d/50-mosaic-device.conf"
