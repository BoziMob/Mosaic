cmake_minimum_required(VERSION 3.16)
project(Mosaic LANGUAGES C CXX)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(MOSAIC_APP_METADATA_DIR "/usr/share/mosaic/apps" CACHE PATH "Installed application metadata directory")
set(MOSAIC_APP_LIFECYCLE "terminate" CACHE STRING "Application lifecycle policy")
set_property(CACHE MOSAIC_APP_LIFECYCLE PROPERTY STRINGS terminate background)
if(MOSAIC_APP_LIFECYCLE STREQUAL "terminate")
    set(lifecycle_policy Terminate)
elseif(MOSAIC_APP_LIFECYCLE STREQUAL "background")
    set(lifecycle_policy Background)
else()
    message(FATAL_ERROR "MOSAIC_APP_LIFECYCLE must be terminate or background")
endif()

find_path(PAM_INCLUDE_DIR NAMES security/pam_appl.h pam/pam_appl.h)
find_library(PAM_LIBRARY NAMES pam)
if(NOT PAM_INCLUDE_DIR OR NOT PAM_LIBRARY)
    message(FATAL_ERROR "PAM development files not found")
endif()

find_package(Qt6 6.7 REQUIRED COMPONENTS Widgets Concurrent)
qt_standard_project_setup(REQUIRES 6.7)

qt_add_library(shell-core STATIC
    src/applicationManager/ApplicationProcessRunner.cpp src/applicationManager/ApplicationProcessRunner.h
    src/applicationManager/ApplicationController.cpp src/applicationManager/ApplicationController.h
    src/applicationManager/ApplicationCatalog.cpp src/applicationManager/ApplicationCatalog.h
    src/applicationManager/ApplicationInfo.h
    src/session/sessionController.cpp src/session/sessionController.h
    src/auth/AuthenticationBackend.h)
target_include_directories(shell-core PUBLIC src/applicationManager src/session src/auth)
target_link_libraries(shell-core PUBLIC Qt6::Core)
target_compile_options(shell-core PRIVATE -Wall -Wextra)

qt_add_library(shell-ui STATIC
    src/ui/ApplicationPresentationState.h
    src/ui/ShellWindow.cpp src/ui/ShellWindow.h
    src/ui/LauncherPage.cpp src/ui/LauncherPage.h
    src/ui/ApplicationListWidget.cpp src/ui/ApplicationListWidget.h)
target_include_directories(shell-ui PUBLIC src/ui)
target_link_libraries(shell-ui PUBLIC Qt6::Widgets)
target_compile_options(shell-ui PRIVATE -Wall -Wextra)

option(MOSAIC_WAYLAND_CONTROL "Build the Mosaic Wayland control client" ON)
qt_add_library(shell-window-control STATIC
    src/windowControl/WindowControlClient.cpp src/windowControl/WindowControlClient.h
    src/windowControl/WindowController.cpp src/windowControl/WindowController.h)
target_include_directories(shell-window-control PUBLIC src/windowControl)
target_link_libraries(shell-window-control PUBLIC shell-core Qt6::Widgets)
target_compile_options(shell-window-control PRIVATE -Wall -Wextra)
if(MOSAIC_WAYLAND_CONTROL)
    find_package(Qt6 6.7 REQUIRED COMPONENTS WaylandClient GuiPrivate)
    find_package(PkgConfig REQUIRED)
    pkg_check_modules(WAYLAND_CLIENT REQUIRED IMPORTED_TARGET wayland-client)
    find_program(WAYLAND_SCANNER wayland-scanner REQUIRED)
    set(control_protocol "${CMAKE_CURRENT_SOURCE_DIR}/../compositor/protocol/mosaic-window-manager-v1.xml")
    set(control_header "${CMAKE_CURRENT_BINARY_DIR}/mosaic-window-manager-v1-client-protocol.h")
    set(control_source "${CMAKE_CURRENT_BINARY_DIR}/mosaic-window-manager-v1-protocol.c")
    add_custom_command(OUTPUT "${control_header}" "${control_source}"
        COMMAND "${WAYLAND_SCANNER}" client-header "${control_protocol}" "${control_header}"
        COMMAND "${WAYLAND_SCANNER}" private-code "${control_protocol}" "${control_source}"
        DEPENDS "${control_protocol}" VERBATIM)
    target_sources(shell-window-control PRIVATE "${control_header}" "${control_source}")
    target_include_directories(shell-window-control PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
    target_compile_definitions(shell-window-control PRIVATE MOSAIC_WAYLAND_CONTROL)
    target_link_libraries(shell-window-control PRIVATE Qt6::WaylandClient Qt6::GuiPrivate PkgConfig::WAYLAND_CLIENT)
endif()

qt_add_executable(app src/main.cpp src/auth/PamAuthenticationBackend.cpp src/auth/PamAuthenticationBackend.h)
target_include_directories(app PRIVATE ${PAM_INCLUDE_DIR})
target_link_libraries(app PRIVATE shell-ui shell-core shell-window-control Qt6::Concurrent ${PAM_LIBRARY})
target_compile_definitions(app PRIVATE
    "MOSAIC_APP_METADATA_DIR=\"${MOSAIC_APP_METADATA_DIR}\""
    "MOSAIC_APP_POLICY=${lifecycle_policy}")
target_compile_options(app PRIVATE -Wall -Wextra)

include(CTest)
if(BUILD_TESTING)
    find_package(Qt6 6.7 REQUIRED COMPONENTS Test)
    qt_add_executable(session-test tests/sessionTest.cpp)
    target_link_libraries(session-test PRIVATE shell-core Qt6::Test)
    add_test(NAME session COMMAND session-test)

    qt_add_executable(window-controller-test tests/windowControllerTest.cpp)
    target_link_libraries(window-controller-test PRIVATE shell-window-control Qt6::Test)
    add_test(NAME window-controller COMMAND window-controller-test)

    qt_add_executable(application-catalog-test tests/applicationCatalogTest.cpp)
    target_link_libraries(application-catalog-test PRIVATE shell-core Qt6::Test)
    add_test(NAME application-catalog COMMAND application-catalog-test)

    qt_add_executable(application-controller-test tests/applicationControllerTest.cpp)
    target_link_libraries(application-controller-test PRIVATE shell-core Qt6::Test)
    add_test(NAME application-controller COMMAND application-controller-test)

    qt_add_executable(shell-window-test tests/shellWindowTest.cpp)
    target_link_libraries(shell-window-test PRIVATE shell-ui shell-core Qt6::Test)
    add_test(NAME shell-window COMMAND shell-window-test -platform offscreen)

    qt_add_executable(process-runner-child tests/processRunnerChild.cpp)
    target_link_libraries(process-runner-child PRIVATE Qt6::Core)
    qt_add_executable(application-process-runner-test tests/applicationProcessRunnerTest.cpp)
    target_link_libraries(application-process-runner-test PRIVATE shell-core Qt6::Test)
    add_dependencies(application-process-runner-test process-runner-child)
    add_test(NAME application-process-runner COMMAND application-process-runner-test)

    qt_add_executable(graphical-runner-child tests/graphicalRunnerChild.cpp)
    target_link_libraries(graphical-runner-child PRIVATE Qt6::Widgets)
    qt_add_executable(application-request-test tests/applicationRequestTest.cpp)
    target_link_libraries(application-request-test PRIVATE shell-ui shell-core Qt6::Test)
    add_dependencies(application-request-test process-runner-child graphical-runner-child)
    add_test(NAME application-request COMMAND application-request-test -platform offscreen)
    set_tests_properties(application-request PROPERTIES TIMEOUT 30)
endif()
