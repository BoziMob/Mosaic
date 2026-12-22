cmake_minimum_required(VERSION 3.19)
project(example LANGUAGES CXX)
include(GNUInstallDirs)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup(REQUIRES 6.5)

set(MOSAIC_APP_EXECUTABLE "hello-application" CACHE STRING "Installed application name")
if(NOT DEFINED MOSAIC_APP_ID)
    set(manifest "${CMAKE_CURRENT_SOURCE_DIR}/../mosaic-app.json")
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${manifest}")
    file(READ "${manifest}" manifest_contents)
    string(JSON MOSAIC_APP_ID GET "${manifest_contents}" id)
endif()

qt_add_executable(hello_application
    src/main.cpp
    src/mainwindow.cpp
    src/mainwindow.h
)
target_link_libraries(hello_application PRIVATE Qt6::Widgets)
target_compile_definitions(hello_application PRIVATE MOSAIC_APP_ID="${MOSAIC_APP_ID}")
set_target_properties(hello_application PROPERTIES
    OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
install(TARGETS hello_application RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
