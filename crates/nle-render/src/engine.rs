//! Headless wgpu compositor. Public timeline types stay in the crate root; this is the GPU backend.

use std::collections::HashMap;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Instant;

use nle_core::BlendMode;

use crate::frame_cache::{frame_state_hash, DirtyRect, FrameCache};
use crate::pipeline_cache::{
    uniform_binding, uniform_bytes, FxUniform, PipelineCache, ProResParamsUniform, UberUniform,
    YuvUniform, PRORES_PARAMS_SIZE,
};
use crate::readback::ReadbackRing;
use crate::texture_pool::{
    TextureDescriptor, TextureFormat, WgpuTexturePool, TEXTURE_USAGE_TARGET,
};
use crate::{PooledTextureId, PoolStats, RenderError};

pub const MASK_CROP: u32 = 1;
pub const MASK_GRADE: u32 = 2;
pub const MASK_LUT: u32 = 4;

/// Floor for preview pools. 4K frames use [`vram_budget_for`], which returns 1024 MiB.
pub const DEFAULT_VRAM_BUDGET: usize = 512 * 1024 * 1024;

const MAX_COMPOSITE_LAYERS: usize = 8;

/// Resolution-adaptive pool budget. 4K and above get 1024 MiB; smaller frames get 512 MiB.
pub fn vram_budget_for(width: u32, height: u32) -> usize {
    let pixels = (width as usize).saturating_mul(height as usize);
    if width >= 3840 || height >= 2160 || pixels >= 3840 * 2160 {
        1024 * 1024 * 1024
    } else {
        512 * 1024 * 1024
    }
}

const USAGE_PLANE: u32 = 1 | 8;
const USAGE_PRORES_RGBA: u32 = TEXTURE_USAGE_TARGET | 16;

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

/// Preview composite size. Sources stay full resolution and are sampled into this target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderScale {
    #[default]
    Full,
    /// 1080p when the sequence is 3840×2160.
    Half,
    /// 540p when the sequence is 3840×2160.
    Quarter,
}

impl RenderScale {
    pub fn divisor(self) -> u32 {
        match self {
            Self::Full => 1,
            Self::Half => 2,
            Self::Quarter => 4,
        }
    }

    pub fn output_size(self, width: u32, height: u32) -> (u32, u32) {
        let divisor = self.divisor();
        ((width / divisor).max(1), (height / divisor).max(1))
    }
}

/// Reconstruction kernel for the scale pass. Preview [`RenderScale`] still composites at the reduced size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScaleFilter {
    #[default]
    Bilinear,
    Bicubic,
    Lanczos,
}

/// Display transform in the present pass. SDR stays on [`ToneMapMode::None`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToneMapMode {
    #[default]
    None = 0,
    Aces = 1,
    Reinhard = 2,
}

/// Optional passes wired to the precompiled FX shaders. Empty by default.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PostFx {
    pub chroma_key: bool,
    pub vignette: bool,
    pub chromatic: bool,
    pub grain: bool,
    pub transition: Option<u32>,
    pub transition_progress: f32,
}

impl PostFx {
    pub fn is_empty(self) -> bool {
        !self.chroma_key
            && !self.vignette
            && !self.chromatic
            && !self.grain
            && self.transition.is_none()
    }

    pub fn pass_count(self) -> u32 {
        u32::from(self.chroma_key)
            + u32::from(self.vignette)
            + u32::from(self.chromatic)
            + u32::from(self.grain)
            + u32::from(self.transition.is_some())
    }
}

/// First layer that must be drawn. Earlier layers are fully covered by an opaque, uncropped, axis-aligned layer.
pub fn first_visible_layer(params: &[LayerParams]) -> usize {
    let mut start = 0usize;
    for (index, layer) in params.iter().enumerate() {
        if layer_covers_frame(layer) {
            start = index;
        }
    }
    start
}

fn layer_covers_frame(layer: &LayerParams) -> bool {
    layer.opacity >= 0.999
        && layer.blend == 0
        && layer.rotation_rad.abs() < 1.0e-3
        && layer.scale_x >= 1.0
        && layer.scale_y >= 1.0
        && layer.pos_x.abs() < 1.0e-3
        && layer.pos_y.abs() < 1.0e-3
        && layer.crop.iter().all(|value| value.abs() <= 1.0e-4)
        && layer.mask & MASK_CROP == 0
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

#[derive(Clone, Copy)]
pub struct ProResFrameUpload<'a> {
    pub width: u32,
    pub height: u32,
    pub mb_width: u32,
    pub mb_height: u32,
    pub matrix: YuvMatrix,
    pub range: YuvRange,
    pub luma_qmat: &'a [u8; 64],
    pub chroma_qmat: &'a [u8; 64],
    pub mb_qscales: &'a [u16],
    pub y_blocks_bytes: &'a [u8],
    pub u_blocks_bytes: &'a [u8],
    pub v_blocks_bytes: &'a [u8],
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
    ten_bit: bool,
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
    ten_bit: bool,
}

struct RgbaSlot {
    width: u32,
    height: u32,
    rgba: PooledTextureId,
}

struct StorageBuf {
    buffer: wgpu::Buffer,
    capacity: u64,
}

struct ProResSlot {
    width: u32,
    height: u32,
    params_buf: wgpu::Buffer,
    qmat_buf: wgpu::Buffer,
    y_blocks: StorageBuf,
    u_blocks: StorageBuf,
    v_blocks: StorageBuf,
    mb_qscales: StorageBuf,
    decoded_yuv: StorageBuf,
    rgba: PooledTextureId,
    idct_bg: wgpu::BindGroup,
    yuv422_bg: wgpu::BindGroup,
}

#[derive(Clone, Copy)]
struct PendingProResPass {
    slot: usize,
    width: u32,
    height: u32,
    mb_width: u32,
    mb_height: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SourceSet {
    ids: [PooledTextureId; MAX_COMPOSITE_LAYERS],
    count: u8,
}

struct SceneBindings {
    transient_ids: [PooledTextureId; 4],
    layer_bgs: Vec<wgpu::BindGroup>,
    ping_bg: [wgpu::BindGroup; 2],
    blur_h_bg: wgpu::BindGroup,
    blur_v_bg: wgpu::BindGroup,
    transition_bg: wgpu::BindGroup,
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
    sources: Option<SourceSet>,
    sources_external: bool,
    scene_size: Option<(u32, u32)>,
    held_transients: Option<[PooledTextureId; 4]>,
    present_held: Option<PooledTextureId>,
    working_format: TextureFormat,
    linear_working: bool,
    render_scale: RenderScale,
    scale_filter: ScaleFilter,
    tone_map: ToneMapMode,
    post_fx: PostFx,
    p010_supported: bool,
    nv12_slots: [Option<Nv12Slot>; MAX_COMPOSITE_LAYERS],
    pending_nv12: [Option<PendingNv12Pass>; MAX_COMPOSITE_LAYERS],
    prores_slots: [Option<ProResSlot>; MAX_COMPOSITE_LAYERS],
    pending_prores: [Option<PendingProResPass>; MAX_COMPOSITE_LAYERS],
    prores_qscale_scratch: Vec<u8>,
    prores_qmat_scratch: [u8; 128],
    p010_fallback_y: Vec<u8>,
    p010_fallback_uv: Vec<u8>,
    rgba_slots: [Option<RgbaSlot>; MAX_COMPOSITE_LAYERS],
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
        let (device, queue, _ts) = open_device(&adapter)?;
        let (working_format, linear_working) = choose_working_format(&adapter);
        Self::init_with_device(
            Arc::new(device),
            queue,
            format!("{} / {:?}", info.name, info.backend),
            software,
            budget_bytes,
            working_format,
            linear_working,
        )
    }

    /// Creates a `GpuRenderEngine` backed by an externally owned `wgpu::Device` and `wgpu::Queue`
    /// (for example `eframe`'s shared `egui_wgpu::RenderState`), enabling zero-readback preview.
    pub fn from_shared_device(
        device: Arc<wgpu::Device>,
        queue: wgpu::Queue,
        adapter_name: String,
        software: bool,
        budget_bytes: usize,
    ) -> Result<Self, RenderError> {
        let (working_format, linear_working) = if software {
            (TextureFormat::Rgba8Unorm, false)
        } else {
            (TextureFormat::Rgba16Float, true)
        };
        Self::init_with_device(
            device,
            queue,
            adapter_name,
            software,
            budget_bytes,
            working_format,
            linear_working,
        )
    }

    /// Creates a `GpuRenderEngine` from an externally owned `wgpu::Adapter`, `Device`, and `Queue`,
    /// probing `adapter` for `Rgba16Float` linear-target support and hardware/software classification.
    pub fn from_shared_adapter(
        adapter: &wgpu::Adapter,
        device: Arc<wgpu::Device>,
        queue: wgpu::Queue,
        budget_bytes: usize,
    ) -> Result<Self, RenderError> {
        let info = adapter.get_info();
        let software = is_software(&info);
        let (working_format, linear_working) = choose_working_format(adapter);
        Self::init_with_device(
            device,
            queue,
            format!("{} / {:?}", info.name, info.backend),
            software,
            budget_bytes,
            working_format,
            linear_working,
        )
    }

    fn init_with_device(
        device: Arc<wgpu::Device>,
        queue: wgpu::Queue,
        adapter_name: String,
        software: bool,
        budget_bytes: usize,
        working_format: TextureFormat,
        linear_working: bool,
    ) -> Result<Self, RenderError> {
        let timestamp_features =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let timestamp_supported = device.features().contains(timestamp_features);
        let timestamps = if timestamp_supported {
            Some(TimestampKit::new(&device, &queue))
        } else {
            None
        };
        let max_texture_2d = device.limits().max_texture_dimension_2d;
        let mut pipelines = PipelineCache::new(Arc::clone(&device)).map_err(RenderError::Gpu)?;
        pipelines.set_working_format(match working_format {
            TextureFormat::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
            _ => wgpu::TextureFormat::Rgba8Unorm,
        });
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
            present_held: None,
            working_format,
            linear_working,
            render_scale: RenderScale::Full,
            scale_filter: ScaleFilter::Bilinear,
            tone_map: ToneMapMode::None,
            post_fx: PostFx::default(),
            p010_supported: device.features().contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM),
            nv12_slots: std::array::from_fn(|_| None),
            pending_nv12: [None; MAX_COMPOSITE_LAYERS],
            prores_slots: std::array::from_fn(|_| None),
            pending_prores: [None; MAX_COMPOSITE_LAYERS],
            prores_qscale_scratch: Vec::new(),
            prores_qmat_scratch: [0u8; 128],
            p010_fallback_y: Vec::new(),
            p010_fallback_uv: Vec::new(),
            rgba_slots: std::array::from_fn(|_| None),
            timestamps,
            timestamp_supported,
            binding_rebuilds: 0,
            adapter_name,
            software,
            max_texture_2d,
            queue,
            device,
        })
    }

    /// Returns the underlying `wgpu::TextureView` for a live pooled texture so callers sharing the
    /// same `wgpu::Device` (such as `egui_wgpu::Renderer`) can display it with zero CPU readback.
    pub fn texture_view(&self, id: PooledTextureId) -> &wgpu::TextureView {
        self.pool.view(id)
    }

    pub fn render_scale(&self) -> RenderScale {
        self.render_scale
    }

    pub fn scale_filter(&self) -> ScaleFilter {
        self.scale_filter
    }

    pub fn set_vram_budget(&mut self, budget_bytes: usize) {
        self.pool.set_budget_bytes(budget_bytes);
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

    pub fn uses_linear_target(&self) -> bool {
        self.linear_working
    }

    pub fn output_size(&self, width: u32, height: u32) -> (u32, u32) {
        self.render_scale.output_size(width, height)
    }

    pub fn set_render_scale(&mut self, scale: RenderScale) {
        self.render_scale = scale;
    }

    pub fn set_scale_filter(&mut self, filter: ScaleFilter) {
        self.scale_filter = filter;
    }

    pub fn set_tone_map(&mut self, mode: ToneMapMode) {
        self.tone_map = mode;
    }

    pub fn p010_supported(&self) -> bool {
        self.p010_supported
    }

    pub fn set_post_fx(&mut self, fx: PostFx) {
        self.post_fx = fx;
    }

    pub fn open_for_frame(width: u32, height: u32) -> Result<Self, RenderError> {
        Self::open(vram_budget_for(width, height))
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
        self.flush_pending_prores()?;
        let started = Instant::now();
        let (tx, rx) = std::sync::mpsc::channel();
        self.queue.on_submitted_work_done(move || {
            let _ = tx.send(());
        });
        loop {
            let status = self.device.poll(wgpu::Maintain::Wait);
            match rx.try_recv() {
                Ok(()) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(RenderError::Gpu(
                        "submitted-work callback was not invoked".into(),
                    ));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    if matches!(status, wgpu::MaintainResult::SubmissionQueueEmpty) {
                        rx.recv().map_err(|_| {
                            RenderError::Gpu("submitted-work callback was not invoked".into())
                        })?;
                        break;
                    }
                }
            }
        }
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
        if slot >= MAX_COMPOSITE_LAYERS || width == 0 || height == 0 {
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
        if slot >= MAX_COMPOSITE_LAYERS || width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err(RenderError::InvalidDimensions(width, height));
        }
        let half_w = width / 2;
        let half_h = height / 2;
        if y_plane.len() < (width as usize) * (height as usize)
            || uv_plane.len() < (half_w as usize) * (half_h as usize) * 2
        {
            return Err(RenderError::Gpu("nv12 plane is short".into()));
        }
        self.ensure_nv12_slot(slot, width, height, false)?;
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
            ten_bit: false,
        });
        Ok(rgba_id)
    }

    /// Uploads P010 (10-bit NV12 in the high bits of uint16) and stages the same YUV pass.
    /// Falls back automatically to 8-bit NV12 downsampling when `TEXTURE_FORMAT_16BIT_NORM` is unavailable.
    pub fn upload_p010_frame(
        &mut self,
        slot: usize,
        width: u32,
        height: u32,
        matrix: YuvMatrix,
        range: YuvRange,
        y_plane: &[u8],
        uv_plane: &[u8],
    ) -> Result<PooledTextureId, RenderError> {
        if slot >= MAX_COMPOSITE_LAYERS || width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err(RenderError::InvalidDimensions(width, height));
        }
        let half_w = width / 2;
        let half_h = height / 2;
        let y_samples = (width as usize).saturating_mul(height as usize);
        let uv_samples = (half_w as usize)
            .saturating_mul(half_h as usize)
            .saturating_mul(2);
        let y_bytes = y_samples.saturating_mul(2);
        let uv_bytes = uv_samples.saturating_mul(2);
        if y_plane.len() < y_bytes || uv_plane.len() < uv_bytes {
            return Err(RenderError::Gpu("p010 plane is short".into()));
        }
        if !self.p010_supported {
            let mut y_buf = std::mem::take(&mut self.p010_fallback_y);
            let mut uv_buf = std::mem::take(&mut self.p010_fallback_uv);
            y_buf.resize(y_samples, 0);
            uv_buf.resize(uv_samples, 0);
            for (dst, src) in y_buf.iter_mut().zip(y_plane[..y_bytes].chunks_exact(2)) {
                *dst = (u16::from_le_bytes([src[0], src[1]]) >> 8) as u8;
            }
            for (dst, src) in uv_buf.iter_mut().zip(uv_plane[..uv_bytes].chunks_exact(2)) {
                *dst = (u16::from_le_bytes([src[0], src[1]]) >> 8) as u8;
            }
            let res = self.upload_nv12_frame(slot, width, height, matrix, range, &y_buf, &uv_buf);
            self.p010_fallback_y = y_buf;
            self.p010_fallback_uv = uv_buf;
            return res;
        }
        self.ensure_nv12_slot(slot, width, height, true)?;
        let (y_id, uv_id, rgba_id) = {
            let stored = self.nv12_slots[slot].as_ref().unwrap();
            (stored.y, stored.uv, stored.rgba)
        };
        self.queue.write_texture(
            copy_tex(self.pool.texture(y_id), 0, 0),
            &y_plane[..y_bytes],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width.saturating_mul(2)),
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
            &uv_plane[..uv_bytes],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(half_w.saturating_mul(4)),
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
            ten_bit: true,
        });
        Ok(rgba_id)
    }

    /// Uploads ProRes 422 DCT blocks, quantization matrices, and per-MB qscales and stages
    /// the GPU compute IDCT + 4:2:2 YUV->RGBA passes into `pending_prores`.
    pub fn upload_prores_frame(
        &mut self,
        slot: usize,
        frame: &ProResFrameUpload<'_>,
    ) -> Result<PooledTextureId, RenderError> {
        if slot >= MAX_COMPOSITE_LAYERS {
            return Err(RenderError::Gpu(format!(
                "prores slot {slot} >= {MAX_COMPOSITE_LAYERS}"
            )));
        }
        if frame.width == 0
            || frame.height == 0
            || frame.width > self.max_texture_2d
            || frame.height > self.max_texture_2d
        {
            return Err(RenderError::InvalidDimensions(frame.width, frame.height));
        }
        let expected_mb_w = frame.width.div_ceil(16);
        let expected_mb_h = frame.height.div_ceil(16);
        if frame.mb_width != expected_mb_w || frame.mb_height != expected_mb_h {
            return Err(RenderError::InvalidDimensions(frame.width, frame.height));
        }
        if frame.mb_width > 65535 / 8 || frame.mb_height > 65535 {
            return Err(RenderError::InvalidDimensions(frame.width, frame.height));
        }
        let total_mbs = (frame.mb_width as usize)
            .checked_mul(frame.mb_height as usize)
            .ok_or_else(|| RenderError::InvalidDimensions(frame.width, frame.height))?;
        if total_mbs == 0 {
            return Err(RenderError::InvalidDimensions(frame.width, frame.height));
        }
        if frame.luma_qmat.contains(&0) || frame.chroma_qmat.contains(&0) {
            return Err(RenderError::Gpu("prores qmat contains zero entry".into()));
        }
        let y_bytes_needed = total_mbs
            .checked_mul(512)
            .ok_or_else(|| RenderError::Gpu("prores y size overflow".into()))?;
        let u_bytes_needed = total_mbs
            .checked_mul(256)
            .ok_or_else(|| RenderError::Gpu("prores u size overflow".into()))?;
        let v_bytes_needed = total_mbs
            .checked_mul(256)
            .ok_or_else(|| RenderError::Gpu("prores v size overflow".into()))?;
        let decoded_yuv_bytes_needed = total_mbs
            .checked_mul(2048)
            .ok_or_else(|| RenderError::Gpu("prores decoded_yuv size overflow".into()))?;
        let qscales_raw_bytes = total_mbs
            .checked_mul(2)
            .ok_or_else(|| RenderError::Gpu("prores qscale size overflow".into()))?;
        let qscales_bytes_needed = qscales_raw_bytes.div_ceil(4).max(1) * 4;

        if frame.mb_qscales.len() != total_mbs {
            return Err(RenderError::Gpu(format!(
                "prores mb_qscales len {} != {total_mbs}",
                frame.mb_qscales.len()
            )));
        }
        if frame.y_blocks_bytes.len() != y_bytes_needed {
            return Err(RenderError::Gpu(format!(
                "prores y_blocks_bytes len {} != {y_bytes_needed}",
                frame.y_blocks_bytes.len()
            )));
        }
        if frame.u_blocks_bytes.len() != u_bytes_needed {
            return Err(RenderError::Gpu(format!(
                "prores u_blocks_bytes len {} != {u_bytes_needed}",
                frame.u_blocks_bytes.len()
            )));
        }
        if frame.v_blocks_bytes.len() != v_bytes_needed {
            return Err(RenderError::Gpu(format!(
                "prores v_blocks_bytes len {} != {v_bytes_needed}",
                frame.v_blocks_bytes.len()
            )));
        }

        if self.pending_prores[slot].is_some() {
            self.flush_pending_prores()?;
        }

        self.ensure_prores_slot(
            slot,
            frame.width,
            frame.height,
            y_bytes_needed as u64,
            u_bytes_needed as u64,
            v_bytes_needed as u64,
            qscales_bytes_needed as u64,
            decoded_yuv_bytes_needed as u64,
        )?;

        self.prores_qmat_scratch[..64].copy_from_slice(frame.luma_qmat);
        self.prores_qmat_scratch[64..128].copy_from_slice(frame.chroma_qmat);

        self.prores_qscale_scratch.resize(qscales_bytes_needed, 0);
        for (dst, &q) in self
            .prores_qscale_scratch
            .chunks_exact_mut(2)
            .zip(frame.mb_qscales.iter())
        {
            dst.copy_from_slice(&q.to_le_bytes());
        }
        if total_mbs % 2 == 1 {
            let tail = total_mbs * 2;
            self.prores_qscale_scratch[tail] = 0;
            self.prores_qscale_scratch[tail + 1] = 0;
        }

        let params_uniform = ProResParamsUniform {
            width: frame.width,
            height: frame.height,
            mb_width: frame.mb_width,
            mb_height: frame.mb_height,
            matrix: frame.matrix as u32,
            range: frame.range as u32,
            _pad0: 0,
            _pad1: 0,
        };

        let rgba_id = {
            let stored = self.prores_slots[slot].as_ref().unwrap();
            self.queue
                .write_buffer(&stored.params_buf, 0, uniform_bytes(&params_uniform));
            self.queue
                .write_buffer(&stored.qmat_buf, 0, &self.prores_qmat_scratch);
            self.queue.write_buffer(
                &stored.mb_qscales.buffer,
                0,
                &self.prores_qscale_scratch[..qscales_bytes_needed],
            );
            self.queue
                .write_buffer(&stored.y_blocks.buffer, 0, frame.y_blocks_bytes);
            self.queue
                .write_buffer(&stored.u_blocks.buffer, 0, frame.u_blocks_bytes);
            self.queue
                .write_buffer(&stored.v_blocks.buffer, 0, frame.v_blocks_bytes);
            stored.rgba
        };

        self.pending_prores[slot] = Some(PendingProResPass {
            slot,
            width: frame.width,
            height: frame.height,
            mb_width: frame.mb_width,
            mb_height: frame.mb_height,
        });
        Ok(rgba_id)
    }

    /// Composites externally uploaded layer textures. The returned id stays valid until the next
    /// `render_external_layers` or `render_layers` call. Its size is [`Self::output_size`].
    pub fn render_external_layers(
        &mut self,
        width: u32,
        height: u32,
        sources: &[PooledTextureId],
        params: &[LayerParams],
        blur: bool,
    ) -> Result<PooledTextureId, RenderError> {
        if sources.is_empty() || params.is_empty() || width == 0 || height == 0 {
            return Err(RenderError::InvalidDimensions(width, height));
        }
        if sources.len() > MAX_COMPOSITE_LAYERS {
            return Err(RenderError::Gpu(format!(
                "composite layer count {} exceeds {MAX_COMPOSITE_LAYERS}",
                sources.len()
            )));
        }
        let count = sources.len().min(params.len());
        let mut ids = [sources[0]; MAX_COMPOSITE_LAYERS];
        for (index, id) in sources.iter().take(count).enumerate() {
            ids[index] = *id;
        }
        let set = SourceSet {
            ids,
            count: count as u8,
        };
        if self.scene_size != Some((width, height)) || !self.sources_external {
            self.drop_scene();
            self.sources_external = true;
            self.scene_size = Some((width, height));
        }
        if self.sources != Some(set) {
            self.sources = Some(set);
            self.bindings = None;
        }
        self.render_composite(width, height, &params[..count], blur)
    }

    /// Draws `plan` bottom-to-top. Fully covered layers below an opaque top layer are not drawn.
    pub fn render_plan(
        &mut self,
        plan: &crate::RenderGraphPlan,
        textures: &[PooledTextureId],
        blur: bool,
    ) -> Result<PooledTextureId, RenderError> {
        if plan.layers.is_empty() || textures.len() < plan.layers.len() || plan.width == 0 || plan.height == 0
        {
            return Err(RenderError::InvalidDimensions(plan.width, plan.height));
        }
        if plan.layers.len() > MAX_COMPOSITE_LAYERS {
            return Err(RenderError::Gpu(format!(
                "render plan has {} layers; the compositor draws at most {MAX_COMPOSITE_LAYERS}",
                plan.layers.len()
            )));
        }
        let params: Vec<LayerParams> = plan.layers.iter().map(layer_params_from_node).collect();
        let start = first_visible_layer(&params);
        self.render_external_layers(
            plan.width,
            plan.height,
            &textures[start..plan.layers.len()],
            &params[start..],
            blur,
        )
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
        self.release_held();
        let hash = hash_layers(width, height, layers, blur, self.preview_fingerprint());
        if self.frame_cache.observe(hash) {
            return Ok(self.stats(true, started, 0, 0));
        }
        self.ensure_scene(width, height)?;
        let (out_w, out_h) = self.output_size(width, height);
        let ids = self.acquire_transients(out_w, out_h);
        self.rebuild_bindings_if_needed(ids);
        let present = self.acquire_present(out_w, out_h);
        let encoded = self.encode_frame(out_w, out_h, layers, blur, ids, false, present);
        self.release_transients(ids);
        if let Some(id) = present {
            self.pool.release(id);
        }
        encoded?;
        let start = first_visible_layer(layers);
        let mut passes = layers.len().saturating_sub(start) as u32;
        passes += self.post_fx.pass_count();
        if blur {
            passes += 3;
        }
        if self.linear_working {
            passes += 1;
        }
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
        let mut dst = Vec::new();
        self.read_rgba_into(id, width, height, &mut dst)?;
        Ok(dst)
    }

    /// Copies `id` into `dst`, reusing `dst`'s allocation when it is already large enough.
    pub fn read_rgba_into(
        &mut self,
        id: PooledTextureId,
        width: u32,
        height: u32,
        dst: &mut Vec<u8>,
    ) -> Result<(), RenderError> {
        self.flush_pending_nv12()?;
        self.flush_pending_prores()?;
        self.readback
            .read_texture_into(&self.device, &self.queue, self.pool.texture(id), width, height, dst)
            .map_err(RenderError::Gpu)
    }

    /// Queues a copy. After three staged frames, [`Self::take_delayed_readback`] returns frame N-2.
    pub fn stage_readback(
        &mut self,
        id: PooledTextureId,
        width: u32,
        height: u32,
    ) -> Result<(), RenderError> {
        self.flush_pending_nv12()?;
        self.flush_pending_prores()?;
        self.readback
            .stage_readback(&self.device, &self.queue, self.pool.texture(id), width, height)
            .map_err(RenderError::Gpu)
    }

    pub fn take_delayed_readback(&mut self, dst: &mut Vec<u8>) -> Result<Option<()>, RenderError> {
        self.readback
            .take_delayed_into(&self.device, dst)
            .map_err(RenderError::Gpu)
    }

    /// Drains one in-flight readback, including the tail of a short export.
    pub fn flush_delayed_readback(&mut self, dst: &mut Vec<u8>) -> Result<Option<()>, RenderError> {
        self.readback
            .flush_delayed_into(&self.device, dst)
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
        let yuv_sampler = self.pipelines.linear().clone();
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
                    resource: wgpu::BindingResource::Sampler(&yuv_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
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
        self.flush_pending_prores()?;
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
        let mut ids = [PooledTextureId(0); MAX_COMPOSITE_LAYERS];
        for (index, color) in COLORS.iter().enumerate() {
            let id = self.pool.acquire(rgba_desc(width, height), TEXTURE_USAGE_TARGET);
            self.upload_solid(id, width, height, *color);
            ids[index] = id;
        }
        self.sources = Some(SourceSet { ids, count: 4 });
        self.sources_external = false;
        self.scene_size = Some((width, height));
        self.bindings = None;
        Ok(())
    }

    fn drop_scene(&mut self) {
        if !self.sources_external {
            if let Some(sources) = self.sources.take() {
                for id in sources.ids.iter().take(sources.count as usize) {
                    self.pool.release(*id);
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
        let ping = self.target_desc(width, height);
        let half = self.target_desc((width / 2).max(1), (height / 2).max(1));
        [
            self.pool.acquire(ping, TEXTURE_USAGE_TARGET),
            self.pool.acquire(ping, TEXTURE_USAGE_TARGET),
            self.pool.acquire(half, TEXTURE_USAGE_TARGET),
            self.pool.acquire(half, TEXTURE_USAGE_TARGET),
        ]
    }

    fn target_desc(&self, width: u32, height: u32) -> TextureDescriptor {
        TextureDescriptor {
            width,
            height,
            format: self.working_format,
        }
    }

    fn acquire_present(&mut self, width: u32, height: u32) -> Option<PooledTextureId> {
        if self.linear_working {
            Some(self.pool.acquire(rgba_desc(width, height), TEXTURE_USAGE_TARGET))
        } else {
            None
        }
    }

    fn release_held(&mut self) {
        if let Some(previous) = self.held_transients.take() {
            self.release_transients(previous);
        }
        if let Some(id) = self.present_held.take() {
            self.pool.release(id);
        }
    }

    fn rebuild_bindings_if_needed(&mut self, ids: [PooledTextureId; 4]) {
        let known = self
            .bindings
            .as_ref()
            .map(|bindings| bindings.transient_ids)
            == Some(ids);
        if !known {
            self.bindings = Some(self.make_bindings(ids));
            self.binding_rebuilds += 1;
        }
    }

    fn preview_fingerprint(&self) -> u32 {
        let scale = match self.render_scale {
            RenderScale::Full => 0,
            RenderScale::Half => 1,
            RenderScale::Quarter => 2,
        };
        let filter = match self.scale_filter {
            ScaleFilter::Bilinear => 0,
            ScaleFilter::Bicubic => 1,
            ScaleFilter::Lanczos => 2,
        };
        let mut fx = 0u32;
        if self.post_fx.chroma_key {
            fx |= 1;
        }
        if self.post_fx.vignette {
            fx |= 2;
        }
        if self.post_fx.chromatic {
            fx |= 4;
        }
        if self.post_fx.grain {
            fx |= 8;
        }
        if self.post_fx.transition.is_some() {
            fx |= 16;
        }
        let tone = match self.tone_map {
            ToneMapMode::None => 0,
            ToneMapMode::Aces => 1,
            ToneMapMode::Reinhard => 2,
        };
        scale | (filter << 2) | (fx << 4) | (u32::from(self.linear_working) << 12) | (tone << 18)
    }

    fn render_composite(
        &mut self,
        width: u32,
        height: u32,
        params: &[LayerParams],
        blur: bool,
    ) -> Result<PooledTextureId, RenderError> {
        self.warmup()?;
        self.release_held();
        let (out_w, out_h) = self.output_size(width, height);
        let ids = self.acquire_transients(out_w, out_h);
        self.rebuild_bindings_if_needed(ids);
        let present = self.acquire_present(out_w, out_h);
        match self.encode_frame(out_w, out_h, params, blur, ids, blur, present) {
            Ok(cursor) => {
                self.held_transients = Some(ids);
                if let Some(id) = present {
                    self.present_held = Some(id);
                    Ok(id)
                } else {
                    Ok(ids[cursor])
                }
            }
            Err(err) => {
                self.release_transients(ids);
                if let Some(id) = present {
                    self.pool.release(id);
                }
                Err(err)
            }
        }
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

    fn ensure_nv12_slot(
        &mut self,
        slot: usize,
        width: u32,
        height: u32,
        ten_bit: bool,
    ) -> Result<(), RenderError> {
        if let Some(existing) = &self.nv12_slots[slot] {
            if existing.width == width && existing.height == height && existing.ten_bit == ten_bit {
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
        let (y_format, uv_format) = if ten_bit {
            (TextureFormat::R16Unorm, TextureFormat::Rg16Unorm)
        } else {
            (TextureFormat::R8Unorm, TextureFormat::Rg8Unorm)
        };
        let y = self.pool.acquire(
            TextureDescriptor {
                width,
                height,
                format: y_format,
            },
            USAGE_PLANE,
        );
        let uv = self.pool.acquire(
            TextureDescriptor {
                width: half_w,
                height: half_h,
                format: uv_format,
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
                    resource: wgpu::BindingResource::Sampler(self.pipelines.linear()),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: uniform_binding(&ring, stride),
                },
            ],
        });
        self.nv12_slots[slot] = Some(Nv12Slot {
            width,
            height,
            ten_bit,
            y,
            uv,
            rgba,
            bg,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn ensure_prores_slot(
        &mut self,
        slot: usize,
        width: u32,
        height: u32,
        y_bytes: u64,
        u_bytes: u64,
        v_bytes: u64,
        qscale_bytes: u64,
        decoded_yuv_bytes: u64,
    ) -> Result<(), RenderError> {
        if let Some(existing) = &self.prores_slots[slot] {
            if existing.width == width
                && existing.height == height
                && existing.y_blocks.capacity >= y_bytes
                && existing.u_blocks.capacity >= u_bytes
                && existing.v_blocks.capacity >= v_bytes
                && existing.mb_qscales.capacity >= qscale_bytes
                && existing.decoded_yuv.capacity >= decoded_yuv_bytes
            {
                return Ok(());
            }
        }

        // Flush any pending ProRes compute work before reallocating buffers or replacing rgba.
        self.flush_pending_prores()?;
        self.warmup()?;

        let make_storage = |label: &str, size: u64| -> StorageBuf {
            let cap = size.max(4);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: cap,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            StorageBuf {
                buffer,
                capacity: cap,
            }
        };

        if let Some(mut old) = self.prores_slots[slot].take() {
            let rgba_changed = old.width != width || old.height != height;
            let mut idct_changed = false;
            let mut decoded_changed = false;

            if old.y_blocks.capacity < y_bytes {
                old.y_blocks = make_storage("prores-y-blocks", y_bytes);
                idct_changed = true;
            }
            if old.u_blocks.capacity < u_bytes {
                old.u_blocks = make_storage("prores-u-blocks", u_bytes);
                idct_changed = true;
            }
            if old.v_blocks.capacity < v_bytes {
                old.v_blocks = make_storage("prores-v-blocks", v_bytes);
                idct_changed = true;
            }
            if old.mb_qscales.capacity < qscale_bytes {
                old.mb_qscales = make_storage("prores-mb-qscales", qscale_bytes);
                idct_changed = true;
            }
            if old.decoded_yuv.capacity < decoded_yuv_bytes {
                old.decoded_yuv = make_storage("prores-decoded-yuv", decoded_yuv_bytes);
                idct_changed = true;
                decoded_changed = true;
            }

            if rgba_changed {
                self.pool.release(old.rgba);
                self.sizes.remove(&old.rgba);
                let new_rgba = self
                    .pool
                    .acquire(rgba_desc(width, height), USAGE_PRORES_RGBA);
                self.sizes.insert(new_rgba, (width, height));
                old.rgba = new_rgba;
                old.width = width;
                old.height = height;
            }

            if idct_changed {
                old.idct_bg = self.make_prores_idct_bg(
                    &old.params_buf,
                    &old.y_blocks.buffer,
                    &old.u_blocks.buffer,
                    &old.v_blocks.buffer,
                    &old.mb_qscales.buffer,
                    &old.qmat_buf,
                    &old.decoded_yuv.buffer,
                );
                self.binding_rebuilds += 1;
            }
            if decoded_changed || rgba_changed {
                old.yuv422_bg = self.make_prores_yuv422_bg(
                    &old.params_buf,
                    &old.decoded_yuv.buffer,
                    self.pool.view(old.rgba),
                );
                self.binding_rebuilds += 1;
            }

            self.prores_slots[slot] = Some(old);
            return Ok(());
        }

        let params_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("prores-params"),
            size: PRORES_PARAMS_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let qmat_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("prores-qmat"),
            size: 128,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let y_blocks = make_storage("prores-y-blocks", y_bytes);
        let u_blocks = make_storage("prores-u-blocks", u_bytes);
        let v_blocks = make_storage("prores-v-blocks", v_bytes);
        let mb_qscales = make_storage("prores-mb-qscales", qscale_bytes);
        let decoded_yuv = make_storage("prores-decoded-yuv", decoded_yuv_bytes);
        let rgba = self
            .pool
            .acquire(rgba_desc(width, height), USAGE_PRORES_RGBA);
        self.sizes.insert(rgba, (width, height));

        let idct_bg = self.make_prores_idct_bg(
            &params_buf,
            &y_blocks.buffer,
            &u_blocks.buffer,
            &v_blocks.buffer,
            &mb_qscales.buffer,
            &qmat_buf,
            &decoded_yuv.buffer,
        );
        let yuv422_bg =
            self.make_prores_yuv422_bg(&params_buf, &decoded_yuv.buffer, self.pool.view(rgba));
        self.binding_rebuilds += 2;

        self.prores_slots[slot] = Some(ProResSlot {
            width,
            height,
            params_buf,
            qmat_buf,
            y_blocks,
            u_blocks,
            v_blocks,
            mb_qscales,
            decoded_yuv,
            rgba,
            idct_bg,
            yuv422_bg,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn make_prores_idct_bg(
        &self,
        params_buf: &wgpu::Buffer,
        y_blocks: &wgpu::Buffer,
        u_blocks: &wgpu::Buffer,
        v_blocks: &wgpu::Buffer,
        mb_qscales: &wgpu::Buffer,
        qmat_buf: &wgpu::Buffer,
        decoded_yuv: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("prores-idct-bg"),
            layout: self.pipelines.prores_idct_layout(),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: y_blocks.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: u_blocks.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: v_blocks.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: mb_qscales.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: qmat_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: decoded_yuv.as_entire_binding(),
                },
            ],
        })
    }

    fn make_prores_yuv422_bg(
        &self,
        params_buf: &wgpu::Buffer,
        decoded_yuv: &wgpu::Buffer,
        out_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("prores-yuv422-bg"),
            layout: self.pipelines.prores_yuv422_layout(),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: decoded_yuv.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(out_view),
                },
            ],
        })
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
        let count = sources.count as usize;
        let mut layer_bgs = Vec::with_capacity(count);
        for index in 0..count {
            let bg = if index == 0 {
                self.uber_bg(&self.black_view, self.pool.view(sources.ids[index]))
            } else if index % 2 == 1 {
                self.uber_bg(self.pool.view(ids[0]), self.pool.view(sources.ids[index]))
            } else {
                self.uber_bg(self.pool.view(ids[1]), self.pool.view(sources.ids[index]))
            };
            layer_bgs.push(bg);
        }
        let second = if count > 1 { 1 } else { 0 };
        SceneBindings {
            transient_ids: ids,
            ping_bg: [
                self.fx_bg(self.pool.view(ids[0])),
                self.fx_bg(self.pool.view(ids[1])),
            ],
            blur_h_bg: self.fx_bg(self.pool.view(ids[2])),
            blur_v_bg: self.fx_bg(self.pool.view(ids[3])),
            transition_bg: self.transition_bg(
                self.pool.view(sources.ids[0]),
                self.pool.view(sources.ids[second]),
            ),
            layer_bgs,
        }
    }

    fn transition_bg(&self, from: &wgpu::TextureView, to: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("transition-bg"),
            layout: self.pipelines.transition_layout(),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(from),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(to),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(self.pipelines.linear()),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: uniform_binding(self.pipelines.ring(), self.pipelines.stride()),
                },
            ],
        })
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
                flags: [job.matrix as u32, job.range as u32, u32::from(job.ten_bit), 0],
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

    fn encode_pending_prores(&mut self, encoder: &mut wgpu::CommandEncoder) -> Result<bool, RenderError> {
        if !self.pending_prores.iter().any(Option::is_some) {
            return Ok(false);
        }
        let idct_pipe = self.pipelines.ensure_prores_idct().map_err(RenderError::Gpu)?.clone();
        let yuv422_pipe = self.pipelines.ensure_prores_yuv422().map_err(RenderError::Gpu)?.clone();

        let mut encoded_any = false;
        for slot_idx in 0..self.pending_prores.len() {
            let Some(job) = self.pending_prores[slot_idx].take() else {
                continue;
            };
            let Some(stored) = self.prores_slots[job.slot].as_ref() else {
                continue;
            };
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("prores-idct"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&idct_pipe);
                pass.set_bind_group(0, &stored.idct_bg, &[]);
                pass.dispatch_workgroups(job.mb_width * 8, job.mb_height, 1);
            }
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("prores-yuv422"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&yuv422_pipe);
                pass.set_bind_group(0, &stored.yuv422_bg, &[]);
                pass.dispatch_workgroups(job.width.div_ceil(16), job.height.div_ceil(16), 1);
            }
            encoded_any = true;
        }
        Ok(encoded_any)
    }

    fn flush_pending_prores(&mut self) -> Result<(), RenderError> {
        if !self.pending_prores.iter().any(Option::is_some) {
            return Ok(());
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("nle-prores-flush"),
            });
        if self.encode_pending_prores(&mut encoder)? {
            self.queue.submit(Some(encoder.finish()));
            self.device.poll(wgpu::Maintain::Poll);
        }
        Ok(())
    }

    fn encode_frame(
        &mut self,
        width: u32,
        height: u32,
        layers: &[LayerParams],
        blur: bool,
        ids: [PooledTextureId; 4],
        upsample_blur: bool,
        present: Option<PooledTextureId>,
    ) -> Result<usize, RenderError> {
        let queue = self.queue.clone();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("nle-frame"),
            });
        if let Some(ts) = &self.timestamps {
            encoder.write_timestamp(&ts.query, 0);
        }
        let _ = self.encode_pending_nv12(&mut encoder)?;
        let _ = self.encode_pending_prores(&mut encoder)?;
        let mut scale_temp = None;
        let start = first_visible_layer(layers);
        let count = layers.len();
        for index in start..count {
            let uniform = uber_from(
                &layers[index],
                self.linear_working,
                self.linear_working && index != start,
            );
            let offset = self.pipelines.write(&queue, uniform_bytes(&uniform));
            let owned_bg = if index == start && start > 0 {
                let source_id = self.sources.expect("scene sources").ids[index];
                Some(self.uber_bg(&self.black_view, self.pool.view(source_id)))
            } else {
                None
            };
            let pipeline = self.pipelines.ensure_uber().map_err(RenderError::Gpu)?;
            let view = self.pool.view(ids[index % 2]);
            if let Some(bg) = owned_bg.as_ref() {
                draw_pass(&mut encoder, pipeline, bg, view, offset, true);
            } else {
                let bg = &self.bindings.as_ref().unwrap().layer_bgs[index];
                draw_pass(&mut encoder, pipeline, bg, view, offset, index == start);
            }
        }
        let mut cursor = count.saturating_sub(1) % 2;
        cursor = self.apply_post_fx(&mut encoder, &queue, ids, cursor, width, height)?;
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
                    0 => &bindings.ping_bg[cursor],
                    1 => &bindings.blur_h_bg,
                    _ => &bindings.blur_v_bg,
                };
                draw_pass(&mut encoder, pipeline, bg, view, offset, false);
            }
            if upsample_blur {
                let (mode, use_scale) = match self.scale_filter {
                    ScaleFilter::Bilinear => (0.0, false),
                    ScaleFilter::Bicubic => (1.0, true),
                    ScaleFilter::Lanczos => (2.0, true),
                };
                let dest = 1 - cursor;
                if use_scale {
                    let temp_h = (height / 2).max(1);
                    let temp = self.pool.acquire(
                        self.target_desc(width, temp_h),
                        TEXTURE_USAGE_TARGET,
                    );
                    let uniform_h = FxUniform {
                        params: [mode, 1.0 / half_w, 1.0 / half_h, 0.0],
                        extra: [0.0; 4],
                    };
                    let offset_h = self.pipelines.write(&queue, uniform_bytes(&uniform_h));
                    let pipeline_h = self
                        .pipelines
                        .ensure_scale_horizontal()
                        .map_err(RenderError::Gpu)?;
                    let view_h = self.pool.view(temp);
                    let bg_h = &self.bindings.as_ref().unwrap().blur_h_bg;
                    draw_pass(&mut encoder, pipeline_h, bg_h, view_h, offset_h, true);
                    let vertical_bg = self.fx_bg(self.pool.view(temp));
                    let uniform_v = FxUniform {
                        params: [mode, 1.0 / half_w, 1.0 / half_h, 0.0],
                        extra: [0.0; 4],
                    };
                    let offset_v = self.pipelines.write(&queue, uniform_bytes(&uniform_v));
                    let pipeline_v = self
                        .pipelines
                        .ensure_scale_vertical()
                        .map_err(RenderError::Gpu)?;
                    let view_v = self.pool.view(ids[dest]);
                    draw_pass(&mut encoder, pipeline_v, &vertical_bg, view_v, offset_v, true);
                    scale_temp = Some(temp);
                } else {
                    let uniform = FxUniform {
                        params: [0.0, 0.0, 0.0, 0.0],
                        extra: [0.0; 4],
                    };
                    let offset = self.pipelines.write(&queue, uniform_bytes(&uniform));
                    let pipeline = self.pipelines.ensure_blur().map_err(RenderError::Gpu)?;
                    let view = self.pool.view(ids[dest]);
                    let bg = &self.bindings.as_ref().unwrap().blur_h_bg;
                    draw_pass(&mut encoder, pipeline, bg, view, offset, false);
                }
                cursor = dest;
            }
        }
        if let Some(present_id) = present {
            let uniform = FxUniform {
                params: [self.tone_map as u32 as f32, 0.0, 0.0, 0.0],
                extra: [0.0; 4],
            };
            let offset = self.pipelines.write(&queue, uniform_bytes(&uniform));
            let pipeline = self.pipelines.ensure_present().map_err(RenderError::Gpu)?;
            let view = self.pool.view(present_id);
            let bg = &self.bindings.as_ref().unwrap().ping_bg[cursor];
            draw_pass(&mut encoder, pipeline, bg, view, offset, true);
        }
        if let Some(ts) = &self.timestamps {
            encoder.write_timestamp(&ts.query, 1);
            encoder.resolve_query_set(&ts.query, 0..2, &ts.resolve, 0);
            encoder.copy_buffer_to_buffer(&ts.resolve, 0, &ts.read, 0, 16);
        }
        self.queue.submit(Some(encoder.finish()));
        if self.software {
            // Keep software rasterizers (Windows WARP / Mesa Lavapipe) from queuing
            // multi-frame 4K backlogs that trip wgpu's 6.3s Queue::drop timeout or
            // 8s readback polling deadline. Hardware GPUs stay non-blocking.
            self.device.poll(wgpu::Maintain::Wait);
        } else {
            self.device.poll(wgpu::Maintain::Poll);
        }
        if let Some(id) = scale_temp {
            self.pool.release(id);
        }
        Ok(cursor)
    }

    fn apply_post_fx(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        ids: [PooledTextureId; 4],
        mut cursor: usize,
        width: u32,
        height: u32,
    ) -> Result<usize, RenderError> {
        let fx = self.post_fx;
        if fx.chroma_key {
            cursor = self.blit_fx(
                encoder,
                queue,
                ids,
                cursor,
                FxUniform {
                    params: [0.0, 1.0, 0.0, 0.25],
                    extra: [0.15, 0.0, 0.0, 0.0],
                },
                0,
            )?;
        }
        if fx.vignette {
            cursor = self.blit_fx(
                encoder,
                queue,
                ids,
                cursor,
                FxUniform {
                    params: [0.45, 1.15, 0.65, 0.0],
                    extra: [0.0; 4],
                },
                1,
            )?;
        }
        if fx.chromatic {
            cursor = self.blit_fx(
                encoder,
                queue,
                ids,
                cursor,
                FxUniform {
                    params: [0.008, 0.0, 0.0, 0.0],
                    extra: [0.0; 4],
                },
                2,
            )?;
        }
        if fx.grain {
            cursor = self.blit_fx(
                encoder,
                queue,
                ids,
                cursor,
                FxUniform {
                    params: [0.035, 1.0, 2.0, 0.0],
                    extra: [width as f32, height as f32, 0.0, 0.0],
                },
                3,
            )?;
        }
        if let Some(kind) = fx.transition {
            cursor = self.blit_fx(
                encoder,
                queue,
                ids,
                cursor,
                FxUniform {
                    params: [kind as f32, fx.transition_progress, 0.0, 0.0],
                    extra: [0.0; 4],
                },
                4,
            )?;
        }
        Ok(cursor)
    }

    fn blit_fx(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        ids: [PooledTextureId; 4],
        cursor: usize,
        uniform: FxUniform,
        which: u8,
    ) -> Result<usize, RenderError> {
        let offset = self.pipelines.write(queue, uniform_bytes(&uniform));
        let pipeline = match which {
            0 => self.pipelines.ensure_chroma().map_err(RenderError::Gpu)?,
            1 => self.pipelines.ensure_vignette().map_err(RenderError::Gpu)?,
            2 => self.pipelines.ensure_chromatic().map_err(RenderError::Gpu)?,
            3 => self.pipelines.ensure_grain().map_err(RenderError::Gpu)?,
            _ => self.pipelines.ensure_transition().map_err(RenderError::Gpu)?,
        };
        let dest = 1 - cursor;
        let view = self.pool.view(ids[dest]);
        if which == 4 {
            let bg = &self.bindings.as_ref().unwrap().transition_bg;
            draw_pass(encoder, pipeline, bg, view, offset, false);
        } else {
            let bg = &self.bindings.as_ref().unwrap().ping_bg[cursor];
            draw_pass(encoder, pipeline, bg, view, offset, false);
        }
        Ok(dest)
    }
}

impl Drop for GpuRenderEngine {
    fn drop(&mut self) {
        // Drain queued GPU work before wgpu::Queue::drop runs its fixed 6.3s
        // backoff, which otherwise panics on slow software adapters.
        for _ in 0..5 {
            if matches!(
                self.device.poll(wgpu::Maintain::Wait),
                wgpu::MaintainResult::SubmissionQueueEmpty
            ) {
                break;
            }
        }
    }
}

pub fn layer_params_from_node(node: &crate::RenderNode) -> LayerParams {
    let eval = &node.evaluated_transform;
    let crop = [
        node.transform.crop_left,
        node.transform.crop_right,
        node.transform.crop_top,
        node.transform.crop_bottom,
    ];
    let mut mask = MASK_GRADE;
    if crop.iter().any(|value| *value > 0.0) {
        mask |= MASK_CROP;
    }
    if eval.color_grade.lut_path.is_some() {
        mask |= MASK_LUT;
    }
    LayerParams {
        opacity: eval.opacity,
        blend: gpu_blend_index(eval.blend_mode),
        rotation_rad: eval.rotation_deg.to_radians(),
        scale_x: eval.scale_x,
        scale_y: eval.scale_y,
        pos_x: eval.pos_x,
        pos_y: eval.pos_y,
        anchor_x: node.transform.anchor_x,
        anchor_y: node.transform.anchor_y,
        crop,
        exposure: eval.color_grade.exposure,
        contrast: eval.color_grade.contrast,
        saturation: eval.color_grade.saturation,
        temperature: eval.color_grade.temperature,
        highlights: eval.color_grade.highlights,
        shadows: eval.color_grade.shadows,
        lut_intensity: eval.color_grade.lut_intensity,
        mask,
    }
}

fn uber_from(layer: &LayerParams, linear: bool, base_already_linear: bool) -> UberUniform {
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
        flags: [
            layer.blend,
            layer.mask,
            u32::from(linear),
            u32::from(base_already_linear),
        ],
        anchor: [layer.anchor_x, layer.anchor_y, 0.0, 0.0],
    }
}

fn hash_layers(
    width: u32,
    height: u32,
    layers: &[LayerParams; 4],
    blur: bool,
    fingerprint: u32,
) -> u64 {
    let mut bytes = [0u8; 384];
    let mut cursor = 0usize;
    push_u32(&mut bytes, &mut cursor, width);
    push_u32(&mut bytes, &mut cursor, height);
    push_u32(&mut bytes, &mut cursor, u32::from(blur));
    push_u32(&mut bytes, &mut cursor, fingerprint);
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

fn choose_working_format(adapter: &wgpu::Adapter) -> (TextureFormat, bool) {
    let features = adapter.get_texture_format_features(wgpu::TextureFormat::Rgba16Float);
    let needed = wgpu::TextureUsages::RENDER_ATTACHMENT
        | wgpu::TextureUsages::TEXTURE_BINDING
        | wgpu::TextureUsages::COPY_SRC;
    let supported = features
        .flags
        .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
        && features.allowed_usages.contains(needed);
    if supported {
        (TextureFormat::Rgba16Float, true)
    } else {
        (TextureFormat::Rgba8Unorm, false)
    }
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
    let norm16 = wgpu::Features::TEXTURE_FORMAT_16BIT_NORM;
    let limits = adapter.limits();
    let mut features = if want_timestamps {
        timestamp_features
    } else {
        wgpu::Features::empty()
    };
    if adapter.features().contains(norm16) {
        features |= norm16;
    }
    match request_device(adapter, features, limits.clone(), "nle-render") {
        Ok(pair) => Ok((pair.0, pair.1, want_timestamps)),
        Err(first) => {
            let without_norm16 = features - norm16;
            if without_norm16 != features {
                if let Ok(pair) = request_device(adapter, without_norm16, limits.clone(), "nle-render")
                {
                    return Ok((pair.0, pair.1, want_timestamps && without_norm16.contains(timestamp_features)));
                }
            }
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

#[cfg(test)]
mod shared_device_tests {
    use super::*;
    use crate::{build_render_plan, RenderError};
    use nle_core::{Clip, Project, TICKS_PER_SECOND};

    #[test]
    fn shared_device_renders_plan_and_exposes_texture_view() {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        let Ok(adapter) = request_adapter(&instance) else {
            return;
        };
        let info = adapter.get_info();
        let Ok((device, queue)) = request_device(
            &adapter,
            wgpu::Features::empty(),
            adapter.limits(),
            "nle-shared-test",
        ) else {
            return;
        };
        let mut engine = GpuRenderEngine::from_shared_device(
            Arc::new(device),
            queue,
            format!("{} / {:?}", info.name, info.backend),
            is_software(&info),
            DEFAULT_VRAM_BUDGET,
        )
        .expect("from_shared_device");

        engine.set_render_scale(RenderScale::Half);
        assert_eq!(engine.render_scale(), RenderScale::Half);
        assert_eq!(engine.output_size(128, 72), (64, 36));

        let y = vec![128u8; 128 * 72];
        let uv = vec![128u8; 64 * 36 * 2];
        let src_id = engine
            .upload_nv12_frame(0, 128, 72, YuvMatrix::Bt709, YuvRange::Limited, &y, &uv)
            .expect("upload nv12");

        let mut project = Project::new("Shared Device Test");
        let v1 = project.active_sequence().tracks[0].id;
        project.active_sequence_mut().width = 128;
        project.active_sequence_mut().height = 72;
        project
            .active_sequence_mut()
            .track_mut(v1)
            .unwrap()
            .clips
            .push(Clip::new_media("Shot", "synthetic://bars", 0, 2 * TICKS_PER_SECOND));
        let plan = build_render_plan(project.active_sequence(), 0).expect("plan");

        let out_id = engine.render_plan(&plan, &[src_id], false).expect("render_plan");
        let _view: &wgpu::TextureView = engine.texture_view(out_id);
        let (out_w, out_h) = engine.output_size(plan.width, plan.height);
        let rgba = engine.read_rgba(out_id, out_w, out_h).expect("read_rgba");
        assert_eq!(rgba.len(), (out_w * out_h * 4) as usize);
        assert_ne!(
            engine.render_plan(&plan, &[], false).unwrap_err(),
            RenderError::CycleDetected(0)
        );
    }
}
