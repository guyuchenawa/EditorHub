//! Lazily built render/compute pipelines and a single dynamic-offset uniform ring.
//! Layouts are created once. Pipelines are created on first use and then reused.

use std::num::NonZeroU64;
use std::sync::Arc;

use crate::shaders::{
    COMPOSITE_UBER_WGSL, FX_BLUR_WGSL, FX_CHROMA_KEY_WGSL, FX_CHROMATIC_WGSL, FX_GRAIN_WGSL,
    FX_HISTOGRAM_WGSL, FX_PRESENT_WGSL, FX_SCALE_WGSL, FX_TRANSITION_WGSL, FX_VIGNETTE_WGSL,
    PRORES_IDCT_WGSL, YUV_TO_RGBA_WGSL,
};

pub(crate) const UBER_SIZE: u64 = 112;
pub(crate) const FX_SIZE: u64 = 32;
pub(crate) const YUV_SIZE: u64 = 16;
pub(crate) const PRORES_PARAMS_SIZE: u64 = 32;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct UberUniform {
    pub m0: [f32; 4],
    pub m1: [f32; 4],
    pub crop: [f32; 4],
    pub grade0: [f32; 4],
    pub grade1: [f32; 4],
    pub flags: [u32; 4],
    pub anchor: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FxUniform {
    pub params: [f32; 4],
    pub extra: [f32; 4],
}

/// `flags`: `[matrix, range, bit_depth, 0]`
/// - matrix: 0 = BT.601, 1 = BT.709, 2 = BT.2020
/// - range: 0 = full, 1 = limited
/// - bit_depth: 0 = 8-bit, 1 = 10-bit P010
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct YuvUniform {
    pub flags: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ProResParamsUniform {
    pub width: u32,
    pub height: u32,
    pub mb_width: u32,
    pub mb_height: u32,
    pub matrix: u32,
    pub range: u32,
    pub _pad0: u32,
    pub _pad1: u32,
}

pub(crate) fn uniform_bytes<T>(value: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((value as *const T).cast::<u8>(), std::mem::size_of::<T>()) }
}

pub(crate) struct PipelineCache {
    device: Arc<wgpu::Device>,
    linear: wgpu::Sampler,
    #[allow(dead_code)]
    nearest: wgpu::Sampler,
    uber_layout: wgpu::BindGroupLayout,
    single_layout: wgpu::BindGroupLayout,
    transition_layout: wgpu::BindGroupLayout,
    yuv_layout: wgpu::BindGroupLayout,
    hist_layout: wgpu::BindGroupLayout,
    prores_idct_layout: wgpu::BindGroupLayout,
    prores_yuv422_layout: wgpu::BindGroupLayout,
    uber: Option<wgpu::RenderPipeline>,
    blur: Option<wgpu::RenderPipeline>,
    chroma: Option<wgpu::RenderPipeline>,
    vignette: Option<wgpu::RenderPipeline>,
    chromatic: Option<wgpu::RenderPipeline>,
    grain: Option<wgpu::RenderPipeline>,
    transition: Option<wgpu::RenderPipeline>,
    yuv_nv12: Option<wgpu::RenderPipeline>,
    yuv_420: Option<wgpu::RenderPipeline>,
    present: Option<wgpu::RenderPipeline>,
    scale: Option<wgpu::RenderPipeline>,
    scale_h: Option<wgpu::RenderPipeline>,
    scale_v: Option<wgpu::RenderPipeline>,
    histogram: Option<wgpu::ComputePipeline>,
    prores_idct: Option<wgpu::ComputePipeline>,
    prores_yuv422: Option<wgpu::ComputePipeline>,
    working_format: wgpu::TextureFormat,
    ring: wgpu::Buffer,
    stride: u32,
    slots: u32,
    cursor: u32,
    pipeline_builds: u64,
    layout_creates: u64,
}

impl PipelineCache {
    pub(crate) fn new(device: Arc<wgpu::Device>) -> Result<Self, String> {
        debug_assert_eq!(std::mem::size_of::<UberUniform>() as u64, UBER_SIZE);
        debug_assert_eq!(std::mem::size_of::<FxUniform>() as u64, FX_SIZE);
        debug_assert_eq!(std::mem::size_of::<YuvUniform>() as u64, YUV_SIZE);
        debug_assert_eq!(std::mem::size_of::<ProResParamsUniform>() as u64, PRORES_PARAMS_SIZE);

        let align = device.limits().min_uniform_buffer_offset_alignment.max(256);
        let stride = align_up(UBER_SIZE as u32, align);
        let slots = 64u32;
        let ring = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nle-uniform-ring"),
            size: (stride as u64) * (slots as u64),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        ring.unmap();

        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nle-linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nle-nearest"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let mut layout_creates = 0u64;
        let uber_layout = uber_layout(&device);
        layout_creates += 1;
        let single_layout = single_layout(&device);
        layout_creates += 1;
        let transition_layout = transition_layout(&device);
        layout_creates += 1;
        let yuv_layout = yuv_layout(&device);
        layout_creates += 1;
        let hist_layout = hist_layout(&device);
        layout_creates += 1;
        let prores_idct_layout = prores_idct_layout(&device);
        layout_creates += 1;
        let prores_yuv422_layout = prores_yuv422_layout(&device);
        layout_creates += 1;

        Ok(Self {
            device,
            linear,
            nearest,
            uber_layout,
            single_layout,
            transition_layout,
            yuv_layout,
            hist_layout,
            prores_idct_layout,
            prores_yuv422_layout,
            uber: None,
            blur: None,
            chroma: None,
            vignette: None,
            chromatic: None,
            grain: None,
            transition: None,
            yuv_nv12: None,
            yuv_420: None,
            present: None,
            scale: None,
            scale_h: None,
            scale_v: None,
            histogram: None,
            prores_idct: None,
            prores_yuv422: None,
            working_format: wgpu::TextureFormat::Rgba8Unorm,
            ring,
            stride,
            slots,
            cursor: 0,
            pipeline_builds: 0,
            layout_creates,
        })
    }

    pub(crate) fn set_working_format(&mut self, format: wgpu::TextureFormat) {
        if self.uber.is_none() {
            self.working_format = format;
        }
    }

    pub(crate) fn warmup(&mut self) -> Result<(), String> {
        self.ensure_uber()?;
        self.ensure_blur()?;
        self.ensure_fx()?;
        self.ensure_yuv()?;
        self.ensure_histogram()?;
        self.ensure_prores()?;
        self.ensure_present()?;
        self.ensure_scale()?;
        self.ensure_scale_horizontal()?;
        self.ensure_scale_vertical()?;
        Ok(())
    }

    pub(crate) fn pipeline_builds(&self) -> u64 {
        self.pipeline_builds
    }

    pub(crate) fn layout_creates(&self) -> u64 {
        self.layout_creates
    }

    pub(crate) fn stride(&self) -> u32 {
        self.stride
    }

    pub(crate) fn linear(&self) -> &wgpu::Sampler {
        &self.linear
    }

    pub(crate) fn ring(&self) -> &wgpu::Buffer {
        &self.ring
    }

    pub(crate) fn uber_layout(&self) -> &wgpu::BindGroupLayout {
        &self.uber_layout
    }

    pub(crate) fn single_layout(&self) -> &wgpu::BindGroupLayout {
        &self.single_layout
    }

    pub(crate) fn yuv_layout(&self) -> &wgpu::BindGroupLayout {
        &self.yuv_layout
    }

    pub(crate) fn transition_layout(&self) -> &wgpu::BindGroupLayout {
        &self.transition_layout
    }

    pub(crate) fn hist_layout(&self) -> &wgpu::BindGroupLayout {
        &self.hist_layout
    }

    pub(crate) fn prores_idct_layout(&self) -> &wgpu::BindGroupLayout {
        &self.prores_idct_layout
    }

    pub(crate) fn prores_yuv422_layout(&self) -> &wgpu::BindGroupLayout {
        &self.prores_yuv422_layout
    }

    pub(crate) fn write(&mut self, queue: &wgpu::Queue, bytes: &[u8]) -> u32 {
        debug_assert!(bytes.len() <= self.stride as usize);
        let offset = self.cursor * self.stride;
        self.cursor = (self.cursor + 1) % self.slots;
        queue.write_buffer(&self.ring, offset as u64, bytes);
        offset
    }

    pub(crate) fn ensure_uber(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        if self.uber.is_none() {
            let layout = self.uber_layout.clone();
            let format = self.working_format;
            let pipeline = self.build_render("uber", COMPOSITE_UBER_WGSL, "fs_main", &layout, format)?;
            self.uber = Some(pipeline);
        }
        Ok(self.uber.as_ref().unwrap())
    }

    pub(crate) fn ensure_blur(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        if self.blur.is_none() {
            let layout = self.single_layout.clone();
            let format = self.working_format;
            let pipeline = self.build_render("blur", FX_BLUR_WGSL, "fs_main", &layout, format)?;
            self.blur = Some(pipeline);
        }
        Ok(self.blur.as_ref().unwrap())
    }

    pub(crate) fn ensure_yuv_nv12(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        self.ensure_yuv()?;
        Ok(self.yuv_nv12.as_ref().unwrap())
    }

    pub(crate) fn ensure_yuv_420(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        self.ensure_yuv()?;
        Ok(self.yuv_420.as_ref().unwrap())
    }

    pub(crate) fn ensure_histogram(&mut self) -> Result<&wgpu::ComputePipeline, String> {
        if self.histogram.is_none() {
            let module = self.shader("histogram", FX_HISTOGRAM_WGSL)?;
            let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("hist-pl"),
                bind_group_layouts: &[&self.hist_layout],
                push_constant_ranges: &[],
            });
            self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let pipe = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("histogram"),
                layout: Some(&layout),
                module: &module,
                entry_point: Some("cs_main"),
                compilation_options: Default::default(),
                cache: None,
            });
            self.note_pipeline("histogram")?;
            self.histogram = Some(pipe);
        }
        Ok(self.histogram.as_ref().unwrap())
    }

    fn ensure_prores(&mut self) -> Result<(), String> {
        if self.prores_idct.is_some() && self.prores_yuv422.is_some() {
            return Ok(());
        }
        let module = self.shader("prores-idct", PRORES_IDCT_WGSL)?;
        if self.prores_idct.is_none() {
            let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("prores-idct-pl"),
                bind_group_layouts: &[&self.prores_idct_layout],
                push_constant_ranges: &[],
            });
            self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let pipe = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("prores-idct"),
                layout: Some(&layout),
                module: &module,
                entry_point: Some("cs_idct"),
                compilation_options: Default::default(),
                cache: None,
            });
            self.note_pipeline("prores-idct")?;
            self.prores_idct = Some(pipe);
        }
        if self.prores_yuv422.is_none() {
            let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("prores-yuv422-pl"),
                bind_group_layouts: &[&self.prores_yuv422_layout],
                push_constant_ranges: &[],
            });
            self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let pipe = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("prores-yuv422"),
                layout: Some(&layout),
                module: &module,
                entry_point: Some("cs_yuv422_to_rgba"),
                compilation_options: Default::default(),
                cache: None,
            });
            self.note_pipeline("prores-yuv422")?;
            self.prores_yuv422 = Some(pipe);
        }
        Ok(())
    }

    pub(crate) fn ensure_prores_idct(&mut self) -> Result<&wgpu::ComputePipeline, String> {
        self.ensure_prores()?;
        Ok(self.prores_idct.as_ref().unwrap())
    }

    pub(crate) fn ensure_prores_yuv422(&mut self) -> Result<&wgpu::ComputePipeline, String> {
        self.ensure_prores()?;
        Ok(self.prores_yuv422.as_ref().unwrap())
    }

    fn ensure_fx(&mut self) -> Result<(), String> {
        if self.chroma.is_none() {
            let layout = self.single_layout.clone();
            let transition = self.transition_layout.clone();
            let format = self.working_format;
            let chroma = self.build_render("chroma", FX_CHROMA_KEY_WGSL, "fs_main", &layout, format)?;
            let vignette = self.build_render("vignette", FX_VIGNETTE_WGSL, "fs_main", &layout, format)?;
            let chromatic = self.build_render("chromatic", FX_CHROMATIC_WGSL, "fs_main", &layout, format)?;
            let grain = self.build_render("grain", FX_GRAIN_WGSL, "fs_main", &layout, format)?;
            let transition = self.build_render(
                "transition",
                FX_TRANSITION_WGSL,
                "fs_main",
                &transition,
                format,
            )?;
            self.chroma = Some(chroma);
            self.vignette = Some(vignette);
            self.chromatic = Some(chromatic);
            self.grain = Some(grain);
            self.transition = Some(transition);
        }
        Ok(())
    }

    fn ensure_yuv(&mut self) -> Result<(), String> {
        if self.yuv_nv12.is_none() {
            let layout = self.yuv_layout.clone();
            let nv12 = self.build_render(
                "yuv-nv12",
                YUV_TO_RGBA_WGSL,
                "fs_nv12",
                &layout,
                wgpu::TextureFormat::Rgba8Unorm,
            )?;
            let yuv420 = self.build_render(
                "yuv-420",
                YUV_TO_RGBA_WGSL,
                "fs_yuv420",
                &layout,
                wgpu::TextureFormat::Rgba8Unorm,
            )?;
            self.yuv_nv12 = Some(nv12);
            self.yuv_420 = Some(yuv420);
        }
        Ok(())
    }

    pub(crate) fn ensure_chroma(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        self.ensure_fx()?;
        Ok(self.chroma.as_ref().unwrap())
    }

    pub(crate) fn ensure_vignette(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        self.ensure_fx()?;
        Ok(self.vignette.as_ref().unwrap())
    }

    pub(crate) fn ensure_chromatic(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        self.ensure_fx()?;
        Ok(self.chromatic.as_ref().unwrap())
    }

    pub(crate) fn ensure_grain(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        self.ensure_fx()?;
        Ok(self.grain.as_ref().unwrap())
    }

    pub(crate) fn ensure_transition(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        self.ensure_fx()?;
        Ok(self.transition.as_ref().unwrap())
    }

    pub(crate) fn ensure_present(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        if self.present.is_none() {
            let layout = self.single_layout.clone();
            let pipeline = self.build_render(
                "present",
                FX_PRESENT_WGSL,
                "fs_main",
                &layout,
                wgpu::TextureFormat::Rgba8Unorm,
            )?;
            self.present = Some(pipeline);
        }
        Ok(self.present.as_ref().unwrap())
    }

    pub(crate) fn ensure_scale(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        if self.scale.is_none() {
            let layout = self.single_layout.clone();
            let format = self.working_format;
            let pipeline = self.build_render("scale", FX_SCALE_WGSL, "fs_main", &layout, format)?;
            self.scale = Some(pipeline);
        }
        Ok(self.scale.as_ref().unwrap())
    }

    pub(crate) fn ensure_scale_horizontal(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        if self.scale_h.is_none() {
            let layout = self.single_layout.clone();
            let format = self.working_format;
            let pipeline =
                self.build_render("scale-h", FX_SCALE_WGSL, "fs_horizontal", &layout, format)?;
            self.scale_h = Some(pipeline);
        }
        Ok(self.scale_h.as_ref().unwrap())
    }

    pub(crate) fn ensure_scale_vertical(&mut self) -> Result<&wgpu::RenderPipeline, String> {
        if self.scale_v.is_none() {
            let layout = self.single_layout.clone();
            let format = self.working_format;
            let pipeline =
                self.build_render("scale-v", FX_SCALE_WGSL, "fs_vertical", &layout, format)?;
            self.scale_v = Some(pipeline);
        }
        Ok(self.scale_v.as_ref().unwrap())
    }

    fn shader(&self, label: &str, source: &str) -> Result<wgpu::ShaderModule, String> {
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        self.device.poll(wgpu::Maintain::Poll);
        if let Some(err) = pollster::block_on(self.device.pop_error_scope()) {
            return Err(format!("{label} shader: {err}"));
        }
        Ok(module)
    }

    fn build_render(
        &mut self,
        label: &str,
        source: &str,
        entry: &str,
        group: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> Result<wgpu::RenderPipeline, String> {
        let module = self.shader(label, source)?;
        let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[group],
            push_constant_ranges: &[],
        });
        let targets = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::REPLACE),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview: None,
            cache: None,
        });
        self.note_pipeline(label)?;
        Ok(pipeline)
    }

    fn note_pipeline(&mut self, label: &str) -> Result<(), String> {
        self.device.poll(wgpu::Maintain::Poll);
        if let Some(err) = pollster::block_on(self.device.pop_error_scope()) {
            return Err(format!("{label} pipeline: {err}"));
        }
        self.pipeline_builds += 1;
        Ok(())
    }
}

fn align_up(value: u32, align: u32) -> u32 {
    value.saturating_add(align - 1) / align * align
}

fn tex_entry(binding: u32, view: wgpu::TextureViewDimension, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: view,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32, filtering: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(if filtering {
            wgpu::SamplerBindingType::Filtering
        } else {
            wgpu::SamplerBindingType::NonFiltering
        }),
        count: None,
    }
}

fn uniform_entry(binding: u32, size: u64, stages: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: NonZeroU64::new(size),
        },
        count: None,
    }
}

fn uber_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("uber-bgl"),
        entries: &[
            tex_entry(0, wgpu::TextureViewDimension::D2, true),
            tex_entry(1, wgpu::TextureViewDimension::D2, true),
            tex_entry(2, wgpu::TextureViewDimension::D3, true),
            sampler_entry(3, true),
            uniform_entry(4, UBER_SIZE, wgpu::ShaderStages::VERTEX_FRAGMENT),
        ],
    })
}

fn single_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("fx-bgl"),
        entries: &[
            tex_entry(0, wgpu::TextureViewDimension::D2, true),
            sampler_entry(1, true),
            uniform_entry(2, FX_SIZE, wgpu::ShaderStages::FRAGMENT),
        ],
    })
}

fn transition_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("transition-bgl"),
        entries: &[
            tex_entry(0, wgpu::TextureViewDimension::D2, true),
            tex_entry(1, wgpu::TextureViewDimension::D2, true),
            sampler_entry(2, true),
            uniform_entry(3, FX_SIZE, wgpu::ShaderStages::FRAGMENT),
        ],
    })
}

fn yuv_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    // 0 Y, 1 C1 (NV12 UV or 420 U), 2 C2 (420 V or dummy R8), 3 linear sampler, 4 uniform.
    // Filterable float covers R8Unorm/Rg8Unorm and R16Unorm/Rg16Unorm so chroma can bilinear-sample.
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("yuv-bgl"),
        entries: &[
            tex_entry(0, wgpu::TextureViewDimension::D2, true),
            tex_entry(1, wgpu::TextureViewDimension::D2, true),
            tex_entry(2, wgpu::TextureViewDimension::D2, true),
            sampler_entry(3, true),
            uniform_entry(4, YUV_SIZE, wgpu::ShaderStages::FRAGMENT),
        ],
    })
}

fn hist_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("hist-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(1024),
                },
                count: None,
            },
        ],
    })
}

fn storage_entry(binding: u32, read_only: bool, min_bytes: u64) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: NonZeroU64::new(min_bytes),
        },
        count: None,
    }
}

fn prores_idct_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("prores-idct-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(PRORES_PARAMS_SIZE),
                },
                count: None,
            },
            storage_entry(1, true, 4),
            storage_entry(2, true, 4),
            storage_entry(3, true, 4),
            storage_entry(4, true, 4),
            storage_entry(5, true, 128),
            storage_entry(6, false, 4),
        ],
    })
}

fn prores_yuv422_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("prores-yuv422-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(PRORES_PARAMS_SIZE),
                },
                count: None,
            },
            storage_entry(6, false, 4),
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
        ],
    })
}

pub(crate) fn uniform_binding(buffer: &wgpu::Buffer, stride: u32) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset: 0,
        size: NonZeroU64::new(stride as u64),
    })
}
