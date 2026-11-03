cmake_minimum_required(VERSION 3.16)
project(dummy_application_tests LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(Qt6 6.5 REQUIRED COMPONENTS Core Gui Test)
qt_standard_project_setup(REQUIRES 6.5)

enable_testing()
qt_add_executable(test_dummy_application
    test_dummy_application.cpp
    ../app/src/frameprocessor.cpp
    ../app/src/frameprocessor.h
    ../app/src/frameworker.cpp
    ../app/src/frameworker.h
)
target_include_directories(test_dummy_application PRIVATE ../app/src)
target_link_libraries(test_dummy_application PRIVATE Qt6::Core Qt6::Gui Qt6::Test)
add_test(NAME dummy_application_tests COMMAND test_dummy_application)
set_tests_properties(dummy_application_tests PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
