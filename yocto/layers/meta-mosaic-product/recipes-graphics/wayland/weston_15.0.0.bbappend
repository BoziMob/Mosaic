FILESEXTRAPATHS:prepend := "${THISDIR}/files:"
SRC_URI += "file://0001-input-honor-compositor-bindings-during-grabs.patch"

REQUIRED_DISTRO_FEATURES:remove = "opengl"
DEPENDS:remove = "virtual/egl"

PACKAGECONFIG = "kms shell-desktop systemd"
PACKAGECONFIG[kms] = "-Dbackend-drm=true,-Dbackend-drm=false,drm udev seatd mtdev"

RRECOMMENDS:${PN}:remove = "weston-init"
