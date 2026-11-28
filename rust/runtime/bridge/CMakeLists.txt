cmake_minimum_required(VERSION 3.22)
project(MicroNoiseRnNoise122 LANGUAGES C CXX)

if(NOT MSVC OR NOT CMAKE_SIZEOF_VOID_P EQUAL 8)
    message(FATAL_ERROR "Use the MSVC x64 build environment.")
endif()

set(CMAKE_MSVC_RUNTIME_LIBRARY MultiThreaded)
set(CMAKE_CXX_STANDARD 14)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)

set(BUILD_TESTS OFF)
set(BUILD_AUDIO_EVAL_TOOL OFF)
set(BUILD_FOR_RELEASE OFF)
set(BUILD_RTCD ON)
set(RNNOISE_ENABLE_DEBUG_FLOAT OFF)
set(CMAKE_POLICY_DEFAULT_CMP0077 NEW)

if(NOT EXISTS "${WERMAN_SOURCE}/external/rnnoise/src/rnnoise_data.c")
    message(FATAL_ERROR "WERMAN_SOURCE must point to v1.22 source with the model unpacked.")
endif()

add_compile_definitions(WINVER=0x0601 _WIN32_WINNT=0x0601)
add_subdirectory("${WERMAN_SOURCE}/external/rnnoise" rnnoise)
add_subdirectory("${WERMAN_SOURCE}/src/common" werman_common)

add_library(micronoise_rnnoise122 SHARED RnNoise122Bridge.cpp)
target_link_libraries(micronoise_rnnoise122 PRIVATE RnNoisePluginCommon)
target_link_options(micronoise_rnnoise122 PRIVATE /SUBSYSTEM:WINDOWS,6.01)
