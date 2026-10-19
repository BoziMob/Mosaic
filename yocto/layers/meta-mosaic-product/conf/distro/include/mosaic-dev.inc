# Development policy shared by all supported machines

# The development image does not install upstream package test suites.
DISTRO_FEATURES:remove = "ptest"
