use nle_core::{
    AddClipEffectCommand, BuiltinEffectKind, Clip, EffectInstance, InsertTrackAtCommand,
    InterpolationMode, Project, RemoveClipKeyframeCommand, ReorderTrackCommand, SetTrackStateCommand,
    TrackKind, TrackStatePatch, UndoStack, UpsertClipKeyframeCommand, TICKS_PER_SECOND,
};

#[test]
fn wave7_500_step_randomized_undo_redo_invariants() {
    let mut project = Project::new("Wave7 Fuzz");
    let mut history = UndoStack::new(1000);
    let clip = Clip::new_media("Base", "synthetic://bars", 0, 4 * TICKS_PER_SECOND);
    let cid = clip.id;
    project.active_sequence_mut().tracks[0].clips.push(clip);

    let init_tracks = project.active_sequence().tracks.len();
    let mut seed: u64 = 0x5EED_CAFE_BABE_1234;
    let mut next_u32 = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 32) as u32
    };

    let mut executed = 0usize;
    for step in 0..500 {
        let op = next_u32() % 6;
        let res = match op {
            0 => {
                let idx = (next_u32() as usize) % (project.active_sequence().tracks.len() + 1);
                history.execute(
                    &mut project,
                    Box::new(InsertTrackAtCommand::new(idx, format!("T{step}"), TrackKind::Video)),
                )
            }
            1 => {
                let n = project.active_sequence().tracks.len();
                if n >= 2 {
                    let from = (next_u32() as usize) % n;
                    let to = (next_u32() as usize) % n;
                    history.execute(&mut project, Box::new(ReorderTrackCommand::new(from, to)))
                } else {
                    continue;
                }
            }
            2 => {
                let tid = project.active_sequence().tracks[0].id;
                history.execute(
                    &mut project,
                    Box::new(SetTrackStateCommand::new(
                        tid,
                        TrackStatePatch {
                            visible: Some(step % 2 == 0),
                            ..Default::default()
                        },
                    )),
                )
            }
            3 => history.execute(
                &mut project,
                Box::new(AddClipEffectCommand::new(
                    cid,
                    EffectInstance::new(BuiltinEffectKind::Vignette, "Vignette"),
                )),
            ),
            4 => history.execute(
                &mut project,
                Box::new(UpsertClipKeyframeCommand::new(
                    cid,
                    "pos_x",
                    ((step as i64) * 10_000) % (3 * TICKS_PER_SECOND),
                    0.25,
                    InterpolationMode::Linear,
                )),
            ),
            _ => history.execute(
                &mut project,
                Box::new(RemoveClipKeyframeCommand::new(cid, "pos_x", 0)),
            ),
        };
        if res.is_ok() {
            executed += 1;
        }
    }
    assert!(executed > 100);

    for _ in 0..executed {
        history.undo(&mut project).expect("undo");
    }
    assert_eq!(project.active_sequence().tracks.len(), init_tracks);
    assert!(project.active_sequence().clip(cid).unwrap().effects.is_empty());

    for _ in 0..executed {
        history.redo(&mut project).expect("redo");
    }
}
