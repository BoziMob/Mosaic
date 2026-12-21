MACHINEOVERRIDES =. "stm32mp1common:stm32mp15common:osd32mp15x:"
require conf/machine/include/st-machine-common-stm32mp.inc
require conf/machine/include/st-machine-providers-stm32mp.inc

DEFAULTTUNE = "cortexa7thf-neon-vfpv4"
require conf/machine/include/arm/armv7a/tune-cortexa7.inc

OCTAVO_PATCH_ROOT = "https://raw.githubusercontent.com/octavosystems/meta-octavo-osd32mp1/24620c639dd55bd1148bb26e5f9eae55ed72e03e"
