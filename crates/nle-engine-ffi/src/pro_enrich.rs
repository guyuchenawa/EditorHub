use std::ptr::{self, NonNull};

use crate::{check_status, sys, EngineError};

pub use sys::{
    NleAutoReframeResult as AutoReframeResult, NleAutomationPoint as AutomationPoint,
    NleAudioProRackParams as AudioProRackParams, NleMotionVector as MotionVector,
    NleParamEqBand as ParamEqBand, NleTitleStyleParams as TitleStyleParams,
    NleVideoScopesData as VideoScopesData,
};

pub fn compute_scopes_rgba8(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<VideoScopesData, EngineError> {
    if rgba.len() < (width as usize) * (height as usize) * 4 {
        check_status(sys::NleStatus::ErrInvalidArg)?;
    }
    let mut out = VideoScopesData::default();
    let st = unsafe {
        sys::nle_proc_compute_scopes_rgba8(rgba.as_ptr(), width, height, &mut out)
    };
    check_status(st)?;
    Ok(out)
}

pub fn auto_reframe_rgba8(
    rgba: &[u8],
    width: u32,
    height: u32,
    target_aspect: f32,
) -> Result<AutoReframeResult, EngineError> {
    if rgba.len() < (width as usize) * (height as usize) * 4 {
        check_status(sys::NleStatus::ErrInvalidArg)?;
    }
    let mut out = AutoReframeResult::default();
    let st = unsafe {
        sys::nle_proc_auto_reframe_rgba8(rgba.as_ptr(), width, height, target_aspect, &mut out)
    };
    check_status(st)?;
    Ok(out)
}

pub fn render_title_overlay_rgba8(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    style: &TitleStyleParams,
) -> Result<(), EngineError> {
    if rgba.len() < (width as usize) * (height as usize) * 4 {
        check_status(sys::NleStatus::ErrInvalidArg)?;
    }
    let st = unsafe {
        sys::nle_proc_render_title_overlay_rgba8(rgba.as_mut_ptr(), width, height, style)
    };
    check_status(st)
}

pub struct AudioProRack {
    raw: NonNull<sys::NleAudioProRackHandle>,
}

unsafe impl Send for AudioProRack {}

impl Drop for AudioProRack {
    fn drop(&mut self) {
        unsafe { sys::nle_audio_pro_rack_destroy(self.raw.as_ptr()) };
    }
}

impl AudioProRack {
    pub fn new(sample_rate_hz: u32, channels: u32) -> Result<Self, EngineError> {
        let mut raw: *mut sys::NleAudioProRackHandle = ptr::null_mut();
        let st = unsafe { sys::nle_audio_pro_rack_create(sample_rate_hz, channels, &mut raw) };
        check_status(st)?;
        let nn = NonNull::new(raw).ok_or_else(|| {
            check_status(sys::NleStatus::ErrInternal).unwrap_err()
        })?;
        Ok(Self { raw: nn })
    }

    pub fn set_params(&mut self, params: &AudioProRackParams) -> Result<(), EngineError> {
        let st = unsafe { sys::nle_audio_pro_rack_set_params(self.raw.as_ptr(), params) };
        check_status(st)
    }

    pub fn process(&mut self, interleaved_pcm: &mut [f32], frame_count: usize) -> Result<(), EngineError> {
        let st = unsafe {
            sys::nle_audio_pro_rack_process(
                self.raw.as_ptr(),
                interleaved_pcm.as_mut_ptr(),
                frame_count,
            )
        };
        check_status(st)
    }

    pub fn gain_reduction_db(&self) -> f32 {
        unsafe { sys::nle_audio_pro_rack_get_gr_db(self.raw.as_ptr()) }
    }
}

pub fn eq_frequency_response(
    bands: &[ParamEqBand],
    sample_rate_hz: u32,
    freqs_hz: &[f32],
) -> Result<Vec<f32>, EngineError> {
    let mut out = vec![0.0f32; freqs_hz.len()];
    let st = unsafe {
        sys::nle_audio_eq_frequency_response(
            bands.as_ptr(),
            bands.len(),
            sample_rate_hz,
            freqs_hz.as_ptr(),
            out.as_mut_ptr(),
            freqs_hz.len(),
        )
    };
    check_status(st)?;
    Ok(out)
}

pub fn vocal_polish_and_normalize(
    interleaved_pcm: &mut [f32],
    frame_count: usize,
    channels: u32,
    sample_rate_hz: u32,
    target_lufs: f32,
) -> Result<f32, EngineError> {
    let mut measured = 0.0f32;
    let st = unsafe {
        sys::nle_audio_vocal_polish_and_normalize(
            interleaved_pcm.as_mut_ptr(),
            frame_count,
            channels,
            sample_rate_hz,
            target_lufs,
            &mut measured,
        )
    };
    check_status(st)?;
    Ok(measured)
}

pub fn time_stretch_wsola(
    in_interleaved: &[f32],
    in_frames: usize,
    channels: u32,
    sample_rate_hz: u32,
    speed_ratio: f32,
) -> Result<Vec<f32>, EngineError> {
    let max_out = ((in_frames as f64) / (speed_ratio.clamp(0.25, 4.0) as f64)).ceil() as usize + 64;
    let mut out = vec![0.0f32; max_out * (channels as usize)];
    let mut out_frames = 0usize;
    let st = unsafe {
        sys::nle_audio_time_stretch_wsola(
            in_interleaved.as_ptr(),
            in_frames,
            channels,
            sample_rate_hz,
            speed_ratio,
            out.as_mut_ptr(),
            max_out,
            &mut out_frames,
        )
    };
    check_status(st)?;
    out.truncate(out_frames * (channels as usize));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_video_scopes_and_audio_pro_rack_roundtrip() {
        let mut rgba = vec![128u8; 32 * 32 * 4];
        let scopes = compute_scopes_rgba8(&rgba, 32, 32).expect("scopes");
        assert!(scopes.histogram[3 * 256..4 * 256].iter().sum::<u32>() > 0);
        let reframe = auto_reframe_rgba8(&rgba, 32, 32, 9.0 / 16.0).expect("reframe");
        assert!(reframe.crop_w > 0 && reframe.crop_w <= 32);
        let style = TitleStyleParams {
            template_kind: 0,
            anim_kind: 1,
            anim_progress: 1.0,
            box_alpha: 0.8,
            bg_r: 20,
            bg_g: 20,
            bg_b: 24,
            accent_r: 220,
            accent_g: 220,
            accent_b: 228,
            _pad: [0, 0],
        };
        render_title_overlay_rgba8(&mut rgba, 32, 32, &style).expect("title");

        let mut rack = AudioProRack::new(48000, 2).expect("rack");
        let mut rp = AudioProRackParams::default();
        rp.limiter_enabled = 1;
        rp.limiter_ceiling_db = -3.0;
        rack.set_params(&rp).expect("set_params");
        let mut pcm = vec![0.8f32; 512 * 2];
        rack.process(&mut pcm, 512).expect("process");
        assert!(pcm[0].abs() <= 0.72);
    }
}
