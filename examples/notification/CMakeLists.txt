cmake_minimum_required(VERSION 3.21)
project(MosaicNotificationExample LANGUAGES CXX)

include(GNUInstallDirs)
find_package(MosaicNotifications REQUIRED)

add_executable(mosaic-notification-example main.cpp)
target_link_libraries(mosaic-notification-example PRIVATE Mosaic::Notifications)

install(TARGETS mosaic-notification-example RUNTIME DESTINATION ${CMAKE_INSTALL_BINDIR})
