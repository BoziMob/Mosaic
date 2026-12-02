cmake_minimum_required(VERSION 3.18)
project(MosaicCompositor LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

find_path(SYSTEMD_INCLUDE_DIR systemd/sd-bus.h REQUIRED)
find_library(SYSTEMD_LIBRARY NAMES systemd libsystemd.so.0 REQUIRED)

add_library(mosaic-window-identity STATIC
    src/ProcessIdentity.cpp
    src/SystemdShellIdentity.cpp
    src/WindowIdentityRegistry.cpp)
target_include_directories(mosaic-window-identity PUBLIC src PRIVATE ${SYSTEMD_INCLUDE_DIR})
target_link_libraries(mosaic-window-identity PRIVATE ${SYSTEMD_LIBRARY})
target_compile_options(mosaic-window-identity PRIVATE -Wall -Wextra -Wpedantic)

add_library(mosaic-window-policy STATIC src/WindowPolicy.cpp)
target_include_directories(mosaic-window-policy PUBLIC src)
target_compile_options(mosaic-window-policy PRIVATE -Wall -Wextra -Wpedantic)

option(MOSAIC_BUILD_WESTON_MODULE "Build the Weston 15 kiosk policy module" OFF)
if(MOSAIC_BUILD_WESTON_MODULE)
    include(GNUInstallDirs)
    find_package(PkgConfig REQUIRED)
    find_package(Threads REQUIRED)
    pkg_check_modules(WESTON REQUIRED IMPORTED_TARGET libweston-15 weston)
    pkg_check_modules(WAYLAND_SERVER REQUIRED IMPORTED_TARGET wayland-server)
    if(NOT WESTON_libweston-15_VERSION VERSION_GREATER_EQUAL 15.0
       OR NOT WESTON_libweston-15_VERSION VERSION_LESS 16.0)
        message(FATAL_ERROR "Mosaic's window manager requires Weston 15")
    endif()
    add_library(mosaic-window-manager MODULE src/WindowManager.cpp)
    set_target_properties(mosaic-window-manager PROPERTIES
        PREFIX ""
        OUTPUT_NAME "mosaic-window-manager-shell")
    target_link_libraries(mosaic-window-manager PRIVATE
        mosaic-window-identity mosaic-window-policy
        PkgConfig::WESTON PkgConfig::WAYLAND_SERVER Threads::Threads)
    target_compile_options(mosaic-window-manager PRIVATE -Wall -Wextra)
    install(TARGETS mosaic-window-manager LIBRARY DESTINATION "${CMAKE_INSTALL_LIBDIR}/weston")
endif()

include(CTest)
if(BUILD_TESTING)
    find_package(Qt6 6.7 REQUIRED COMPONENTS Test)
    find_package(Threads REQUIRED)
    add_executable(identity-client tests/identityClient.cpp)
    target_compile_options(identity-client PRIVATE -Wall -Wextra -Wpedantic)
    qt_add_executable(window-identity-test tests/windowIdentityTest.cpp)
    set_target_properties(window-identity-test PROPERTIES AUTOMOC ON)
    target_link_libraries(window-identity-test PRIVATE mosaic-window-identity Qt6::Test)
    add_dependencies(window-identity-test identity-client)
    add_test(NAME window-identity COMMAND window-identity-test)
    set_tests_properties(window-identity PROPERTIES TIMEOUT 30)
    qt_add_executable(systemd-shell-identity-test tests/systemdShellIdentityTest.cpp)
    set_target_properties(systemd-shell-identity-test PROPERTIES AUTOMOC ON)
    target_include_directories(systemd-shell-identity-test PRIVATE ${SYSTEMD_INCLUDE_DIR})
    target_link_libraries(systemd-shell-identity-test PRIVATE
        mosaic-window-identity Qt6::Test Threads::Threads)
    add_dependencies(systemd-shell-identity-test identity-client)
    add_test(NAME systemd-shell-identity COMMAND systemd-shell-identity-test)
    set_tests_properties(systemd-shell-identity PROPERTIES TIMEOUT 30)
    qt_add_executable(window-policy-test tests/windowPolicyTest.cpp)
    set_target_properties(window-policy-test PROPERTIES AUTOMOC ON)
    target_link_libraries(window-policy-test PRIVATE mosaic-window-policy Qt6::Test)
    add_test(NAME window-policy COMMAND window-policy-test)
endif()
