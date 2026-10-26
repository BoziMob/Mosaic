cmake_minimum_required(VERSION 3.16)
project(Mosaic LANGUAGES CXX)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_path(PAM_INCLUDE_DIR NAMES security/pam_appl.h pam/pam_appl.h)
find_library(PAM_LIBRARY NAMES pam)
if(NOT PAM_INCLUDE_DIR OR NOT PAM_LIBRARY)
    message(FATAL_ERROR "PAM development files not found")
endif()

find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets Concurrent)
qt_standard_project_setup(REQUIRES 6.5)

qt_add_library(shell-ui STATIC
    src/ShellWindow.cpp src/ShellWindow.h
    src/session/sessionController.cpp src/session/sessionController.h
    src/auth/AuthenticationBackend.h)
target_include_directories(shell-ui PUBLIC src src/session src/auth)
target_link_libraries(shell-ui PUBLIC Qt6::Widgets)
target_compile_options(shell-ui PRIVATE -Wall -Wextra)

qt_add_executable(app src/main.cpp src/auth/PamAuthenticationBackend.cpp src/auth/PamAuthenticationBackend.h)
target_include_directories(app PRIVATE ${PAM_INCLUDE_DIR})
target_link_libraries(app PRIVATE shell-ui Qt6::Concurrent ${PAM_LIBRARY})
target_compile_options(app PRIVATE -Wall -Wextra)

include(CTest)
if(BUILD_TESTING)
    find_package(Qt6 6.5 REQUIRED COMPONENTS Test)
    qt_add_executable(session-test tests/sessionTest.cpp)
    target_link_libraries(session-test PRIVATE shell-ui Qt6::Test)
    add_test(NAME session COMMAND session-test -platform offscreen)
endif()
