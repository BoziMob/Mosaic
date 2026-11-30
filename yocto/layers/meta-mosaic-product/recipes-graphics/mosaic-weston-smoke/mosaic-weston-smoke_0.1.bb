SUMMARY = "Manual software-rendered Weston smoke test for Mosaic"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

SRC_URI = "file://mosaic-weston-smoke file://weston.ini"
S = "${UNPACKDIR}"

inherit allarch features_check

REQUIRED_DISTRO_FEATURES = "wayland systemd"

RDEPENDS:${PN} = "weston qtbase-plugins util-linux-setpriv"
FILES:${PN} += "${datadir}/mosaic/weston-smoke"

do_install() {
    install -d ${D}${bindir} ${D}${datadir}/mosaic/weston-smoke
    install -m 0755 ${S}/mosaic-weston-smoke ${D}${bindir}/mosaic-weston-smoke
    install -m 0644 ${S}/weston.ini ${D}${datadir}/mosaic/weston-smoke/
}
