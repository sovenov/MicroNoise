cmake_minimum_required(VERSION 3.22)

if(NOT CMAKE_HOST_WIN32)
    message(FATAL_ERROR "Run this script on Windows with MSVC x64 installed.")
endif()

set(revision 0b8c03b368ca609247a0cb65b0c8eb651759dd69)
set(archive_hash fcc1438a1d93feef1487d7a0b3c231286badc41b2645f260bdd4396388cf146b)
set(model_hash 522b6a64fded05bf85e58c06206eafe57ce7d94f3af58c725b17628b481d7890)
set(prefix "noise-suppression-for-voice-${revision}")

if(NOT DEFINED OUTPUT_DIRECTORY)
    set(OUTPUT_DIRECTORY "${CMAKE_CURRENT_LIST_DIR}/../../../build/rnnoise122")
endif()
if(NOT DEFINED VS_GENERATOR)
    set(VS_GENERATOR "Visual Studio 17 2022")
endif()
if(NOT DEFINED MSVC_TOOLSET)
    set(MSVC_TOOLSET v143)
endif()

function(check_hash file expected)
    file(SHA256 "${file}" actual)
    if(NOT actual STREQUAL expected)
        message(FATAL_ERROR "Unexpected SHA-256 for ${file}: ${actual}")
    endif()
endfunction()

cmake_path(ABSOLUTE_PATH OUTPUT_DIRECTORY NORMALIZE OUTPUT_VARIABLE output)
file(MAKE_DIRECTORY "${output}")
string(RANDOM LENGTH 16 ALPHABET "0123456789abcdef" build_id)

if(DEFINED SOURCE_ARCHIVE)
    cmake_path(ABSOLUTE_PATH SOURCE_ARCHIVE NORMALIZE OUTPUT_VARIABLE archive)
else()
    set(archive "${output}/source.tar.gz")
    if(NOT EXISTS "${archive}")
        set(download "${output}/source-${build_id}.download")
        file(DOWNLOAD "https://codeload.github.com/werman/noise-suppression-for-voice/tar.gz/${revision}"
            "${download}" TLS_VERIFY ON TIMEOUT 120 INACTIVITY_TIMEOUT 30 STATUS download_status)
        list(GET download_status 0 result)
        if(NOT result EQUAL 0)
            file(REMOVE "${download}")
            message(FATAL_ERROR "Source download failed: ${download_status}")
        endif()
        check_hash("${download}" "${archive_hash}")
        file(RENAME "${download}" "${archive}")
    endif()
endif()

# Verify the exact archive before extracting only its known source subtrees.
check_hash("${archive}" "${archive_hash}")
set(work "${output}/work-${build_id}")
set(source "${work}/${prefix}")
set(build "${work}/cmake")
file(ARCHIVE_EXTRACT INPUT "${archive}" DESTINATION "${work}"
    PATTERNS "${prefix}/LICENSE" "${prefix}/external/rnnoise/*" "${prefix}/src/common/*")
check_hash("${source}/external/rnnoise/src/rnnoise_data.c" "${model_hash}")

execute_process(COMMAND "${CMAKE_COMMAND}" -S "${CMAKE_CURRENT_LIST_DIR}" -B "${build}"
    -G "${VS_GENERATOR}" -A x64 -T "${MSVC_TOOLSET}" "-DWERMAN_SOURCE=${source}"
    COMMAND_ERROR_IS_FATAL ANY)
execute_process(COMMAND "${CMAKE_COMMAND}" --build "${build}" --config Release --parallel
    COMMAND_ERROR_IS_FATAL ANY)

set(dll "micronoise_rnnoise122.dll")
file(COPY_FILE "${build}/Release/${dll}" "${output}/${dll}")
file(COPY_FILE "${source}/LICENSE" "${output}/LICENSE-werman.txt")
file(COPY_FILE "${source}/external/rnnoise/COPYING" "${output}/LICENSE-rnnoise.txt")
file(SHA256 "${output}/${dll}" hash)
message(STATUS "${output}/${dll}")
message(STATUS "SHA-256 ${hash}")
