//! Core NLE domain model: Project, Sequence, Track, Clip (including AI PlaceholderClip),
//! Keyframes, Command-pattern Undo/Redo, and serialization.
//!
//! Strictly pure Rust with zero GPU, UI, FFI, audio, media, or network dependencies.

pub mod audio_pro;
pub mod commands;
pub mod commands_ext;
pub mod encoder;
pub mod fx;
pub mod interop;
pub mod midi;
pub mod model;
pub mod model_control;
pub mod photo;
pub mod rough_cut;
pub mod settings;
pub mod subtitles;
pub mod time;
pub mod trim;
pub mod video_pro;

pub use commands::{
    AddClipCommand, AddVst3SlotCommand, CoreError, DeleteClipCommand, EditCommand,
    MarkPlaceholderFailedCommand, MoveClipCommand, ReplaceSubtitlesCommand, SetBezierMaskCommand,
    SetHslSecondaryCommand, SetProxyMediaCommand, SetSmartMatteCommand, SetTrackAudioMixerCommand,
    SplitClipCommand, SwapPlaceholderToMediaCommand, UndoStack,
};
pub use encoder::{
    is_supported_encoder_input_ext, EncoderPreset, WatchFolderConfig, WatchFolderList,
};
pub use interop::{
    encoder_preset_from_json, ImportInteropSequenceCommand, InteropAudioClip, InteropAudioMarker,
    InteropAudioSession, InteropAudioTrack, InteropClip, InteropKeyframe, InteropMarker,
    InteropReport, InteropTimeline, InteropTrack,
};
pub use midi::{
    AddMidiNoteCommand, AddTrackCommand, DeleteMidiCcEventCommand, DeleteMidiNoteCommand,
    ImportMidiFileCommand, MidiCcEvent, MidiClipData, MidiInstrumentSource, MidiNote, MidiNoteId,
    MidiPitchBendEvent, MidiQuantizeGrid, MoveResizeMidiNoteCommand, QuantizeMidiClipCommand,
    TempoChange, TempoMap, UpsertMidiCcEventCommand, MIDI_PPQ,
};
pub use photo::{
    PhotoAdjustmentKind, PhotoAdjustmentParams, PhotoAiEditMode, PhotoBlendMode, PhotoFilterKind,
    PhotoHistoryEntry, PhotoLayerKind, PhotoSelectionOp, PhotoToolKind, PHOTO_LIVE_ASSET_URI,
};
pub use commands_ext::{
    AddClipEffectCommand, BatchAddTracksCommand, CompositeCommand, DeleteTrackCommand,
    InsertTrackAtCommand, PasteClipAttributesCommand, RemoveClipEffectCommand,
    RemoveClipKeyframeCommand, RenameTrackCommand, ReorderClipEffectCommand, ReorderTrackCommand,
    ResetClipEffectCommand, SetClipColorFullCommand, SetClipSpeedCommand,
    SetClipTransformFullCommand, SetClipTransitionCommand, SetTrackStateCommand,
    ToggleClipEffectBypassCommand, TrackStatePatch, UpdateClipEffectCommand,
    UpsertClipKeyframeCommand,
};
pub use fx::{
    builtin_fx_catalog, BuiltinEffectKind, ClipAttributesClipboard, ClipSpeedParams,
    ClipTransition, EffectCatalogEntry, EffectCategory, EffectInstance, EffectPreset,
    TransitionKind,
};
pub use model_control::{
    AiExecutionMode, ModelControlSettings, ModelProviderConfig, ModelRole, ModelSlotBinding,
    ProviderProtocol,
};
pub use rough_cut::{
    AutoBeatSyncAssembleCommand, BatchRippleDeleteRangesCommand, BeatSyncInterval,
    DeleteSubtitleCuesCommand,
};
pub use model::{
    route_file_extension, AdjustmentClipData, AiGenerationMetadata, AiGenerationMode,
    AudioTrackMixerState, BezierMaskData, BezierMaskVertex, BlendMode, Clip, ClipId, ClipKind,
    ColorGradeParams, FailedPlaceholderData, FileDropRoute, HslSecondaryParams, InterpolationMode,
    Keyframe, KeyframeTrack, MediaClipData, NestedSequenceData, PlaceholderClipData, Project,
    ProjectId, ProxyMediaState, ProxyResolution, RecentProjectEntry, RecentProjectsList, Sequence,
    SequenceId, SmartMatteParams, TitleClipData, Track, TrackId, TrackKind, Transform2D,
    Vst3PluginSlot, WorkspaceMode,
};
pub use settings::{
    AiPluginsSettings, AppSettings, AudioMidiSettings, ExportSettings, GeneralSettings,
    NamingConflictPolicy, PerformanceSettings, ShortcutBinding, ShortcutCategory, ShortcutMap,
    StartupBehavior, UiDensity, SETTINGS_SCHEMA_VERSION,
};
pub use subtitles::{SubtitleCue, SubtitleTrack};
pub use time::{
    format_timecode, seconds_from_ticks, ticks_from_seconds, FrameRate, TimeTicks,
    TICKS_PER_SECOND,
};
pub use trim::{
    RippleTrimCommand, RollEditCommand, SlideEditCommand, SlipEditCommand, TrimEdge,
};

/// Returns crate metadata for workspace smoke checks.
pub fn crate_name() -> &'static str {
    "nle-core"
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn ticks_per_second_is_divisible_by_common_framerates() {
        for fps in [24, 25, 30, 48, 50, 60, 120] {
            assert_eq!(TICKS_PER_SECOND % fps, 0);
        }
        assert_eq!(
            format_timecode(TICKS_PER_SECOND * 3661 + FrameRate::FPS_30.frame_duration_ticks() * 15, FrameRate::FPS_30),
            "01:01:01:15"
        );
    }

    #[test]
    fn timeline_add_move_split_delete_undo_redo() {
        let mut project = Project::new("Edit Session");
        let mut history = UndoStack::default();

        let v1 = project.active_sequence().tracks[0].id;
        let v2 = project.active_sequence().tracks[1].id;

        let clip = Clip::new_media("Intro Shot", "synthetic://bars", 0, 4 * TICKS_PER_SECOND);
        let clip_id = clip.id;

        history
            .execute(&mut project, Box::new(AddClipCommand::new(v1, clip)))
            .expect("add clip");
        assert_eq!(project.active_sequence().tracks[0].clips.len(), 1);

        // Move clip to V2 starting at 2s
        history
            .execute(
                &mut project,
                Box::new(MoveClipCommand::new(clip_id, v2, 2 * TICKS_PER_SECOND)),
            )
            .expect("move clip");
        assert!(project.active_sequence().tracks[0].clips.is_empty());
        assert_eq!(project.active_sequence().tracks[1].clips[0].timeline_start, 2 * TICKS_PER_SECOND);

        // Split clip at 3.5s -> left [2.0, 3.5), right [3.5, 6.0) with source_in = 1.5s
        let split_cmd = SplitClipCommand::new(clip_id, ticks_from_seconds(3.5));
        history.execute(&mut project, Box::new(split_cmd)).expect("split clip");
        assert_eq!(project.active_sequence().tracks[1].clips.len(), 2);
        let left = &project.active_sequence().tracks[1].clips[0];
        let right = &project.active_sequence().tracks[1].clips[1];
        assert_eq!(left.duration, ticks_from_seconds(1.5));
        assert_eq!(right.duration, ticks_from_seconds(2.5));
        match &right.kind {
            ClipKind::Media(m) => assert_eq!(m.source_in, ticks_from_seconds(1.5)),
            _ => panic!("expected MediaClip"),
        }

        // Undo split -> back to 1 clip of 4s
        assert!(history.undo(&mut project).expect("undo split"));
        assert_eq!(project.active_sequence().tracks[1].clips.len(), 1);
        assert_eq!(project.active_sequence().tracks[1].clips[0].duration, 4 * TICKS_PER_SECOND);

        // Redo split -> 2 clips again
        assert!(history.redo(&mut project).expect("redo split"));
        assert_eq!(project.active_sequence().tracks[1].clips.len(), 2);

        // Delete left clip and undo
        history
            .execute(&mut project, Box::new(DeleteClipCommand::new(clip_id)))
            .expect("delete");
        assert_eq!(project.active_sequence().tracks[1].clips.len(), 1);
        assert!(history.undo(&mut project).expect("undo delete"));
        assert_eq!(project.active_sequence().tracks[1].clips.len(), 2);
    }

    #[test]
    fn ai_placeholder_progress_hotswap_and_serialization() {
        let mut project = Project::new("AI Video Project");
        let mut history = UndoStack::default();
        let v2 = project.active_sequence().tracks[1].id;

        let meta = AiGenerationMetadata {
            plugin_id: "veo-compat-provider".to_string(),
            model: "veo-2.0".to_string(),
            prompt: "Aerial drone shot over snowy mountains at sunrise".to_string(),
            params: serde_json::json!({ "aspect_ratio": "16:9", "duration": 5 }),
            seed: Some(42),
            mode: AiGenerationMode::TextToVideo,
            reference_frames: vec![],
        };

        let job_id = Uuid::new_v4();
        let placeholder = Clip::new_placeholder(
            "AI: Snowy Mountains",
            TICKS_PER_SECOND,
            5 * TICKS_PER_SECOND,
            job_id,
            meta.clone(),
        );
        let clip_id = placeholder.id;

        history
            .execute(&mut project, Box::new(AddClipCommand::new(v2, placeholder)))
            .expect("insert placeholder");

        // Update live progress non-destructively
        assert!(project
            .active_sequence_mut()
            .update_placeholder_progress(clip_id, 0.65, "Rendering frames..."));

        // Atomically hot-swap into standard MediaClip
        history
            .execute(
                &mut project,
                Box::new(SwapPlaceholderToMediaCommand::new(
                    clip_id,
                    "generated_media/ai_shot_001.mp4",
                    Some(6 * TICKS_PER_SECOND),
                )),
            )
            .expect("hot-swap");

        let (_, swapped) = project.active_sequence().find_clip(clip_id).expect("clip exists");
        assert_eq!(swapped.duration, 6 * TICKS_PER_SECOND);
        match &swapped.kind {
            ClipKind::Media(media) => {
                assert_eq!(media.asset_path, "generated_media/ai_shot_001.mp4");
                assert_eq!(media.ai_metadata.as_ref(), Some(&meta));
            }
            _ => panic!("expected swapped MediaClip"),
        }

        // JSON serialization round-trip preserves AI metadata without leaking secrets
        let json = project.to_json_pretty().expect("serialize");
        assert!(!json.contains("api_key"));
        assert!(!json.contains("Authorization"));
        let restored = Project::from_json(&json).expect("deserialize");
        assert_eq!(restored, project);

        // Undo hot-swap reverts cleanly to PendingPlaceholder
        assert!(history.undo(&mut project).expect("undo hotswap"));
        let (_, reverted) = project.active_sequence().find_clip(clip_id).expect("clip exists");
        assert!(reverted.is_placeholder());
    }

    #[test]
    fn keyframe_linear_hold_and_bezier_interpolation() {
        let mut track = KeyframeTrack::default();
        track.insert(Keyframe {
            time: 0,
            value: 0.0,
            interpolation: InterpolationMode::Linear,
        });
        track.insert(Keyframe {
            time: TICKS_PER_SECOND,
            value: 1.0,
            interpolation: InterpolationMode::Bezier {
                in_tangent: (0.67, 1.0),
                out_tangent: (0.33, 0.0),
            },
        });
        track.insert(Keyframe {
            time: 2 * TICKS_PER_SECOND,
            value: 0.0,
            interpolation: InterpolationMode::Hold,
        });

        assert!((track.evaluate(TICKS_PER_SECOND / 2, 0.0) - 0.5).abs() < 1e-5);
        assert!((track.evaluate(TICKS_PER_SECOND + TICKS_PER_SECOND / 2, 0.0) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn cubic_bezier_solves_x_u_equals_t_accurately() {
        // Asymmetric ease-in: P1=(0.8, 0.0), P2=(0.9, 1.0)
        // Solve X(u) = 0.5 analytically and verify evaluate() returns Y(u) rather than Y(0.5).
        let mut track = KeyframeTrack::default();
        track.insert(Keyframe {
            time: 0,
            value: 10.0,
            interpolation: InterpolationMode::Bezier {
                in_tangent: (0.0, 0.0),
                out_tangent: (0.8, 0.0),
            },
        });
        track.insert(Keyframe {
            time: TICKS_PER_SECOND,
            value: 110.0,
            interpolation: InterpolationMode::Bezier {
                in_tangent: (0.9, 1.0),
                out_tangent: (1.0, 1.0),
            },
        });

        let eval = track.evaluate(TICKS_PER_SECOND / 2, 0.0);
        // Find u where X(u) = 0.5 via fine reference check:
        // At u=0.5, X(0.5) = 3*(0.25)*0.5*0.8 + 3*0.5*(0.25)*0.9 + 0.125 = 0.3 + 0.3375 + 0.125 = 0.7625 != 0.5
        // So true u for X(u)=0.5 is smaller than 0.5 (~0.3435), and Y(u) < Y(0.5) = 0.5.
        let mut lo = 0.0_f64;
        let mut hi = 1.0_f64;
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            let inv = 1.0 - mid;
            let x = 3.0 * inv * inv * mid * 0.8 + 3.0 * inv * mid * mid * 0.9 + mid * mid * mid;
            if x < 0.5 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let u = 0.5 * (lo + hi);
        let inv = 1.0 - u;
        let expected_y = 3.0 * inv * inv * u * 0.0 + 3.0 * inv * u * u * 1.0 + u * u * u;
        let expected_val = 10.0 + 100.0 * (expected_y as f32);
        assert!(
            (eval - expected_val).abs() < 1e-4,
            "expected {expected_val}, got {eval}"
        );
        // Naive Y(0.5) would be 60.0; verify we did not do naive Y(t)
        assert!((eval - 60.0).abs() > 10.0);
    }

    #[test]
    fn nested_sequence_json_roundtrip_and_v1_backwards_compat() {
        let mut project = Project::new("Phase 2 Project");
        let nested_seq = Sequence::new_default("Nested Comp");
        let nested_seq_id = nested_seq.id;
        project.sequences.push(nested_seq);

        let v1 = project.active_sequence().tracks[0].id;
        let mut nested_clip =
            Clip::new_nested_sequence("Nested Shot", nested_seq_id, 0, 3 * TICKS_PER_SECOND);
        nested_clip.transform.blend_mode = BlendMode::Screen;
        nested_clip.transform.color_grade = ColorGradeParams {
            lift: [0.05, -0.02, 0.0],
            gamma: [1.0, 1.05, 0.95],
            gain: [1.1, 1.0, 0.9],
            saturation: 1.2,
            temperature: -0.15,
            ..Default::default()
        };
        nested_clip.transform.pos_x_keyframes.insert(Keyframe {
            time: 0,
            value: -0.25,
            interpolation: InterpolationMode::Linear,
        });
        project
            .active_sequence_mut()
            .track_mut(v1)
            .unwrap()
            .clips
            .push(nested_clip);

        let json = project.to_json_pretty().expect("serialize");
        let restored = Project::from_json(&json).expect("deserialize");
        assert_eq!(restored, project);

        // Verify v1 JSON without Phase 2 Transform2D fields deserializes cleanly with defaults
        let v1_json = serde_json::json!({
            "id": Uuid::new_v4(),
            "name": "Legacy V1",
            "schema_version": 1,
            "active_sequence_index": 0,
            "sequences": [{
                "id": Uuid::new_v4(),
                "name": "Main Timeline",
                "width": 1920,
                "height": 1080,
                "fps": { "num": 30, "den": 1 },
                "playhead": 0,
                "tracks": [{
                    "id": Uuid::new_v4(),
                    "name": "V1",
                    "kind": "Video",
                    "muted": false,
                    "locked": false,
                    "clips": [{
                        "id": Uuid::new_v4(),
                        "name": "V1 Clip",
                        "timeline_start": 0,
                        "duration": 600000,
                        "kind": {
                            "Media": {
                                "asset_path": "synthetic://bars",
                                "source_in": 0,
                                "ai_metadata": null
                            }
                        },
                        "transform": {
                            "pos_x": 0.1,
                            "pos_y": -0.2,
                            "scale_x": 1.5,
                            "scale_y": 1.5,
                            "rotation_deg": 15.0,
                            "opacity": 0.8,
                            "opacity_keyframes": { "keyframes": [] }
                        }
                    }]
                }]
            }]
        })
        .to_string();

        let legacy = Project::from_json(&v1_json).expect("v1 project must deserialize");
        let t = &legacy.active_sequence().tracks[0].clips[0].transform;
        assert_eq!(t.blend_mode, BlendMode::Normal);
        assert_eq!(t.color_grade, ColorGradeParams::default());
        assert!(t.pos_x_keyframes.keyframes.is_empty());
        assert_eq!(t.pos_x, 0.1);
        assert_eq!(t.opacity, 0.8);
    }

    fn make_test_ai_meta() -> AiGenerationMetadata {
        AiGenerationMetadata {
            plugin_id: "test".into(),
            model: "test-1".into(),
            prompt: "test".into(),
            params: serde_json::json!({}),
            seed: None,
            mode: AiGenerationMode::TextToVideo,
            reference_frames: vec![],
        }
    }

    #[test]
    fn ripple_trim_in_out_multitrack_and_undo_redo() {
        let mut project = Project::new("Ripple Test");
        let mut history = UndoStack::default();
        let v1 = project.active_sequence().tracks[0].id;
        let v2 = project.active_sequence().tracks[1].id;
        let a1 = project.active_sequence().tracks[2].id;

        let mut c1 = Clip::new_media("C1", "a.mp4", 0, 4 * TICKS_PER_SECOND);
        if let ClipKind::Media(ref mut m) = c1.kind {
            m.source_in = 2 * TICKS_PER_SECOND;
        }
        let c1_id = c1.id;
        let c2 = Clip::new_media("C2", "b.mp4", 4 * TICKS_PER_SECOND, 3 * TICKS_PER_SECOND);
        let c2_id = c2.id;
        let v2_down = Clip::new_media("V2_Down", "c.mp4", 5 * TICKS_PER_SECOND, 2 * TICKS_PER_SECOND);
        let v2_down_id = v2_down.id;
        let a1_locked = Clip::new_media("A1_Lock", "d.wav", 4 * TICKS_PER_SECOND, 2 * TICKS_PER_SECOND);
        let a1_locked_id = a1_locked.id;

        history.execute(&mut project, Box::new(AddClipCommand::new(v1, c1))).unwrap();
        history.execute(&mut project, Box::new(AddClipCommand::new(v1, c2))).unwrap();
        history.execute(&mut project, Box::new(AddClipCommand::new(v2, v2_down))).unwrap();
        history.execute(&mut project, Box::new(AddClipCommand::new(a1, a1_locked))).unwrap();
        project.active_sequence_mut().track_mut(a1).unwrap().locked = true;

        // 1. Out ripple by +1s across all unlocked tracks
        history
            .execute(
                &mut project,
                Box::new(RippleTrimCommand::new(c1_id, TrimEdge::Out, TICKS_PER_SECOND, true)),
            )
            .unwrap();
        assert_eq!(project.active_sequence().clip(c1_id).unwrap().duration, 5 * TICKS_PER_SECOND);
        assert_eq!(
            project.active_sequence().clip(c2_id).unwrap().timeline_start,
            5 * TICKS_PER_SECOND
        );
        assert_eq!(
            project.active_sequence().clip(v2_down_id).unwrap().timeline_start,
            6 * TICKS_PER_SECOND
        );
        // Locked track A1 must not shift
        assert_eq!(
            project.active_sequence().clip(a1_locked_id).unwrap().timeline_start,
            4 * TICKS_PER_SECOND
        );

        // Undo & Redo Out ripple
        assert!(history.undo(&mut project).unwrap());
        assert_eq!(project.active_sequence().clip(c1_id).unwrap().duration, 4 * TICKS_PER_SECOND);
        assert_eq!(
            project.active_sequence().clip(v2_down_id).unwrap().timeline_start,
            5 * TICKS_PER_SECOND
        );
        assert!(history.redo(&mut project).unwrap());
        assert_eq!(project.active_sequence().clip(c1_id).unwrap().duration, 5 * TICKS_PER_SECOND);

        // 2. In ripple by +1s on single track (keeps c1.timeline_start=0, duration 5s->4s, source_in 2s->3s, downstream shifts -1s on V1 only)
        history
            .execute(
                &mut project,
                Box::new(RippleTrimCommand::new(c1_id, TrimEdge::In, TICKS_PER_SECOND, false)),
            )
            .unwrap();
        let c1_after = project.active_sequence().clip(c1_id).unwrap();
        assert_eq!(c1_after.timeline_start, 0);
        assert_eq!(c1_after.duration, 4 * TICKS_PER_SECOND);
        match &c1_after.kind {
            ClipKind::Media(m) => assert_eq!(m.source_in, 3 * TICKS_PER_SECOND),
            _ => panic!("expected media"),
        }
        assert_eq!(
            project.active_sequence().clip(c2_id).unwrap().timeline_start,
            4 * TICKS_PER_SECOND
        );
        // V2 did not shift because ripple_all_unlocked_tracks = false
        assert_eq!(
            project.active_sequence().clip(v2_down_id).unwrap().timeline_start,
            6 * TICKS_PER_SECOND
        );

        // 3. InsufficientMediaHandle when trimming In with delta = -4s (source_in=3s -> -1s)
        let err = history
            .execute(
                &mut project,
                Box::new(RippleTrimCommand::new(
                    c1_id,
                    TrimEdge::In,
                    -4 * TICKS_PER_SECOND,
                    false,
                )),
            )
            .unwrap_err();
        assert_eq!(err, CoreError::InsufficientMediaHandle(c1_id));

        // 4. TrimOverlap across unlocked V2: place stationary V2 clip [0, 5.5s) while v2_down is at 6s;
        // trimming V1 c1 Out by -1s shifts v2_down from 6s to 5s, overlapping [0, 5.5s)!
        let v2_stat = Clip::new_media("V2_Stat", "s.mp4", 0, ticks_from_seconds(5.5));
        history.execute(&mut project, Box::new(AddClipCommand::new(v2, v2_stat))).unwrap();
        let err = history
            .execute(
                &mut project,
                Box::new(RippleTrimCommand::new(c1_id, TrimEdge::Out, -TICKS_PER_SECOND, true)),
            )
            .unwrap_err();
        assert_eq!(err, CoreError::TrimOverlap { clip_id: v2_down_id });

        // 5. InvalidTrimDelta when downstream clip would shift negative
        let v2_early_down = Clip::new_media("V2_Early", "e.mp4", 4 * TICKS_PER_SECOND, TICKS_PER_SECOND);
        // Put c1 at [0, 4s), so 4s >= old_end(4s); delta = -5s is InvalidDuration on c1,
        // so test with a clip on V2 at 4.5s and c1 Out delta = -3.9s (Wait: 4.5 - 3.9 = 0.6 >= 0).
        // Make c1 duration = 6s, downstream at 6s, wait: negative start happens when clip on V2 starts at 6s? No, 6s - delta where delta < 6s can't make 6s negative!
        //Wait: what if c1 is [5s, 7s], old_end = 7s? Still downstream >= 7s and delta > -2s so >= 5s.
        // Negative timeline_start on In trim with delta > old_dur is InvalidDuration; negative shift happens if clip starts at 0 and? Actually if c1 starts at 0, old_end = dur, downstream >= dur, max negative shift is > -dur, so new_start > 0!
        // Let's also check overflow / extreme delta for InvalidTrimDelta:
        drop(v2_early_down);
        let err = history
            .execute(
                &mut project,
                Box::new(RippleTrimCommand::new(c1_id, TrimEdge::Out, i64::MAX, false)),
            )
            .unwrap_err();
        assert_eq!(err, CoreError::InvalidTrimDelta(i64::MAX));
    }

    #[test]
    fn roll_slip_slide_and_error_cases() {
        let mut project = Project::new("Trim Suite");
        let mut history = UndoStack::default();
        let v1 = project.active_sequence().tracks[0].id;
        let v2 = project.active_sequence().tracks[1].id;

        let c1 = Clip::new_media("C1", "a.mp4", 0, 3 * TICKS_PER_SECOND);
        let mut c2 = Clip::new_media("C2", "b.mp4", 3 * TICKS_PER_SECOND, 4 * TICKS_PER_SECOND);
        if let ClipKind::Media(ref mut m) = c2.kind {
            m.source_in = 2 * TICKS_PER_SECOND;
        }
        let mut c3 = Clip::new_media("C3", "c.mp4", 7 * TICKS_PER_SECOND, 3 * TICKS_PER_SECOND);
        if let ClipKind::Media(ref mut m) = c3.kind {
            m.source_in = 2 * TICKS_PER_SECOND;
        }
        let (c1_id, c2_id, c3_id) = (c1.id, c2.id, c3.id);

        history.execute(&mut project, Box::new(AddClipCommand::new(v1, c1))).unwrap();
        history.execute(&mut project, Box::new(AddClipCommand::new(v1, c2))).unwrap();
        history.execute(&mut project, Box::new(AddClipCommand::new(v1, c3))).unwrap();

        // RollEdit between c1 and c2 by +1s
        history
            .execute(&mut project, Box::new(RollEditCommand::new(c1_id, c2_id, TICKS_PER_SECOND)))
            .unwrap();
        assert_eq!(project.active_sequence().clip(c1_id).unwrap().duration, 4 * TICKS_PER_SECOND);
        assert_eq!(
            project.active_sequence().clip(c2_id).unwrap().timeline_start,
            4 * TICKS_PER_SECOND
        );
        assert_eq!(project.active_sequence().clip(c2_id).unwrap().duration, 3 * TICKS_PER_SECOND);
        match &project.active_sequence().clip(c2_id).unwrap().kind {
            ClipKind::Media(m) => assert_eq!(m.source_in, 3 * TICKS_PER_SECOND),
            _ => panic!("expected media"),
        }

        // Undo & Redo RollEdit
        assert!(history.undo(&mut project).unwrap());
        assert_eq!(project.active_sequence().clip(c1_id).unwrap().duration, 3 * TICKS_PER_SECOND);
        assert!(history.redo(&mut project).unwrap());
        assert_eq!(project.active_sequence().clip(c1_id).unwrap().duration, 4 * TICKS_PER_SECOND);

        // RollEdit error: non-adjacent clips (c1 and c3)
        let err = history
            .execute(&mut project, Box::new(RollEditCommand::new(c1_id, c3_id, TICKS_PER_SECOND)))
            .unwrap_err();
        assert_eq!(err, CoreError::AdjacentClipNotFound(c1_id));

        // RollEdit error: InsufficientMediaHandle on c2 when rolling -4s (right.source_in=3s -> -1s? wait left.dur=4s, -3.5s -> right.source_in=-0.5s)
        let err = history
            .execute(
                &mut project,
                Box::new(RollEditCommand::new(c1_id, c2_id, -ticks_from_seconds(3.5))),
            )
            .unwrap_err();
        assert_eq!(err, CoreError::InsufficientMediaHandle(c2_id));

        // SlipEdit on c2 by -1s
        history
            .execute(&mut project, Box::new(SlipEditCommand::new(c2_id, -TICKS_PER_SECOND)))
            .unwrap();
        match &project.active_sequence().clip(c2_id).unwrap().kind {
            ClipKind::Media(m) => assert_eq!(m.source_in, 2 * TICKS_PER_SECOND),
            _ => panic!("expected media"),
        }
        assert_eq!(
            project.active_sequence().clip(c2_id).unwrap().timeline_start,
            4 * TICKS_PER_SECOND
        );
        assert_eq!(project.active_sequence().clip(c2_id).unwrap().duration, 3 * TICKS_PER_SECOND);

        // Undo & Redo SlipEdit
        assert!(history.undo(&mut project).unwrap());
        match &project.active_sequence().clip(c2_id).unwrap().kind {
            ClipKind::Media(m) => assert_eq!(m.source_in, 3 * TICKS_PER_SECOND),
            _ => panic!("expected media"),
        }
        assert!(history.redo(&mut project).unwrap());

        // SlipEdit error: InsufficientMediaHandle
        let err = history
            .execute(&mut project, Box::new(SlipEditCommand::new(c2_id, -3 * TICKS_PER_SECOND)))
            .unwrap_err();
        assert_eq!(err, CoreError::InsufficientMediaHandle(c2_id));

        // SlideEdit on c2 by +1s (c1 [0,4)->[0,5), c2 [4,7)->[5,8), c3 [7,10)->[8,10), c3.source_in 2s->3s)
        history
            .execute(&mut project, Box::new(SlideEditCommand::new(c2_id, TICKS_PER_SECOND)))
            .unwrap();
        assert_eq!(project.active_sequence().clip(c1_id).unwrap().duration, 5 * TICKS_PER_SECOND);
        assert_eq!(
            project.active_sequence().clip(c2_id).unwrap().timeline_start,
            5 * TICKS_PER_SECOND
        );
        assert_eq!(project.active_sequence().clip(c2_id).unwrap().duration, 3 * TICKS_PER_SECOND);
        assert_eq!(
            project.active_sequence().clip(c3_id).unwrap().timeline_start,
            8 * TICKS_PER_SECOND
        );
        assert_eq!(project.active_sequence().clip(c3_id).unwrap().duration, 2 * TICKS_PER_SECOND);
        match &project.active_sequence().clip(c3_id).unwrap().kind {
            ClipKind::Media(m) => assert_eq!(m.source_in, 3 * TICKS_PER_SECOND),
            _ => panic!("expected media"),
        }
        // Total 3-clip span remains 0..10s
        assert_eq!(project.active_sequence().clip(c3_id).unwrap().timeline_end(), 10 * TICKS_PER_SECOND);

        // Undo & Redo SlideEdit
        assert!(history.undo(&mut project).unwrap());
        assert_eq!(
            project.active_sequence().clip(c2_id).unwrap().timeline_start,
            4 * TICKS_PER_SECOND
        );
        assert!(history.redo(&mut project).unwrap());
        assert_eq!(
            project.active_sequence().clip(c2_id).unwrap().timeline_start,
            5 * TICKS_PER_SECOND
        );

        // SlideEdit error: InvalidTrimDelta (negative clip.timeline_start)
        let err = history
            .execute(&mut project, Box::new(SlideEditCommand::new(c2_id, -6 * TICKS_PER_SECOND)))
            .unwrap_err();
        assert_eq!(err, CoreError::InvalidTrimDelta(-6 * TICKS_PER_SECOND));

        // SlideEdit error: AdjacentClipNotFound when missing prev (c1 has no prev)
        let err = history
            .execute(&mut project, Box::new(SlideEditCommand::new(c1_id, TICKS_PER_SECOND)))
            .unwrap_err();
        assert_eq!(err, CoreError::AdjacentClipNotFound(c1_id));

        // Placeholder rejection on all 4 commands + Title rejection on SlipEdit
        let ph = Clip::new_placeholder("PH", 0, 2 * TICKS_PER_SECOND, Uuid::new_v4(), make_test_ai_meta());
        let ph_id = ph.id;
        let adj_media = Clip::new_media("Adj", "x.mp4", 2 * TICKS_PER_SECOND, 2 * TICKS_PER_SECOND);
        let adj_id = adj_media.id;
        let ph_after = Clip::new_placeholder("PH2", 4 * TICKS_PER_SECOND, 2 * TICKS_PER_SECOND, Uuid::new_v4(), make_test_ai_meta());
        let ph_after_id = ph_after.id;
        let title_clip = Clip {
            id: Uuid::new_v4(),
            name: "Title".into(),
            timeline_start: 10 * TICKS_PER_SECOND,
            duration: 2 * TICKS_PER_SECOND,
            kind: ClipKind::Title(TitleClipData {
                text: "Hello".into(),
                font_size: 32.0,
            }),
            transform: Transform2D::default(),
            audio_fade_in_ticks: 0,
            audio_fade_out_ticks: 0,
            speed: ClipSpeedParams::default(),
            effects: Vec::new(),
            transition_in: None,
            transition_out: None,
            link_group_id: None,
            audio_offset_ticks: 0,
            speed_ramp: Default::default(),
            frame_blend: Default::default(),
            title_style: Default::default(),
            stabilization: Default::default(),
            auto_reframe: Default::default(),
            preserve_pitch: false,
        };
        let title_id = title_clip.id;

        history.execute(&mut project, Box::new(AddClipCommand::new(v2, ph))).unwrap();
        history.execute(&mut project, Box::new(AddClipCommand::new(v2, adj_media))).unwrap();
        history.execute(&mut project, Box::new(AddClipCommand::new(v2, ph_after))).unwrap();
        history.execute(&mut project, Box::new(AddClipCommand::new(v2, title_clip))).unwrap();

        assert_eq!(
            history
                .execute(
                    &mut project,
                    Box::new(RippleTrimCommand::new(ph_id, TrimEdge::Out, TICKS_PER_SECOND, false))
                )
                .unwrap_err(),
            CoreError::UntrimmableClip(ph_id)
        );
        assert_eq!(
            history
                .execute(&mut project, Box::new(RollEditCommand::new(ph_id, adj_id, TICKS_PER_SECOND)))
                .unwrap_err(),
            CoreError::UntrimmableClip(ph_id)
        );
        assert_eq!(
            history
                .execute(&mut project, Box::new(SlipEditCommand::new(ph_id, TICKS_PER_SECOND)))
                .unwrap_err(),
            CoreError::UntrimmableClip(ph_id)
        );
        assert_eq!(
            history
                .execute(&mut project, Box::new(SlipEditCommand::new(title_id, TICKS_PER_SECOND)))
                .unwrap_err(),
            CoreError::UntrimmableClip(title_id)
        );
        // SlideEdit rejects placeholder neighbor
        assert_eq!(
            history
                .execute(&mut project, Box::new(SlideEditCommand::new(adj_id, TICKS_PER_SECOND)))
                .unwrap_err(),
            CoreError::UntrimmableClip(ph_id)
        );
        assert_eq!(
            history
                .execute(&mut project, Box::new(SlideEditCommand::new(ph_after_id, TICKS_PER_SECOND)))
                .unwrap_err(),
            CoreError::UntrimmableClip(ph_after_id)
        );
    }

    #[test]
    fn phase3_subtitles_srt_ass_and_undoable_hsl_mask_mixer() {
        let mut project = Project::new("Phase 3 Session");
        let mut history = UndoStack::default();
        let v1 = project.active_sequence().tracks[0].id;
        let a1 = project.active_sequence().tracks[2].id;

        let clip = Clip::new_media("Interview", "synthetic://bars", 0, 6 * TICKS_PER_SECOND);
        let clip_id = clip.id;
        history
            .execute(&mut project, Box::new(AddClipCommand::new(v1, clip)))
            .unwrap();

        // HSL Secondary + Undo
        let hsl = HslSecondaryParams {
            enabled: true,
            hue_center_deg: 25.0,
            hue_shift_deg: -15.0,
            ..Default::default()
        };
        history
            .execute(&mut project, Box::new(SetHslSecondaryCommand::new(clip_id, hsl)))
            .unwrap();
        assert!(project.active_sequence().clip(clip_id).unwrap().transform.hsl_secondary.enabled);
        history.undo(&mut project).unwrap();
        assert!(!project.active_sequence().clip(clip_id).unwrap().transform.hsl_secondary.enabled);

        // Bezier Mask with tracking offset keyframes + Undo
        let mut mask = BezierMaskData {
            enabled: true,
            feather_px: 6.0,
            invert: false,
            ..Default::default()
        };
        mask.offset_x_keyframes.insert(Keyframe {
            time: 0,
            value: 0.0,
            interpolation: InterpolationMode::Linear,
        });
        mask.offset_x_keyframes.insert(Keyframe {
            time: 2 * TICKS_PER_SECOND,
            value: 0.2,
            interpolation: InterpolationMode::Linear,
        });
        let moved = mask.evaluated_vertices(TICKS_PER_SECOND);
        assert!((moved[0].anchor[0] - 0.6).abs() < 1e-4);
        history
            .execute(&mut project, Box::new(SetBezierMaskCommand::new(clip_id, mask)))
            .unwrap();
        assert!(project.active_sequence().clip(clip_id).unwrap().transform.bezier_mask.enabled);

        // Audio Track Mixer + Undo
        let mixer = AudioTrackMixerState {
            gain_db: -3.5,
            pan: 0.25,
            solo: true,
            eq_low_db: 2.0,
            comp_ratio: 3.0,
            denoise_strength: 0.5,
            ..Default::default()
        };
        history
            .execute(&mut project, Box::new(SetTrackAudioMixerCommand::new(a1, mixer)))
            .unwrap();
        assert!(project.active_sequence().track(a1).unwrap().mixer.solo);
        history.undo(&mut project).unwrap();
        assert!(!project.active_sequence().track(a1).unwrap().mixer.solo);

        // Subtitles SRT round-trip & ASS export
        let cues = vec![
            SubtitleCue::new(ticks_from_seconds(0.5), ticks_from_seconds(2.25), "Hello EditorHub"),
            SubtitleCue::new(ticks_from_seconds(3.0), ticks_from_seconds(4.75), "Offline Whisper Captions"),
        ];
        history
            .execute(&mut project, Box::new(ReplaceSubtitlesCommand::new(cues)))
            .unwrap();
        assert_eq!(
            project.active_sequence().subtitles.cue_at(ticks_from_seconds(1.0)).map(|c| c.text.as_str()),
            Some("Hello EditorHub")
        );

        let srt = project.active_sequence().subtitles.export_srt();
        assert!(srt.contains("00:00:00,500 --> 00:00:02,250"));
        let reparsed = SubtitleTrack::parse_srt(&srt);
        assert_eq!(reparsed.cues.len(), 2);
        assert_eq!(reparsed.cues[1].text, "Offline Whisper Captions");

        let ass = project.active_sequence().subtitles.export_ass(1920, 1080);
        assert!(ass.contains("[V4+ Styles]") && ass.contains("Dialogue: 0,0:00:00.50,0:00:02.25"));
    }

    #[test]
    fn phase4_proxy_smart_matte_and_vst3_slots_with_undo_redo() {
        let mut project = Project::new("Phase 4 Project");
        let mut history = UndoStack::default();
        let v1 = project.active_sequence().tracks[0].id;
        let a1 = project.active_sequence().tracks[2].id;

        let clip = Clip::new_media("4K A-Cam", "synthetic://bars?w=3840&h=2160", 0, 5 * TICKS_PER_SECOND);
        let clip_id = clip.id;
        history.execute(&mut project, Box::new(AddClipCommand::new(v1, clip))).unwrap();

        // Proxy attachment + Undo/Redo
        let proxy = ProxyMediaState {
            enabled: true,
            resolution: ProxyResolution::Quarter,
            proxy_path: Some("synthetic://bars?w=960&h=540".into()),
        };
        history
            .execute(&mut project, Box::new(SetProxyMediaCommand::new(clip_id, proxy.clone())))
            .unwrap();
        match &project.active_sequence().clip(clip_id).unwrap().kind {
            ClipKind::Media(m) => assert_eq!(m.proxy, proxy),
            _ => panic!("expected Media"),
        }
        history.undo(&mut project).unwrap();
        match &project.active_sequence().clip(clip_id).unwrap().kind {
            ClipKind::Media(m) => assert!(!m.proxy.enabled),
            _ => panic!("expected Media"),
        }

        // Smart Matte + Undo
        let matte = SmartMatteParams {
            enabled: true,
            threshold: 0.30,
            ..Default::default()
        };
        history
            .execute(&mut project, Box::new(SetSmartMatteCommand::new(clip_id, matte)))
            .unwrap();
        assert!(project.active_sequence().clip(clip_id).unwrap().transform.smart_matte.enabled);

        // VST3 Slot + Undo
        let slot = Vst3PluginSlot::new("builtin://stereo-widener", "Stereo Widener");
        history.execute(&mut project, Box::new(AddVst3SlotCommand::new(a1, slot))).unwrap();
        assert_eq!(project.active_sequence().track(a1).unwrap().vst3_slots.len(), 1);
        history.undo(&mut project).unwrap();
        assert!(project.active_sequence().track(a1).unwrap().vst3_slots.is_empty());
    }

    #[test]
    fn phase5_midi_notes_quantize_import_and_undo_redo() {
        let mut project = Project::new("MIDI Studio");
        let mut history = UndoStack::default();

        let midi_track_id = project
            .active_sequence()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Midi)
            .expect("default M1 MIDI track")
            .id;

        let initial_clip = MidiClipData {
            notes: vec![MidiNote::new(18, 480, 60, 100, 0)],
            ..Default::default()
        };
        let import_cmd = ImportMidiFileCommand::new(
            midi_track_id,
            "Synth Arp",
            0,
            ticks_from_seconds(4.0),
            initial_clip,
            vec![TempoChange {
                tick: 0,
                bpm: 128.0,
                numerator: 4,
                denominator: 4,
            }],
        );
        let clip_id = import_cmd.clip_id();
        history.execute(&mut project, Box::new(import_cmd)).unwrap();
        assert!((project.active_sequence().tempo_map.primary_bpm() - 128.0).abs() < 1e-6);

        // Add note + edit + quantize + delete with full Undo/Redo
        let add_note = AddMidiNoteCommand::new(clip_id, MidiNote::new(492, 480, 67, 110, 0));
        let note_id = add_note.note_id();
        history.execute(&mut project, Box::new(add_note)).unwrap();

        history
            .execute(
                &mut project,
                Box::new(MoveResizeMidiNoteCommand::new(clip_id, note_id, 495, 720, 69, 115)),
            )
            .unwrap();
        history
            .execute(
                &mut project,
                Box::new(QuantizeMidiClipCommand::new(clip_id, MidiQuantizeGrid::Sixteenth, 1.0)),
            )
            .unwrap();

        let ClipKind::Midi(ref midi_data) = project.active_sequence().clip(clip_id).unwrap().kind else {
            panic!("expected MIDI clip");
        };
        assert_eq!(midi_data.notes.len(), 2);
        assert_eq!(midi_data.notes[0].start_tick, 0);
        assert_eq!(midi_data.notes[1].start_tick, 480);
        assert_eq!(midi_data.notes[1].pitch, 69);

        history.execute(&mut project, Box::new(DeleteMidiNoteCommand::new(clip_id, note_id))).unwrap();
        let ClipKind::Midi(ref midi_after_del) = project.active_sequence().clip(clip_id).unwrap().kind else {
            panic!("expected MIDI clip");
        };
        assert_eq!(midi_after_del.notes.len(), 1);

        history.undo(&mut project).unwrap();
        let ClipKind::Midi(ref midi_restored) = project.active_sequence().clip(clip_id).unwrap().kind else {
            panic!("expected MIDI clip");
        };
        assert_eq!(midi_restored.notes.len(), 2);

        // JSON serialization round-trip
        let json = project.to_json_pretty().unwrap();
        let reparsed = Project::from_json(&json).unwrap();
        assert_eq!(reparsed.active_sequence().tempo_map.primary_bpm(), 128.0);
    }

    #[test]
    fn home_hub_file_drop_routing_and_recent_projects_persistence() {
        assert_eq!(route_file_extension("mp4"), Some(FileDropRoute::Workspace(WorkspaceMode::Video)));
        assert_eq!(route_file_extension(".MKV"), Some(FileDropRoute::Workspace(WorkspaceMode::Video)));
        assert_eq!(route_file_extension("wav"), Some(FileDropRoute::Workspace(WorkspaceMode::Audio)));
        assert_eq!(route_file_extension("mid"), Some(FileDropRoute::Workspace(WorkspaceMode::Audio)));
        assert_eq!(route_file_extension("psd"), Some(FileDropRoute::Workspace(WorkspaceMode::Picture)));
        assert_eq!(route_file_extension("PNG"), Some(FileDropRoute::Workspace(WorkspaceMode::Picture)));
        assert_eq!(route_file_extension("proj"), Some(FileDropRoute::Project));
        assert_eq!(route_file_extension("txt"), None);

        let mut list = RecentProjectsList::default();
        list.upsert(RecentProjectEntry {
            name: "First".into(),
            path: "C:/proj/a.proj".into(),
            workspace: WorkspaceMode::Video,
            modified_label: "2026-12-05 20:00".into(),
        });
        list.upsert(RecentProjectEntry {
            name: "Audio Mix".into(),
            path: "C:/proj/b.proj".into(),
            workspace: WorkspaceMode::Audio,
            modified_label: "2026-12-05 20:10".into(),
        });
        list.upsert(RecentProjectEntry {
            name: "First Updated".into(),
            path: "C:/proj/a.proj".into(),
            workspace: WorkspaceMode::Picture,
            modified_label: "2026-12-05 20:15".into(),
        });
        assert_eq!(list.entries.len(), 2);
        assert_eq!(list.entries[0].name, "First Updated");
        assert_eq!(list.entries[0].workspace, WorkspaceMode::Picture);

        let json = list.to_json_pretty().unwrap();
        let mut loaded = RecentProjectsList::from_json(&json).unwrap();
        assert_eq!(loaded, list);
        loaded.remove_path("C:/proj/a.proj");
        assert_eq!(loaded.entries.len(), 1);
    }

    #[test]
    fn s05_midi_cc_upsert_delete_undo_redo() {
        let mut project = Project::new("CC Test");
        let mut undo = UndoStack::new(64);
        let track_id = project.active_sequence().tracks.iter().find(|t| t.kind == TrackKind::Midi).unwrap().id;
        let clip = Clip::new_midi("Synth", 0, TICKS_PER_SECOND * 4, MidiClipData::default());
        let clip_id = clip.id;
        undo.execute(&mut project, Box::new(AddClipCommand::new(track_id, clip))).unwrap();

        undo.execute(
            &mut project,
            Box::new(UpsertMidiCcEventCommand::new(
                clip_id,
                MidiCcEvent { tick: 480, controller: 1, value: 96, channel: 0 },
            )),
        )
        .unwrap();
        undo.execute(
            &mut project,
            Box::new(UpsertMidiCcEventCommand::new(
                clip_id,
                MidiCcEvent { tick: 500, controller: 1, value: 112, channel: 0 },
            )),
        )
        .unwrap();
        let ClipKind::Midi(ref midi) = project.active_sequence().clip(clip_id).unwrap().kind else {
            panic!("expected midi");
        };
        assert_eq!(midi.cc_events.len(), 1);
        assert_eq!(midi.cc_events[0].value, 112);

        undo.execute(&mut project, Box::new(DeleteMidiCcEventCommand::new(clip_id, 1, 510))).unwrap();
        let ClipKind::Midi(ref midi) = project.active_sequence().clip(clip_id).unwrap().kind else {
            panic!("expected midi");
        };
        assert!(midi.cc_events.is_empty());

        undo.undo(&mut project).unwrap();
        let ClipKind::Midi(ref midi) = project.active_sequence().clip(clip_id).unwrap().kind else {
            panic!("expected midi");
        };
        assert_eq!(midi.cc_events.len(), 1);
        assert_eq!(midi.cc_events[0].value, 112);
    }

    #[test]
    fn s_smart_rough_cut_batch_ripple_beat_sync_and_undo_redo() {
        let mut project = Project::new("Smart Rough Cut");
        let v_track = project.active_sequence().tracks[0].id;
        let mut undo = UndoStack::default();

        let clip = Clip::new_media("Interview", "interview.mp4", 0, 10 * TICKS_PER_SECOND);
        undo.execute(
            &mut project,
            Box::new(AddClipCommand::new(v_track, clip)),
        )
        .unwrap();

        // 1. BatchRippleDeleteRangesCommand removes [2s, 4s) and [6s, 7s) -> 3s removed -> 7s remaining
        let xf = ticks_from_seconds(0.015);
        undo.execute(
            &mut project,
            Box::new(BatchRippleDeleteRangesCommand::new(
                vec![
                    (2 * TICKS_PER_SECOND, 4 * TICKS_PER_SECOND),
                    (6 * TICKS_PER_SECOND, 7 * TICKS_PER_SECOND),
                ],
                xf,
            )),
        )
        .unwrap();

        let total_dur: TimeTicks = project.active_sequence().tracks[0]
            .clips
            .iter()
            .map(|c| c.duration)
            .sum();
        assert_eq!(total_dur, 7 * TICKS_PER_SECOND);
        assert_eq!(project.active_sequence().tracks[0].clips.len(), 3);
        assert_eq!(project.active_sequence().tracks[0].clips[0].audio_fade_out_ticks, xf);

        undo.undo(&mut project).unwrap();
        assert_eq!(project.active_sequence().tracks[0].clips.len(), 1);
        assert_eq!(
            project.active_sequence().tracks[0].clips[0].duration,
            10 * TICKS_PER_SECOND
        );

        // 2. AutoBeatSyncAssembleCommand lays out clips on every beat
        let beats = vec![
            (0, true),
            (TICKS_PER_SECOND / 2, false),
            (TICKS_PER_SECOND, false),
            (3 * TICKS_PER_SECOND / 2, false),
            (2 * TICKS_PER_SECOND, true),
        ];
        undo.execute(
            &mut project,
            Box::new(AutoBeatSyncAssembleCommand::new(
                v_track,
                beats,
                BeatSyncInterval::Every1Beat,
                vec![
                    ("ShotA".into(), "a.mp4".into(), 5 * TICKS_PER_SECOND),
                    ("ShotB".into(), "b.mp4".into(), 5 * TICKS_PER_SECOND),
                ],
            )),
        )
        .unwrap();
        assert_eq!(project.active_sequence().tracks[0].clips.len(), 4);
        undo.undo(&mut project).unwrap();
        assert_eq!(project.active_sequence().tracks[0].clips.len(), 1);
    }

    #[test]
    fn wave7_tracks_composite_fx_keyframes_and_model_control_zero_secret() {
        let mut project = Project::new("Wave7 Core");
        let mut undo = UndoStack::default();

        // 1. Track CRUD + Reorder + Undo/Redo
        let ins = InsertTrackAtCommand::new(0, "Adj 1", TrackKind::Adjustment);
        let adj_id = ins.created_id;
        undo.execute(&mut project, Box::new(ins)).unwrap();
        assert_eq!(project.active_sequence().tracks[0].kind, TrackKind::Adjustment);
        undo.execute(&mut project, Box::new(RenameTrackCommand::new(adj_id, "Master Grade"))).unwrap();
        assert_eq!(project.active_sequence().tracks[0].name, "Master Grade");
        undo.undo(&mut project).unwrap();
        assert_eq!(project.active_sequence().tracks[0].name, "Adj 1");

        // 2. CompositeCommand atomic 1-step Undo
        let v_track = project.active_sequence().tracks[1].id;
        let clip = Clip::new_media("Hero", "hero.mp4", 0, 4 * TICKS_PER_SECOND);
        let cid = clip.id;
        undo.execute(&mut project, Box::new(AddClipCommand::new(v_track, clip))).unwrap();

        let fx1 = EffectInstance::new(BuiltinEffectKind::Vignette, "Vignette");
        let fx2 = EffectInstance::new(BuiltinEffectKind::GaussianBlur, "Blur");
        let comp = CompositeCommand::new(
            "AI: Add FX & Keyframe",
            vec![
                Box::new(AddClipEffectCommand::new(cid, fx1)),
                Box::new(AddClipEffectCommand::new(cid, fx2)),
                Box::new(UpsertClipKeyframeCommand::new(cid, "opacity", 0, 0.2, InterpolationMode::Linear)),
                Box::new(UpsertClipKeyframeCommand::new(cid, "opacity", 2 * TICKS_PER_SECOND, 1.0, InterpolationMode::Bezier { in_tangent: (0.42, 0.0), out_tangent: (0.58, 1.0) })),
            ],
        );
        undo.execute(&mut project, Box::new(comp)).unwrap();
        assert_eq!(project.active_sequence().clip(cid).unwrap().effects.len(), 2);
        let mid_op = project.active_sequence().clip(cid).unwrap().transform.opacity_keyframes.evaluate(TICKS_PER_SECOND, 1.0);
        assert!((mid_op - 0.6).abs() < 0.05);

        // Single Ctrl+Z rolls back all 4 inner commands!
        undo.undo(&mut project).unwrap();
        assert!(project.active_sequence().clip(cid).unwrap().effects.is_empty());
        assert!(project.active_sequence().clip(cid).unwrap().transform.opacity_keyframes.keyframes.is_empty());

        // 3. ModelControlSettings zero-secret serialization
        let mc = ModelControlSettings::default();
        let json = serde_json::to_string(&mc).unwrap().to_ascii_lowercase();
        assert!(!json.contains("sk-"));
        assert!(!json.contains("api_key"));
    }
}
