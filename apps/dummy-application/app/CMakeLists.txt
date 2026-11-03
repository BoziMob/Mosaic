cmake_minimum_required(VERSION 3.16)
project(dummy_application LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

include(GNUInstallDirs)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup(REQUIRES 6.5)

set(MOSAIC_APP_EXECUTABLE "dummy-application" CACHE STRING "Installed application name")

qt_add_executable(dummy_application
    src/main.cpp
    src/frameprocessor.cpp
    src/frameworker.cpp
    src/frameview.cpp
    src/frameworker.h
    src/frameview.h
    src/frameprocessor.h
)
target_link_libraries(dummy_application PRIVATE Qt6::Widgets)
set_target_properties(dummy_application PROPERTIES OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
install(TARGETS dummy_application RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
