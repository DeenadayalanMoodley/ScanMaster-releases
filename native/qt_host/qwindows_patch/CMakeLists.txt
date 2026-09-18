cmake_minimum_required(VERSION 3.24)
project(ScanMasterQtWindows LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_AUTOMOC ON)

# Mirror BookMaster's CMake exactly - same Qt sources, same
# link libraries, same plugin metadata. Only the sources we pull in
# have been patched (BookMaster's helpers + ours).
find_package(Qt6 6.11.2 EXACT REQUIRED COMPONENTS Core Gui OpenGL Widgets
    CorePrivate GuiPrivate OpenGLPrivate)

if(NOT QTBASE_SOURCE_DIR)
    message(FATAL_ERROR
        "Set QTBASE_SOURCE_DIR to the patched Qt 6.11.2 source tree "
        "(BookMaster's patch + ScanMaster's additions applied)")
endif()

set(windows "${QTBASE_SOURCE_DIR}/src/plugins/platforms/windows")
file(GLOB sources CONFIGURE_DEPENDS
    "${windows}/*.cpp" "${windows}/*.h"
    "${windows}/uiautomation/*.cpp" "${windows}/uiautomation/*.h")

qt_add_plugin(ScanMasterWindowsPlugin SHARED
    CLASS_NAME QWindowsIntegrationPlugin
    PLUGIN_TYPE platforms
    OUTPUT_NAME qwindows)
target_sources(ScanMasterWindowsPlugin PRIVATE ${sources})
target_compile_definitions(ScanMasterWindowsPlugin PRIVATE QT_NO_CAST_FROM_ASCII)
target_include_directories(ScanMasterWindowsPlugin PRIVATE
    "${windows}"
    "${QTBASE_SOURCE_DIR}/src/3rdparty/wintab")
target_link_libraries(ScanMasterWindowsPlugin PRIVATE
    Qt6::CorePrivate Qt6::GuiPrivate Qt6::OpenGLPrivate Qt6::Widgets
    advapi32 dwmapi gdi32 uxtheme imm32 ole32 oleaut32 setupapi
    shell32 shlwapi user32 winmm winspool wtsapi32 shcore comdlg32
    d3d9 runtimeobject uiautomationcore)

qt_add_resources(ScanMasterWindowsPlugin openglblacklists
    PREFIX "/qt-project.org/windows/openglblacklists"
    BASE "${windows}/openglblacklists"
    FILES "${windows}/openglblacklists/default.json")

file(GLOB cursor_images "${windows}/images/*.png")
qt_add_resources(ScanMasterWindowsPlugin cursors
    PREFIX "/qt-project.org/windows/cursors"
    BASE "${windows}"
    FILES ${cursor_images})
