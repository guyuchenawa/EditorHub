//! Headless wgpu compositor. Public timeline types stay in the crate root; this is the GPU backend.

use std::collections::HashMap;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Instant;

use nle_core::BlendMode;

use crate::frame_cache::{frame_state_hash, DirtyRect, FrameCache};
use crate::pipeline_cache::{
    uniform_binding, uniform_bytes, FxUniform, PipelineCache, UberUniform, YuvUniform,
};
use crate::readback::ReadbackRing;
use crate::texture_pool::{
    TextureDescriptor, TextureFormat, WgpuTexturePool, TEXTURE_USAGE_TARGET,
};
use crate::{PooledTextureId, PoolStats, RenderError};

pub const MASK_CROP: u32 = 1;
pub const MASK_GRADE: u32 = 2;
pub const MASK_LUT: u32 = 4;

/// Default pool budget for integrated GPUs. Raise it for stacked 4K targets.
pub const DEFAULT_VRAM_BUDGET: usize = 256 * 1024 * 1024;

const USAGE_PLANE: u32 = 1 | 8;

/// Maps [`BlendMode`] onto the uber-shader index. Discriminants already match.
pub fn gpu_blend_index(mode: BlendMode) -> u32 {
    mode as u32
}

#[derive(Debug, Clone, Copy)]
pub struct LayerParams {
    pub opacity: f32,
    pub blend: u32,
    pub rotation_rad: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub pos_x: f32,
    pub pos_y: f32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub crop: [f32; 4],
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub lut_intensity: f32,
    pub mask: u32,
}

impl Default for LayerParams {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            blend: 0,
            rotation_rad: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            pos_x: 0.0,
            pos_y: 0.0,
            anchor_x: 0.5,
            anchor_y: 0.5,
            crop: [0.0; 4],
            exposure: 0.0,
            contrast: 0.0,
            saturation: 1.0,
            temperature: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            lut_intensity: 0.0,
            mask: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YuvMatrix {
    Bt601 = 0,
    Bt709 = 1,
    Bt2020 = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YuvRange {
    Full = 0,
    Limited = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YuvLayout {
    Nv12,
    Yuv420p,
}

#[derive(Clone, Copy)]
pub struct YuvFrame<'a> {
    pub width: u32,
    pub height: u32,
    pub matrix: YuvMatrix,
    pub range: YuvRange,
    pub layout: YuvLayout,
    pub y: &'a [u8],
    pub c1: &'a [u8],
    pub c2: &'a [u8],
}

/// Wall time spent inside `wait_idle`, plus an optional hardware timestamp delta.
#[derive(Debug, Clone, Copy)]
pub struct GpuTiming {
    pub wait_ms: f32,
    pub timestamp_ms: Option<f32>,
}

#[derive(Debug, Clone, Copy)]
pub struct FrameStats {
    pub skipped: bool,
    pub elapsed_ms: f32,
    pub passes: u32,
    pub clears: u32,
    pub pipeline_builds: u64,
    pub fresh_allocs: u64,
    pub gpu_texture_creates: u64,
    pub hit_rate: f32,
    pub active_vram_mb: f32,
    pub evictions: u64,
    pub binding_rebuilds: u64,
}

struct TimestampKit {
    query: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period: f32,
}

struct Nv12Slot {
    width: u32,
    height: u32,
    y: PooledTextureId,
    uv: PooledTextureId,
    rgba: PooledTextureId,
    bg: wgpu::BindGroup,
}

#[derive(Clone, Copy)]
struct PendingNv12Pass {
    slot: usize,
    matrix: YuvMatrix,
    range: YuvRange,
}

struct RgbaSlot {
    width: u32,
    height: u32,
    rgba: PooledTextureId,
}

struct SceneBindings {
    transient_ids: [PooledTextureId; 4],
    layer_bgs: [wgpu::BindGroup; 4],
    down_bg: wgpu::BindGroup,
    blur_h_bg: wgpu::BindGroup,
    blur_v_bg: wgpu::BindGroup,
}

pub struct GpuRenderEngine {
    bindings: Option<SceneBindings>,
    pipelines: PipelineCache,
    readback: ReadbackRing,
    frame_cache: FrameCache,
    // Texture handles must stay alive for the views. They are not read by name.
    #[allow(dead_code)]
    black: wgpu::Texture,
    black_view: wgpu::TextureView,
    #[allow(dead_code)]
    lut: wgpu::Texture,
    lut_view: wgpu::TextureView,
    #[allow(dead_code)]
    dummy_r8: wgpu::Texture,
    dummy_r8_view: wgpu::TextureView,
    hist_storage: Option<wgpu::Buffer>,
    hist_read: Option<wgpu::Buffer>,
    pool: WgpuTexturePool,
    sizes: HashMap<PooledTextureId, (u32, u32)>,
    sources: Option<[PooledTextureId; 4]>,
    sources_external: bool,
    scene_size: Option<(u32, u32)>,
    held_transients: Option<[PooledTextureId; 4]>,
    nv12_slots: [Option<Nv12Slot>; 4],
    pending_nv12: [Option<PendingNv12Pass>; 4],
    rgba_slots: [Option<RgbaSlot>; 4],
    timestamps: Option<TimestampKit>,
    timestamp_supported: bool,
    binding_rebuilds: u64,
    adapter_name: String,
    software: bool,
    max_texture_2d: u32,
    queue: wgpu::Queue,
    device: Arc<wgpu::Device>,
}

impl GpuRenderEngine {
    pub fn open(budget_bytes: usize) -> Result<Self, RenderError> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        let adapter = request_adapter(&instance)?;
        let info = adapter.get_info();
        let software = is_software(&info);
        let (device, queue, timestamp_supported) = open_device(&adapter)?;
        let device = Arc::new(device);
        let timestamps = if timestamp_supported {
            Some(TimestampKit::new(&device, &queue))
        } else {
            None
        };
        let max_texture_2d = device.limits().max_texture_dimension_2d;
        let pipelines = PipelineCache::new(Arc::clone(&device)).map_err(RenderError::Gpu)?;
        let pool = WgpuTexturePool::new(Arc::clone(&device), budget_bytes);

        let black = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nle-black"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            copy_tex(&black, 0, 0),
            &[0, 0, 0, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let black_view = black.create_view(&wgpu::TextureViewDescriptor::default());

        let dummy_r8 = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nle-dummy-r8"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            copy_tex(&dummy_r8, 0, 0),
            &[128],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(1),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let dummy_r8_view = dummy_r8.create_view(&wgpu::TextureViewDescriptor::default());

        let lut = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nle-identity-lut"),
            size: wgpu::Extent3d {
                width: 2,
                height: 2,
                depth_or_array_layers: 2,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut lut_bytes = vec![0u8; 256 * 2 * 2];
        for z in 0..2u32 {
            for y in 0..2u32 {
                for x in 0..2u32 {
                    let offset = ((z * 2 + y) * 256 + x * 4) as usize;
                    lut_bytes[offset] = if x == 1 { 255 } else { 0 };
                    lut_bytes[offset + 1] = if y == 1 { 255 } else { 0 };
                    lut_bytes[offset + 2] = if z == 1 { 255 } else { 0 };
                    lut_bytes[offset + 3] = 255;
                }
            }
        }
        queue.write_texture(
            copy_tex(&lut, 0, 0),
            &lut_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: Some(2),
            },
            wgpu::Extent3d {
                width: 2,
                height: 2,
                depth_or_array_layers: 2,
            },
        );
        let lut_view = lut.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D3),
            ..Default::default()
        });

        Ok(Self {
            bindings: None,
            pipelines,
            readback: ReadbackRing::new(),
            frame_cache: FrameCache::new(),
            black,
            black_view,
            lut,
            lut_view,
            dummy_r8,
            dummy_r8_view,
            hist_storage: None,
            hist_read: None,
            pool,
            sizes: HashMap::new(),
            sources: None,
            sources_external: false,
            scene_size: None,
            held_transients: None,
            nv12_slots: [None, None, None, None],
            pending_nv12: [None, None, None, None],
            rgba_slots: [None, None, None, None],
            timestamps,
            timestamp_supported,
            binding_rebuilds: 0,
            adapter_name: format!("{} / {:?}", info.name, info.backend),
            software,
            max_texture_2d,
            queue,
            device,
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn is_software(&self) -> bool {
        self.software
    }

    pub fn max_texture_2d(&self) -> u32 {
        self.max_texture_2d
    }

    pub fn pool_stats(&self) -> PoolStats {
        self.pool.stats()
    }

    pub fn gpu_texture_creates(&self) -> u64 {
        self.pool.gpu_creates()
    }

    pub fn pipeline_builds(&self) -> u64 {
        self.pipelines.pipeline_builds()
    }

    pub fn layout_creates(&self) -> u64 {
        self.pipelines.layout_creates()
    }

    pub fn binding_rebuilds(&self) -> u64 {
        self.binding_rebuilds
    }

    pub fn warmup(&mut self) -> Result<(), RenderError> {
        self.pipelines.warmup().map_err(RenderError::Gpu)
    }

    pub fn timestamp_supported(&self) -> bool {
        self.timestamp_supported
    }

    /// Blocks until the GPU finishes every submission already queued.
    /// Uses `on_submitted_work_done` together with `Maintain::Wait`.
    pub fn wait_idle(&mut self) -> Result<GpuTiming, RenderError> {
        self.flush_pending_nv12()?;
        let started = Instant::now();
        let (tx, rx) = std::sync::mpsc::channel();
        self.queue.on_submitted_work_done(move || {
            let _ = tx.send(());
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|_| RenderError::Gpu("submitted-work callback was not invoked".into()))?;
        let wait_ms = started.elapsed().as_secs_f32() * 1000.0;
        let timestamp_ms = self.take_timestamp_ms();
        Ok(GpuTiming {
            wait_ms,
            timestamp_ms,
        })
    }

    /// Uploads one RGBA8 frame into a reusable slot. After the first frame of a given size,
    /// this only calls `queue.write_texture`.
    pub fn upload_rgba_frame(
        &mut self,
        slot: usize,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<PooledTextureId, RenderError> {
        if slot >= 4 || width == 0 || height == 0 {
            return Err(RenderError::InvalidDimensions(width, height));
        }
        let need = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if pixels.len() < need {
            return Err(RenderError::Gpu("rgba upload is short".into()));
        }
        let id = if let Some(existing) = &self.rgba_slots[slot] {
            if existing.width == width && existing.height == height {
                existing.rgba
            } else {
                let old = self.rgba_slots[slot].take().unwrap();
                self.pool.release(old.rgba);
                self.sizes.remove(&old.rgba);
                self.alloc_rgba_slot(slot, width, height)?
            }
        } else {
            self.alloc_rgba_slot(slot, width, height)?
        };
        self.queue.write_texture(
            copy_tex(self.pool.texture(id), 0, 0),
            &pixels[..need],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width.saturating_mul(4)),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        Ok(id)
    }

    /// Uploads NV12 planes and stages their `yuv_to_rgba.wgsl` conversion pass so it merges
    /// into the next frame's `CommandEncoder` (single `queue.submit` per frame).
    /// Direct consumers such as `read_rgba`, `histogram`, or `wait_idle` flush any staged pass
    /// automatically, keeping the public API backward-compatible.
    pub fn upload_nv12_frame(
        &mut self,
        slot: usize,
        width: u32,
        height: u32,
        matrix: YuvMatrix,
        range: YuvRange,
        y_plane: &[u8],
        uv_plane: &[u8],
    ) -> Result<PooledTextureId, RenderError> {
        if slot >= 4 || width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err(RenderError::InvalidDimensions(width, height));
        }
        let half_w = width / 2;
        let half_h = height / 2;
        if y_plane.len() < (width as usize) * (height as usize)
            || uv_plane.len() < (half_w as usize) * (half_h as usize) * 2
        {
            return Err(RenderError::Gpu("nv12 plane is short".into()));
        }
        self.ensure_nv12_slot(slot, width, height)?;
        let (y_id, uv_id, rgba_id) = {
            let stored = self.nv12_slots[slot].as_ref().unwrap();
            (stored.y, stored.uv, stored.rgba)
        };
        self.queue.write_texture(
            copy_tex(self.pool.texture(y_id), 0, 0),
            &y_plane[..(width as usize) * (height as usize)],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.write_texture(
            copy_tex(self.pool.texture(uv_id), 0, 0),
            &uv_plane[..(half_w as usize) * (half_h as usize) * 2],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(half_w * 2),
                rows_per_image: Some(half_h),
            },
            wgpu::Extent3d {
                width: half_w,
                height: half_h,
                depth_or_array_layers: 1,
            },
        );
        self.pending_nv12[slot] = Some(PendingNv12Pass {
            slot,
            matrix,
            range,
        });
        Ok(rgba_id)
    }

    /// Composites externally uploaded layer textures. The returned id stays valid until the next
    /// `render_external_layers` or `render_layers` call.
    pub fn render_external_layers(
        &mut self,
        width: u32,
        height: u32,
        sources: &[PooledTextureId],
        params: &[LayerParams],
        blur: bool,
    ) -> Result<PooledTextureId, RenderError> {
        if sources.is_empty() || sources.len() > 4 || params.is_empty() || width == 0 || height == 0
        {
            return Err(RenderError::InvalidDimensions(width, height));
        }
        let mut padded_src = [sources[0]; 4];
        for (index, id) in sources.iter().take(4).enumerate() {
            padded_src[index] = *id;
        }
        let mut padded_params = [LayerParams::default(); 4];
        for (index, param) in params.iter().take(4).enumerate() {
            padded_params[index] = *param;
        }
        for param in padded_params.iter_mut().skip(sources.len().min(params.len())) {
            param.opacity = 0.0;
        }
        if self.scene_size != Some((width, height)) || !self.sources_external {
            self.drop_scene();
            self.sources_external = true;
            self.scene_size = Some((width, height));
        }
        if self.sources != Some(padded_src) {
            self.sources = Some(padded_src);
            self.bindings = None;
        }
        if let Some(previous) = self.held_transients.take() {
            self.release_transients(previous);
        }
        let ids = self.acquire_transients(width, height);
        let known = self
            .bindings
            .as_ref()
            .map(|bindings| bindings.transient_ids)
            == Some(ids);
        if !known {
            self.bindings = Some(self.make_bindings(ids));
            self.binding_rebuilds += 1;
        }
        self.encode_frame(width, height, &padded_params, blur, ids, blur)?;
        self.held_transients = Some(ids);
        Ok(if blur { ids[0] } else { ids[1] })
    }

    pub fn render_layers(
        &mut self,
        width: u32,
        height: u32,
        layers: &[LayerParams; 4],
        blur: bool,
    ) -> Result<FrameStats, RenderError> {
        let started = Instant::now();
        self.warmup()?;
        if width == 0 || height == 0 || width > self.max_texture_2d || height > self.max_texture_2d {
            return Err(RenderError::InvalidDimensions(width, height));
        }
        if let Some(previous) = self.held_transients.take() {
            self.release_transients(previous);
        }
        let hash = hash_layers(width, height, layers, blur);
        if self.frame_cache.observe(hash) {
            return Ok(self.stats(true, started, 0, 0));
        }
        self.ensure_scene(width, height)?;
        let ids = self.acquire_transients(width, height);
        let known = self
            .bindings
            .as_ref()
            .map(|bindings| bindings.transient_ids)
            == Some(ids);
        if !known {
            self.bindings = Some(self.make_bindings(ids));
            self.binding_rebuilds += 1;
        }
        let encoded = self.encode_frame(width, height, layers, blur, ids, false);
        self.release_transients(ids);
        encoded?;
        let passes = if blur { 7 } else { 4 };
        Ok(self.stats(false, started, passes, 1))
    }

    pub fn alloc_rgba(&mut self, width: u32, height: u32) -> Result<PooledTextureId, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::InvalidDimensions(width, height));
        }
        let id = self.pool.acquire(rgba_desc(width, height), TEXTURE_USAGE_TARGET);
        self.sizes.insert(id, (width, height));
        Ok(id)
    }

    pub fn release_texture(&mut self, id: PooledTextureId) -> bool {
        self.sizes.remove(&id);
        self.pool.release(id)
    }

    pub fn upload_rgba_subrect(
        &self,
        id: PooledTextureId,
        rect: DirtyRect,
        pixels: &[u8],
    ) -> Result<(), RenderError> {
        let Some(&(width, height)) = self.sizes.get(&id) else {
            return Err(RenderError::Gpu("texture is not a tracked RGBA target".into()));
        };
        if rect.width == 0 || rect.height == 0 {
            return Err(RenderError::InvalidDimensions(rect.width, rect.height));
        }
        if rect.x.saturating_add(rect.width) > width || rect.y.saturating_add(rect.height) > height {
            return Err(RenderError::Gpu("dirty rect is outside the texture".into()));
        }
        let needed = (rect.width as usize)
            .saturating_mul(rect.height as usize)
            .saturating_mul(4);
        if pixels.len() != needed {
            return Err(RenderError::Gpu(format!(
                "subrect byte length {} != {needed}",
                pixels.len()
            )));
        }
        self.queue.write_texture(
            copy_tex(self.pool.texture(id), rect.x, rect.y),
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(rect.width.saturating_mul(4)),
                rows_per_image: Some(rect.height),
            },
            wgpu::Extent3d {
                width: rect.width,
                height: rect.height,
                depth_or_array_layers: 1,
            },
        );
        Ok(())
    }

    pub fn read_rgba(
        &mut self,
        id: PooledTextureId,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, RenderError> {
        self.flush_pending_nv12()?;
        self.readback
            .read_texture(&self.device, &self.queue, self.pool.texture(id), width, height)
            .map_err(RenderError::Gpu)
    }

    pub fn convert_yuv(&mut self, frame: YuvFrame<'_>) -> Result<Vec<u8>, RenderError> {
        self.warmup()?;
        if frame.width == 0 || frame.height == 0 || frame.width % 2 != 0 || frame.height % 2 != 0 {
            return Err(RenderError::InvalidDimensions(frame.width, frame.height));
        }
        let y_id = self.pool.acquire(
            TextureDescriptor {
                width: frame.width,
                height: frame.height,
                format: TextureFormat::R8Unorm,
            },
            USAGE_PLANE,
        );
        let half_w = frame.width / 2;
        let half_h = frame.height / 2;
        let c1_format = match frame.layout {
            YuvLayout::Nv12 => TextureFormat::Rg8Unorm,
            YuvLayout::Yuv420p => TextureFormat::R8Unorm,
        };
        let c1_id = self.pool.acquire(
            TextureDescriptor {
                width: half_w,
                height: half_h,
                format: c1_format,
            },
            USAGE_PLANE,
        );
        let c2_id = if frame.layout == YuvLayout::Yuv420p {
            Some(self.pool.acquire(
                TextureDescriptor {
                    width: half_w,
                    height: half_h,
                    format: TextureFormat::R8Unorm,
                },
                USAGE_PLANE,
            ))
        } else {
            None
        };
        let target = self
            .pool
            .acquire(rgba_desc(frame.width, frame.height), TEXTURE_USAGE_TARGET);

        let expected_y = (frame.width as usize) * (frame.height as usize);
        if frame.y.len() != expected_y {
            return Err(RenderError::Gpu("Y plane size mismatch".into()));
        }
        self.queue.write_texture(
            copy_tex(self.pool.texture(y_id), 0, 0),
            frame.y,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame.width),
                rows_per_image: Some(frame.height),
            },
            wgpu::Extent3d {
                width: frame.width,
                height: frame.height,
                depth_or_array_layers: 1,
            },
        );
        let c1_bpr = match frame.layout {
            YuvLayout::Nv12 => half_w * 2,
            YuvLayout::Yuv420p => half_w,
        };
        self.queue.write_texture(
            copy_tex(self.pool.texture(c1_id), 0, 0),
            frame.c1,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(c1_bpr),
                rows_per_image: Some(half_h),
            },
            wgpu::Extent3d {
                width: half_w,
                height: half_h,
                depth_or_array_layers: 1,
            },
        );
        if let Some(id) = c2_id {
            self.queue.write_texture(
                copy_tex(self.pool.texture(id), 0, 0),
                frame.c2,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(half_w),
                    rows_per_image: Some(half_h),
                },
                wgpu::Extent3d {
                    width: half_w,
                    height: half_h,
                    depth_or_array_layers: 1,
                },
            );
        }

        let uniform = YuvUniform {
            flags: [frame.matrix as u32, frame.range as u32, 0, 0],
        };
        let queue = self.queue.clone();
        let offset = self.pipelines.write(&queue, uniform_bytes(&uniform));
        let yuv_layout = self.pipelines.yuv_layout().clone();
        let uniform_ring = self.pipelines.ring().clone();
        let uniform_stride = self.pipelines.stride();
        let pipeline = match frame.layout {
            YuvLayout::Nv12 => self.pipelines.ensure_yuv_nv12().map_err(RenderError::Gpu)?,
            YuvLayout::Yuv420p => self.pipelines.ensure_yuv_420().map_err(RenderError::Gpu)?,
        };
        let c2_view;
        let c2_ref: &wgpu::TextureView = if let Some(id) = c2_id {
            c2_view = self.pool.view(id);
            c2_view
        } else {
            &self.dummy_r8_view
        };
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("yuv-bg"),
            layout: &yuv_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(self.pool.view(y_id)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(self.pool.view(c1_id)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(c2_ref),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: uniform_binding(&uniform_ring, uniform_stride),
                },
            ],
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("nle-yuv"),
            });
        draw_pass(
            &mut encoder,
            pipeline,
            &bg,
            self.pool.view(target),
            offset,
            true,
        );
        self.queue.submit(Some(encoder.finish()));
        self.device.poll(wgpu::Maintain::Poll);
        let pixels = self.read_rgba(target, frame.width, frame.height);
        self.pool.release(y_id);
        self.pool.release(c1_id);
        if let Some(id) = c2_id {
            self.pool.release(id);
        }
        self.pool.release(target);
        pixels
    }

    pub fn histogram(
        &mut self,
        id: PooledTextureId,
        width: u32,
        height: u32,
    ) -> Result<[u32; 256], RenderError> {
        self.warmup()?;
        self.flush_pending_nv12()?;
        if self.hist_storage.is_none() {
            self.hist_storage = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("nle-hist"),
                size: 1024,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }));
            self.hist_read = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("nle-hist-read"),
                size: 1024,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }));
        }
        let zeros = [0u8; 1024];
        let storage = self.hist_storage.as_ref().unwrap();
        self.queue.write_buffer(storage, 0, &zeros);
        let hist_layout = self.pipelines.hist_layout().clone();
        let pipeline = self.pipelines.ensure_histogram().map_err(RenderError::Gpu)?;
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hist-bg"),
            layout: &hist_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(self.pool.view(id)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: storage,
                        offset: 0,
                        size: NonZeroU64::new(1024),
                    }),
                },
            ],
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("nle-hist"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("hist"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups(width.div_ceil(16), height.div_ceil(16), 1);
        }
        encoder.copy_buffer_to_buffer(storage, 0, self.hist_read.as_ref().unwrap(), 0, 1024);
        self.queue.submit(Some(encoder.finish()));
        let read = self.hist_read.as_ref().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let mut mapped_ok = false;
        for _ in 0..200_000 {
            self.device.poll(wgpu::Maintain::Poll);
            match rx.try_recv() {
                Ok(Ok(())) => {
                    mapped_ok = true;
                    break;
                }
                Ok(Err(err)) => return Err(RenderError::Gpu(format!("histogram map: {err}"))),
                Err(std::sync::mpsc::TryRecvError::Empty) => std::thread::yield_now(),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(RenderError::Gpu("histogram map dropped".into()))
                }
            }
        }
        if !mapped_ok {
            return Err(RenderError::Gpu(
                "histogram map did not complete under Maintain::Poll".into(),
            ));
        }
        let mapped = read.slice(..).get_mapped_range();
        let mut bins = [0u32; 256];
        for (index, chunk) in mapped.chunks_exact(4).enumerate() {
            bins[index] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        drop(mapped);
        read.unmap();
        Ok(bins)
    }

    fn stats(&self, skipped: bool, started: Instant, passes: u32, clears: u32) -> FrameStats {
        let pool = self.pool.stats();
        FrameStats {
            skipped,
            elapsed_ms: started.elapsed().as_secs_f32() * 1000.0,
            passes,
            clears,
            pipeline_builds: self.pipelines.pipeline_builds(),
            fresh_allocs: pool.fresh_allocs,
            gpu_texture_creates: self.pool.gpu_creates(),
            hit_rate: pool.hit_rate(),
            active_vram_mb: pool.active_vram_mb(),
            evictions: pool.evictions,
            binding_rebuilds: self.binding_rebuilds,
        }
    }

    fn ensure_scene(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        if self.scene_size == Some((width, height)) && self.sources.is_some() && !self.sources_external
        {
            return Ok(());
        }
        self.drop_scene();
        const COLORS: [[u8; 4]; 4] = [
            [220, 40, 40, 255],
            [40, 180, 60, 255],
            [40, 80, 220, 255],
            [230, 230, 230, 255],
        ];
        let mut sources = [PooledTextureId(0); 4];
        for (index, color) in COLORS.iter().enumerate() {
            let id = self.pool.acquire(rgba_desc(width, height), TEXTURE_USAGE_TARGET);
            self.upload_solid(id, width, height, *color);
            sources[index] = id;
        }
        self.sources = Some(sources);
        self.sources_external = false;
        self.scene_size = Some((width, height));
        self.bindings = None;
        Ok(())
    }

    fn drop_scene(&mut self) {
        if !self.sources_external {
            if let Some(sources) = self.sources.take() {
                for id in sources {
                    self.pool.release(id);
                }
            }
        } else {
            self.sources = None;
        }
        self.sources_external = false;
        self.bindings = None;
        self.scene_size = None;
        self.pool.evict_all_free();
    }

    fn upload_solid(&self, id: PooledTextureId, width: u32, height: u32, color: [u8; 4]) {
        let mut data = vec![0u8; (width as usize) * (height as usize) * 4];
        for pixel in data.chunks_exact_mut(4) {
            pixel.copy_from_slice(&color);
        }
        self.queue.write_texture(
            copy_tex(self.pool.texture(id), 0, 0),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width.saturating_mul(4)),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }

    fn acquire_transients(&mut self, width: u32, height: u32) -> [PooledTextureId; 4] {
        let ping = rgba_desc(width, height);
        let half = rgba_desc((width / 2).max(1), (height / 2).max(1));
        [
            self.pool.acquire(ping, TEXTURE_USAGE_TARGET),
            self.pool.acquire(ping, TEXTURE_USAGE_TARGET),
            self.pool.acquire(half, TEXTURE_USAGE_TARGET),
            self.pool.acquire(half, TEXTURE_USAGE_TARGET),
        ]
    }

    fn alloc_rgba_slot(
        &mut self,
        slot: usize,
        width: u32,
        height: u32,
    ) -> Result<PooledTextureId, RenderError> {
        let id = self
            .pool
            .acquire(rgba_desc(width, height), TEXTURE_USAGE_TARGET);
        self.sizes.insert(id, (width, height));
        self.rgba_slots[slot] = Some(RgbaSlot {
            width,
            height,
            rgba: id,
        });
        Ok(id)
    }

    fn ensure_nv12_slot(&mut self, slot: usize, width: u32, height: u32) -> Result<(), RenderError> {
        if let Some(existing) = &self.nv12_slots[slot] {
            if existing.width == width && existing.height == height {
                return Ok(());
            }
        }
        if let Some(old) = self.nv12_slots[slot].take() {
            self.pending_nv12[slot] = None;
            self.pool.release(old.y);
            self.pool.release(old.uv);
            self.pool.release(old.rgba);
            self.sizes.remove(&old.rgba);
        }
        let half_w = width / 2;
        let half_h = height / 2;
        let y = self.pool.acquire(
            TextureDescriptor {
                width,
                height,
                format: TextureFormat::R8Unorm,
            },
            USAGE_PLANE,
        );
        let uv = self.pool.acquire(
            TextureDescriptor {
                width: half_w,
                height: half_h,
                format: TextureFormat::Rg8Unorm,
            },
            USAGE_PLANE,
        );
        let rgba = self
            .pool
            .acquire(rgba_desc(width, height), TEXTURE_USAGE_TARGET);
        self.sizes.insert(rgba, (width, height));
        self.warmup()?;
        let layout = self.pipelines.yuv_layout().clone();
        let ring = self.pipelines.ring().clone();
        let stride = self.pipelines.stride();
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nv12-slot"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(self.pool.view(y)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(self.pool.view(uv)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.dummy_r8_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: uniform_binding(&ring, stride),
                },
            ],
        });
        self.nv12_slots[slot] = Some(Nv12Slot {
            width,
            height,
            y,
            uv,
            rgba,
            bg,
        });
        Ok(())
    }

    fn take_timestamp_ms(&mut self) -> Option<f32> {
        let ts = self.timestamps.as_ref()?;
        let (tx, rx) = std::sync::mpsc::channel();
        ts.read.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device.poll(wgpu::Maintain::Wait);
        if rx.recv().ok().and_then(|r| r.ok()).is_none() {
            return None;
        }
        let period = ts.period;
        let mapped = ts.read.slice(..).get_mapped_range();
        let start = u64::from_le_bytes(mapped[0..8].try_into().ok()?);
        let end = u64::from_le_bytes(mapped[8..16].try_into().ok()?);
        drop(mapped);
        ts.read.unmap();
        if end < start {
            return None;
        }
        Some((end - start) as f32 * period / 1_000_000.0)
    }

    fn release_transients(&mut self, ids: [PooledTextureId; 4]) {
        for id in ids {
            self.pool.release(id);
        }
    }

    fn make_bindings(&self, ids: [PooledTextureId; 4]) -> SceneBindings {
        let sources = self.sources.expect("scene sources");
        let layer_bgs = [
            self.uber_bg(&self.black_view, self.pool.view(sources[0])),
            self.uber_bg(self.pool.view(ids[0]), self.pool.view(sources[1])),
            self.uber_bg(self.pool.view(ids[1]), self.pool.view(sources[2])),
            self.uber_bg(self.pool.view(ids[0]), self.pool.view(sources[3])),
        ];
        SceneBindings {
            transient_ids: ids,
            down_bg: self.fx_bg(self.pool.view(ids[1])),
            blur_h_bg: self.fx_bg(self.pool.view(ids[2])),
            blur_v_bg: self.fx_bg(self.pool.view(ids[3])),
            layer_bgs,
        }
    }

    fn uber_bg(&self, base: &wgpu::TextureView, layer: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("uber-bg"),
            layout: self.pipelines.uber_layout(),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(base),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(layer),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.lut_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(self.pipelines.linear()),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: uniform_binding(self.pipelines.ring(), self.pipelines.stride()),
                },
            ],
        })
    }

    fn fx_bg(&self, src: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-bg"),
            layout: self.pipelines.single_layout(),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(self.pipelines.linear()),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform_binding(self.pipelines.ring(), self.pipelines.stride()),
                },
            ],
        })
    }

    fn encode_pending_nv12(&mut self, encoder: &mut wgpu::CommandEncoder) -> Result<bool, RenderError> {
        if !self.pending_nv12.iter().any(Option::is_some) {
            return Ok(false);
        }
        let queue = self.queue.clone();
        let mut encoded_any = false;
        for slot_idx in 0..self.pending_nv12.len() {
            let Some(job) = self.pending_nv12[slot_idx].take() else {
                continue;
            };
            let Some(rgba_id) = self.nv12_slots[job.slot].as_ref().map(|s| s.rgba) else {
                continue;
            };
            let uniform = YuvUniform {
                flags: [job.matrix as u32, job.range as u32, 0, 0],
            };
            let offset = self.pipelines.write(&queue, uniform_bytes(&uniform));
            let pipeline = self.pipelines.ensure_yuv_nv12().map_err(RenderError::Gpu)?;
            let bg = &self.nv12_slots[job.slot].as_ref().unwrap().bg;
            draw_pass(
                encoder,
                pipeline,
                bg,
                self.pool.view(rgba_id),
                offset,
                true,
            );
            encoded_any = true;
        }
        Ok(encoded_any)
    }

    fn flush_pending_nv12(&mut self) -> Result<(), RenderError> {
        if !self.pending_nv12.iter().any(Option::is_some) {
            return Ok(());
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("nle-nv12-flush"),
            });
        if self.encode_pending_nv12(&mut encoder)? {
            self.queue.submit(Some(encoder.finish()));
            self.device.poll(wgpu::Maintain::Poll);
        }
        Ok(())
    }

    fn encode_frame(
        &mut self,
        width: u32,
        height: u32,
        layers: &[LayerParams; 4],
        blur: bool,
        ids: [PooledTextureId; 4],
        upsample_blur: bool,
    ) -> Result<(), RenderError> {
        let queue = self.queue.clone();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("nle-frame"),
            });
        if let Some(ts) = &self.timestamps {
            encoder.write_timestamp(&ts.query, 0);
        }
        // Merge staged NV12 -> RGBA conversion passes into this frame's CommandEncoder
        // so upload conversion + layer compositing execute in a single queue.submit.
        let _ = self.encode_pending_nv12(&mut encoder)?;
        let dest = [ids[0], ids[1], ids[0], ids[1]];
        for (index, layer) in layers.iter().enumerate() {
            let uniform = uber_from(layer);
            let offset = self.pipelines.write(&queue, uniform_bytes(&uniform));
            let clear = index == 0;
            let pipeline = self.pipelines.ensure_uber().map_err(RenderError::Gpu)?;
            let view = self.pool.view(dest[index]);
            let bg = &self.bindings.as_ref().unwrap().layer_bgs[index];
            draw_pass(&mut encoder, pipeline, bg, view, offset, clear);
        }
        if blur {
            let half_w = (width / 2).max(1) as f32;
            let half_h = (height / 2).max(1) as f32;
            let jobs = [
                (0.0, [0.0, 0.0], ids[2], 0usize),
                (1.0, [1.0 / half_w, 1.0 / half_h], ids[3], 1usize),
                (2.0, [1.0 / half_w, 1.0 / half_h], ids[2], 2usize),
            ];
            for (mode, texel, dest_id, bg_index) in jobs {
                let uniform = FxUniform {
                    params: [mode, texel[0], texel[1], 0.0],
                    extra: [0.0; 4],
                };
                let offset = self.pipelines.write(&queue, uniform_bytes(&uniform));
                let pipeline = self.pipelines.ensure_blur().map_err(RenderError::Gpu)?;
                let view = self.pool.view(dest_id);
                let bindings = self.bindings.as_ref().unwrap();
                let bg = match bg_index {
                    0 => &bindings.down_bg,
                    1 => &bindings.blur_h_bg,
                    _ => &bindings.blur_v_bg,
                };
                draw_pass(&mut encoder, pipeline, bg, view, offset, false);
            }
            if upsample_blur {
                let uniform = FxUniform {
                    params: [0.0, 0.0, 0.0, 0.0],
                    extra: [0.0; 4],
                };
                let offset = self.pipelines.write(&queue, uniform_bytes(&uniform));
                let pipeline = self.pipelines.ensure_blur().map_err(RenderError::Gpu)?;
                let view = self.pool.view(ids[0]);
                let bg = &self.bindings.as_ref().unwrap().blur_h_bg;
                draw_pass(&mut encoder, pipeline, bg, view, offset, false);
            }
        }
        if let Some(ts) = &self.timestamps {
            encoder.write_timestamp(&ts.query, 1);
            encoder.resolve_query_set(&ts.query, 0..2, &ts.resolve, 0);
            encoder.copy_buffer_to_buffer(&ts.resolve, 0, &ts.read, 0, 16);
        }
        self.queue.submit(Some(encoder.finish()));
        self.device.poll(wgpu::Maintain::Poll);
        Ok(())
    }
}

fn uber_from(layer: &LayerParams) -> UberUniform {
    UberUniform {
        m0: [layer.pos_x, layer.pos_y, layer.scale_x, layer.scale_y],
        m1: [layer.rotation_rad, 0.0, 0.0, 0.0],
        crop: layer.crop,
        grade0: [
            layer.exposure,
            layer.contrast,
            layer.saturation,
            layer.temperature,
        ],
        grade1: [
            layer.highlights,
            layer.shadows,
            layer.opacity,
            layer.lut_intensity,
        ],
        flags: [layer.blend, layer.mask, 0, 0],
        anchor: [layer.anchor_x, layer.anchor_y, 0.0, 0.0],
    }
}

fn hash_layers(width: u32, height: u32, layers: &[LayerParams; 4], blur: bool) -> u64 {
    let mut bytes = [0u8; 384];
    let mut cursor = 0usize;
    push_u32(&mut bytes, &mut cursor, width);
    push_u32(&mut bytes, &mut cursor, height);
    push_u32(&mut bytes, &mut cursor, u32::from(blur));
    for layer in layers {
        push_f32(&mut bytes, &mut cursor, layer.opacity);
        push_u32(&mut bytes, &mut cursor, layer.blend);
        push_f32(&mut bytes, &mut cursor, layer.rotation_rad);
        push_f32(&mut bytes, &mut cursor, layer.scale_x);
        push_f32(&mut bytes, &mut cursor, layer.scale_y);
        push_f32(&mut bytes, &mut cursor, layer.pos_x);
        push_f32(&mut bytes, &mut cursor, layer.pos_y);
        push_f32(&mut bytes, &mut cursor, layer.anchor_x);
        push_f32(&mut bytes, &mut cursor, layer.anchor_y);
        for value in layer.crop {
            push_f32(&mut bytes, &mut cursor, value);
        }
        push_f32(&mut bytes, &mut cursor, layer.exposure);
        push_f32(&mut bytes, &mut cursor, layer.contrast);
        push_f32(&mut bytes, &mut cursor, layer.saturation);
        push_f32(&mut bytes, &mut cursor, layer.temperature);
        push_f32(&mut bytes, &mut cursor, layer.highlights);
        push_f32(&mut bytes, &mut cursor, layer.shadows);
        push_f32(&mut bytes, &mut cursor, layer.lut_intensity);
        push_u32(&mut bytes, &mut cursor, layer.mask);
    }
    frame_state_hash(&bytes[..cursor])
}

fn push_u32(bytes: &mut [u8], cursor: &mut usize, value: u32) {
    bytes[*cursor..*cursor + 4].copy_from_slice(&value.to_le_bytes());
    *cursor += 4;
}

fn push_f32(bytes: &mut [u8], cursor: &mut usize, value: f32) {
    push_u32(bytes, cursor, value.to_bits());
}

fn rgba_desc(width: u32, height: u32) -> TextureDescriptor {
    TextureDescriptor {
        width,
        height,
        format: TextureFormat::Rgba8Unorm,
    }
}

fn copy_tex(texture: &wgpu::Texture, x: u32, y: u32) -> wgpu::TexelCopyTextureInfo<'_> {
    wgpu::TexelCopyTextureInfo {
        texture,
        mip_level: 0,
        origin: wgpu::Origin3d { x, y, z: 0 },
        aspect: wgpu::TextureAspect::All,
    }
}

fn draw_pass(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    bg: &wgpu::BindGroup,
    view: &wgpu::TextureView,
    offset: u32,
    clear: bool,
) {
    let load = if clear {
        wgpu::LoadOp::Clear(wgpu::Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        })
    } else {
        wgpu::LoadOp::Load
    };
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("nle-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bg, &[offset]);
    pass.draw(0..6, 0..1);
}

impl TimestampKit {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let query = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("nle-timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nle-ts-resolve"),
            size: 16,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nle-ts-read"),
            size: 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            query,
            resolve,
            read,
            period: queue.get_timestamp_period(),
        }
    }
}

fn is_software(info: &wgpu::AdapterInfo) -> bool {
    let name = info.name.to_ascii_lowercase();
    info.device_type == wgpu::DeviceType::Cpu
        || name.contains("llvmpipe")
        || name.contains("swiftshader")
        || name.contains("microsoft basic")
        || name.contains("software")
}

fn request_adapter(instance: &wgpu::Instance) -> Result<wgpu::Adapter, RenderError> {
    let primary = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
    }));
    if let Some(adapter) = primary {
        return Ok(adapter);
    }
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        force_fallback_adapter: true,
        compatible_surface: None,
    }))
    .ok_or_else(|| RenderError::GpuUnavailable("no wgpu adapter".into()))
}

fn open_device(
    adapter: &wgpu::Adapter,
) -> Result<(wgpu::Device, wgpu::Queue, bool), RenderError> {
    let timestamp_features =
        wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let want_timestamps = adapter.features().contains(timestamp_features);
    let limits = adapter.limits();
    let features = if want_timestamps {
        timestamp_features
    } else {
        wgpu::Features::empty()
    };
    match request_device(adapter, features, limits.clone(), "nle-render") {
        Ok(pair) => Ok((pair.0, pair.1, want_timestamps)),
        Err(first) => {
            if want_timestamps {
                if let Ok(pair) =
                    request_device(adapter, wgpu::Features::empty(), limits, "nle-render")
                {
                    return Ok((pair.0, pair.1, false));
                }
            }
            let have = adapter.limits();
            let mut downlevel = wgpu::Limits::downlevel_defaults();
            downlevel.max_texture_dimension_2d = have.max_texture_dimension_2d.min(8192);
            downlevel.max_buffer_size = have.max_buffer_size.min(256 * 1024 * 1024);
            request_device(
                adapter,
                wgpu::Features::empty(),
                downlevel,
                "nle-render-downlevel",
            )
            .map(|(device, queue)| (device, queue, false))
            .map_err(|err| RenderError::Gpu(format!("{first}; fallback: {err}")))
        }
    }
}

fn request_device(
    adapter: &wgpu::Adapter,
    features: wgpu::Features,
    limits: wgpu::Limits,
    label: &str,
) -> Result<(wgpu::Device, wgpu::Queue), String> {
    pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some(label),
            required_features: features,
            required_limits: limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
        },
        None,
    ))
    .map_err(|err| err.to_string())
}
