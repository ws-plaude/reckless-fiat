cmake_minimum_required(VERSION 3.22)
project(silent_fiat VERSION 0.1.0 LANGUAGES C CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_AUTOMOC ON)
set(CMAKE_AUTOGEN_PARALLEL 1)
set_property(GLOBAL PROPERTY JOB_POOLS compile_serial=1)
set(CMAKE_JOB_POOL_COMPILE compile_serial)
find_package(Qt6 REQUIRED COMPONENTS Core Gui Widgets)
find_package(Threads REQUIRED)
find_package(Python3 REQUIRED COMPONENTS Interpreter)
find_program(CARGO cargo REQUIRED)
set(FIAT_TLS_ENV)
if(NOT WIN32 AND NOT APPLE)
    option(FIAT_STATIC_OPENSSL "Link native TLS against static OpenSSL" OFF)
    set(OPENSSL_USE_STATIC_LIBS ${FIAT_STATIC_OPENSSL})
    find_package(OpenSSL REQUIRED)
    get_filename_component(FIAT_OPENSSL_LIB_DIR "${OPENSSL_SSL_LIBRARY}" DIRECTORY)
    if(FIAT_STATIC_OPENSSL)
        set(FIAT_OPENSSL_STATIC 1)
    else()
        set(FIAT_OPENSSL_STATIC 0)
    endif()
    set(FIAT_TLS_ENV OPENSSL_NO_VENDOR=1 OPENSSL_STATIC=${FIAT_OPENSSL_STATIC}
        OPENSSL_INCLUDE_DIR=${OPENSSL_INCLUDE_DIR} OPENSSL_LIB_DIR=${FIAT_OPENSSL_LIB_DIR})
endif()
set(RECKLESS_SDK "${CMAKE_CURRENT_SOURCE_DIR}/sdk/include")
include(cmake/HostImports.cmake)
set(RUST_TARGET "" CACHE STRING "Rust target matching the C++ toolchain")
set(RUST_PROFILE "dev" CACHE STRING "Cargo profile: dev or release")
include(cmake/ValidateAppleTarget.cmake)
if(APPLE)
    fiat_validate_apple_target("${CMAKE_OSX_ARCHITECTURES}" "${RUST_TARGET}")
endif()
if(CMAKE_CROSSCOMPILING AND NOT RUST_TARGET)
    message(FATAL_ERROR "Cross builds require RUST_TARGET")
endif()
if(NOT RUST_PROFILE MATCHES "^(dev|release)$")
    message(FATAL_ERROR "RUST_PROFILE must be dev or release")
endif()
set(RUST_ARGS --profile "${RUST_PROFILE}")
set(RUST_SUBDIR "")
if(RUST_TARGET)
    list(APPEND RUST_ARGS --target "${RUST_TARGET}")
    set(RUST_SUBDIR "${RUST_TARGET}/")
endif()
if(RUST_PROFILE STREQUAL "dev")
    string(APPEND RUST_SUBDIR "debug")
else()
    string(APPEND RUST_SUBDIR "release")
endif()
if(MSVC)
    set(RUST_NAME "silent_fiat.lib")
else()
    set(RUST_NAME "libsilent_fiat.a")
endif()

function(add_fiat_rust target directory)
    set(library "${directory}/${RUST_SUBDIR}/${RUST_NAME}")
    # Cargo tracks generated lockfiles and all Rust inputs on every build.
    add_custom_target(${target}
        COMMAND ${CMAKE_COMMAND} -E env CARGO_BUILD_JOBS=1 CMAKE_BUILD_PARALLEL_LEVEL=1
            CARGO_TARGET_DIR=${directory} CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic
            CC=${CMAKE_C_COMPILER} CXX=${CMAKE_CXX_COMPILER}
            ${FIAT_TLS_ENV}
            ${CARGO} build --locked -j 1 --manifest-path "${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml" ${RUST_ARGS} ${ARGN}
        BYPRODUCTS "${library}" "${directory}/cxxbridge/silent-fiat/src/lib.rs.h"
        WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}" JOB_POOL compile_serial VERBATIM)
endfunction()

function(fiat_native_libraries target)
    target_link_libraries(${target} PRIVATE Threads::Threads ${CMAKE_DL_LIBS})
    if(APPLE)
        target_link_libraries(${target} PRIVATE "-framework Security" "-framework CoreFoundation")
    elseif(WIN32)
        target_link_libraries(${target} PRIVATE ws2_32 userenv bcrypt ntdll advapi32 crypt32 secur32 iphlpapi)
    else()
        target_link_libraries(${target} PRIVATE OpenSSL::SSL OpenSSL::Crypto m)
    endif()
endfunction()

function(add_fiat_plugin target rust_target rust_dir)
    add_library(${target} SHARED cpp/FiatPlugin.cpp cpp/FiatPlugin.h cpp/fiat.json)
    add_dependencies(${target} ${rust_target})
    set_target_properties(${target} PROPERTIES CXX_VISIBILITY_PRESET hidden VISIBILITY_INLINES_HIDDEN YES
        LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/${target}" RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/${target}")
    target_include_directories(${target} PRIVATE "${RECKLESS_SDK}/src" "${RECKLESS_SDK}/lib/qontrol/src"
        "${rust_dir}/cxxbridge")
    foreach(component Core Gui Widgets)
        get_target_property(qt_includes Qt6::${component} INTERFACE_INCLUDE_DIRECTORIES)
        get_target_property(qt_definitions Qt6::${component} INTERFACE_COMPILE_DEFINITIONS)
        target_include_directories(${target} PRIVATE ${qt_includes})
        target_compile_definitions(${target} PRIVATE ${qt_definitions})
    endforeach()
    target_link_libraries(${target} PRIVATE "${rust_dir}/${RUST_SUBDIR}/${RUST_NAME}")
    fiat_native_libraries(${target})
    if(APPLE)
        target_link_options(${target} PRIVATE "-undefined" "dynamic_lookup"
            "-Wl,-exported_symbol,_qt_plugin_instance" "-Wl,-exported_symbol,_qt_plugin_query_metadata_v2")
    elseif(WIN32)
        add_dependencies(${target} reckless_host_imports)
        target_link_libraries(${target} PRIVATE "${RECKLESS_HOST_IMPORT_LIB}")
    else()
        target_link_options(${target} PRIVATE "-Wl,--allow-shlib-undefined" "-Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/cmake/exports.map")
        set_property(TARGET ${target} APPEND PROPERTY LINK_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/cmake/exports.map")
    endif()
endfunction()

add_fiat_rust(fiat_rust "${CMAKE_BINARY_DIR}/cargo")
add_fiat_plugin(fiat fiat_rust "${CMAKE_BINARY_DIR}/cargo")

# The single importable bundle. Its compatibility block comes from the built library's
# Qt metadata and must match the Qt and plugin IID this build used.
file(STRINGS "${RECKLESS_SDK}/src/interfaces/module.h" iid_line REGEX "^#define RECKLESS_IPlugin_IID ")
string(REGEX REPLACE "^#define RECKLESS_IPlugin_IID \"([^\"]+)\"$" "\\1" FIAT_IID "${iid_line}")
if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    set(FIAT_TARGET_OS linux)
elseif(CMAKE_SYSTEM_NAME STREQUAL "Windows")
    set(FIAT_TARGET_OS windows)
elseif(CMAKE_SYSTEM_NAME STREQUAL "Darwin")
    set(FIAT_TARGET_OS macos)
else()
    message(FATAL_ERROR "Unsupported plugin target OS ${CMAKE_SYSTEM_NAME}")
endif()
if(NOT FIAT_IID OR NOT DEFINED Qt6Core_VERSION_MINOR)
    message(FATAL_ERROR "Cannot determine the SDK plugin IID or the Qt Core version")
endif()
get_property(multi_config GLOBAL PROPERTY GENERATOR_IS_MULTI_CONFIG)
if(multi_config)
    set(FIAT_BUNDLE "${CMAKE_BINARY_DIR}/$<CONFIG>/fiat.reckless")
else()
    set(FIAT_BUNDLE "${CMAKE_BINARY_DIR}/fiat.reckless")
endif()
add_custom_command(OUTPUT "${FIAT_BUNDLE}"
    COMMAND Python3::Interpreter -I "${CMAKE_CURRENT_SOURCE_DIR}/scripts/bundle.py"
        --metadata "${CMAKE_CURRENT_SOURCE_DIR}/cpp/fiat.json" --version "${PROJECT_VERSION}"
        --library "$<TARGET_FILE:fiat>" --iid "${FIAT_IID}"
        --qt-version "${Qt6Core_VERSION_MAJOR}.${Qt6Core_VERSION_MINOR}" --target-os ${FIAT_TARGET_OS}
        --output "${FIAT_BUNDLE}"
    DEPENDS fiat "$<TARGET_FILE:fiat>" "${CMAKE_CURRENT_SOURCE_DIR}/scripts/bundle.py"
        "${CMAKE_CURRENT_SOURCE_DIR}/cpp/fiat.json"
    VERBATIM)
add_custom_target(fiat_bundle ALL DEPENDS "${FIAT_BUNDLE}")
install(FILES "${FIAT_BUNDLE}" DESTINATION .)

option(FIAT_TESTS "Build local wrapper and host-loader tests" OFF)
if(FIAT_TESTS)
    if(NOT EXISTS "${RECKLESS_TEST_SOURCE_DIR}/src/host/PluginLibrary.cpp")
        message(FATAL_ERROR "Host tests require explicit RECKLESS_TEST_SOURCE_DIR")
    endif()
    set(RECKLESS_SOURCE_DIR "${RECKLESS_TEST_SOURCE_DIR}")
    set(QONTROL_SOURCE_DIR "${RECKLESS_TEST_SOURCE_DIR}/lib/qontrol" CACHE PATH
        "Pinned qontrol source for host integration")
    include(cmake/ValidateHostSdk.cmake)
    if(NOT CMAKE_SYSTEM_NAME STREQUAL "Linux")
        message(FATAL_ERROR "The host-loader test harness targets Linux")
    endif()
    find_package(Qt6 REQUIRED COMPONENTS Network Test)
    enable_testing()
    foreach(case arm64 x86_64 universal mismatch missing_target missing_architecture unsupported)
        add_test(NAME apple_target_${case} COMMAND ${CMAKE_COMMAND}
            -DCASE=${case} -P "${CMAKE_CURRENT_SOURCE_DIR}/tests/apple_target.cmake")
        if(NOT case MATCHES "^(arm64|x86_64)$")
            set_tests_properties(apple_target_${case} PROPERTIES WILL_FAIL TRUE)
        endif()
    endforeach()
    add_test(NAME fiat_bundle COMMAND Python3::Interpreter -I
        "${CMAKE_CURRENT_SOURCE_DIR}/tests/bundle_cases.py"
        "${CMAKE_CURRENT_SOURCE_DIR}/scripts/bundle.py" "$<TARGET_FILE:fiat>" "${FIAT_IID}"
        "${Qt6Core_VERSION_MAJOR}.${Qt6Core_VERSION_MINOR}" ${FIAT_TARGET_OS} "${PROJECT_VERSION}"
        "${CMAKE_CURRENT_SOURCE_DIR}/cpp/fiat.json")
    add_fiat_rust(fiat_test_rust "${CMAKE_BINARY_DIR}/cargo-test" --features test-clock,test-transport)
    add_dependencies(fiat_test_rust fiat_rust)
    add_fiat_plugin(fiat_loader_fixture fiat_test_rust "${CMAKE_BINARY_DIR}/cargo-test")
    target_compile_definitions(fiat_loader_fixture PRIVATE FIAT_TEST_TRANSPORT FIAT_LOADER_FIXTURE)
    target_include_directories(fiat_loader_fixture PRIVATE tests)
    # The host's admission and price coordinator call its Rust library. This shared
    # fixture exports only the host classes, so its CXX runtime cannot clash with the
    # backend's.
    add_library(fiat_host_fixture SHARED
        "${RECKLESS_SOURCE_DIR}/src/host/PriceFeedCoordinator.cpp" "${RECKLESS_SOURCE_DIR}/src/host/PriceFeedCoordinator.h"
        "${RECKLESS_SOURCE_DIR}/src/host/PluginLibrary.cpp" "${RECKLESS_SOURCE_DIR}/src/host/PluginLibrary.h")
    target_include_directories(fiat_host_fixture PUBLIC "${RECKLESS_SOURCE_DIR}/src" "${RECKLESS_SOURCE_DIR}/lib/include"
        "${QONTROL_SOURCE_DIR}/src" "${QONTROL_SOURCE_DIR}/include")
    target_link_libraries(fiat_host_fixture PRIVATE Qt6::Core Qt6::Gui Qt6::Widgets
        "${RECKLESS_SOURCE_DIR}/lib/libreckless.a" udev)
    target_link_options(fiat_host_fixture PRIVATE "-Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/tests/host_fixture.map")
    set_property(TARGET fiat_host_fixture APPEND PROPERTY LINK_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/tests/host_fixture.map")
    fiat_native_libraries(fiat_host_fixture)
    add_executable(fiat_wrapper_test tests/wrapper.cpp cpp/FiatPlugin.cpp cpp/FiatPlugin.h
        "${RECKLESS_SOURCE_DIR}/src/interfaces/feed.h" "${RECKLESS_SOURCE_DIR}/src/interfaces/module.h"
        "${RECKLESS_SOURCE_DIR}/src/interfaces/host.h")
    add_dependencies(fiat_wrapper_test fiat fiat_loader_fixture fiat_test_rust)
    set_target_properties(fiat_wrapper_test PROPERTIES ENABLE_EXPORTS ON)
    target_compile_definitions(fiat_wrapper_test PRIVATE FIAT_TEST_TRANSPORT FIAT_TEST_CLOCK)
    target_include_directories(fiat_wrapper_test PRIVATE cpp tests "${CMAKE_BINARY_DIR}/cargo-test/cxxbridge")
    target_link_libraries(fiat_wrapper_test PRIVATE fiat_host_fixture Qt6::Core Qt6::Gui Qt6::Widgets Qt6::Network
        Qt6::Test "${CMAKE_BINARY_DIR}/cargo-test/${RUST_SUBDIR}/${RUST_NAME}")
    fiat_native_libraries(fiat_wrapper_test)
    add_test(NAME fiat_wrapper COMMAND fiat_wrapper_test "$<TARGET_FILE:fiat>" "$<TARGET_FILE:fiat_loader_fixture>")
    set_tests_properties(fiat_wrapper PROPERTIES TIMEOUT 45 RUN_SERIAL TRUE)
endif()
