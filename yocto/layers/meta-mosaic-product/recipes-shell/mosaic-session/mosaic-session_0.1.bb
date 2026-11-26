SUMMARY = "Mosaic graphical session"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

SRC_URI = " \
    file://mosaic-shell.service \
    file://session.env \
    file://70-mosaic-session.rules \
"
S = "${UNPACKDIR}"

COMPATIBLE_MACHINE = "^(qemuarm64|stm32mp13-disco)$"

inherit systemd useradd features_check

REQUIRED_DISTRO_FEATURES = "systemd"

RDEPENDS:${PN} = "shell qtbase-plugins ttf-dejavu-sans"

USERADD_PACKAGES = "${PN}"
GROUPADD_PARAM:${PN} = "--system mosaic"
USERADD_PARAM:${PN} = "--system --gid mosaic --groups video,input --home-dir /var/lib/mosaic \
    --no-create-home --shell ${base_sbindir}/nologin --password '\$6\$tF/VxvbFcYWBLruF\$HfOT/jAc.QHApXL7QGTe1Kes0LYAgSEge5HeUAxb.RA7EH5dl8Lik5q217Iv.uHrhlECozyRs/5UNzgcudeTG0' mosaic"

SYSTEMD_SERVICE:${PN} = "mosaic-shell.service"
SYSTEMD_AUTO_ENABLE:${PN} = "enable"

do_install() {
    install -d ${D}${systemd_system_unitdir} ${D}${sysconfdir}/mosaic ${D}${nonarch_libdir}/udev/rules.d
    install -m 0644 ${UNPACKDIR}/mosaic-shell.service ${D}${systemd_system_unitdir}/mosaic-shell.service
    install -m 0644 ${UNPACKDIR}/session.env ${D}${sysconfdir}/mosaic/session.env
    install -m 0644 ${UNPACKDIR}/70-mosaic-session.rules ${D}${nonarch_libdir}/udev/rules.d/70-mosaic-session.rules
}

CONFFILES:${PN} = "${sysconfdir}/mosaic/session.env"
FILES:${PN} += "${systemd_system_unitdir}/mosaic-shell.service ${nonarch_libdir}/udev/rules.d/70-mosaic-session.rules"
