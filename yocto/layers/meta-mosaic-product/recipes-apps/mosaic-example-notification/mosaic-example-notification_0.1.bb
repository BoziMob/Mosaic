SUMMARY = "Service account for the Example Application notification check"
LICENSE = "GPL-3.0-only"
LIC_FILES_CHKSUM = "file://${COMMON_LICENSE_DIR}/GPL-3.0-only;md5=c79ff39f19dfec6d293b95dea7b07891"

inherit useradd

USERADD_PACKAGES = "${PN}"
USERADD_DEPENDS = "shell"
USERADD_PARAM:${PN} = "--system --gid mosaic-notifications --no-create-home --shell ${base_sbindir}/nologin mosaic-example-notify"

ALLOW_EMPTY:${PN} = "1"
RDEPENDS:${PN} = "shell"
