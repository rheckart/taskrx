cmake_minimum_required(VERSION 3.21)
project(taskrx-desktop LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
set(CMAKE_AUTORCC ON)

if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

set(TASKRX_FFI_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../crates/taskrx-desktop-ffi/include"
    CACHE PATH "Path containing taskrx_desktop_ffi.h")
set(TASKRX_FFI_LIB_DIR "" CACHE PATH "Directory containing libtaskrx_desktop_ffi.so")

find_package(Qt6 REQUIRED COMPONENTS Core Gui Network Qml Quick QuickControls2 Svg Test)

if(NOT EXISTS "${TASKRX_FFI_INCLUDE_DIR}/taskrx_desktop_ffi.h")
  message(FATAL_ERROR "taskrx_desktop_ffi.h not found in ${TASKRX_FFI_INCLUDE_DIR}")
endif()

set(_ffi_search_dirs
  "${TASKRX_FFI_LIB_DIR}"
  "${CMAKE_CURRENT_SOURCE_DIR}/../target/release"
  "${CMAKE_CURRENT_SOURCE_DIR}/../target/debug"
  "/usr/lib"
)
set(RESOLVED_FFI_LIB_DIR "")
foreach(_dir IN LISTS _ffi_search_dirs)
  if(_dir AND EXISTS "${_dir}/libtaskrx_desktop_ffi.so")
    set(RESOLVED_FFI_LIB_DIR "${_dir}")
    break()
  endif()
endforeach()

if(NOT RESOLVED_FFI_LIB_DIR)
  message(STATUS "taskrx-desktop: building taskrx-desktop-ffi via cargo")
  execute_process(
    COMMAND cargo build --release --locked -p taskrx-desktop-ffi
    WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/.."
    RESULT_VARIABLE _cargo_res
  )
  if(NOT _cargo_res EQUAL 0 OR NOT EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/../target/release/libtaskrx_desktop_ffi.so")
    message(FATAL_ERROR "Failed to build libtaskrx_desktop_ffi.so")
  endif()
  set(RESOLVED_FFI_LIB_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../target/release")
endif()

message(STATUS "taskrx-desktop: linking real FFI library in ${RESOLVED_FFI_LIB_DIR}")

add_library(taskrx_desktop_core STATIC
  src/theme.h
  src/theme.cpp
  src/bridge.h
  src/bridge.cpp
)
target_include_directories(taskrx_desktop_core PUBLIC
  src
  "${TASKRX_FFI_INCLUDE_DIR}"
)
target_link_directories(taskrx_desktop_core PUBLIC "${RESOLVED_FFI_LIB_DIR}")
target_link_libraries(taskrx_desktop_core PUBLIC
  taskrx_desktop_ffi
  Qt6::Core Qt6::Gui Qt6::Network Qt6::Qml Qt6::Quick Qt6::QuickControls2 Qt6::Svg
)
target_compile_options(taskrx_desktop_core PUBLIC -Wall -Wextra)

add_executable(taskrx-desktop src/main.cpp src/resources.qrc)
target_link_libraries(taskrx-desktop PRIVATE taskrx_desktop_core)
set_target_properties(taskrx-desktop PROPERTIES
  BUILD_RPATH "${RESOLVED_FFI_LIB_DIR}"
  INSTALL_RPATH "\$ORIGIN/../lib;/usr/lib"
)

enable_testing()
add_executable(taskrx_desktop_tests tests/ui_tests.cpp src/resources.qrc)
target_link_libraries(taskrx_desktop_tests PRIVATE taskrx_desktop_core Qt6::Test)
set_target_properties(taskrx_desktop_tests PROPERTIES
  BUILD_RPATH "${RESOLVED_FFI_LIB_DIR}"
)
add_test(NAME taskrx_desktop_tests COMMAND taskrx_desktop_tests)
set_tests_properties(taskrx_desktop_tests PROPERTIES ENVIRONMENT QT_QPA_PLATFORM=offscreen)

include(GNUInstallDirs)
install(TARGETS taskrx-desktop RUNTIME DESTINATION ${CMAKE_INSTALL_BINDIR})
install(FILES ../pkgbuild/taskrx-desktop.desktop DESTINATION ${CMAKE_INSTALL_DATADIR}/applications)
install(FILES ../pkgbuild/taskrx-desktop.svg DESTINATION ${CMAKE_INSTALL_DATADIR}/icons/hicolor/scalable/apps)
install(FILES ../../../LICENSE DESTINATION ${CMAKE_INSTALL_DATADIR}/licenses/taskrx-desktop)
if(NOT RESOLVED_FFI_LIB_DIR STREQUAL "/usr/lib")
  install(FILES "${RESOLVED_FFI_LIB_DIR}/libtaskrx_desktop_ffi.so" DESTINATION ${CMAKE_INSTALL_LIBDIR})
endif()
