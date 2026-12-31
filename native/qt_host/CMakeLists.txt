cmake_minimum_required(VERSION 3.24)
project(ScanMasterQtHost LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

if(NOT DEFINED QT6_SDK_DIR)
    set(QT6_SDK_DIR "$ENV{QT6_SDK_DIR}" CACHE PATH "Qt 6.11.2 SDK root")
endif()
if(NOT QT6_SDK_DIR)
    # Fall back to the BookMaster-built SDK on this workstation.
    set(QT6_SDK_DIR "D:/Projects/BookMaster/build/qt-sdk" CACHE PATH "Qt 6.11.2 SDK root" FORCE)
endif()
list(PREPEND CMAKE_PREFIX_PATH "${QT6_SDK_DIR}")

find_package(Qt6 6.11 REQUIRED COMPONENTS Core Gui Widgets)

add_library(scanmaster_qt_host SHARED
    src/qt_host.cpp
    src/qt_host.h
    src/qt_host_api.cpp
    include/scanmaster_qt_host.h
)

target_include_directories(scanmaster_qt_host
    PUBLIC ${CMAKE_CURRENT_SOURCE_DIR}/include
    PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src
)

target_compile_definitions(scanmaster_qt_host PRIVATE SCANMASTER_QT_HOST_BUILDING_DLL)

target_link_libraries(scanmaster_qt_host PRIVATE
    Qt6::Core Qt6::Gui Qt6::Widgets
    user32 gdi32 comctl32 oleacc
)

set_target_properties(scanmaster_qt_host PROPERTIES
    OUTPUT_NAME "ScanMaster.Editor.QtHost"
    WINDOWS_EXPORT_ALL_SYMBOLS OFF
    CXX_VISIBILITY_PRESET hidden
)

if(WIN32)
    target_compile_definitions(scanmaster_qt_host PRIVATE
        UNICODE _UNICODE
        WIN32_LEAN_AND_MEAN
        NOMINMAX
    )
endif()

# Small spike-test executable that exercises the shim with a plain Win32
# window and a Win32 GetMessage loop (no QApplication::exec).
add_executable(qt_host_spike WIN32 spike/spike_main.cpp)
target_link_libraries(qt_host_spike PRIVATE scanmaster_qt_host user32)
target_include_directories(qt_host_spike PRIVATE include)

# Pure Qt baseline: QApplication + QTextEdit + exec(). No shim, no
# reparenting. Confirms what Qt itself does for accessibility.
add_executable(pure_qt_edit WIN32 spike/pure_qt_main.cpp)
target_link_libraries(pure_qt_edit PRIVATE Qt6::Core Qt6::Gui Qt6::Widgets)

# Caret movement over typeset equations (trial): drives the shim with real key events.
add_executable(eq_nav_test spike/eq_nav_test.cpp)
target_link_libraries(eq_nav_test PRIVATE scanmaster_qt_host Qt6::Core Qt6::Gui Qt6::Widgets)

add_executable(word_move_test spike/word_move_test.cpp)
target_link_libraries(word_move_test PRIVATE scanmaster_qt_host Qt6::Core Qt6::Gui Qt6::Widgets)
