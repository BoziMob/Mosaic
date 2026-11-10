cmake_minimum_required(VERSION 3.16)
project(example_application_tests LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets Test)
qt_standard_project_setup(REQUIRES 6.5)

enable_testing()
qt_add_executable(test_example_application
    test_example_application.cpp
    ../app/src/imageinspectionwindow.cpp
    ../app/src/imageinspectionwindow.h
    ../app/src/frameview.cpp
    ../app/src/frameview.h
    ../app/src/frameprocessor.cpp
    ../app/src/frameprocessor.h
    ../app/src/frameworker.cpp
    ../app/src/frameworker.h
    ../app/src/telemetryreader.cpp
    ../app/src/telemetryreader.h
)
qt_add_resources(test_example_application "example_resources"
    PREFIX "/example"
    BASE ../app/resources
    FILES ../app/resources/about.txt
)
target_include_directories(test_example_application PRIVATE ../app/src)
target_link_libraries(test_example_application PRIVATE Qt6::Widgets Qt6::Test)
add_test(NAME example_application_tests COMMAND test_example_application)
set_tests_properties(example_application_tests PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
