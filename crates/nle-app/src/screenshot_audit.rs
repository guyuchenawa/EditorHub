use std::path::Path;
use std::time::Instant;

use eframe::egui_wgpu;
use eframe::wgpu;
use nle_core::WorkspaceMode;
use nle_ui::i18n::Locale;
use nle_ui::{AppScreen, RightPanelTab, UiCommand};

use crate::{resolve_project_dir, AppController};

pub fn run_dump_ui_screenshots(
    out_dir: &Path,
    locale: Locale,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::fs::create_dir_all(out_dir)?;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..Default::default()
    });

    let adapter = rt
        .block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .or_else(|| {
            rt.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
            }))
        })
        .ok_or("No wgpu adapter available for offscreen UI screenshot audit")?;

    let (device, queue) = rt.block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("editorhub_ui_audit_device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::default(),
        },
        None,
    ))?;

    let target_format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = egui_wgpu::Renderer::new(&device, target_format, None, 1, false);
    let ctx = egui::Context::default();

    let mut ctrl = AppController::new(resolve_project_dir())?;
    ctrl.ui.set_locale(locale);

    let views: [(&str, AppScreen, bool, bool); 7] = [
        ("home", AppScreen::Home, false, false),
        ("video", AppScreen::Workspace(WorkspaceMode::Video), false, false),
        ("audio", AppScreen::Workspace(WorkspaceMode::Audio), false, false),
        ("picture", AppScreen::Workspace(WorkspaceMode::Picture), false, false),
        ("encoder", AppScreen::Workspace(WorkspaceMode::Encoder), false, false),
        ("settings", AppScreen::Home, true, false),
        ("ai_control", AppScreen::Workspace(WorkspaceMode::Video), false, true),
    ];

    let resolutions: [(u32, u32); 2] = [(1280, 720), (1920, 1080)];
    let mut total_ms = 0.0_f64;
    let mut count = 0usize;

    for (view_name, screen, open_settings, open_ai_ctrl) in views {
        match screen {
            AppScreen::Home => {
                let _ = ctrl.cmd_tx.send(UiCommand::ReturnHome);
            }
            AppScreen::Workspace(mode) => {
                let _ = ctrl.cmd_tx.send(UiCommand::EnterWorkspace {
                    mode,
                    preset: None,
                });
            }
        }
        ctrl.process_ui_commands();
        let snap = ctrl.build_snapshot();

        if open_settings {
            ctrl.ui.open_settings(&snap.settings);
        } else {
            ctrl.ui.close_settings();
        }
        if open_ai_ctrl {
            ctrl.ui.set_panels_visible(false, true);
            ctrl.ui.set_right_tab(RightPanelTab::AiControl);
        } else {
            ctrl.ui.set_panels_visible(false, false);
        }

        for (w, h) in resolutions {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w as f32, h as f32),
                )),
                ..Default::default()
            };

            // Warmup frame: upload any newly rasterized glyphs/textures before capture frame
            let warmup = ctx.run(raw.clone(), |ctx| ctrl.ui.render(ctx, &snap));
            for (id, delta) in &warmup.textures_delta.set {
                renderer.update_texture(&device, &queue, *id, delta);
            }
            let t0 = Instant::now();
            let full_output = ctx.run(raw, |ctx| ctrl.ui.render(ctx, &snap));
            let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
            total_ms += dt_ms;
            count += 1;

            for (id, delta) in &full_output.textures_delta.set {
                renderer.update_texture(&device, &queue, *id, delta);
            }

            let clipped_primitives =
                ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
            let screen_desc = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [w, h],
                pixels_per_point: 1.0,
            };

            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ui_audit_target"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: target_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let tex_view = tex.create_view(&wgpu::TextureViewDescriptor::default());

            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ui_audit_encoder"),
            });

            renderer.update_buffers(&device, &queue, &mut encoder, &clipped_primitives, &screen_desc);

            {
                let render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("ui_audit_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &tex_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.086,
                                g: 0.086,
                                b: 0.094,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                let mut render_pass = render_pass.forget_lifetime();
                renderer.render(&mut render_pass, &clipped_primitives, &screen_desc);
            }

            let bytes_per_pixel = 4u32;
            let unpadded_row = w * bytes_per_pixel;
            let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let padded_row = unpadded_row.div_ceil(align) * align;
            let buf_size = (padded_row * h) as u64;

            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ui_audit_staging"),
                size: buf_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });

            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_row),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );

            queue.submit(Some(encoder.finish()));

            let slice = staging.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
            device.poll(wgpu::Maintain::Wait);
            rx.recv()??;

            let mapped = slice.get_mapped_range();
            let mut rgba = Vec::with_capacity((unpadded_row * h) as usize);
            for row in 0..h {
                let start = (row * padded_row) as usize;
                let end = start + unpadded_row as usize;
                rgba.extend_from_slice(&mapped[start..end]);
            }
            drop(mapped);
            staging.unmap();

            for id in warmup.textures_delta.free.iter().chain(full_output.textures_delta.free.iter()) {
                renderer.free_texture(id);
            }

            let png_bytes = nle_engine_ffi::encode_rgba8_to_png(&rgba, w, h)
                .map_err(|e| format!("PNG encode failed for {view_name}_{w}x{h}: {e}"))?;
            let out_path = out_dir.join(format!("{view_name}_{w}x{h}.png"));
            std::fs::write(&out_path, png_bytes)?;
            println!(
                "[UI_AUDIT] wrote {} ({:.2} ms)",
                out_path.display(),
                dt_ms
            );
        }
    }

    println!(
        "[PASS] dumped {} UI audit screenshots to {} (avg {:.2} ms/frame)",
        count,
        out_dir.display(),
        total_ms / (count.max(1) as f64)
    );
    Ok(())
}
