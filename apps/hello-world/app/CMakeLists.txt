cmake_minimum_required(VERSION 3.16)
project(example LANGUAGES CXX)
include(GNUInstallDirs)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup(REQUIRES 6.5)

set(MOSAIC_APP_EXECUTABLE "hello-application" CACHE STRING "Installed application name")
qt_add_executable(hello_application
    src/main.cpp
    src/mainwindow.cpp
    src/mainwindow.h
)
target_link_libraries(hello_application PRIVATE Qt6::Widgets)
set_target_properties(hello_application PROPERTIES
    OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
install(TARGETS hello_application RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
