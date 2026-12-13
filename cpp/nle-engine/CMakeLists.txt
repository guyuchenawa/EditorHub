cmake_minimum_required(VERSION 3.22)
project(nle_engine VERSION 1.0.1 LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)

option(NLE_ENABLE_FFMPEG "Enable FFmpeg hardware-accelerated decoding/muxing if dev libraries are present" ON)
option(NLE_ENABLE_MINIAUDIO "Enable miniaudio live audio device output" ON)
option(NLE_ENABLE_TSF "Enable TinySoundFont (.sf2) MIDI synthesis if tsf.h is present" ON)
option(NLE_ENABLE_STB_IMAGE_WRITE "Enable stb_image_write PNG encoding if stb_image_write.h is present" ON)
option(NLE_ENABLE_STB_IMAGE "Enable stb_image PNG/JPG/BMP decoding if stb_image.h is present" ON)
option(NLE_ENABLE_POCKETFFT "Enable PocketFFT STFT spectral analysis if pocketfft_hdronly.h is present" ON)
option(NLE_ENABLE_PUGIXML "Enable pugixml XML parsing/serialization for Adobe interop if present" ON)
option(NLE_ENABLE_MINIZ "Enable miniz Gzip/Zlib decompression for .prproj and PSD ZIP channels if present" ON)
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

# Locate optional single-header TinySoundFont (tsf.h)
set(NLE_TSF_FOUND FALSE)
set(NLE_TSF_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/third_party/tsf")
if(NLE_ENABLE_TSF AND EXISTS "${NLE_TSF_INCLUDE_DIR}/tsf.h")
    set(NLE_TSF_FOUND TRUE)
    message(STATUS "[nle_engine] TinySoundFont detected: ${NLE_TSF_INCLUDE_DIR}/tsf.h")
endif()

# Locate optional single-header stb_image_write.h & stb_image.h
set(NLE_STB_FOUND FALSE)
set(NLE_STB_IMAGE_FOUND FALSE)
set(NLE_STB_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/third_party/stb")
if(NLE_ENABLE_STB_IMAGE_WRITE AND EXISTS "${NLE_STB_INCLUDE_DIR}/stb_image_write.h")
    set(NLE_STB_FOUND TRUE)
    message(STATUS "[nle_engine] stb_image_write detected: ${NLE_STB_INCLUDE_DIR}/stb_image_write.h")
endif()
if(NLE_ENABLE_STB_IMAGE AND EXISTS "${NLE_STB_INCLUDE_DIR}/stb_image.h")
    set(NLE_STB_IMAGE_FOUND TRUE)
    message(STATUS "[nle_engine] stb_image detected: ${NLE_STB_INCLUDE_DIR}/stb_image.h")
endif()

# Locate optional single-header PocketFFT (pocketfft_hdronly.h)
set(NLE_POCKETFFT_FOUND FALSE)
set(NLE_POCKETFFT_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/third_party/pocketfft")
if(NLE_ENABLE_POCKETFFT AND EXISTS "${NLE_POCKETFFT_INCLUDE_DIR}/pocketfft_hdronly.h")
    set(NLE_POCKETFFT_FOUND TRUE)
    message(STATUS "[nle_engine] PocketFFT detected: ${NLE_POCKETFFT_INCLUDE_DIR}/pocketfft_hdronly.h")
endif()

# Locate optional pugixml (third_party/pugixml)
set(NLE_PUGIXML_FOUND FALSE)
set(NLE_PUGIXML_DIR "${CMAKE_CURRENT_SOURCE_DIR}/third_party/pugixml")
if(NLE_ENABLE_PUGIXML AND EXISTS "${NLE_PUGIXML_DIR}/pugixml.hpp" AND EXISTS "${NLE_PUGIXML_DIR}/pugixml.cpp")
    set(NLE_PUGIXML_FOUND TRUE)
    message(STATUS "[nle_engine] pugixml detected: ${NLE_PUGIXML_DIR}/pugixml.hpp")
endif()

# Locate optional miniz (third_party/miniz)
set(NLE_MINIZ_FOUND FALSE)
set(NLE_MINIZ_DIR "${CMAKE_CURRENT_SOURCE_DIR}/third_party/miniz")
if(NLE_ENABLE_MINIZ AND EXISTS "${NLE_MINIZ_DIR}/miniz.h" AND EXISTS "${NLE_MINIZ_DIR}/miniz.c")
    set(NLE_MINIZ_FOUND TRUE)
    message(STATUS "[nle_engine] miniz detected: ${NLE_MINIZ_DIR}/miniz.h")
endif()

add_library(nle_engine STATIC
    src/eval/timeline_eval.cpp
    src/media/media_engine.cpp
    src/media/native_mov_demuxer.cpp
    src/media/native_mf_decoder.cpp
    src/media/prores_entropy_decoder.cpp
    src/audio/audio_engine.cpp
    src/audio/audio_device_miniaudio.cpp
    src/audio/audio_pro_dsp.cpp
    src/audio/spectral_engine.cpp
    src/audio/spectral_processor.cpp
    src/audio/vst3_host.cpp
    src/midi/midi_engine.cpp
    src/midi/tsf_bridge.cpp
    src/processing/color_processing.cpp
    src/processing/video_pro_kernels.cpp
    src/processing/image_encode.cpp
    src/processing/matting_engine.cpp
    src/processing/subtitle_engine.cpp
    src/raster/tile_store.cpp
    src/raster/image_io.cpp
    src/raster/selection_engine.cpp
    src/raster/brush_engine.cpp
    src/raster/raster_filters.cpp
    src/raster/raster_engine.cpp
    src/encoder/encoder_engine.cpp
    src/encoder/fanout_batch.cpp
    src/encoder/watch_folder_poller.cpp
    src/interop/interop_common.cpp
    src/interop/psd_codec.cpp
    src/interop/fcp7_xml.cpp
    src/interop/edl_codec.cpp
    src/interop/prproj_importer.cpp
    src/interop/sesx_codec.cpp
    src/interop/epr_importer.cpp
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

if(WIN32)
    # Hardware MIDI I/O (winmm) + OS-native Media Foundation / D3D11 decoder (zero FFmpeg)
    target_link_libraries(nle_engine PUBLIC winmm mfplat mfreadwrite mfuuid d3d11 ole32 uuid)
endif()

if(NLE_TSF_FOUND)
    target_compile_definitions(nle_engine PRIVATE NLE_HAS_TSF=1)
    target_include_directories(nle_engine SYSTEM PRIVATE ${NLE_TSF_INCLUDE_DIR})
endif()

if(NLE_STB_FOUND)
    target_compile_definitions(nle_engine PRIVATE NLE_HAS_STB_IMAGE_WRITE=1)
    target_include_directories(nle_engine SYSTEM PRIVATE ${NLE_STB_INCLUDE_DIR})
endif()

if(NLE_STB_IMAGE_FOUND)
    target_compile_definitions(nle_engine PRIVATE NLE_HAS_STB_IMAGE=1)
    target_include_directories(nle_engine SYSTEM PRIVATE ${NLE_STB_INCLUDE_DIR})
endif()

if(NLE_POCKETFFT_FOUND)
    target_compile_definitions(nle_engine PRIVATE NLE_HAS_POCKETFFT=1)
    target_include_directories(nle_engine SYSTEM PRIVATE ${NLE_POCKETFFT_INCLUDE_DIR})
    if(CMAKE_CXX_COMPILER_ID STREQUAL "GNU")
        set_source_files_properties(src/audio/spectral_engine.cpp PROPERTIES COMPILE_OPTIONS "-Wno-maybe-uninitialized")
        set_source_files_properties(src/audio/spectral_processor.cpp PROPERTIES COMPILE_OPTIONS "-Wno-maybe-uninitialized")
    endif()
endif()
target_sources(nle_engine PRIVATE src/audio/beat_detector.cpp src/processing/fx_kernels.cpp src/processing/transform_compositor.cpp)

if(NLE_PUGIXML_FOUND)
    target_sources(nle_engine PRIVATE "${NLE_PUGIXML_DIR}/pugixml.cpp")
    target_compile_definitions(nle_engine PRIVATE NLE_HAS_PUGIXML=1)
    target_include_directories(nle_engine SYSTEM PRIVATE ${NLE_PUGIXML_DIR})
    if(NOT MSVC)
        set_source_files_properties("${NLE_PUGIXML_DIR}/pugixml.cpp" PROPERTIES COMPILE_OPTIONS "-w")
    endif()
endif()

if(NLE_MINIZ_FOUND)
    target_sources(nle_engine PRIVATE "${NLE_MINIZ_DIR}/miniz.c")
    target_compile_definitions(nle_engine PRIVATE NLE_HAS_MINIZ=1 MINIZ_NO_STDIO=0)
    target_include_directories(nle_engine SYSTEM PRIVATE ${NLE_MINIZ_DIR})
    if(NOT MSVC)
        set_source_files_properties("${NLE_MINIZ_DIR}/miniz.c" PROPERTIES COMPILE_OPTIONS "-w")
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

    add_executable(nle_encoder_batch_tests tests/test_encoder_batch.cpp)
    target_link_libraries(nle_encoder_batch_tests PRIVATE nle_engine)
    target_include_directories(nle_encoder_batch_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_encoder_batch_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_encoder_batch_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_encoder_batch_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_encoder_batch_tests COMMAND nle_encoder_batch_tests)
    if(WIN32 AND NLE_FFMPEG_FOUND AND NOT "${NLE_FFMPEG_BIN_DIR}" STREQUAL "")
        target_compile_definitions(nle_encoder_batch_tests PRIVATE NLE_FFMPEG_BIN_DIR="${NLE_FFMPEG_BIN_DIR}")
        foreach(_dll ${_ffmpeg_runtime_dlls})
            add_custom_command(TARGET nle_encoder_batch_tests POST_BUILD
                COMMAND ${CMAKE_COMMAND} -E copy_if_different "${_dll}" "$<TARGET_FILE_DIR:nle_encoder_batch_tests>"
            )
        endforeach()
    endif()

    add_executable(nle_spectral_processor_tests tests/test_spectral_processor.cpp)
    target_link_libraries(nle_spectral_processor_tests PRIVATE nle_engine)
    target_include_directories(nle_spectral_processor_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_spectral_processor_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_spectral_processor_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_spectral_processor_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_spectral_processor_tests COMMAND nle_spectral_processor_tests)
    if(WIN32 AND NLE_FFMPEG_FOUND AND NOT "${NLE_FFMPEG_BIN_DIR}" STREQUAL "")
        foreach(_dll ${_ffmpeg_runtime_dlls})
            add_custom_command(TARGET nle_spectral_processor_tests POST_BUILD
                COMMAND ${CMAKE_COMMAND} -E copy_if_different "${_dll}" "$<TARGET_FILE_DIR:nle_spectral_processor_tests>"
            )
        endforeach()
    endif()

    add_executable(nle_interop_tests tests/test_interop.cpp)
    target_link_libraries(nle_interop_tests PRIVATE nle_engine)
    target_include_directories(nle_interop_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_interop_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_interop_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_interop_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_interop_tests COMMAND nle_interop_tests)
    if(WIN32 AND NLE_FFMPEG_FOUND AND NOT "${NLE_FFMPEG_BIN_DIR}" STREQUAL "")
        foreach(_dll ${_ffmpeg_runtime_dlls})
            add_custom_command(TARGET nle_interop_tests POST_BUILD
                COMMAND ${CMAKE_COMMAND} -E copy_if_different "${_dll}" "$<TARGET_FILE_DIR:nle_interop_tests>"
            )
        endforeach()
    endif()

    add_executable(nle_ps_core_tests tests/test_ps_core.cpp)
    target_link_libraries(nle_ps_core_tests PRIVATE nle_engine)
    target_include_directories(nle_ps_core_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_ps_core_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_ps_core_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_ps_core_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_ps_core_tests COMMAND nle_ps_core_tests)
    if(WIN32 AND NLE_FFMPEG_FOUND AND NOT "${NLE_FFMPEG_BIN_DIR}" STREQUAL "")
        foreach(_dll ${_ffmpeg_runtime_dlls})
            add_custom_command(TARGET nle_ps_core_tests POST_BUILD
                COMMAND ${CMAKE_COMMAND} -E copy_if_different "${_dll}" "$<TARGET_FILE_DIR:nle_ps_core_tests>"
            )
        endforeach()
    endif()

    add_executable(nle_ps_tools_tests tests/test_ps_tools.cpp)
    target_link_libraries(nle_ps_tools_tests PRIVATE nle_engine)
    target_include_directories(nle_ps_tools_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_ps_tools_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_ps_tools_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_ps_tools_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_ps_tools_tests COMMAND nle_ps_tools_tests)
    if(WIN32 AND NLE_FFMPEG_FOUND AND NOT "${NLE_FFMPEG_BIN_DIR}" STREQUAL "")
        foreach(_dll ${_ffmpeg_runtime_dlls})
            add_custom_command(TARGET nle_ps_tools_tests POST_BUILD
                COMMAND ${CMAKE_COMMAND} -E copy_if_different "${_dll}" "$<TARGET_FILE_DIR:nle_ps_tools_tests>"
            )
        endforeach()
    endif()

    add_executable(nle_beat_detector_tests tests/test_beat_detector.cpp)
    target_link_libraries(nle_beat_detector_tests PRIVATE nle_engine)
    target_include_directories(nle_beat_detector_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_beat_detector_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_beat_detector_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_beat_detector_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_beat_detector_tests COMMAND nle_beat_detector_tests)
    if(WIN32 AND NLE_FFMPEG_FOUND AND NOT "${NLE_FFMPEG_BIN_DIR}" STREQUAL "")
        foreach(_dll ${_ffmpeg_runtime_dlls})
            add_custom_command(TARGET nle_beat_detector_tests POST_BUILD
                COMMAND ${CMAKE_COMMAND} -E copy_if_different "${_dll}" "$<TARGET_FILE_DIR:nle_beat_detector_tests>"
            )
        endforeach()
    endif()

    add_executable(nle_fx_kernels_tests tests/test_fx_kernels.cpp)
    target_link_libraries(nle_fx_kernels_tests PRIVATE nle_engine)
    target_include_directories(nle_fx_kernels_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_fx_kernels_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_fx_kernels_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_fx_kernels_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_fx_kernels_tests COMMAND nle_fx_kernels_tests)
    if(WIN32 AND NLE_FFMPEG_FOUND AND NOT "${NLE_FFMPEG_BIN_DIR}" STREQUAL "")
        foreach(_dll ${_ffmpeg_runtime_dlls})
            add_custom_command(TARGET nle_fx_kernels_tests POST_BUILD
                COMMAND ${CMAKE_COMMAND} -E copy_if_different "${_dll}" "$<TARGET_FILE_DIR:nle_fx_kernels_tests>"
            )
        endforeach()
    endif()

    add_executable(nle_transform_compositor_tests tests/test_transform_compositor.cpp)
    target_link_libraries(nle_transform_compositor_tests PRIVATE nle_engine)
    target_include_directories(nle_transform_compositor_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_transform_compositor_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_transform_compositor_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_transform_compositor_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_transform_compositor_tests COMMAND nle_transform_compositor_tests)
    if(WIN32 AND NLE_FFMPEG_FOUND AND NOT "${NLE_FFMPEG_BIN_DIR}" STREQUAL "")
        foreach(_dll ${_ffmpeg_runtime_dlls})
            add_custom_command(TARGET nle_transform_compositor_tests POST_BUILD
                COMMAND ${CMAKE_COMMAND} -E copy_if_different "${_dll}" "$<TARGET_FILE_DIR:nle_transform_compositor_tests>"
            )
        endforeach()
    endif()

    add_executable(nle_native_mov_demuxer_tests tests/test_native_mov_demuxer.cpp)
    target_link_libraries(nle_native_mov_demuxer_tests PRIVATE nle_engine)
    target_include_directories(nle_native_mov_demuxer_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_native_mov_demuxer_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_native_mov_demuxer_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_native_mov_demuxer_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_native_mov_demuxer_tests COMMAND nle_native_mov_demuxer_tests)

    add_executable(nle_prores_entropy_tests tests/test_prores_entropy_decoder.cpp)
    target_link_libraries(nle_prores_entropy_tests PRIVATE nle_engine)
    target_include_directories(nle_prores_entropy_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_prores_entropy_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_prores_entropy_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_prores_entropy_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_prores_entropy_tests COMMAND nle_prores_entropy_tests)

    add_executable(nle_native_mf_decoder_tests tests/test_native_mf_decoder.cpp)
    target_link_libraries(nle_native_mf_decoder_tests PRIVATE nle_engine)
    target_include_directories(nle_native_mf_decoder_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
    if(MSVC)
        target_compile_options(nle_native_mf_decoder_tests PRIVATE /std:c++20 /W4 /EHsc)
    else()
        target_compile_options(nle_native_mf_decoder_tests PRIVATE -Wall -Wextra -Wpedantic)
        if(MINGW)
            target_link_options(nle_native_mf_decoder_tests PRIVATE -static-libgcc -static-libstdc++)
        endif()
    endif()
    add_test(NAME nle_native_mf_decoder_tests COMMAND nle_native_mf_decoder_tests)
endif()
