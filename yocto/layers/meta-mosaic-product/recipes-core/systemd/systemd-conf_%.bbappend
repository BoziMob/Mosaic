FILESEXTRAPATHS:prepend := "${THISDIR}/files:"

SRC_URI += "file://50-mosaic-journal.conf"

do_install:append() {
    install -m 0644 ${UNPACKDIR}/50-mosaic-journal.conf ${D}${systemd_unitdir}/journald.conf.d/50-mosaic.conf
}
