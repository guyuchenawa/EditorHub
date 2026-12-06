//! CURSOR_03 boundary stress for undo history, subtitles, projects, and encoder presets.

use nle_core::{
    AddClipCommand, AddMidiNoteCommand, Clip, DeleteClipCommand, EncoderPreset, MidiClipData,
    MidiNote, MoveClipCommand, Project, ReplaceSubtitlesCommand, RippleTrimCommand,
    SetSmartMatteCommand, SmartMatteParams, SplitClipCommand, SubtitleCue, SubtitleTrack,
    TrackKind, TrimEdge, UndoStack, UpsertMidiCcEventCommand, WatchFolderList, TICKS_PER_SECOND,
};
use nle_core::MidiCcEvent;

#[test]
fn five_hundred_undo_steps_round_trip_and_clear_redo() {
    let mut project = Project::new("undo-stress");
    let mut history = UndoStack::new(500);
    let video = project
        .active_sequence()
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video)
        .expect("video track")
        .id;
    let midi_track = project
        .active_sequence()
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Midi)
        .expect("midi track")
        .id;
    let initial = project.to_json_pretty().expect("initial json");

    let mut media_ids = Vec::new();
    for i in 0..100 {
        let clip = Clip::new_media(
            format!("shot-{i}"),
            "synthetic://bars",
            i * 4 * TICKS_PER_SECOND,
            2 * TICKS_PER_SECOND,
        );
        media_ids.push(clip.id);
        history
            .execute(&mut project, Box::new(AddClipCommand::new(video, clip)))
            .expect("add");
    }
    for (i, id) in media_ids.iter().copied().enumerate() {
        history
            .execute(
                &mut project,
                Box::new(MoveClipCommand::new(id, video, i as i64 * 4 * TICKS_PER_SECOND)),
            )
            .expect("move");
    }
    for id in media_ids.iter().copied().take(40) {
        let start = project
            .active_sequence()
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.id == id)
            .expect("clip")
            .timeline_start;
        history
            .execute(
                &mut project,
                Box::new(SplitClipCommand::new(id, start + TICKS_PER_SECOND)),
            )
            .expect("split");
    }
    for id in media_ids.iter().copied().skip(40).take(40) {
        history
            .execute(
                &mut project,
                Box::new(RippleTrimCommand::new(id, TrimEdge::Out, -TICKS_PER_SECOND / 10, false)),
            )
            .expect("trim");
    }
    for id in media_ids.iter().copied().take(40) {
        history
            .execute(
                &mut project,
                Box::new(SetSmartMatteCommand::new(id, SmartMatteParams::default())),
            )
            .expect("matte");
    }
    for i in 0..40 {
        history
            .execute(
                &mut project,
                Box::new(ReplaceSubtitlesCommand::new(vec![SubtitleCue::new(
                    0,
                    TICKS_PER_SECOND,
                    format!("cue {i}"),
                )])),
            )
            .expect("subs");
    }
    let midi_clip = Clip::new_midi("arp", 0, 4 * TICKS_PER_SECOND, MidiClipData::default());
    let midi_id = midi_clip.id;
    history
        .execute(&mut project, Box::new(AddClipCommand::new(midi_track, midi_clip)))
        .expect("midi clip");
    for i in 0..70 {
        history
            .execute(
                &mut project,
                Box::new(AddMidiNoteCommand::new(
                    midi_id,
                    MidiNote::new(i * 120, 100, 60 + (i % 12) as u8, 90, 0),
                )),
            )
            .expect("note");
    }
    for i in 0..69 {
        history
            .execute(
                &mut project,
                Box::new(UpsertMidiCcEventCommand::new(
                    midi_id,
                    MidiCcEvent {
                        tick: i * 80,
                        controller: 1,
                        value: (i % 127) as u8,
                        channel: 0,
                    },
                )),
            )
            .expect("cc");
    }
    let executed = 100 + 100 + 40 + 40 + 40 + 40 + 1 + 70 + 69;
    assert_eq!(executed, 500);

    let final_state = project.clone();
    let final_json = project.to_json_pretty().expect("final json");
    for _ in 0..500 {
        assert!(history.undo(&mut project).expect("undo"));
    }
    assert_eq!(project.to_json_pretty().expect("restored"), initial);
    for _ in 0..500 {
        assert!(history.redo(&mut project).expect("redo"));
    }
    assert_eq!(project.to_json_pretty().expect("redone"), final_json);
    assert_eq!(project, final_state);

    assert!(history.undo(&mut project).expect("branch undo"));
    history
        .execute(
            &mut project,
            Box::new(DeleteClipCommand::new(media_ids[0])),
        )
        .expect("branch delete");
    assert!(!history.redo(&mut project).expect("redo cleared"));
}

#[test]
fn malformed_subtitles_projects_and_presets_do_not_panic() {
    let junk = [
        "",
        "not srt",
        "\u{feff}1\r\n00:00:02,000 --> 00:00:01,000\r\nreversed\r\n",
        "999999999\n\n\n",
        "1\nno-arrow\ntext\n\n",
        "1\n00:00:00,000 --> 00:00:01,000\n\n\n2\n",
    ];
    for text in junk {
        let _ = SubtitleTrack::parse_srt(text);
    }

    assert!(Project::from_json("{").is_err());
    assert!(Project::from_json(r#"{"schema_version":"nope"}"#).is_err());
    assert!(Project::from_json(r#"{"name":"x","schema_version":1,"active_sequence_index":0,"sequences":[{"clips":[{"duration":-5}]}]}"#).is_err());

    assert!(EncoderPreset::from_json_str("{").is_err());
    let bad = EncoderPreset {
        id: String::new(),
        name: "x".into(),
        category: "Video".into(),
        description: String::new(),
        container: "avi".into(),
        video_codec: "h265".into(),
        audio_codec: "aac".into(),
        width: 0,
        height: 0,
        fps_num: 30,
        fps_den: 1,
        scale_mode: "fit_letterbox".into(),
        rate_control: "vbr".into(),
        video_bitrate_kbps: 1000,
        crf: 20,
        audio_sample_rate: 48000,
        audio_channels: 2,
        audio_bitrate_kbps: 128,
        burn_timecode: false,
        watermark_text: String::new(),
        lut_cube_path: String::new(),
    };
    assert!(bad.validate().is_err());

    assert!(WatchFolderList::from_json("{").is_err());
    assert!(WatchFolderList::from_json(r#"{"folders":[{"folder_path":""}]}"#).is_err());
}
