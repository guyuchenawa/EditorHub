//! GPU DAG Render Graph planner, WGSL shader library, and timeline frame composition plan.
//!
//! Strictly depends only on `nle-core` + lightweight abstractions.

pub mod engine;
pub mod frame_cache;
pub mod graph;
pub mod pipeline_cache;
pub mod readback;
pub mod shaders;
pub mod texture_pool;

pub use engine::{
    first_visible_layer, gpu_blend_index, layer_params_from_node, vram_budget_for, FrameStats,
    GpuRenderEngine, GpuTiming, LayerParams, PostFx, ProResFrameUpload, RenderScale, ScaleFilter,
    ToneMapMode, YuvFrame, YuvLayout, YuvMatrix, YuvRange, DEFAULT_VRAM_BUDGET, MASK_CROP,
    MASK_GRADE, MASK_LUT,
};
pub use frame_cache::{frame_state_hash, DirtyRect, FrameCache};
pub use graph::{plan_frame_graph, FrameGraph, FrameGraphDesc, GraphPass, GraphStage};
pub use readback::{aligned_bytes_per_row, ReadbackRing};
pub use shaders::{
    BEZIER_MASK_COMPOSITE_WGSL, BLEND_MODES_WGSL, COLOR_WHEELS_WGSL, COMPOSITE_UBER_WGSL,
    COMPOSITE_WGSL, FX_BLUR_WGSL, FX_CHROMA_KEY_WGSL, FX_CHROMATIC_WGSL, FX_GRAIN_WGSL,
    FX_HISTOGRAM_WGSL, FX_PRESENT_WGSL, FX_SCALE_WGSL, FX_TRANSITION_WGSL, FX_VIGNETTE_WGSL,
    HSL_SECONDARY_WGSL, PRORES_IDCT_WGSL, TRANSITIONS_WGSL, YUV_TO_RGBA_WGSL,
};
pub use texture_pool::{
    GpuTexturePool, PoolStats, PooledTextureId, TextureDescriptor, TextureFormat, TexturePoolStats,
    WgpuTexturePool, TEXTURE_USAGE_TARGET,
};

use nle_core::{
    BlendMode, ClipId, ClipKind, ColorGradeParams, HslSecondaryParams, Project, Sequence,
    SequenceId, SubtitleCue, TimeTicks, TrackKind, Transform2D,
};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RenderError {
    #[error("render graph contains a cycle at depth {0}")]
    CycleDetected(usize),
    #[error("invalid render dimensions: {0}x{1}")]
    InvalidDimensions(u32, u32),
    #[error("sequence not found: {0}")]
    SequenceNotFound(SequenceId),
    #[error("gpu adapter unavailable: {0}")]
    GpuUnavailable(String),
    #[error("gpu error: {0}")]
    Gpu(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RenderLayerSource {
    MediaFrame {
        asset_path: String,
        source_pts: TimeTicks,
    },
    PlaceholderOverlay {
        progress: f32,
        status_message: String,
        failed: bool,
    },
    TitleOverlay {
        text: String,
        font_size: f32,
    },
    AdjustmentLayer {
        lut_path: Option<String>,
        lut_intensity: f32,
    },
    NestedFrame {
        sequence_id: SequenceId,
        nested_pts: TimeTicks,
    },
}

/// Time-evaluated 2D transform, blend mode, and color grading parameters at a clip's local PTS.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluatedTransform {
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation_deg: f32,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub color_grade: ColorGradeParams,
    pub hsl_secondary: HslSecondaryParams,
    pub bezier_mask_enabled: bool,
    pub smart_matte_enabled: bool,
}

impl EvaluatedTransform {
    pub fn evaluate(transform: &Transform2D, local_pts: TimeTicks) -> Self {
        Self {
            pos_x: transform.pos_x_keyframes.evaluate(local_pts, transform.pos_x),
            pos_y: transform.pos_y_keyframes.evaluate(local_pts, transform.pos_y),
            scale_x: transform
                .scale_x_keyframes
                .evaluate(local_pts, transform.scale_x),
            scale_y: transform
                .scale_y_keyframes
                .evaluate(local_pts, transform.scale_y),
            rotation_deg: transform
                .rotation_keyframes
                .evaluate(local_pts, transform.rotation_deg),
            opacity: transform
                .opacity_keyframes
                .evaluate(local_pts, transform.opacity)
                .clamp(0.0, 1.0),
            blend_mode: transform.blend_mode,
            color_grade: transform.color_grade.clone(),
            hsl_secondary: transform.hsl_secondary,
            bezier_mask_enabled: transform.bezier_mask.enabled,
            smart_matte_enabled: transform.smart_matte.enabled,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RenderNode {
    pub id: usize,
    pub clip_id: ClipId,
    pub track_index: usize,
    pub source: RenderLayerSource,
    pub transform: Transform2D,
    pub evaluated_opacity: f32,
    pub evaluated_transform: EvaluatedTransform,
    pub inputs: Vec<usize>,
}

/// Evaluated DAG render plan for a single timeline timestamp (`pts`).
#[derive(Debug, Clone, PartialEq)]
pub struct RenderGraphPlan {
    pub pts: TimeTicks,
    pub width: u32,
    pub height: u32,
    /// Topologically sorted layers from bottom track (`V1`) to top track (`Vn`).
    pub layers: Vec<RenderNode>,
    /// Active subtitle cue at `pts` when the sequence subtitle track is enabled.
    pub active_subtitle: Option<SubtitleCue>,
}

/// Alias for [`RenderGraphPlan`].
pub type RenderPlan = RenderGraphPlan;

/// Evaluates all visible video tracks at `pts` into a deterministic bottom-to-top DAG render plan.
pub fn build_render_plan(seq: &Sequence, pts: TimeTicks) -> Result<RenderGraphPlan, RenderError> {
    let mut layers = Vec::new();
    let mut visited = vec![seq.id];
    append_sequence_layers(None, seq, pts, &mut layers, &mut visited)?;
    Ok(RenderGraphPlan {
        pts,
        width: seq.width,
        height: seq.height,
        layers,
        active_subtitle: seq.subtitles.cue_at(pts).cloned(),
    })
}

/// Evaluates all visible video tracks of `seq_id` within `project` at `pts`,
/// recursively resolving [`ClipKind::NestedSequence`] clips and detecting circular nesting.
pub fn build_render_plan_with_project(
    project: &Project,
    seq_id: SequenceId,
    pts: TimeTicks,
) -> Result<RenderPlan, RenderError> {
    let seq = project
        .sequences
        .iter()
        .find(|s| s.id == seq_id)
        .ok_or(RenderError::SequenceNotFound(seq_id))?;

    let mut layers = Vec::new();
    let mut visited = vec![seq.id];
    append_sequence_layers(Some(project), seq, pts, &mut layers, &mut visited)?;

    Ok(RenderGraphPlan {
        pts,
        width: seq.width,
        height: seq.height,
        layers,
        active_subtitle: seq.subtitles.cue_at(pts).cloned(),
    })
}

fn append_sequence_layers(
    project: Option<&Project>,
    seq: &Sequence,
    pts: TimeTicks,
    layers: &mut Vec<RenderNode>,
    visited: &mut Vec<SequenceId>,
) -> Result<Option<usize>, RenderError> {
    if seq.width == 0 || seq.height == 0 {
        return Err(RenderError::InvalidDimensions(seq.width, seq.height));
    }

    let mut prev_node_id: Option<usize> = None;

    for (track_index, track) in seq.tracks.iter().enumerate() {
        if !matches!(track.kind, TrackKind::Video | TrackKind::Adjustment)
            || track.muted
            || !track.visible
        {
            continue;
        }
        let Some(clip) = track.clip_at(pts) else {
            continue;
        };

        let local_pts = (pts - clip.timeline_start).max(0);
        let evaluated_transform = EvaluatedTransform::evaluate(&clip.transform, local_pts);
        let evaluated_opacity = evaluated_transform.opacity;

        let mut inputs: Vec<usize> = prev_node_id.into_iter().collect();

        let source = match &clip.kind {
            ClipKind::Media(media) => {
                let speed_rate = f64::from(clip.speed.rate.clamp(0.1, 10.0));
                let effective_local = if let Some(ft) = clip.speed.freeze_frame_ticks {
                    ft
                } else if clip.speed.reversed {
                    let rev = (clip.duration - local_pts).max(0);
                    ((rev as f64) * speed_rate).round() as TimeTicks
                } else {
                    ((local_pts as f64) * speed_rate).round() as TimeTicks
                };
                RenderLayerSource::MediaFrame {
                    asset_path: media.asset_path.clone(),
                    source_pts: media.source_in + effective_local,
                }
            }
            ClipKind::PendingPlaceholder(ph) => RenderLayerSource::PlaceholderOverlay {
                progress: ph.progress,
                status_message: ph.status_message.clone(),
                failed: false,
            },
            ClipKind::FailedPlaceholder(fail) => RenderLayerSource::PlaceholderOverlay {
                progress: 0.0,
                status_message: fail.error_message.clone(),
                failed: true,
            },
            ClipKind::Title(title) => RenderLayerSource::TitleOverlay {
                text: title.text.clone(),
                font_size: title.font_size,
            },
            ClipKind::Adjustment(adj) => RenderLayerSource::AdjustmentLayer {
                lut_path: adj.lut_path.clone(),
                lut_intensity: adj.lut_intensity.clamp(0.0, 1.0),
            },
            ClipKind::NestedSequence(nested) => {
                let nested_pts = nested.source_in + local_pts;
                if let Some(proj) = project {
                    if visited.contains(&nested.sequence_id) {
                        return Err(RenderError::CycleDetected(visited.len()));
                    }
                    let nested_seq = proj
                        .sequences
                        .iter()
                        .find(|s| s.id == nested.sequence_id)
                        .ok_or(RenderError::SequenceNotFound(nested.sequence_id))?;

                    visited.push(nested.sequence_id);
                    let child_top = append_sequence_layers(
                        Some(proj),
                        nested_seq,
                        nested_pts,
                        layers,
                        visited,
                    );
                    visited.pop();

                    if let Some(child_id) = child_top? {
                        if !inputs.contains(&child_id) {
                            inputs.push(child_id);
                        }
                    }
                }
                RenderLayerSource::NestedFrame {
                    sequence_id: nested.sequence_id,
                    nested_pts,
                }
            }
            ClipKind::Midi(_) => continue,
        };

        let id = layers.len();
        prev_node_id = Some(id);

        layers.push(RenderNode {
            id,
            clip_id: clip.id,
            track_index,
            source,
            transform: clip.transform.clone(),
            evaluated_opacity,
            evaluated_transform,
            inputs,
        });
    }

    Ok(prev_node_id)
}

pub fn crate_name() -> &'static str {
    "nle-render"
}

#[cfg(test)]
mod tests {
    use super::*;
    use nle_core::{
        AddClipCommand, AdjustmentClipData, AiGenerationMetadata, AiGenerationMode, Clip,
        InterpolationMode, Keyframe, Project, Sequence, Transform2D, UndoStack, TICKS_PER_SECOND,
    };
    use uuid::Uuid;

    #[test]
    fn builds_bottom_to_top_dag_for_media_and_placeholder() {
        let mut project = Project::new("Render Test");
        let mut history = UndoStack::default();
        let v1 = project.active_sequence().tracks[0].id;
        let v2 = project.active_sequence().tracks[1].id;

        let base = Clip::new_media("Base", "synthetic://bars", 0, 5 * TICKS_PER_SECOND);
        let ph = Clip::new_placeholder(
            "AI Overlay",
            TICKS_PER_SECOND,
            3 * TICKS_PER_SECOND,
            Uuid::new_v4(),
            AiGenerationMetadata {
                plugin_id: "veo".into(),
                model: "veo-2.0".into(),
                prompt: "fireworks".into(),
                params: serde_json::json!({}),
                seed: None,
                mode: AiGenerationMode::TextToVideo,
                reference_frames: vec![],
            },
        );
        history
            .execute(&mut project, Box::new(AddClipCommand::new(v1, base)))
            .unwrap();
        history
            .execute(&mut project, Box::new(AddClipCommand::new(v2, ph)))
            .unwrap();

        let plan = build_render_plan(project.active_sequence(), 2 * TICKS_PER_SECOND).unwrap();
        assert_eq!(plan.layers.len(), 2);
        assert!(matches!(
            plan.layers[0].source,
            RenderLayerSource::MediaFrame { source_pts, .. } if source_pts == 2 * TICKS_PER_SECOND
        ));
        assert_eq!(plan.layers[1].inputs, vec![0]);
        assert!(matches!(
            plan.layers[1].source,
            RenderLayerSource::PlaceholderOverlay { failed: false, .. }
        ));
    }

    #[test]
    fn wgsl_phase2_shaders_contain_valid_entry_points_and_bindings() {
        for shader in [
            COMPOSITE_WGSL,
            BLEND_MODES_WGSL,
            TRANSITIONS_WGSL,
            COLOR_WHEELS_WGSL,
        ] {
            assert!(!shader.trim().is_empty());
            assert!(shader.contains("@vertex"));
            assert!(shader.contains("@fragment"));
            assert!(shader.contains("fn vs_main"));
            assert!(shader.contains("fn fs_main"));
        }

        assert!(BLEND_MODES_WGSL.contains("blend_mode: u32"));
        assert!(BLEND_MODES_WGSL.contains("base_tex"));
        assert!(BLEND_MODES_WGSL.contains("layer_tex"));
        for mode in ["1u", "2u", "3u", "4u"] {
            assert!(BLEND_MODES_WGSL.contains(mode));
        }

        assert!(TRANSITIONS_WGSL.contains("transition_kind: u32"));
        assert!(TRANSITIONS_WGSL.contains("progress: f32"));
        assert!(TRANSITIONS_WGSL.contains("from_tex"));
        assert!(TRANSITIONS_WGSL.contains("to_tex"));

        assert!(COLOR_WHEELS_WGSL.contains("lift: vec3<f32>"));
        assert!(COLOR_WHEELS_WGSL.contains("gamma: vec3<f32>"));
        assert!(COLOR_WHEELS_WGSL.contains("gain: vec3<f32>"));
        assert!(COLOR_WHEELS_WGSL.contains("saturation: f32"));
        assert!(COLOR_WHEELS_WGSL.contains("temperature: f32"));
    }

    #[test]
    fn evaluates_animated_transform_keyframes_blend_mode_and_color_grade() {
        let mut project = Project::new("Animated Transform Test");
        let v1 = project.active_sequence().tracks[0].id;

        let mut clip = Clip::new_media("Animated", "shot.mp4", TICKS_PER_SECOND, 4 * TICKS_PER_SECOND);
        clip.transform.blend_mode = BlendMode::Overlay;
        clip.transform.color_grade = ColorGradeParams {
            lift: [0.05, 0.0, -0.05],
            gamma: [1.0, 1.1, 0.9],
            gain: [1.2, 1.0, 0.95],
            saturation: 1.35,
            temperature: 0.25,
            ..Default::default()
        };
        clip.transform.pos_x_keyframes.insert(Keyframe {
            time: 0,
            value: -0.5,
            interpolation: InterpolationMode::Linear,
        });
        clip.transform.pos_x_keyframes.insert(Keyframe {
            time: 2 * TICKS_PER_SECOND,
            value: 0.5,
            interpolation: InterpolationMode::Linear,
        });
        clip.transform.scale_x_keyframes.insert(Keyframe {
            time: 0,
            value: 1.0,
            interpolation: InterpolationMode::Linear,
        });
        clip.transform.scale_x_keyframes.insert(Keyframe {
            time: 2 * TICKS_PER_SECOND,
            value: 2.0,
            interpolation: InterpolationMode::Linear,
        });
        clip.transform.rotation_keyframes.insert(Keyframe {
            time: 0,
            value: 0.0,
            interpolation: InterpolationMode::Linear,
        });
        clip.transform.rotation_keyframes.insert(Keyframe {
            time: 2 * TICKS_PER_SECOND,
            value: 90.0,
            interpolation: InterpolationMode::Linear,
        });
        clip.transform.opacity_keyframes.insert(Keyframe {
            time: 0,
            value: 0.2,
            interpolation: InterpolationMode::Linear,
        });
        clip.transform.opacity_keyframes.insert(Keyframe {
            time: 2 * TICKS_PER_SECOND,
            value: 1.0,
            interpolation: InterpolationMode::Linear,
        });

        project
            .active_sequence_mut()
            .track_mut(v1)
            .unwrap()
            .clips
            .push(clip);

        // Evaluate at timeline pts = 2s -> local_pts = 1s (midpoint of 0..2s)
        let plan = build_render_plan(project.active_sequence(), 2 * TICKS_PER_SECOND).unwrap();
        assert_eq!(plan.layers.len(), 1);
        let eval = &plan.layers[0].evaluated_transform;
        assert!((eval.pos_x - 0.0).abs() < 1e-5);
        assert!((eval.scale_x - 1.5).abs() < 1e-5);
        assert!((eval.rotation_deg - 45.0).abs() < 1e-5);
        assert!((eval.opacity - 0.6).abs() < 1e-5);
        assert!((plan.layers[0].evaluated_opacity - 0.6).abs() < 1e-5);
        assert_eq!(eval.blend_mode, BlendMode::Overlay);
        assert!((eval.color_grade.saturation - 1.35).abs() < 1e-5);
        assert!((eval.color_grade.temperature - 0.25).abs() < 1e-5);
    }

    #[test]
    fn emits_adjustment_layer_nodes() {
        let mut project = Project::new("Adjustment Test");
        let v1 = project.active_sequence().tracks[0].id;
        let v2 = project.active_sequence().tracks[1].id;

        let base = Clip::new_media("Base", "synthetic://bars", 0, 4 * TICKS_PER_SECOND);
        let adj = Clip {
            id: Uuid::new_v4(),
            name: "Cinema Look".into(),
            timeline_start: 0,
            duration: 4 * TICKS_PER_SECOND,
            kind: ClipKind::Adjustment(AdjustmentClipData {
                lut_path: Some("luts/teal_orange.cube".into()),
                lut_intensity: 0.85,
            }),
            transform: Transform2D::default(),
            speed: nle_core::ClipSpeedParams::default(),
            effects: Vec::new(),
            transition_in: None,
            transition_out: None,
            audio_fade_in_ticks: 0,
            audio_fade_out_ticks: 0,
            link_group_id: None,
            audio_offset_ticks: 0,
            speed_ramp: Default::default(),
            frame_blend: Default::default(),
            title_style: Default::default(),
            stabilization: Default::default(),
            auto_reframe: Default::default(),
            preserve_pitch: false,
        };

        project
            .active_sequence_mut()
            .track_mut(v1)
            .unwrap()
            .clips
            .push(base);
        project
            .active_sequence_mut()
            .track_mut(v2)
            .unwrap()
            .clips
            .push(adj);

        let plan = build_render_plan_with_project(
            &project,
            project.active_sequence().id,
            TICKS_PER_SECOND,
        )
        .unwrap();
        assert_eq!(plan.layers.len(), 2);
        assert_eq!(plan.layers[1].inputs, vec![0]);
        assert!(matches!(
            &plan.layers[1].source,
            RenderLayerSource::AdjustmentLayer {
                lut_path: Some(p),
                lut_intensity
            } if p == "luts/teal_orange.cube" && (*lut_intensity - 0.85).abs() < 1e-5
        ));
    }

    #[test]
    fn resolves_nested_sequences_and_detects_cycles() {
        let mut project = Project::new("Nested Test");
        let main_seq_id = project.active_sequence().id;
        let main_v1 = project.active_sequence().tracks[0].id;

        let mut child_seq = Sequence::new_default("Child Comp");
        let child_seq_id = child_seq.id;
        let child_v1 = child_seq.tracks[0].id;
        let mut child_clip =
            Clip::new_media("Inner Shot", "inner.mp4", 0, 5 * TICKS_PER_SECOND);
        if let ClipKind::Media(ref mut m) = child_clip.kind {
            m.source_in = TICKS_PER_SECOND;
        }
        child_seq.track_mut(child_v1).unwrap().clips.push(child_clip);
        project.sequences.push(child_seq);

        let mut nested_clip = Clip::new_nested_sequence(
            "Nested Comp Clip",
            child_seq_id,
            TICKS_PER_SECOND,
            3 * TICKS_PER_SECOND,
        );
        if let ClipKind::NestedSequence(ref mut n) = nested_clip.kind {
            n.source_in = TICKS_PER_SECOND;
        }
        project
            .sequences[0]
            .track_mut(main_v1)
            .unwrap()
            .clips
            .push(nested_clip);

        // Evaluate main at pts = 2s -> local_pts = 1s -> nested_pts = 1s + 1s = 2s -> child source_pts = 1s + 2s = 3s
        let plan = build_render_plan_with_project(&project, main_seq_id, 2 * TICKS_PER_SECOND)
            .expect("nested sequence should resolve");
        assert_eq!(plan.layers.len(), 2);
        assert!(matches!(
            &plan.layers[0].source,
            RenderLayerSource::MediaFrame { asset_path, source_pts }
            if asset_path == "inner.mp4" && *source_pts == 3 * TICKS_PER_SECOND
        ));
        assert!(matches!(
            plan.layers[1].source,
            RenderLayerSource::NestedFrame { sequence_id, nested_pts }
            if sequence_id == child_seq_id && nested_pts == 2 * TICKS_PER_SECOND
        ));
        assert_eq!(plan.layers[1].inputs, vec![0]);

        // Introduce circular nesting: child_seq references main_seq_id on V2
        let child_v2 = project.sequences[1].tracks[1].id;
        let cycle_clip = Clip::new_nested_sequence(
            "Back to Main",
            main_seq_id,
            0,
            5 * TICKS_PER_SECOND,
        );
        project.sequences[1]
            .track_mut(child_v2)
            .unwrap()
            .clips
            .push(cycle_clip);

        let err = build_render_plan_with_project(&project, main_seq_id, 2 * TICKS_PER_SECOND)
            .unwrap_err();
        assert_eq!(err, RenderError::CycleDetected(2));

        // Missing sequence ID returns SequenceNotFound
        let missing_id = Uuid::new_v4();
        let err_missing =
            build_render_plan_with_project(&project, missing_id, 0).unwrap_err();
        assert_eq!(err_missing, RenderError::SequenceNotFound(missing_id));
    }

    #[test]
    fn phase3_render_plan_evaluates_subtitles_hsl_and_bezier_shaders() {
        assert!(HSL_SECONDARY_WGSL.contains("fn fs_main"));
        assert!(BEZIER_MASK_COMPOSITE_WGSL.contains("mask_tex"));

        let mut project = Project::new("Phase 3 Render");
        let seq = project.active_sequence_mut();
        seq.subtitles.cues.push(nle_core::SubtitleCue::new(
            0,
            2 * TICKS_PER_SECOND,
            "Subtitle Overlay Test",
        ));
        let plan = build_render_plan(seq, TICKS_PER_SECOND).expect("plan");
        assert_eq!(
            plan.active_subtitle.as_ref().map(|c| c.text.as_str()),
            Some("Subtitle Overlay Test")
        );
    }
}
