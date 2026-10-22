if(NOT WIN32)
    return()
endif()
if(NOT MINGW)
    message(FATAL_ERROR "Standalone Windows imports require the matching MinGW toolchain")
endif()

find_package(Qt6 REQUIRED COMPONENTS Svg)
find_package(Python3 REQUIRED COMPONENTS Interpreter)
find_program(HOST_DLLTOOL NAMES ${CMAKE_C_COMPILER_TARGET}-dlltool x86_64-w64-mingw32-dlltool REQUIRED)

# These objects describe exports only. They are never linked into the plugin.
# Every public QObject interface and the host's public palette implementation,
# so any SDK signal, meta-object or palette function resolves.
set(silent_sdk_objects)
foreach(header account feed host keys module signer storage theme transactions)
    list(APPEND silent_sdk_objects "${SILENT_SDK}/src/interfaces/${header}.h")
endforeach()
add_library(silent_sdk_symbols OBJECT "${CMAKE_CURRENT_LIST_DIR}/HostSymbol.cpp"
    "${SILENT_SDK}/src/theme/Palette.cpp" ${silent_sdk_objects})
target_include_directories(silent_sdk_symbols PRIVATE "${SILENT_SDK}/src")
target_link_libraries(silent_sdk_symbols PRIVATE Qt6::Core Qt6::Gui Qt6::Widgets)
set(SILENT_HOST_IMPORT_LIB "${CMAKE_BINARY_DIR}/libsilent_host_imports.a")
set(host_qt_archives)
foreach(component Core Gui Widgets Svg)
    get_target_property(qt_type Qt6::${component} TYPE)
    if(NOT qt_type STREQUAL "STATIC_LIBRARY")
        message(FATAL_ERROR "Windows imports require matching static Qt archives")
    endif()
    list(APPEND host_qt_archives "$<TARGET_FILE:Qt6::${component}>")
endforeach()
add_custom_command(OUTPUT "${SILENT_HOST_IMPORT_LIB}"
    COMMAND Python3::Interpreter -I "${CMAKE_CURRENT_LIST_DIR}/host_imports.py"
        --nm "${CMAKE_NM}" --dlltool "${HOST_DLLTOOL}"
        --output "${SILENT_HOST_IMPORT_LIB}" $<TARGET_OBJECTS:silent_sdk_symbols> ${host_qt_archives}
    DEPENDS silent_sdk_symbols $<TARGET_OBJECTS:silent_sdk_symbols> ${host_qt_archives}
        "${CMAKE_CURRENT_LIST_DIR}/host_imports.py"
    COMMAND_EXPAND_LISTS VERBATIM)
add_custom_target(silent_host_imports DEPENDS "${SILENT_HOST_IMPORT_LIB}")
