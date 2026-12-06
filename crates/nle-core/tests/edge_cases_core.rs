//! Boundary / fuzz-style checks for nle-core (CURSOR_04 / Task 4).
//!
//! Covers: 500-deep undo ring, malformed project JSON, malformed SRT.
//! Encoder concurrency APIs are absent on `main` (Wave-3 not landed) — noted in AUDIT_REPORT.

use nle_core::{
    AddClipCommand, Clip, Project, SubtitleTrack, UndoStack, TICKS_PER_SECOND,
};

#[test]
fn undo_stack_caps_at_500_and_drops_oldest() {
    let mut project = Project::new("Undo Stress");
    let mut history = UndoStack::new(500);
    let track_id = project.active_sequence().tracks[0].id;

    for i in 0..520 {
        let clip = Clip::new_media(
            format!("clip-{i}"),
            format!("synthetic://clip-{i}"),
            (i as i64) * TICKS_PER_SECOND / 10,
            TICKS_PER_SECOND / 20,
        );
        history
            .execute(&mut project, Box::new(AddClipCommand::new(track_id, clip)))
            .unwrap_or_else(|e| panic!("add clip {i}: {e}"));
    }

    assert_eq!(history.len(), 500);
    assert!(history.can_undo());
    // Oldest 20 adds were dropped from the ring; project still holds all clips that remain.
    assert_eq!(
        project.active_sequence().tracks[0].clips.len(),
        520,
        "depth ring trims history, not timeline state"
    );

    // Drain undo — should succeed exactly 500 times then stop.
    let mut undone = 0usize;
    while history.undo(&mut project).expect("undo") {
        undone += 1;
    }
    assert_eq!(undone, 500);
    assert!(!history.can_undo());
    assert_eq!(history.len(), 0);
    // 20 oldest clips remain (never entered the retained undo window as the oldest ops).
    assert_eq!(project.active_sequence().tracks[0].clips.len(), 20);
}

#[test]
fn malformed_project_json_is_rejected() {
    assert!(Project::from_json("").is_err());
    assert!(Project::from_json("{").is_err());
    assert!(Project::from_json("null").is_err());
    assert!(Project::from_json(r#"{"name":"x"}"#).is_err());
    assert!(Project::from_json("[]").is_err());

    let ok = Project::new("Roundtrip");
    let json = ok.to_json_pretty().expect("serialize");
    let back = Project::from_json(&json).expect("deserialize");
    assert_eq!(back.name, "Roundtrip");
}

#[test]
fn malformed_srt_is_tolerated_without_panic() {
    let empty = SubtitleTrack::parse_srt("");
    assert!(empty.cues.is_empty());

    let garbage = SubtitleTrack::parse_srt("not a subtitle file\n!!!\n");
    assert!(garbage.cues.is_empty());

    let bad_ts = SubtitleTrack::parse_srt(
        "1\n99:99:99,999 --> aa:bb:cc,ddd\nBroken\n\n2\n00:00:01,000 --> 00:00:02,000\nOk\n",
    );
    assert_eq!(bad_ts.cues.len(), 1);
    assert_eq!(bad_ts.cues[0].text, "Ok");

    let inverted = SubtitleTrack::parse_srt(
        "1\n00:00:05,000 --> 00:00:01,000\nBackwards still accepted by parser\n",
    );
    assert_eq!(inverted.cues.len(), 1);
}
