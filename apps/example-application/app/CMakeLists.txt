cmake_minimum_required(VERSION 3.16)
project(example_application LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

include(GNUInstallDirs)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup(REQUIRES 6.5)

set(MOSAIC_APP_EXECUTABLE "example-application" CACHE STRING "Installed application name")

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
set_target_properties(example_application PROPERTIES OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
install(TARGETS example_application RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
