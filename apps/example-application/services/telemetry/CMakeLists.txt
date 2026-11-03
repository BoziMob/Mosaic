cmake_minimum_required(VERSION 3.16)
project(example_application_telemetry LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

include(GNUInstallDirs)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core)

add_executable(example_application_telemetry src/main.cpp)
target_link_libraries(example_application_telemetry PRIVATE Qt6::Core)
set_target_properties(example_application_telemetry PROPERTIES
    OUTPUT_NAME "example-application-telemetry"
)
install(TARGETS example_application_telemetry RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
install(FILES systemd/example-application-telemetry.service
    DESTINATION "${CMAKE_INSTALL_LIBDIR}/systemd/system"
)

include(CTest)
if(BUILD_TESTING)
    find_package(Python3 COMPONENTS Interpreter QUIET)
    if(Python3_Interpreter_FOUND)
        add_test(NAME telemetry_contract
            COMMAND "${Python3_EXECUTABLE}" "${CMAKE_CURRENT_SOURCE_DIR}/tests/test_telemetry.py"
                    "$<TARGET_FILE:example_application_telemetry>"
        )
    endif()
endif()
