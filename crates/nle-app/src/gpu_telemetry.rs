//! Real GPU adapter & live VRAM telemetry (zero new external crate dependencies).
//!
//! Queries `eframe::wgpu` adapter info once at startup and on Windows dynamically
//! loads `dxgi.dll` (`CreateDXGIFactory1` + `IDXGIAdapter1` + `IDXGIAdapter3`) to
//! report the active hardware GPU name, total dedicated VRAM, and live VRAM usage.

use std::time::{Duration, Instant};

use nle_ui::GpuInfoView;

pub struct GpuTelemetryMonitor {
    cached: GpuInfoView,
    last_refresh: Instant,
}

impl GpuTelemetryMonitor {
    pub fn new() -> Self {
        let mut info = probe_gpu_info();
        if info.adapter_name.is_empty() {
            info.adapter_name = "GPU".to_string();
        }
        Self {
            cached: info,
            last_refresh: Instant::now(),
        }
    }

    /// Returns cached GPU/VRAM telemetry, refreshing live VRAM usage at most once every 2 seconds.
    pub fn snapshot(&mut self, fallback_used_mb: f32, fallback_total_mb: f32) -> GpuInfoView {
        if self.last_refresh.elapsed() >= Duration::from_secs(2) {
            self.last_refresh = Instant::now();
            #[cfg(target_os = "windows")]
            if let Some((used_mb, total_mb)) = query_dxgi_vram_usage_only() {
                if total_mb > 0.0 {
                    self.cached.vram_used_mb = used_mb;
                    self.cached.vram_total_mb = total_mb;
                }
            }
        }
        let mut out = self.cached.clone();
        if out.vram_total_mb <= 0.0 {
            out.vram_used_mb = fallback_used_mb;
            out.vram_total_mb = fallback_total_mb;
        }
        out
    }
}

fn probe_gpu_info() -> GpuInfoView {
    let mut info = GpuInfoView::default();

    #[cfg(target_os = "windows")]
    if let Some(dxgi) = query_dxgi_full() {
        info = dxgi;
    }

    // Supplement backend / adapter name from wgpu if available
    if let Ok(rt) = tokio::runtime::Builder::new_current_thread().build() {
        let instance = eframe::wgpu::Instance::default();
        if let Some(adapter) = rt.block_on(instance.request_adapter(&eframe::wgpu::RequestAdapterOptions {
            power_preference: eframe::wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })) {
            let winfo = adapter.get_info();
            if info.adapter_name.is_empty() || !info.is_hardware {
                info.adapter_name = winfo.name;
                info.is_hardware = !matches!(winfo.device_type, eframe::wgpu::DeviceType::Cpu);
            }
            info.backend = format!("{:?}", winfo.backend);
        }
    }

    info
}

#[cfg(target_os = "windows")]
mod win_dxgi {
    use super::GpuInfoView;
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const IID_IDXGI_FACTORY1: Guid = Guid {
        data1: 0x770aae78,
        data2: 0xf26f,
        data3: 0x4dba,
        data4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
    };

    const IID_IDXGI_ADAPTER3: Guid = Guid {
        data1: 0x645967a4,
        data2: 0x1392,
        data3: 0x4310,
        data4: [0xa7, 0x98, 0x80, 0x53, 0xce, 0x3e, 0x93, 0xfd],
    };

    #[repr(C)]
    struct Luid {
        low_part: u32,
        high_part: i32,
    }

    #[repr(C)]
    struct DxgiAdapterDesc1 {
        description: [u16; 128],
        vendor_id: u32,
        device_id: u32,
        sub_sys_id: u32,
        revision: u32,
        dedicated_video_memory: usize,
        dedicated_system_memory: usize,
        shared_system_memory: usize,
        adapter_luid: Luid,
        flags: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct DxgiQueryVideoMemoryInfo {
        budget: u64,
        current_usage: u64,
        available_for_reservation: u64,
        current_reservation: u64,
    }

    const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
    }

    type CreateDxgiFactory1Fn = unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> i32;
    type QueryInterfaceFn = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
    type EnumAdapters1Fn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type GetDesc1Fn = unsafe extern "system" fn(*mut c_void, *mut DxgiAdapterDesc1) -> i32;
    type QueryVideoMemoryInfoFn =
        unsafe extern "system" fn(*mut c_void, u32, u32, *mut DxgiQueryVideoMemoryInfo) -> i32;

    unsafe fn vtable_fn<T: Copy>(obj: *mut c_void, index: usize) -> T {
        let vtable = *(obj as *const *const usize);
        let ptr = *vtable.add(index);
        std::mem::transmute_copy(&ptr)
    }

    unsafe fn release_com(obj: *mut c_void) {
        if !obj.is_null() {
            let release: ReleaseFn = vtable_fn(obj, 2);
            release(obj);
        }
    }

    pub fn query_dxgi_full() -> Option<GpuInfoView> {
        unsafe {
            let dll = LoadLibraryA(b"dxgi.dll\0".as_ptr());
            if dll.is_null() {
                return None;
            }
            let proc = GetProcAddress(dll, b"CreateDXGIFactory1\0".as_ptr());
            if proc.is_null() {
                return None;
            }
            let create_factory: CreateDxgiFactory1Fn = std::mem::transmute(proc);
            let mut factory: *mut c_void = ptr::null_mut();
            if create_factory(&IID_IDXGI_FACTORY1, &mut factory) < 0 || factory.is_null() {
                return None;
            }

            let enum_adapters1: EnumAdapters1Fn = vtable_fn(factory, 12);
            let mut best: Option<GpuInfoView> = None;

            for idx in 0..8 {
                let mut adapter: *mut c_void = ptr::null_mut();
                if enum_adapters1(factory, idx, &mut adapter) < 0 || adapter.is_null() {
                    break;
                }
                let get_desc1: GetDesc1Fn = vtable_fn(adapter, 10);
                let mut desc: DxgiAdapterDesc1 = std::mem::zeroed();
                if get_desc1(adapter, &mut desc) >= 0 {
                    let is_sw = (desc.flags & DXGI_ADAPTER_FLAG_SOFTWARE) != 0;
                    let len = desc.description.iter().position(|&c| c == 0).unwrap_or(128);
                    let name = String::from_utf16_lossy(&desc.description[..len]).trim().to_string();
                    let mut total_mb = (desc.dedicated_video_memory as f64 / (1024.0 * 1024.0)) as f32;

                    let mut used_mb = 0.0_f32;
                    let qi: QueryInterfaceFn = vtable_fn(adapter, 0);
                    let mut adapter3: *mut c_void = ptr::null_mut();
                    if qi(adapter, &IID_IDXGI_ADAPTER3, &mut adapter3) >= 0 && !adapter3.is_null() {
                        let qvmi: QueryVideoMemoryInfoFn = vtable_fn(adapter3, 14);
                        let mut vmi = DxgiQueryVideoMemoryInfo::default();
                        if qvmi(adapter3, 0, 0, &mut vmi) >= 0 {
                            used_mb = (vmi.current_usage as f64 / (1024.0 * 1024.0)) as f32;
                            if total_mb <= 256.0 && vmi.budget > 0 {
                                total_mb = (vmi.budget as f64 / (1024.0 * 1024.0)) as f32;
                            }
                        }
                        release_com(adapter3);
                    }

                    let candidate = GpuInfoView {
                        adapter_name: name,
                        backend: "Dx12".to_string(),
                        vram_used_mb: used_mb,
                        vram_total_mb: total_mb,
                        is_hardware: !is_sw,
                    };
                    if !is_sw && total_mb > 0.0 {
                        best = Some(candidate);
                        release_com(adapter);
                        break;
                    } else if best.is_none() {
                        best = Some(candidate);
                    }
                }
                release_com(adapter);
            }

            release_com(factory);
            best
        }
    }

    pub fn query_dxgi_vram_usage_only() -> Option<(f32, f32)> {
        query_dxgi_full().map(|g| (g.vram_used_mb, g.vram_total_mb))
    }
}

#[cfg(target_os = "windows")]
use win_dxgi::{query_dxgi_full, query_dxgi_vram_usage_only};
