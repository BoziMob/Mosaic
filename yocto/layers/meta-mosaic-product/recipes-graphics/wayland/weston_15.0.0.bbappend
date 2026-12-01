REQUIRED_DISTRO_FEATURES:remove = "opengl"
DEPENDS:remove = "virtual/egl"

PACKAGECONFIG = "kms shell-desktop systemd"
PACKAGECONFIG[kms] = "-Dbackend-drm=true,-Dbackend-drm=false,drm udev seatd mtdev"

RRECOMMENDS:${PN}:remove = "weston-init"
