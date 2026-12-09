cmake_minimum_required(VERSION 3.19)
project(example_application LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

include(GNUInstallDirs)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup(REQUIRES 6.5)

set(MOSAIC_APP_EXECUTABLE "example-application" CACHE STRING "Installed application name")
if(NOT DEFINED MOSAIC_APP_ID)
    set(manifest "${CMAKE_CURRENT_SOURCE_DIR}/../mosaic-app.json")
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${manifest}")
    file(READ "${manifest}" manifest_contents)
    string(JSON MOSAIC_APP_ID GET "${manifest_contents}" id)
endif()

qt_add_executable(example_application
    src/main.cpp
    src/imageinspectionwindow.cpp
    src/imageinspectionwindow.h
    src/frameprocessor.cpp
    src/frameworker.cpp
    src/frameview.cpp
    src/frameworker.h
    src/frameview.h
    src/frameprocessor.h
    src/telemetryreader.cpp
    src/telemetryreader.h
)
qt_add_resources(example_application "example_resources"
    PREFIX "/example"
    BASE resources
    FILES resources/about.txt
)
target_link_libraries(example_application PRIVATE Qt6::Widgets)
target_compile_definitions(example_application PRIVATE MOSAIC_APP_ID="${MOSAIC_APP_ID}")
set_target_properties(example_application PROPERTIES OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
install(TARGETS example_application RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
