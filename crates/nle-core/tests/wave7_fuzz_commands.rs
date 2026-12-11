//! CURSOR_06: 500-step track / FX / keyframe undo-redo invariant.

use nle_core::{
    AddClipCommand, AddClipEffectCommand, BuiltinEffectKind, Clip, EffectInstance, InsertTrackAtCommand,
    InterpolationMode, Project, RemoveClipKeyframeCommand, ReorderClipEffectCommand, ReorderTrackCommand,
    ToggleClipEffectBypassCommand, TrackKind, UndoStack, UpsertClipKeyframeCommand, TICKS_PER_SECOND,
};

#[test]
fn five_hundred_track_fx_keyframe_steps_round_trip_undo_redo() {
    let mut project = Project::new("wave7-fuzz");
    let initial = project.clone();
    let mut history = UndoStack::new(500);
    let mut rng = 0xC0FFEE_u32;
    let mut inserted: Vec<nle_core::TrackId> = Vec::new();
    let mut clips: Vec<nle_core::ClipId> = Vec::new();
    let mut effects: Vec<(nle_core::ClipId, nle_core::ClipId)> = Vec::new();
    let mut keyframes: Vec<(nle_core::ClipId, i64)> = Vec::new();
    let params = ["opacity", "pos_x", "scale_x", "rotation_deg"];

    let mut next_u32 = || {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        rng
    };

    for step in 0..500 {
        let op = step % 8;
        let before = project.clone();
        let result = match op {
            0 | 2 => {
                if op == 2 {
                    if let Some(pos) = inserted.iter().position(|id| {
                        project
                            .active_sequence()
                            .tracks
                            .iter()
                            .find(|t| t.id == *id)
                            .is_some_and(|t| t.clips.is_empty())
                    }) {
                        let id = inserted[pos];
                        let outcome = history.execute(
                            &mut project,
                            Box::new(nle_core::DeleteTrackCommand::new(id, false)),
                        );
                        if outcome.is_ok() {
                            inserted.remove(pos);
                        }
                        outcome
                    } else {
                        let cmd = InsertTrackAtCommand::new(
                            (next_u32() as usize) % (project.active_sequence().tracks.len() + 1),
                            format!("T{step}"),
                            TrackKind::Video,
                        );
                        let id = cmd.created_id;
                        let outcome = history.execute(&mut project, Box::new(cmd));
                        if outcome.is_ok() {
                            inserted.push(id);
                        }
                        outcome
                    }
                } else {
                    let cmd = InsertTrackAtCommand::new(
                        (next_u32() as usize) % (project.active_sequence().tracks.len() + 1),
                        format!("T{step}"),
                        if step % 16 == 0 { TrackKind::Audio } else { TrackKind::Video },
                    );
                    let id = cmd.created_id;
                    let outcome = history.execute(&mut project, Box::new(cmd));
                    if outcome.is_ok() {
                        inserted.push(id);
                    }
                    outcome
                }
            }
            1 => {
                let len = project.active_sequence().tracks.len();
                let from = (next_u32() as usize) % len;
                let to = (next_u32() as usize) % len;
                history.execute(&mut project, Box::new(ReorderTrackCommand::new(from, to)))
            }
            3 => {
                let videos: Vec<_> = project
                    .active_sequence()
                    .tracks
                    .iter()
                    .filter(|t| t.kind == TrackKind::Video)
                    .map(|t| t.id)
                    .collect();
                let track = videos[(next_u32() as usize) % videos.len()];
                let clip = Clip::new_media(
                    format!("clip-{step}"),
                    "synthetic://bars",
                    (step as i64) * TICKS_PER_SECOND,
                    TICKS_PER_SECOND,
                );
                let id = clip.id;
                let outcome = history.execute(&mut project, Box::new(AddClipCommand::new(track, clip)));
                if outcome.is_ok() {
                    clips.push(id);
                }
                outcome
            }
            4 | 5 | 6 => {
                if clips.is_empty() {
                    let track = project.active_sequence().tracks[0].id;
                    let clip = Clip::new_media("seed", "synthetic://bars", 0, TICKS_PER_SECOND);
                    let id = clip.id;
                    let outcome = history.execute(&mut project, Box::new(AddClipCommand::new(track, clip)));
                    if outcome.is_ok() {
                        clips.push(id);
                    }
                    outcome
                } else {
                    let clip_id = clips[(next_u32() as usize) % clips.len()];
                    if op == 4 || effects.iter().filter(|(c, _)| *c == clip_id).count() < 2 && op == 5 {
                        let kind = if step % 2 == 0 {
                            BuiltinEffectKind::Vignette
                        } else {
                            BuiltinEffectKind::GaussianBlur
                        };
                        let fx = EffectInstance::new(kind, format!("fx-{step}"));
                        let eid = fx.id;
                        let outcome =
                            history.execute(&mut project, Box::new(AddClipEffectCommand::new(clip_id, fx)));
                        if outcome.is_ok() {
                            effects.push((clip_id, eid));
                        }
                        outcome
                    } else if op == 6 {
                        let eid = effects.iter().find(|(c, _)| *c == clip_id).map(|(_, e)| *e);
                        if let Some(eid) = eid {
                            history.execute(
                                &mut project,
                                Box::new(ToggleClipEffectBypassCommand::new(clip_id, eid)),
                            )
                        } else {
                            let fx = EffectInstance::new(BuiltinEffectKind::GlowBloom, format!("fx-{step}"));
                            let eid = fx.id;
                            let outcome = history.execute(
                                &mut project,
                                Box::new(AddClipEffectCommand::new(clip_id, fx)),
                            );
                            if outcome.is_ok() {
                                effects.push((clip_id, eid));
                            }
                            outcome
                        }
                    } else {
                        let owned: Vec<_> = effects.iter().filter(|(c, _)| *c == clip_id).copied().collect();
                        history.execute(
                            &mut project,
                            Box::new(ReorderClipEffectCommand::new(clip_id, 0, owned.len() - 1)),
                        )
                    }
                }
            }
            _ => {
                if clips.is_empty() {
                    let track = project.active_sequence().tracks[0].id;
                    let clip = Clip::new_media("kf-seed", "synthetic://bars", 0, TICKS_PER_SECOND);
                    let id = clip.id;
                    let outcome = history.execute(&mut project, Box::new(AddClipCommand::new(track, clip)));
                    if outcome.is_ok() {
                        clips.push(id);
                    }
                    outcome
                } else {
                    let clip_id = clips[(next_u32() as usize) % clips.len()];
                    if step % 2 == 0 && !keyframes.is_empty() {
                        let (cid, tick) = keyframes.pop().unwrap();
                        history.execute(
                            &mut project,
                            Box::new(RemoveClipKeyframeCommand::new(cid, params[step % params.len()], tick)),
                        )
                    } else {
                        let tick = (step as i64) * 10;
                        let outcome = history.execute(
                            &mut project,
                            Box::new(UpsertClipKeyframeCommand::new(
                                clip_id,
                                params[step % params.len()],
                                tick,
                                (step % 100) as f32 / 100.0,
                                if step % 3 == 0 {
                                    InterpolationMode::Hold
                                } else {
                                    InterpolationMode::Linear
                                },
                            )),
                        );
                        if outcome.is_ok() {
                            keyframes.push((clip_id, tick));
                        }
                        outcome
                    }
                }
            }
        };
        match result {
            Ok(()) => {}
            Err(_) => {
                assert_eq!(project, before, "failed command mutated the project at step {step}");
            }
        }
    }

    assert_eq!(history.len(), 500, "every fuzz step must land on the undo stack");
    assert!(inserted.len() + clips.len() > 10);
    assert!(!effects.is_empty());
    assert!(history.can_undo());

    let final_state = project.clone();
    for _ in 0..500 {
        assert!(history.undo(&mut project).expect("undo"));
    }
    assert_eq!(project, initial);
    assert!(!history.can_undo());
    for _ in 0..500 {
        assert!(history.redo(&mut project).expect("redo"));
    }
    assert_eq!(project, final_state);

    assert!(history.undo(&mut project).expect("branch"));
    history
        .execute(
            &mut project,
            Box::new(InsertTrackAtCommand::new(0, "branch", TrackKind::Adjustment)),
        )
        .expect("branch insert");
    assert!(!history.redo(&mut project).expect("redo cleared"));
}
