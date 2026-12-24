SUMMARY = "Mosaic embedded system shell"
DESCRIPTION = "Qt Widgets system shell for embedded Linux devices."
HOMEPAGE = "https://github.com/BoziMob/Mosaic"
LICENSE = "GPL-3.0-only & ISC & MIT"
LIC_FILES_CHKSUM = " \
    file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891 \
    file://assets/lucide/LICENSE;md5=964930aaa903b8749a80714880937396 \
"

FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../../:"
SRC_URI = " \
    file://shell/CMakeLists.txt \
    file://shell/cmake/MosaicNotificationsConfig.cmake \
    file://shell/include \
    file://shell/src \
    file://shell/assets/lucide \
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
    install -d ${D}${bindir} ${D}${sysconfdir}/pam.d ${D}${datadir}/dbus-1/system.d \
        ${D}${datadir}/licenses/${PN}
    install -m 0755 ${B}/app ${D}${bindir}/mosaic-shell
    install -m 0644 ${UNPACKDIR}/mosaic-shell.pam ${D}${sysconfdir}/pam.d/mosaic-shell
    install -m 0644 ${UNPACKDIR}/org.mosaic.Notifications.conf \
        ${D}${datadir}/dbus-1/system.d/org.mosaic.Notifications.conf
    install -m 0644 ${S}/assets/lucide/LICENSE ${D}${datadir}/licenses/${PN}/Lucide-LICENSE
}

FILES:${PN} += " \
    ${datadir}/dbus-1/system.d/org.mosaic.Notifications.conf \
    ${datadir}/licenses/${PN}/Lucide-LICENSE \
"
