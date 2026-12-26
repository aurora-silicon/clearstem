cmake_minimum_required(VERSION 3.20)
project(clearstem_low_dpi_qt6 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

find_package(Qt6 REQUIRED COMPONENTS Gui GuiPrivate Quick Qml)

add_executable(probe_qt6_low_dpi src/probe_qt6_low_dpi.cpp)
target_link_libraries(probe_qt6_low_dpi PRIVATE Qt6::Gui Qt6::Quick Qt6::Qml Qt6::GuiPrivate)
