cmake_minimum_required(VERSION 3.22)
project(nle_engine VERSION 0.1.0 LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)

option(NLE_ENABLE_FFMPEG "Enable FFmpeg hardware-accelerated decoding/muxing if dev libraries are present" ON)
option(NLE_ENABLE_MINIAUDIO "Enable miniaudio live audio device output" ON)
option(NLE_BUILD_TESTS "Build C++20 CTest unit tests" ON)

# Locate optional FFmpeg development headers & libraries
set(NLE_FFMPEG_FOUND FALSE)
set(NLE_FFMPEG_BIN_DIR "")
if(NLE_ENABLE_FFMPEG)
    set(_ffmpeg_hints "")
    if(DEFINED ENV{FFMPEG_DIR} AND NOT "$ENV{FFMPEG_DIR}" STREQUAL "")
        list(APPEND _ffmpeg_hints "$ENV{FFMPEG_DIR}")
    endif()
    if(DEFINED FFMPEG_DIR AND NOT "${FFMPEG_DIR}" STREQUAL "")
        list(APPEND _ffmpeg_hints "${FFMPEG_DIR}")
    endif()
    if(NOT _ffmpeg_hints)
        set(_auto_ffmpeg_dir "${CMAKE_CURRENT_SOURCE_DIR}/../../.ffmpeg")
        if(EXISTS "${_auto_ffmpeg_dir}/include/libavcodec/avcodec.h")
            list(APPEND _ffmpeg_hints "${_auto_ffmpeg_dir}")
        endif()
    endif()

    find_path(FFMPEG_INCLUDE_DIR libavcodec/avcodec.h
        HINTS ${_ffmpeg_hints}
        PATH_SUFFIXES include
    )
    find_library(AVCODEC_LIB NAMES avcodec HINTS ${_ffmpeg_hints} PATH_SUFFIXES lib lib64)
    find_library(AVFORMAT_LIB NAMES avformat HINTS ${_ffmpeg_hints} PATH_SUFFIXES lib lib64)
    find_library(AVUTIL_LIB NAMES avutil HINTS ${_ffmpeg_hints} PATH_SUFFIXES lib lib64)
    find_library(SWSCALE_LIB NAMES swscale HINTS ${_ffmpeg_hints} PATH_SUFFIXES lib lib64)
    find_library(SWRESAMPLE_LIB NAMES swresample HINTS ${_ffmpeg_hints} PATH_SUFFIXES lib lib64)

    if(FFMPEG_INCLUDE_DIR AND AVCODEC_LIB AND AVFORMAT_LIB AND AVUTIL_LIB AND SWSCALE_LIB AND SWRESAMPLE_LIB)
        set(NLE_FFMPEG_FOUND TRUE)
        get_filename_component(_ffmpeg_root_dir "${FFMPEG_INCLUDE_DIR}" DIRECTORY)
        if(EXISTS "${_ffmpeg_root_dir}/bin")
            set(NLE_FFMPEG_BIN_DIR "${_ffmpeg_root_dir}/bin")
        endif()
        message(STATUS "[nle_engine] FFmpeg detected: ${FFMPEG_INCLUDE_DIR}")
    else()
        message(STATUS "[nle_engine] FFmpeg dev libraries not found; building without FFmpeg backend (synthetic & processing kernels active)")
    endif()
endif()

# Locate optional single-header miniaudio.h
set(NLE_MINIAUDIO_FOUND FALSE)
set(NLE_MINIAUDIO_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/third_party/miniaudio")
if(NLE_ENABLE_MINIAUDIO)
    if(EXISTS "${NLE_MINIAUDIO_INCLUDE_DIR}/miniaudio.h")
        set(NLE_MINIAUDIO_FOUND TRUE)
        message(STATUS "[nle_engine] miniaudio detected: ${NLE_MINIAUDIO_INCLUDE_DIR}/miniaudio.h")
    else()
        message(STATUS "[nle_engine] miniaudio.h not found; building without live audio device output")
    endif()
endif()

add_library(nle_engine STATIC
    src/media/media_engine.cpp
    src/audio/audio_engine.cpp
    src/audio/audio_device_miniaudio.cpp
    src/audio/vst3_host.cpp
    src/processing/color_processing.cpp
    src/processing/matting_engine.cpp
    src/processing/subtitle_engine.cpp
    src/c_api.cpp
)

target_include_directories(nle_engine
    PUBLIC
        $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
        $<INSTALL_INTERFACE:include>
    PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/src
)

if(NLE_FFMPEG_FOUND)
    target_compile_definitions(nle_engine PRIVATE NLE_HAS_FFMPEG=1)
    target_include_directories(nle_engine SYSTEM PRIVATE ${FFMPEG_INCLUDE_DIR})
    target_link_libraries(nle_engine PUBLIC
        ${AVFORMAT_LIB}
        ${AVCODEC_LIB}
        ${AVUTIL_LIB}
        ${SWSCALE_LIB}
        ${SWRESAMPLE_LIB}
    )
endif()

if(NLE_MINIAUDIO_FOUND)
    target_compile_definitions(nle_engine PRIVATE NLE_HAS_MINIAUDIO=1)
    target_include_directories(nle_engine SYSTEM PRIVATE ${NLE_MINIAUDIO_INCLUDE_DIR})
    if(WIN32)
        target_link_libraries(nle_engine PUBLIC ole32 winmm uuid)
    elseif(UNIX AND NOT APPLE)
        target_link_libraries(nle_engine PUBLIC pthread dl m)
    endif()
endif()

if(MSVC)
    target_compile_options(nle_engine PRIVATE
        /std:c++20 /W4 /EHsc /permissive-
        $<$<CONFIG:Release>:/O2>
    )
else()
    target_compile_options(nle_engine PRIVATE
        -Wall -Wextra -Wpedantic
        $<$<CONFIG:Release>:-O3>
    )
endif()

# Install targets for seamless Rust build.rs (cmake crate) consumption
install(TARGETS nle_engine
    ARCHIVE DESTINATION lib
    LIBRARY DESTINATION lib
    RUNTIME DESTINATION bin
)
install(FILES include/nle_engine_c_api.h DESTINATION include)

if(NLE_BUILD_TESTS)
    enable_testing()
    add_executable(nle_engine_tests tests/test_engine.cpp)
    target_link_libraries(nle_engine_tests PRIVATE nle_engine)
    if(MSVC)
        target_compile_options(nle_engine_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_engine_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_engine_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_engine_unit_tests COMMAND nle_engine_tests)
    if(WIN32 AND NLE_FFMPEG_FOUND AND NOT "${NLE_FFMPEG_BIN_DIR}" STREQUAL "")
        target_compile_definitions(nle_engine_tests PRIVATE NLE_FFMPEG_BIN_DIR="${NLE_FFMPEG_BIN_DIR}")
        file(GLOB _ffmpeg_runtime_dlls
            "${NLE_FFMPEG_BIN_DIR}/avcodec-*.dll"
            "${NLE_FFMPEG_BIN_DIR}/avformat-*.dll"
            "${NLE_FFMPEG_BIN_DIR}/avutil-*.dll"
            "${NLE_FFMPEG_BIN_DIR}/swscale-*.dll"
            "${NLE_FFMPEG_BIN_DIR}/swresample-*.dll"
        )
        foreach(_dll ${_ffmpeg_runtime_dlls})
            add_custom_command(TARGET nle_engine_tests POST_BUILD
                COMMAND ${CMAKE_COMMAND} -E copy_if_different "${_dll}" "$<TARGET_FILE_DIR:nle_engine_tests>"
            )
        endforeach()
    endif()
endif()
