SUMMARY = "Mosaic graphical session"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

SRC_URI = " \
    file://mosaic-shell.service \
    file://mosaic-weston.service \
    file://mosaic-weston.socket \
    file://weston.ini \
    file://session.env \
    file://70-mosaic-session.rules \
"
S = "${UNPACKDIR}"

COMPATIBLE_MACHINE = "^(qemuarm64|stm32mp13-disco|osd32mp15x|rpi)$"

PACKAGE_ARCH:rpi = "${MACHINE_ARCH}"

inherit systemd useradd features_check

REQUIRED_DISTRO_FEATURES = "systemd wayland"

RDEPENDS:${PN} = "shell qtbase-plugins ttf-dejavu-sans weston seatd mosaic-compositor"

USERADD_PACKAGES = "${PN}"
USERADD_DEPENDS = "seatd"
GROUPADD_PARAM:${PN} = "--system mosaic; --system mosaic-weston; --system mosaic-wayland"
USERADD_PARAM:${PN} = "--system --gid mosaic --groups mosaic-wayland --home-dir /var/lib/mosaic \
    --no-create-home --shell ${base_sbindir}/nologin --password '\$6\$tF/VxvbFcYWBLruF\$HfOT/jAc.QHApXL7QGTe1Kes0LYAgSEge5HeUAxb.RA7EH5dl8Lik5q217Iv.uHrhlECozyRs/5UNzgcudeTG0' mosaic; \
    --system --gid mosaic-weston --groups seat --home-dir /var/lib/mosaic-weston \
    --no-create-home --shell ${base_sbindir}/nologin mosaic-weston"

SYSTEMD_SERVICE:${PN} = "mosaic-weston.service mosaic-shell.service"
SYSTEMD_AUTO_ENABLE:${PN} = "enable"

do_install() {
    install -d ${D}${systemd_system_unitdir} ${D}${sysconfdir}/mosaic ${D}${nonarch_libdir}/udev/rules.d
    install -m 0644 ${UNPACKDIR}/mosaic-shell.service ${D}${systemd_system_unitdir}/mosaic-shell.service
    install -m 0644 ${UNPACKDIR}/mosaic-weston.service ${D}${systemd_system_unitdir}/mosaic-weston.service
    install -m 0644 ${UNPACKDIR}/mosaic-weston.socket ${D}${systemd_system_unitdir}/mosaic-weston.socket
    install -m 0644 ${UNPACKDIR}/weston.ini ${D}${sysconfdir}/mosaic/weston.ini
    install -m 0644 ${UNPACKDIR}/session.env ${D}${sysconfdir}/mosaic/session.env
    install -m 0644 ${UNPACKDIR}/70-mosaic-session.rules ${D}${nonarch_libdir}/udev/rules.d/70-mosaic-session.rules
}

# V3D can register before VC4, so card0 may have no display outputs.
do_install:append:rpi() {
    sed -i 's/dev-dri-card0.device/dev-dri-mosaic.device/g' \
        ${D}${systemd_system_unitdir}/mosaic-weston.service
    echo 'SUBSYSTEM=="drm", KERNEL=="card[0-9]*", KERNEL!="card*-*", DRIVERS=="vc4-drm", TAG+="systemd", ENV{SYSTEMD_ALIAS}+="/dev/dri/mosaic"' \
        >> ${D}${nonarch_libdir}/udev/rules.d/70-mosaic-session.rules
}

CONFFILES:${PN} = "${sysconfdir}/mosaic/session.env ${sysconfdir}/mosaic/weston.ini"
FILES:${PN} += "${systemd_system_unitdir}/mosaic-shell.service ${systemd_system_unitdir}/mosaic-weston.service ${systemd_system_unitdir}/mosaic-weston.socket ${nonarch_libdir}/udev/rules.d/70-mosaic-session.rules"
