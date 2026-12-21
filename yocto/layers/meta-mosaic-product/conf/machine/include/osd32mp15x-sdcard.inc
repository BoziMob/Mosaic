require conf/machine/include/osd32mp15x.inc

# Use a single board name across TF-A, OP-TEE, U-Boot, Linux and Wic.
OSD32MP15X_DT ?= "${MACHINE}"
BOOTSCHEME_LABELS += "optee"
BOOTDEVICE_LABELS += "sdcard"
ST_OPTEE_EXPORT_TA_REF_BOARD:stm32mp1common = "${OSD32MP15X_DT}.dts"

ST_VENDORFS = "0"
WKS_IMAGE_FSTYPES += "wic wic.bz2 wic.bmap"
WKS_FILE = "sdcard-osd32mp15x.wks.in"
WIC_CREATE_EXTRA_ARGS = "--no-fstab-update"
WKS_FILE_DEPENDS ?= "virtual/bootloader virtual/trusted-firmware-a virtual-optee-os"
