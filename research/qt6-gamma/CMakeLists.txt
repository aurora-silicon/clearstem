cmake_minimum_required(VERSION 3.20)
project(qt6_gamma_probes LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 REQUIRED COMPONENTS Core Gui Widgets Quick Qml GuiPrivate)
find_package(PkgConfig REQUIRED)
pkg_check_modules(FREETYPE REQUIRED IMPORTED_TARGET freetype2)

add_executable(probe_qt6_widgets src/probe_qt6_widgets.cpp)
target_link_libraries(probe_qt6_widgets PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::GuiPrivate
    Qt6::Widgets
    PkgConfig::FREETYPE
)

add_executable(probe_qt6_quick src/probe_qt6_quick.cpp)
target_link_libraries(probe_qt6_quick PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::GuiPrivate
    Qt6::Quick
    Qt6::Qml
    PkgConfig::FREETYPE
)
