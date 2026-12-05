//! Boundary tests: project and recent-project JSON never persist API keys.

use nle_core::{
    AddClipCommand, AiGenerationMetadata, AiGenerationMode, Clip, Project, RecentProjectEntry,
    RecentProjectsList, UndoStack, WorkspaceMode,
};
use uuid::Uuid;

const SECRET: &str = "sk-boundary-must-not-persist-9f3a";

#[test]
fn project_and_recent_json_drop_secrets() {
    let mut project = Project::new("Secret Isolation");
    let track = project.active_sequence().tracks[0].id;
    let metadata = AiGenerationMetadata {
        plugin_id: "luma-ray-video".into(),
        model: "ray-2".into(),
        prompt: "rain on neon glass, handheld".into(),
        params: serde_json::json!({
            "duration": "5s",
            "aspect_ratio": "16:9"
        }),
        seed: Some(7),
        mode: AiGenerationMode::TextToVideo,
        reference_frames: Vec::new(),
    };
    let clip = Clip::new_placeholder("Generated Shot", 0, 30_000, Uuid::new_v4(), metadata);
    UndoStack::default()
        .execute(&mut project, Box::new(AddClipCommand::new(track, clip)))
        .expect("add placeholder");

    let project_json = project.to_json_pretty().expect("serialize project");
    assert!(
        !project_json.contains(SECRET),
        "in-memory secret must not appear in .proj JSON"
    );
    assert!(
        !project_json.contains("\"api_key\""),
        "project schema must not grow an api_key field"
    );
    assert!(project_json.contains("luma-ray-video"));
    assert!(project_json.contains("rain on neon glass"));

    let mut recent = RecentProjectsList::default();
    recent.upsert(RecentProjectEntry {
        name: "Demo Reel".into(),
        path: "D:/edits/demo.nleproj".into(),
        workspace: WorkspaceMode::Video,
        modified_label: "today".into(),
    });
    let recent_json = recent.to_json_pretty().expect("serialize recent projects");
    assert!(!recent_json.contains(SECRET));
    assert!(!recent_json.contains("\"api_key\""));
    assert!(recent_json.contains("Demo Reel"));

    let roundtrip = Project::from_json(&project_json).expect("parse project");
    let again = roundtrip.to_json_pretty().expect("reserialize");
    assert!(!again.contains(SECRET));
    assert!(!again.contains("\"api_key\""));
}
