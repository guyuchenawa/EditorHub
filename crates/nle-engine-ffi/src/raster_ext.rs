//! Safe Rust RAII extensions on `RasterDocument` for `S_ps_01` & `S_ps_02`.

use std::ffi::{c_char, CStr, CString};

use nle_core::{
    PhotoAdjustmentKind, PhotoAdjustmentParams, PhotoHistoryEntry, PhotoLayerKind,
    PhotoSelectionOp,
};

use crate::{check_status, sys, EngineError, RasterDocument};

#[derive(Debug, Clone)]
pub struct RasterLayerExtInfo {
    pub id: u32,
    pub parent_id: u32,
    pub name: String,
    pub kind: PhotoLayerKind,
    pub visible: bool,
    pub opacity: f32,
    pub fill_opacity: f32,
    pub blend_mode: u32,
    pub has_mask: bool,
    pub clip_to_below: bool,
    pub lock_transparent: bool,
    pub lock_position: bool,
    pub lock_all: bool,
    pub allocated_tiles: u32,
    pub adjustment_kind: PhotoAdjustmentKind,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RasterToolParams {
    pub tool: u32,
    pub size_px: f32,
    pub roundness: f32,
    pub hardness: f32,
    pub flow: f32,
    pub opacity: f32,
    pub spacing: f32,
    pub pressure: f32,
    pub rgba: [u8; 4],
    pub paint_mask: bool,
    pub clone_src_x: f32,
    pub clone_src_y: f32,
    pub clone_aligned: bool,
}

impl RasterDocument {
    pub fn add_layer_ex(
        &mut self,
        name: &str,
        kind: PhotoLayerKind,
        parent_id: u32,
    ) -> Result<u32, EngineError> {
        let c_name = CString::new(name).map_err(|_| EngineError::InteriorNul)?;
        let mut idx = 0u32;
        check_status(unsafe {
            sys::nle_raster_add_layer_ex(
                self.as_raw_ptr(),
                c_name.as_ptr(),
                kind as u32,
                parent_id,
                &mut idx,
            )
        })?;
        Ok(idx)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_layer_ext(
        &mut self,
        layer_index: u32,
        visible: bool,
        opacity: f32,
        fill_opacity: f32,
        blend_mode: u32,
        clip_to_below: bool,
        lock_transparent: bool,
        lock_position: bool,
        lock_all: bool,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_set_layer_ext(
                self.as_raw_ptr(),
                layer_index,
                u32::from(visible),
                opacity,
                fill_opacity,
                std::mem::transmute::<u32, sys::NleRasterBlendMode>(blend_mode.min(11)),
                u32::from(clip_to_below),
                u32::from(lock_transparent),
                u32::from(lock_position),
                u32::from(lock_all),
            )
        })
    }

    pub fn layer_ext_info(&self, layer_index: u32) -> Result<RasterLayerExtInfo, EngineError> {
        let mut raw = unsafe { std::mem::zeroed::<sys::NleRasterLayerExtInfo>() };
        check_status(unsafe {
            sys::nle_raster_get_layer_ext_info(self.raw_const(), layer_index, &mut raw)
        })?;
        let name = unsafe { CStr::from_ptr(raw.name.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        let kind = match raw.kind {
            1 => PhotoLayerKind::Group,
            2 => PhotoLayerKind::SolidFill,
            3 => PhotoLayerKind::GradientFill,
            4 => PhotoLayerKind::Text,
            5 => PhotoLayerKind::Adjustment,
            _ => PhotoLayerKind::Raster,
        };
        let adjustment_kind = match raw.adjustment_kind {
            1 => PhotoAdjustmentKind::Levels,
            2 => PhotoAdjustmentKind::Curves,
            3 => PhotoAdjustmentKind::HueSaturation,
            4 => PhotoAdjustmentKind::ColorBalance,
            5 => PhotoAdjustmentKind::BlackWhite,
            6 => PhotoAdjustmentKind::Lut3D,
            _ => PhotoAdjustmentKind::BrightnessContrast,
        };
        Ok(RasterLayerExtInfo {
            id: raw.id,
            parent_id: raw.parent_id,
            name,
            kind,
            visible: raw.visible != 0,
            opacity: raw.opacity,
            fill_opacity: raw.fill_opacity,
            blend_mode: raw.blend_mode as u32,
            has_mask: raw.has_mask != 0,
            clip_to_below: raw.clip_to_below != 0,
            lock_transparent: raw.lock_transparent != 0,
            lock_position: raw.lock_position != 0,
            lock_all: raw.lock_all != 0,
            allocated_tiles: raw.allocated_tiles,
            adjustment_kind,
        })
    }

    pub fn set_adjustment(
        &mut self,
        layer_index: u32,
        params: &PhotoAdjustmentParams,
    ) -> Result<(), EngineError> {
        let mut c_params = sys::NleRasterAdjustmentParams {
            brightness: params.brightness,
            contrast: params.contrast,
            levels_black: params.levels_black,
            levels_gamma: params.levels_gamma,
            levels_white: params.levels_white,
            hue_shift_deg: params.hue_shift_deg,
            saturation: params.saturation,
            lightness: params.lightness,
            balance_rgb: params.balance_rgb,
            curve_midtone: params.curve_midtone,
            lut_intensity: params.lut_intensity,
            lut_cube_path: [0; 256],
        };
        let bytes = params.lut_cube_path.as_bytes();
        let n = bytes.len().min(255);
        for i in 0..n {
            c_params.lut_cube_path[i] = bytes[i] as c_char;
        }
        check_status(unsafe {
            sys::nle_raster_set_adjustment(
                self.as_raw_ptr(),
                layer_index,
                params.kind as u32,
                &c_params,
            )
        })
    }

    pub fn set_text_layer(
        &mut self,
        layer_index: u32,
        text: &str,
        font_size_px: f32,
        pos_x: f32,
        pos_y: f32,
        rgba: [u8; 4],
    ) -> Result<(), EngineError> {
        let c_text = CString::new(text).map_err(|_| EngineError::InteriorNul)?;
        check_status(unsafe {
            sys::nle_raster_set_text_layer(
                self.as_raw_ptr(),
                layer_index,
                c_text.as_ptr(),
                font_size_px,
                pos_x,
                pos_y,
                rgba[0],
                rgba[1],
                rgba[2],
                rgba[3],
            )
        })
    }

    pub fn add_mask(&mut self, layer_index: u32, default_white: bool) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_add_mask(self.as_raw_ptr(), layer_index, u32::from(default_white))
        })
    }

    pub fn remove_mask(&mut self, layer_index: u32) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_remove_mask(self.as_raw_ptr(), layer_index) })
    }

    pub fn composite_dirty(&mut self) -> Result<sys::NleDirtyRect, EngineError> {
        let mut rect = sys::NleDirtyRect::default();
        check_status(unsafe { sys::nle_raster_composite_dirty(self.as_raw_ptr(), &mut rect) })?;
        Ok(rect)
    }

    pub fn compute_histogram(&mut self) -> Result<[[u32; 256]; 4], EngineError> {
        let mut h = sys::NleRasterHistogram {
            r: [0; 256],
            g: [0; 256],
            b: [0; 256],
            luma: [0; 256],
        };
        check_status(unsafe { sys::nle_raster_compute_histogram(self.as_raw_ptr(), &mut h) })?;
        Ok([h.r, h.g, h.b, h.luma])
    }

    pub fn export_image_format(
        &mut self,
        path: &str,
        format: u32,
        quality: i32,
    ) -> Result<(), EngineError> {
        let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
        check_status(unsafe {
            sys::nle_raster_export_image_format(self.as_raw_ptr(), c_path.as_ptr(), format, quality)
        })
    }

    pub fn history_entries(&self) -> Vec<PhotoHistoryEntry> {
        let count = unsafe { sys::nle_raster_history_count(self.raw_const()) };
        let mut out = Vec::with_capacity(count);
        let mut buf = [0 as c_char; 128];
        for i in 0..count {
            let st = unsafe {
                sys::nle_raster_history_label(self.raw_const(), i, buf.as_mut_ptr(), buf.len())
            };
            let label = if st == sys::NleStatus::Ok {
                unsafe { CStr::from_ptr(buf.as_ptr()) }
                    .to_string_lossy()
                    .into_owned()
            } else {
                format!("Step {}", i + 1)
            };
            out.push(PhotoHistoryEntry {
                index: i,
                label,
                is_current: i + 1 == count,
            });
        }
        out
    }

    pub fn jump_to_history(&mut self, index: usize) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_history_jump(self.as_raw_ptr(), index) })
    }

    pub fn stroke_begin(
        &mut self,
        layer_index: u32,
        x: f32,
        y: f32,
        params: RasterToolParams,
    ) -> Result<(), EngineError> {
        let c_params = sys::NleRasterToolParams {
            tool: params.tool,
            size_px: params.size_px,
            roundness: params.roundness,
            hardness: params.hardness,
            flow: params.flow,
            opacity: params.opacity,
            spacing: params.spacing,
            pressure: params.pressure,
            r: params.rgba[0],
            g: params.rgba[1],
            b: params.rgba[2],
            a: params.rgba[3],
            paint_mask: u32::from(params.paint_mask),
            clone_src_x: params.clone_src_x,
            clone_src_y: params.clone_src_y,
            clone_aligned: u32::from(params.clone_aligned),
        };
        check_status(unsafe {
            sys::nle_raster_stroke_begin(self.as_raw_ptr(), layer_index, x, y, &c_params)
        })
    }

    pub fn stroke_move(&mut self, x: f32, y: f32, pressure: f32) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_stroke_move(self.as_raw_ptr(), x, y, pressure) })
    }

    pub fn stroke_end(&mut self) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_stroke_end(self.as_raw_ptr()) })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn flood_fill(
        &mut self,
        layer_index: u32,
        x: u32,
        y: u32,
        rgba: [u8; 4],
        tolerance: u8,
        contiguous: bool,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_flood_fill(
                self.as_raw_ptr(),
                layer_index,
                x,
                y,
                rgba[0],
                rgba[1],
                rgba[2],
                rgba[3],
                tolerance,
                u32::from(contiguous),
            )
        })
    }

    pub fn apply_gradient(
        &mut self,
        layer_index: u32,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        c0: [u8; 4],
        c1: [u8; 4],
        radial: bool,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_apply_gradient(
                self.as_raw_ptr(),
                layer_index,
                x0,
                y0,
                x1,
                y1,
                c0[0],
                c0[1],
                c0[2],
                c0[3],
                c1[0],
                c1[1],
                c1[2],
                c1[3],
                u32::from(radial),
            )
        })
    }

    pub fn sample_color(&self, x: u32, y: u32, sample_size: u32) -> Result<[u8; 4], EngineError> {
        let mut rgba = [0u8; 4];
        check_status(unsafe {
            sys::nle_raster_sample_color(self.raw_const(), x, y, sample_size, rgba.as_mut_ptr())
        })?;
        Ok(rgba)
    }

    pub fn select_rect(
        &mut self,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        op: PhotoSelectionOp,
    ) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_select_rect(self.as_raw_ptr(), x, y, w, h, op as u32) })
    }

    pub fn select_ellipse(
        &mut self,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        op: PhotoSelectionOp,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_select_ellipse(self.as_raw_ptr(), x, y, w, h, op as u32)
        })
    }

    pub fn select_lasso(&mut self, pts: &[[f32; 2]], op: PhotoSelectionOp) -> Result<(), EngineError> {
        if pts.len() < 3 {
            return Err(EngineError::InvalidArg);
        }
        let flat: Vec<f32> = pts.iter().flat_map(|p| [p[0], p[1]]).collect();
        check_status(unsafe {
            sys::nle_raster_select_lasso(self.as_raw_ptr(), flat.as_ptr(), pts.len(), op as u32)
        })
    }

    pub fn select_magic_wand(
        &mut self,
        seed_x: u32,
        seed_y: u32,
        tolerance: u8,
        contiguous: bool,
        op: PhotoSelectionOp,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_select_magic_wand(
                self.as_raw_ptr(),
                seed_x,
                seed_y,
                tolerance,
                u32::from(contiguous),
                op as u32,
            )
        })
    }

    pub fn modify_selection(
        &mut self,
        feather_px: f32,
        expand_delta_px: i32,
        invert: bool,
        clear: bool,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_selection_modify(
                self.as_raw_ptr(),
                feather_px,
                expand_delta_px,
                u32::from(invert),
                u32::from(clear),
            )
        })
    }

    pub fn has_selection(&self) -> bool {
        unsafe { sys::nle_raster_has_selection(self.raw_const()) != 0 }
    }

    pub fn selection_contours(&self, max_segments: usize) -> Vec<[f32; 4]> {
        if max_segments == 0 || !self.has_selection() {
            return Vec::new();
        }
        let mut flat = vec![0.0_f32; max_segments * 4];
        let n = unsafe {
            sys::nle_raster_get_selection_contours(self.raw_const(), flat.as_mut_ptr(), max_segments)
        };
        (0..n)
            .map(|i| [flat[i * 4], flat[i * 4 + 1], flat[i * 4 + 2], flat[i * 4 + 3]])
            .collect()
    }

    pub fn crop(&mut self, x: u32, y: u32, w: u32, h: u32) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_crop(self.as_raw_ptr(), x, y, w, h) })
    }

    pub fn resize_image(&mut self, w: u32, h: u32, interp: u32) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_resize_image(self.as_raw_ptr(), w, h, interp) })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn transform_layer(
        &mut self,
        layer_index: u32,
        dx: f32,
        dy: f32,
        scale_x: f32,
        scale_y: f32,
        angle_deg: f32,
        flip_h: bool,
        flip_v: bool,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_transform_layer(
                self.as_raw_ptr(),
                layer_index,
                dx,
                dy,
                scale_x,
                scale_y,
                angle_deg,
                u32::from(flip_h),
                u32::from(flip_v),
            )
        })
    }

    pub fn filter_gaussian_blur(&mut self, layer_index: u32, radius_px: f32) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_filter_gaussian_blur(self.as_raw_ptr(), layer_index, radius_px)
        })
    }

    pub fn filter_motion_blur(
        &mut self,
        layer_index: u32,
        angle_deg: f32,
        distance_px: f32,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_filter_motion_blur(self.as_raw_ptr(), layer_index, angle_deg, distance_px)
        })
    }

    pub fn filter_usm_sharpen(
        &mut self,
        layer_index: u32,
        amount: f32,
        radius_px: f32,
        threshold: f32,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_filter_usm_sharpen(
                self.as_raw_ptr(),
                layer_index,
                amount,
                radius_px,
                threshold,
            )
        })
    }

    pub fn filter_high_pass(&mut self, layer_index: u32, radius_px: f32) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_filter_high_pass(self.as_raw_ptr(), layer_index, radius_px)
        })
    }

    pub fn filter_denoise(&mut self, layer_index: u32, strength: f32) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_filter_denoise(self.as_raw_ptr(), layer_index, strength)
        })
    }

    pub fn filter_vignette(
        &mut self,
        layer_index: u32,
        amount: f32,
        midpoint: f32,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_filter_vignette(self.as_raw_ptr(), layer_index, amount, midpoint)
        })
    }

    pub fn auto_subject_mask(
        &mut self,
        layer_index: u32,
        tolerance: f32,
        feather_px: f32,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_auto_subject_mask(self.as_raw_ptr(), layer_index, tolerance, feather_px)
        })
    }
}
