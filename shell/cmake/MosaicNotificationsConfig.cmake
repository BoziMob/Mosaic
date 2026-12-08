include(CMakeFindDependencyMacro)
find_dependency(Qt6 6.7 COMPONENTS DBus)

include("${CMAKE_CURRENT_LIST_DIR}/MosaicNotificationsTargets.cmake")
