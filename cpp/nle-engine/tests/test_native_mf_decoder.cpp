#include "media/native_mf_decoder.hpp"
#include "media/native_mov_demuxer.hpp"
#include "nle_engine_c_api.h"

#include <cassert>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <vector>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>

namespace {

bool write_synthetic_h264_mp4(const std::wstring& path) {
    if (FAILED(CoInitializeEx(nullptr, COINIT_MULTITHREADED)) &&
        CoInitializeEx(nullptr, COINIT_MULTITHREADED) != RPC_E_CHANGED_MODE) {
        return false;
    }
    if (FAILED(MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET))) {
        return false;
    }

    IMFSinkWriter* writer = nullptr;
    HRESULT hr = MFCreateSinkWriterFromURL(path.c_str(), nullptr, nullptr, &writer);
    if (FAILED(hr) || !writer) {
        MFShutdown();
        return false;
    }

    const UINT32 w = 320, h = 180, fps = 30;
    DWORD v_stream = 0;

    IMFMediaType* out_v = nullptr;
    MFCreateMediaType(&out_v);
    out_v->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    out_v->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_H264);
    out_v->SetUINT32(MF_MT_AVG_BITRATE, 400000);
    out_v->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    MFSetAttributeSize(out_v, MF_MT_FRAME_SIZE, w, h);
    MFSetAttributeRatio(out_v, MF_MT_FRAME_RATE, fps, 1);
    MFSetAttributeRatio(out_v, MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
    hr = writer->AddStream(out_v, &v_stream);
    out_v->Release();
    if (FAILED(hr)) {
        writer->Release();
        MFShutdown();
        return false;
    }

    IMFMediaType* in_v = nullptr;
    MFCreateMediaType(&in_v);
    in_v->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    in_v->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_RGB32);
    in_v->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    MFSetAttributeSize(in_v, MF_MT_FRAME_SIZE, w, h);
    MFSetAttributeRatio(in_v, MF_MT_FRAME_RATE, fps, 1);
    MFSetAttributeRatio(in_v, MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
    hr = writer->SetInputMediaType(v_stream, in_v, nullptr);
    in_v->Release();
    if (FAILED(hr)) {
        writer->Release();
        MFShutdown();
        return false;
    }

    hr = writer->BeginWriting();
    if (FAILED(hr)) {
        writer->Release();
        MFShutdown();
        return false;
    }

    const LONGLONG frame_dur = 10'000'000LL / fps;
    for (UINT32 f = 0; f < 20; ++f) {
        IMFMediaBuffer* buf = nullptr;
        const DWORD cb = w * h * 4;
        if (SUCCEEDED(MFCreateMemoryBuffer(cb, &buf)) && buf) {
            BYTE* p = nullptr;
            if (SUCCEEDED(buf->Lock(&p, nullptr, nullptr)) && p) {
                const BYTE val = static_cast<BYTE>(40 + f * 8);
                std::memset(p, val, cb);
                buf->Unlock();
                buf->SetCurrentLength(cb);
            }
            IMFSample* sample = nullptr;
            if (SUCCEEDED(MFCreateSample(&sample)) && sample) {
                sample->AddBuffer(buf);
                sample->SetSampleTime(static_cast<LONGLONG>(f) * frame_dur);
                sample->SetSampleDuration(frame_dur);
                writer->WriteSample(v_stream, sample);
                sample->Release();
            }
            buf->Release();
        }
    }

    hr = writer->Finalize();
    writer->Release();
    MFShutdown();
    return SUCCEEDED(hr);
}

} // namespace
#endif

int main() {
    assert(nle_native_decoder_open(nullptr, nullptr) == NLE_ERR_INVALID_ARG);
    NleNativeDecoderHandle* bad_h = nullptr;
    assert(nle_native_decoder_open("Z:/does_not_exist_12345.mp4", &bad_h) != NLE_OK);
    assert(bad_h == nullptr);

#ifdef _WIN32
    assert(nle_native_decoder_is_available() == 1u);
    const auto temp_mp4 = std::filesystem::temp_directory_path() / "nle_phase2_mf_test.mp4";
    std::filesystem::remove(temp_mp4);
    const bool wrote = write_synthetic_h264_mp4(temp_mp4.wstring());
    assert(wrote && std::filesystem::exists(temp_mp4));

    const std::string utf8_path = temp_mp4.string();
    NleNativeDecoderHandle* handle = nullptr;
    assert(nle_native_decoder_open(utf8_path.c_str(), &handle) == NLE_OK);
    assert(handle != nullptr);

    NleNativeMediaInfo info{};
    assert(nle_native_decoder_probe(handle, &info) == NLE_OK);
    assert(info.has_video == 1);
    assert(info.width == 320 && info.height == 180);
    assert(info.video_codec == NLE_CODEC_H264);

    std::vector<uint8_t> y(320 * 180, 0);
    std::vector<uint8_t> uv(320 * 90, 0);
    NleNativeNv12Frame frame{};
    assert(nle_native_decoder_decode_nv12(handle, 0, y.data(), y.size(), uv.data(), uv.size(), &frame) == NLE_OK);
    assert(frame.width == 320 && frame.height == 180);
    assert(frame.y_bytes == y.size() && frame.uv_bytes == uv.size());

    // Seek forward & backward
    assert(nle_native_decoder_decode_nv12(handle, 300'000, y.data(), y.size(), uv.data(), uv.size(), &frame) == NLE_OK);
    assert(nle_native_decoder_decode_nv12(handle, 0, y.data(), y.size(), uv.data(), uv.size(), &frame) == NLE_OK);

    nle_native_decoder_close(handle);
    std::filesystem::remove(temp_mp4);
#endif
    std::printf("[PASS] nle_native_mf_decoder_tests\n");
    return 0;
}
