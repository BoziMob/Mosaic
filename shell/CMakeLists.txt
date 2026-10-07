cmake_minimum_required(VERSION 3.16)

project(Mosaic LANGUAGES CXX)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_path(PAM_INCLUDE_DIR NAMES security/pam_appl.h)
find_library(PAM_LIBRARY NAMES pam)
if(NOT PAM_INCLUDE_DIR OR NOT PAM_LIBRARY)
    message(FATAL_ERROR "PAM development files not found. Install libpam0g-dev on Ubuntu, or provide PAM in the target sysroot.")
endif()

find_package(Qt6 6.5 REQUIRED COMPONENTS Quick QuickControls2 Concurrent)
qt_standard_project_setup(REQUIRES 6.5)

qt_add_executable(app src/main.cpp)

set_source_files_properties(qml/Main.qml PROPERTIES QT_RESOURCE_ALIAS Main.qml)

qt_add_qml_module(app
    URI Mosaic
    QML_FILES 
      qml/Main.qml
      qml/Shell.qml
      qml/LockScreen.qml
      qml/HomeScreen.qml
    SOURCES
      src/session/sessionController.h
      src/session/sessionController.cpp

      src/auth/AuthenticationBackend.h
      src/auth/PamAuthenticationBackend.h
      src/auth/PamAuthenticationBackend.cpp
)

target_include_directories(app PRIVATE src/session src/auth ${PAM_INCLUDE_DIR})

target_link_libraries(app PRIVATE Qt6::Quick Qt6::QuickControls2 Qt6::Concurrent ${PAM_LIBRARY})
target_compile_options(app PRIVATE -Wall -Wextra)
