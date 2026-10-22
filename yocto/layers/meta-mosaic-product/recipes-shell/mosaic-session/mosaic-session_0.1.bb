SUMMARY = "Mosaic graphical session for QEMU"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

SRC_URI = " \
    file://mosaic-shell.service \
    file://session.env \
    file://eglfs_kms.json \
    file://70-mosaic-session.rules \
"
S = "${UNPACKDIR}"

COMPATIBLE_MACHINE = "^qemuarm64$"

inherit systemd useradd

RDEPENDS:${PN} = "shell qtbase-plugins qtdeclarative-qmlplugins mesa-megadriver ttf-dejavu-sans"

USERADD_PACKAGES = "${PN}"
GROUPADD_PARAM:${PN} = "--system mosaic; --system render"
USERADD_PARAM:${PN} = "--system --gid mosaic --groups video,input,render --home-dir /var/lib/mosaic \
    --no-create-home --shell ${base_sbindir}/nologin --password '!' mosaic"

SYSTEMD_SERVICE:${PN} = "mosaic-shell.service"
SYSTEMD_AUTO_ENABLE:${PN} = "enable"

do_install() {
    install -d ${D}${systemd_system_unitdir} ${D}${sysconfdir}/mosaic ${D}${nonarch_libdir}/udev/rules.d
    install -m 0644 ${UNPACKDIR}/mosaic-shell.service ${D}${systemd_system_unitdir}/mosaic-shell.service
    install -m 0644 ${UNPACKDIR}/session.env ${D}${sysconfdir}/mosaic/session.env
    install -m 0644 ${UNPACKDIR}/eglfs_kms.json ${D}${sysconfdir}/mosaic/eglfs_kms.json
    install -m 0644 ${UNPACKDIR}/70-mosaic-session.rules ${D}${nonarch_libdir}/udev/rules.d/70-mosaic-session.rules
}

CONFFILES:${PN} = "${sysconfdir}/mosaic/session.env ${sysconfdir}/mosaic/eglfs_kms.json"
FILES:${PN} += "${systemd_system_unitdir}/mosaic-shell.service ${nonarch_libdir}/udev/rules.d/70-mosaic-session.rules"
