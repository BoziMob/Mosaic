cmake_minimum_required(VERSION 3.16)
project(Mosaic LANGUAGES CXX)

include(GNUInstallDirs)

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

find_package(Qt6 6.7 REQUIRED COMPONENTS Widgets Concurrent DBus)
qt_standard_project_setup(REQUIRES 6.7)

add_library(mosaic-notifications INTERFACE)
add_library(Mosaic::Notifications ALIAS mosaic-notifications)
set_target_properties(mosaic-notifications PROPERTIES EXPORT_NAME Notifications)
target_compile_features(mosaic-notifications INTERFACE cxx_std_17)
target_include_directories(mosaic-notifications INTERFACE
    "$<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>"
    "$<INSTALL_INTERFACE:${CMAKE_INSTALL_INCLUDEDIR}>")
target_link_libraries(mosaic-notifications INTERFACE Qt6::DBus)

install(TARGETS mosaic-notifications EXPORT MosaicNotificationsTargets)
install(EXPORT MosaicNotificationsTargets NAMESPACE Mosaic::
    DESTINATION "${CMAKE_INSTALL_LIBDIR}/cmake/MosaicNotifications")
install(FILES cmake/MosaicNotificationsConfig.cmake
    DESTINATION "${CMAKE_INSTALL_LIBDIR}/cmake/MosaicNotifications")
install(FILES include/mosaic/NotificationClient.h DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}/mosaic")

qt_add_library(shell-core STATIC
    src/applicationManager/ApplicationProcessRunner.cpp src/applicationManager/ApplicationProcessRunner.h
    src/applicationManager/ApplicationController.cpp src/applicationManager/ApplicationController.h
    src/applicationManager/ApplicationCatalog.cpp src/applicationManager/ApplicationCatalog.h
    src/applicationManager/ApplicationInfo.h
    src/notifications/NotificationController.cpp src/notifications/NotificationController.h
    src/session/sessionController.cpp src/session/sessionController.h
    src/auth/AuthenticationBackend.h)
target_include_directories(shell-core PUBLIC src/applicationManager src/notifications src/session src/auth)
target_link_libraries(shell-core PUBLIC Qt6::Core)
target_compile_options(shell-core PRIVATE -Wall -Wextra)

qt_add_library(shell-ui STATIC
    src/ui/ApplicationPresentationState.h
    src/ui/NotificationCard.cpp src/ui/NotificationCard.h
    src/ui/ShellWindow.cpp src/ui/ShellWindow.h
    src/ui/LauncherPage.cpp src/ui/LauncherPage.h
    src/ui/ApplicationListWidget.cpp src/ui/ApplicationListWidget.h)
target_include_directories(shell-ui PUBLIC src/ui)
target_link_libraries(shell-ui PUBLIC Qt6::Widgets)
target_compile_options(shell-ui PRIVATE -Wall -Wextra)

qt_add_library(shell-notification-service STATIC
    src/notifications/NotificationService.cpp src/notifications/NotificationService.h)
target_link_libraries(shell-notification-service PUBLIC shell-core Qt6::DBus)
target_compile_options(shell-notification-service PRIVATE -Wall -Wextra)

qt_add_executable(app src/main.cpp src/auth/PamAuthenticationBackend.cpp src/auth/PamAuthenticationBackend.h)
target_include_directories(app PRIVATE ${PAM_INCLUDE_DIR})
target_link_libraries(app PRIVATE shell-ui shell-notification-service Qt6::Concurrent ${PAM_LIBRARY})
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

    qt_add_executable(notification-controller-test tests/notificationControllerTest.cpp)
    target_link_libraries(notification-controller-test PRIVATE shell-core Qt6::Test)
    add_test(NAME notification-controller COMMAND notification-controller-test)

    find_program(DBUS_DAEMON_EXECUTABLE dbus-daemon)
    if(DBUS_DAEMON_EXECUTABLE)
        qt_add_executable(notification-service-test tests/notificationServiceTest.cpp)
        target_link_libraries(notification-service-test PRIVATE
            shell-notification-service Mosaic::Notifications Qt6::Test)
        target_compile_definitions(notification-service-test PRIVATE
            "DBUS_DAEMON_EXECUTABLE=\"${DBUS_DAEMON_EXECUTABLE}\""
            "NOTIFICATION_POLICY_PATH=\"${CMAKE_CURRENT_SOURCE_DIR}/../yocto/layers/meta-mosaic/recipes-shell/shell/files/org.mosaic.Notifications.conf\"")
        add_test(NAME notification-service COMMAND notification-service-test)
        set_tests_properties(notification-service PROPERTIES TIMEOUT 30)
    endif()

    qt_add_executable(application-catalog-test tests/applicationCatalogTest.cpp)
    target_link_libraries(application-catalog-test PRIVATE shell-core Qt6::Test)
    add_test(NAME application-catalog COMMAND application-catalog-test)

    qt_add_executable(application-controller-test tests/applicationControllerTest.cpp)
    target_link_libraries(application-controller-test PRIVATE shell-core Qt6::Test)
    add_test(NAME application-controller COMMAND application-controller-test)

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
