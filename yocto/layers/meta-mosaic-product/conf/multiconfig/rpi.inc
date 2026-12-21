TMPDIR .= "-${BB_CURRENT_MC}"

# Weston uses the DRM backend with Pixman, including on older Pi boards.
VC4DTBO = "vc4-kms-v3d"
IMAGE_FSTYPES = "wic.bz2 wic.bmap"
ENABLE_UART = "1"
