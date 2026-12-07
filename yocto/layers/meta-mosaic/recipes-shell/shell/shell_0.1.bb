SUMMARY = "Mosaic embedded system shell"
DESCRIPTION = "Qt Widgets system shell for embedded Linux devices."
HOMEPAGE = "https://git.ntnu.no/sindrelm/Mosaic"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../../:"
SRC_URI = " \
    file://shell/CMakeLists.txt \
    file://shell/cmake/MosaicNotificationsConfig.cmake \
    file://shell/include \
    file://shell/src \
    file://compositor/protocol/mosaic-window-manager-v1.xml \
    file://LICENSE \
    file://mosaic-shell.pam \
    file://org.mosaic.Notifications.conf \
"
S = "${UNPACKDIR}/shell"

inherit qt6-cmake features_check useradd

REQUIRED_DISTRO_FEATURES = "pam wayland"

EXTRA_OECMAKE += " \
    -DBUILD_TESTING=OFF \
    -DMOSAIC_WAYLAND_CONTROL=ON \
    -DMOSAIC_APP_LIFECYCLE:STRING=${MOSAIC_APP_LIFECYCLE} \
    -DMOSAIC_APP_METADATA_DIR:PATH=${datadir}/mosaic/apps \
"

DEPENDS += "qtbase libpam wayland wayland-native"

RDEPENDS:${PN} += "qtbase-plugins libpam-runtime ${VIRTUAL-RUNTIME_dbus}"

USERADD_PACKAGES = "${PN}"
GROUPADD_PARAM:${PN} = "--system mosaic-notifications"

CONFFILES:${PN} += "${sysconfdir}/pam.d/mosaic-shell"

do_install:append() {
    install -d ${D}${bindir} ${D}${sysconfdir}/pam.d ${D}${datadir}/dbus-1/system.d
    install -m 0755 ${B}/app ${D}${bindir}/mosaic-shell
    install -m 0644 ${UNPACKDIR}/mosaic-shell.pam ${D}${sysconfdir}/pam.d/mosaic-shell
    install -m 0644 ${UNPACKDIR}/org.mosaic.Notifications.conf \
        ${D}${datadir}/dbus-1/system.d/org.mosaic.Notifications.conf
}

FILES:${PN} += "${datadir}/dbus-1/system.d/org.mosaic.Notifications.conf"
