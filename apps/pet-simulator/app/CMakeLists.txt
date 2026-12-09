cmake_minimum_required(VERSION 3.16)
project(pet_simulator LANGUAGES CXX)
include(GNUInstallDirs)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup(REQUIRES 6.5)

set(MOSAIC_APP_EXECUTABLE "pet-simulator-application" CACHE STRING "Installed application name")
qt_add_executable(pet_simulator_application
    src/main.cpp
    src/mainwindow.cpp
    src/mainwindow.h
)
if(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/resources/pet.png")
    qt_add_resources(pet_simulator_application "pet_resources"
        PREFIX "/pet-simulator"
        BASE resources
        FILES resources/pet.png
    )
endif()
target_link_libraries(pet_simulator_application PRIVATE Qt6::Widgets)
set_target_properties(pet_simulator_application PROPERTIES
    OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
install(TARGETS pet_simulator_application RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
