SUMMARY = "Mosaic's Weston window policy module"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

FILESEXTRAPATHS:prepend := "${THISDIR}/../../../../../:"
SRC_URI = "file://compositor/CMakeLists.txt file://compositor/src file://compositor/protocol"
S = "${UNPACKDIR}/compositor"

inherit cmake pkgconfig features_check

REQUIRED_DISTRO_FEATURES = "systemd wayland"
DEPENDS += "weston wayland wayland-native pixman libxkbcommon systemd"
RDEPENDS:${PN} = "weston dbus"

EXTRA_OECMAKE += "-DBUILD_TESTING=OFF -DMOSAIC_BUILD_WESTON_MODULE=ON"

FILES:${PN} += "${libdir}/weston/mosaic-window-manager-shell.so"
FILES:${PN}-dev += "${datadir}/mosaic/protocols"
