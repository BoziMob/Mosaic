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
endif()
