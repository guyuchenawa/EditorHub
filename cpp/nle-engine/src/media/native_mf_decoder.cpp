#include "media/native_mf_decoder.hpp"

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <d3d11.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mfobjects.h>
#include <mfreadwrite.h>
#include <propvarutil.h>

namespace nle::media {

namespace {

template <typename T>
class ComPtr {
public:
    ComPtr() = default;
    ~ComPtr() { reset(); }
    ComPtr(const ComPtr&) = delete;
    ComPtr& operator=(const ComPtr&) = delete;
    ComPtr(ComPtr&& other) noexcept : ptr_(other.ptr_) { other.ptr_ = nullptr; }
    ComPtr& operator=(ComPtr&& other) noexcept {
        if (this != &other) {
            reset();
            ptr_ = other.ptr_;
            other.ptr_ = nullptr;
        }
        return *this;
    }

    void reset() noexcept {
        if (ptr_) {
            ptr_->Release();
            ptr_ = nullptr;
        }
    }

    T** put() noexcept {
        reset();
        return &ptr_;
    }

    T* get() const noexcept { return ptr_; }
    T* operator->() const noexcept { return ptr_; }
    explicit operator bool() const noexcept { return ptr_ != nullptr; }

private:
    T* ptr_ = nullptr;
};

struct MfSessionGuard {
    bool com_inited = false;
    bool mf_inited = false;

    bool init() noexcept {
        const HRESULT hr_com = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
        if (SUCCEEDED(hr_com)) {
            com_inited = true;
        } else if (hr_com != RPC_E_CHANGED_MODE) {
            return false;
        }
        if (SUCCEEDED(MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET))) {
            mf_inited = true;
            return true;
        }
        if (com_inited) {
            CoUninitialize();
            com_inited = false;
        }
        return false;
    }

    ~MfSessionGuard() {
        if (mf_inited) {
            MFShutdown();
        }
        if (com_inited) {
            CoUninitialize();
        }
    }
};

std::wstring utf8_to_wide(const std::string& utf8) {
    if (utf8.empty()) {
        return {};
    }
    const int needed = MultiByteToWideChar(CP_UTF8, 0, utf8.c_str(), -1, nullptr, 0);
    if (needed <= 0) {
        return {};
    }
    std::wstring out(static_cast<size_t>(needed), L'\0');
    MultiByteToWideChar(CP_UTF8, 0, utf8.c_str(), -1, out.data(), needed);
    if (!out.empty() && out.back() == L'\0') {
        out.pop_back();
    }
    return out;
}

int64_t ticks_to_hnsecs(int64_t pts_ticks) noexcept {
    if (pts_ticks <= 0) {
        return 0;
    }
    return (pts_ticks / 6) * 100 + ((pts_ticks % 6) * 100) / 6;
}

int64_t hnsecs_to_ticks(int64_t hnsecs) noexcept {
    if (hnsecs <= 0) {
        return 0;
    }
    return (hnsecs / 100) * 6 + ((hnsecs % 100) * 6) / 100;
}

NleCodecKind map_video_subtype(const GUID& sub) noexcept {
    if (sub == MFVideoFormat_H264) return NLE_CODEC_H264;
    if (sub == MFVideoFormat_HEVC) return NLE_CODEC_HEVC;
    return NLE_CODEC_UNKNOWN;
}

NleCodecKind map_audio_subtype(const GUID& sub) noexcept {
    if (sub == MFAudioFormat_AAC) return NLE_CODEC_AAC;
    if (sub == MFAudioFormat_PCM || sub == MFAudioFormat_Float) return NLE_CODEC_PCM;
    return NLE_CODEC_UNKNOWN;
}

uint8_t clamp_u8(int v) noexcept {
    return static_cast<uint8_t>(std::clamp(v, 0, 255));
}

} // namespace

struct NativeMfDecoder::Impl {
    MfSessionGuard session;
    ComPtr<ID3D11Device> d3d_device;
    ComPtr<IMFDXGIDeviceManager> dxgi_mgr;
    ComPtr<IMFSourceReader> reader;
    UINT dxgi_token = 0;
    int32_t video_stride = 0;
    int64_t last_video_pts_ticks = -1;
    std::vector<uint8_t> scratch_y;
    std::vector<uint8_t> scratch_uv;
};

NativeMfDecoder::~NativeMfDecoder() {
    close();
}

bool NativeMfDecoder::is_available() noexcept {
    return true;
}

void NativeMfDecoder::close() noexcept {
    std::lock_guard<std::mutex> lock(mutex_);
    impl_.reset();
    info_ = NativeMediaInfoCpp{};
}

NleStatus NativeMfDecoder::open(
    const std::string& path_utf8,
    std::unique_ptr<NativeMfDecoder>& out_decoder
) {
    out_decoder.reset();
    if (path_utf8.empty()) {
        return NLE_ERR_INVALID_ARG;
    }
    const std::wstring wide_path = utf8_to_wide(path_utf8);
    if (wide_path.empty()) {
        return NLE_ERR_INVALID_ARG;
    }

    auto dec = std::make_unique<NativeMfDecoder>();
    auto impl = std::make_unique<Impl>();
    if (!impl->session.init()) {
        return NLE_ERR_INTERNAL;
    }

    // Hardware-first D3D11 device + DXGI device manager
    UINT flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    D3D_FEATURE_LEVEL fl = D3D_FEATURE_LEVEL_11_0;
    if (SUCCEEDED(D3D11CreateDevice(
            nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, flags,
            &fl, 1, D3D11_SDK_VERSION, impl->d3d_device.put(), nullptr, nullptr))) {
        if (SUCCEEDED(MFCreateDXGIDeviceManager(&impl->dxgi_token, impl->dxgi_mgr.put()))) {
            if (SUCCEEDED(impl->dxgi_mgr->ResetDevice(impl->d3d_device.get(), impl->dxgi_token))) {
                dec->info_.is_hardware = 1;
            } else {
                impl->dxgi_mgr.reset();
                impl->d3d_device.reset();
            }
        }
    }

    ComPtr<IMFAttributes> attrs;
    if (FAILED(MFCreateAttributes(attrs.put(), 4))) {
        return NLE_ERR_INTERNAL;
    }
    attrs->SetUINT32(MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, TRUE);
    attrs->SetUINT32(MF_LOW_LATENCY, TRUE);
    if (impl->dxgi_mgr) {
        attrs->SetUnknown(MF_SOURCE_READER_D3D_MANAGER, impl->dxgi_mgr.get());
    }

    HRESULT hr = MFCreateSourceReaderFromURL(wide_path.c_str(), attrs.get(), impl->reader.put());
    if (FAILED(hr) && impl->dxgi_mgr) {
        // Fallback to software MF SourceReader if D3D manager rejected the stream
        dec->info_.is_hardware = 0;
        ComPtr<IMFAttributes> sw_attrs;
        if (SUCCEEDED(MFCreateAttributes(sw_attrs.put(), 2))) {
            sw_attrs->SetUINT32(MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, TRUE);
            hr = MFCreateSourceReaderFromURL(wide_path.c_str(), sw_attrs.get(), impl->reader.put());
        }
    }
    if (FAILED(hr) || !impl->reader) {
        return NLE_ERR_IO;
    }

    // Query duration
    PROPVARIANT var;
    PropVariantInit(&var);
    if (SUCCEEDED(impl->reader->GetPresentationAttribute(
            MF_SOURCE_READER_MEDIASOURCE, MF_PD_DURATION, &var))) {
        if (var.vt == VT_UI8) {
            dec->info_.duration_ticks = hnsecs_to_ticks(static_cast<int64_t>(var.uhVal.QuadPart));
        }
    }
    PropVariantClear(&var);

    // Configure Video Stream -> NV12
    ComPtr<IMFMediaType> native_vtype;
    if (SUCCEEDED(impl->reader->GetNativeMediaType(
            MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0, native_vtype.put()))) {
        GUID sub{};
        if (SUCCEEDED(native_vtype->GetGUID(MF_MT_SUBTYPE, &sub))) {
            dec->info_.video_codec = map_video_subtype(sub);
        }
        ComPtr<IMFMediaType> out_vtype;
        if (SUCCEEDED(MFCreateMediaType(out_vtype.put()))) {
            out_vtype->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
            out_vtype->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_NV12);
            if (SUCCEEDED(impl->reader->SetCurrentMediaType(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM, nullptr, out_vtype.get()))) {
                ComPtr<IMFMediaType> cur_vtype;
                if (SUCCEEDED(impl->reader->GetCurrentMediaType(
                        MF_SOURCE_READER_FIRST_VIDEO_STREAM, cur_vtype.put()))) {
                    UINT32 w = 0, h = 0;
                    if (SUCCEEDED(MFGetAttributeSize(cur_vtype.get(), MF_MT_FRAME_SIZE, &w, &h)) && w > 0 && h > 0) {
                        dec->info_.width = w;
                        dec->info_.height = h;
                        dec->info_.has_video = 1;
                    }
                    UINT32 fps_n = 30, fps_d = 1;
                    if (SUCCEEDED(MFGetAttributeRatio(cur_vtype.get(), MF_MT_FRAME_RATE, &fps_n, &fps_d)) && fps_d > 0) {
                        dec->info_.fps_num = fps_n;
                        dec->info_.fps_den = fps_d;
                    }
                    UINT32 stride_u = 0;
                    if (SUCCEEDED(cur_vtype->GetUINT32(MF_MT_DEFAULT_STRIDE, &stride_u))) {
                        impl->video_stride = static_cast<int32_t>(stride_u);
                    } else {
                        impl->video_stride = static_cast<int32_t>(w);
                    }
                }
            }
        }
    }

    // Configure Audio Stream -> 32-bit IEEE Float PCM
    ComPtr<IMFMediaType> native_atype;
    if (SUCCEEDED(impl->reader->GetNativeMediaType(
            MF_SOURCE_READER_FIRST_AUDIO_STREAM, 0, native_atype.put()))) {
        GUID sub{};
        if (SUCCEEDED(native_atype->GetGUID(MF_MT_SUBTYPE, &sub))) {
            dec->info_.audio_codec = map_audio_subtype(sub);
        }
        ComPtr<IMFMediaType> out_atype;
        if (SUCCEEDED(MFCreateMediaType(out_atype.put()))) {
            out_atype->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Audio);
            out_atype->SetGUID(MF_MT_SUBTYPE, MFAudioFormat_Float);
            if (SUCCEEDED(impl->reader->SetCurrentMediaType(
                    MF_SOURCE_READER_FIRST_AUDIO_STREAM, nullptr, out_atype.get()))) {
                ComPtr<IMFMediaType> cur_atype;
                if (SUCCEEDED(impl->reader->GetCurrentMediaType(
                        MF_SOURCE_READER_FIRST_AUDIO_STREAM, cur_atype.put()))) {
                    UINT32 sr = 0, ch = 0;
                    cur_atype->GetUINT32(MF_MT_AUDIO_SAMPLES_PER_SECOND, &sr);
                    cur_atype->GetUINT32(MF_MT_AUDIO_NUM_CHANNELS, &ch);
                    if (sr > 0 && ch > 0) {
                        dec->info_.audio_sample_rate = sr;
                        dec->info_.audio_channels = ch;
                        dec->info_.has_audio = 1;
                    }
                }
            }
        }
    }

    if (dec->info_.has_video == 0 && dec->info_.has_audio == 0) {
        return NLE_ERR_UNSUPPORTED;
    }

    dec->impl_ = std::move(impl);
    out_decoder = std::move(dec);
    return NLE_OK;
}

NleStatus NativeMfDecoder::decode_nv12(
    int64_t pts_ticks,
    uint8_t* out_y,
    size_t y_cap,
    uint8_t* out_uv,
    size_t uv_cap,
    NleNativeNv12Frame& out_frame
) {
    std::lock_guard<std::mutex> lock(mutex_);
    if (!impl_ || !impl_->reader || info_.has_video == 0) {
        return NLE_ERR_UNSUPPORTED;
    }
    if (!out_y || !out_uv) {
        return NLE_ERR_INVALID_ARG;
    }
    const size_t w = info_.width;
    const size_t h = info_.height;
    const size_t need_y = w * h;
    const size_t need_uv = w * (h / 2);
    if (y_cap < need_y || uv_cap < need_uv) {
        return NLE_ERR_INVALID_ARG;
    }

    const int64_t clamped_pts = std::max<int64_t>(0, pts_ticks);
    const int64_t target_hnsecs = ticks_to_hnsecs(clamped_pts);

    if (impl_->last_video_pts_ticks < 0 || clamped_pts < impl_->last_video_pts_ticks ||
        (clamped_pts - impl_->last_video_pts_ticks) > 1'200'000) {
        PROPVARIANT var;
        PropVariantInit(&var);
        var.vt = VT_I8;
        var.hVal.QuadPart = target_hnsecs;
        impl_->reader->SetCurrentPosition(GUID_NULL, var);
        PropVariantClear(&var);
    }

    ComPtr<IMFSample> last_sample;
    int64_t last_sample_hnsecs = 0;

    for (int iter = 0; iter < 512; ++iter) {
        DWORD stream_flags = 0;
        LONGLONG sample_ts = 0;
        ComPtr<IMFSample> sample;
        const HRESULT hr = impl_->reader->ReadSample(
            MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0, nullptr, &stream_flags, &sample_ts, sample.put());
        if (FAILED(hr)) {
            return NLE_ERR_IO;
        }
        if ((stream_flags & MF_SOURCE_READERF_ENDOFSTREAM) != 0) {
            break;
        }
        if (!sample) {
            continue;
        }
        last_sample = std::move(sample);
        last_sample_hnsecs = sample_ts;
        if (sample_ts >= target_hnsecs) {
            break;
        }
    }

    if (!last_sample) {
        return NLE_ERR_IO;
    }

    ComPtr<IMFMediaBuffer> buf;
    if (FAILED(last_sample->ConvertToContiguousBuffer(buf.put())) || !buf) {
        return NLE_ERR_IO;
    }

    BYTE* data = nullptr;
    DWORD max_len = 0;
    DWORD cur_len = 0;
    if (FAILED(buf->Lock(&data, &max_len, &cur_len)) || !data) {
        return NLE_ERR_IO;
    }

    const size_t pitch = static_cast<size_t>(std::max<int32_t>(
        static_cast<int32_t>(w), std::abs(impl_->video_stride)));
    if (cur_len >= pitch * (h + h / 2)) {
        for (size_t row = 0; row < h; ++row) {
            std::memcpy(out_y + row * w, data + row * pitch, w);
        }
        const BYTE* uv_src = data + pitch * h;
        for (size_t row = 0; row < h / 2; ++row) {
            std::memcpy(out_uv + row * w, uv_src + row * pitch, w);
        }
    } else if (cur_len >= need_y + need_uv) {
        std::memcpy(out_y, data, need_y);
        std::memcpy(out_uv, data + need_y, need_uv);
    } else {
        buf->Unlock();
        return NLE_ERR_IO;
    }
    buf->Unlock();

    impl_->last_video_pts_ticks = hnsecs_to_ticks(last_sample_hnsecs);
    out_frame.width = info_.width;
    out_frame.height = info_.height;
    out_frame.pts_ticks = impl_->last_video_pts_ticks;
    out_frame.is_hardware = info_.is_hardware;
    out_frame.y_bytes = need_y;
    out_frame.uv_bytes = need_uv;
    return NLE_OK;
}

NleStatus NativeMfDecoder::decode_rgba8(
    int64_t pts_ticks,
    std::vector<uint8_t>& out_rgba,
    uint32_t& out_w,
    uint32_t& out_h
) {
    if (info_.width == 0 || info_.height == 0) {
        return NLE_ERR_UNSUPPORTED;
    }
    const size_t w = info_.width;
    const size_t h = info_.height;
    impl_->scratch_y.resize(w * h);
    impl_->scratch_uv.resize(w * (h / 2));

    NleNativeNv12Frame frame{};
    const NleStatus st = decode_nv12(
        pts_ticks,
        impl_->scratch_y.data(),
        impl_->scratch_y.size(),
        impl_->scratch_uv.data(),
        impl_->scratch_uv.size(),
        frame);
    if (st != NLE_OK) {
        return st;
    }

    out_rgba.resize(w * h * 4);
    for (size_t y = 0; y < h; ++y) {
        const size_t uv_row = (y / 2) * w;
        for (size_t x = 0; x < w; ++x) {
            const int y_val = static_cast<int>(impl_->scratch_y[y * w + x]) - 16;
            const size_t uv_idx = uv_row + (x & ~size_t{1});
            const int u_val = static_cast<int>(impl_->scratch_uv[uv_idx]) - 128;
            const int v_val = static_cast<int>(impl_->scratch_uv[uv_idx + 1]) - 128;

            const int c = 298 * y_val;
            const int r = (c + 459 * v_val + 128) >> 8;
            const int g = (c - 55 * u_val - 136 * v_val + 128) >> 8;
            const int b = (c + 541 * u_val + 128) >> 8;

            const size_t dst = (y * w + x) * 4;
            out_rgba[dst + 0] = clamp_u8(r);
            out_rgba[dst + 1] = clamp_u8(g);
            out_rgba[dst + 2] = clamp_u8(b);
            out_rgba[dst + 3] = 255;
        }
    }
    out_w = info_.width;
    out_h = info_.height;
    return NLE_OK;
}

NleStatus NativeMfDecoder::decode_audio_f32(
    int64_t start_pts_ticks,
    float* out_pcm,
    size_t max_frames,
    size_t& out_frames,
    uint32_t& out_sample_rate,
    uint32_t& out_channels
) {
    std::lock_guard<std::mutex> lock(mutex_);
    out_frames = 0;
    if (!impl_ || !impl_->reader || info_.has_audio == 0) {
        return NLE_ERR_UNSUPPORTED;
    }
    if (!out_pcm || max_frames == 0 || info_.audio_channels == 0) {
        return NLE_ERR_INVALID_ARG;
    }

    PROPVARIANT var;
    PropVariantInit(&var);
    var.vt = VT_I8;
    var.hVal.QuadPart = ticks_to_hnsecs(std::max<int64_t>(0, start_pts_ticks));
    impl_->reader->SetCurrentPosition(GUID_NULL, var);
    PropVariantClear(&var);

    const size_t ch = info_.audio_channels;
    size_t frames_written = 0;

    while (frames_written < max_frames) {
        DWORD stream_flags = 0;
        LONGLONG ts = 0;
        ComPtr<IMFSample> sample;
        const HRESULT hr = impl_->reader->ReadSample(
            MF_SOURCE_READER_FIRST_AUDIO_STREAM, 0, nullptr, &stream_flags, &ts, sample.put());
        if (FAILED(hr)) {
            return NLE_ERR_IO;
        }
        if ((stream_flags & MF_SOURCE_READERF_ENDOFSTREAM) != 0) {
            break;
        }
        if (!sample) {
            continue;
        }
        ComPtr<IMFMediaBuffer> buf;
        if (FAILED(sample->ConvertToContiguousBuffer(buf.put())) || !buf) {
            continue;
        }
        BYTE* data = nullptr;
        DWORD cur_len = 0;
        if (SUCCEEDED(buf->Lock(&data, nullptr, &cur_len)) && data && cur_len > 0) {
            const size_t sample_frames = cur_len / (sizeof(float) * ch);
            const size_t to_copy = std::min(sample_frames, max_frames - frames_written);
            std::memcpy(out_pcm + frames_written * ch, data, to_copy * ch * sizeof(float));
            frames_written += to_copy;
            buf->Unlock();
        }
    }

    out_frames = frames_written;
    out_sample_rate = info_.audio_sample_rate;
    out_channels = info_.audio_channels;
    return NLE_OK;
}

} // namespace nle::media

#else

namespace nle::media {

struct NativeMfDecoder::Impl {};

NativeMfDecoder::~NativeMfDecoder() = default;

bool NativeMfDecoder::is_available() noexcept {
    return false;
}

void NativeMfDecoder::close() noexcept {
    impl_.reset();
    info_ = NativeMediaInfoCpp{};
}

NleStatus NativeMfDecoder::open(const std::string&, std::unique_ptr<NativeMfDecoder>& out_decoder) {
    out_decoder.reset();
    return NLE_ERR_UNSUPPORTED;
}

NleStatus NativeMfDecoder::decode_nv12(int64_t, uint8_t*, size_t, uint8_t*, size_t, NleNativeNv12Frame&) {
    return NLE_ERR_UNSUPPORTED;
}

NleStatus NativeMfDecoder::decode_rgba8(int64_t, std::vector<uint8_t>&, uint32_t&, uint32_t&) {
    return NLE_ERR_UNSUPPORTED;
}

NleStatus NativeMfDecoder::decode_audio_f32(int64_t, float*, size_t, size_t&, uint32_t&, uint32_t&) {
    return NLE_ERR_UNSUPPORTED;
}

} // namespace nle::media

#endif
