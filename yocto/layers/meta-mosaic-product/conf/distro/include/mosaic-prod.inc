# Production policy shared by all supported machines
DISTRO_FEATURES:remove = "ptest"

QB_KERNEL_ROOT:qemuarm64 = "/dev/vda ro"
UBOOT_EXTLINUX_KERNEL_ARGS:osd32mp15x = "rootwait ro"
UBOOT_EXTLINUX_KERNEL_ARGS:stm32mp13-disco = "rootwait ro"
CMDLINE_ROOTFS:append:rpi = " ro"
