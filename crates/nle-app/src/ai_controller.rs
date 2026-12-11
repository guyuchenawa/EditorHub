use std::collections::BTreeMap;

use nle_core::{
    builtin_fx_catalog, AddClipEffectCommand, AddTrackCommand, BuiltinEffectKind, ClipId,
    ClipSpeedParams, ClipTransition, CompositeCommand, DeleteClipCommand, DeleteTrackCommand,
    EditCommand, EffectInstance, InterpolationMode, MoveClipCommand, Project,
    RemoveClipEffectCommand, SetClipColorFullCommand, SetClipSpeedCommand,
    SetClipTransformFullCommand, SetClipTransitionCommand, SetTrackStateCommand, SplitClipCommand,
    TrackId, TrackKind, TrackStatePatch, TransitionKind, UndoStack, UpdateClipEffectCommand,
    UpsertClipKeyframeCommand,
};
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct PlannedToolAction {
    pub tool_name: String,
    pub arguments: Value,
    pub summary: String,
    pub approved: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PendingAiPlan {
    pub prompt: String,
    pub actions: Vec<PlannedToolAction>,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub enum AiAgentEvent {
    StepLog(String),
    PlanReady(PendingAiPlan),
    Failed(String),
    Cancelled,
}

/// Returns the 21 OpenAI-compatible JSON Tool Schemas for EditorHub control.
pub fn editor_tool_schemas() -> Vec<Value> {
    let tool = |name: &str, desc: &str, props: Value, req: &[&str]| {
        json!({
            "type": "function",
            "function": {
                "name": name,
                "description": desc,
                "parameters": {
                    "type": "object",
                    "properties": props,
                    "required": req,
                }
            }
        })
    };
    vec![
        tool("get_timeline_summary", "Read active sequence summary", json!({}), &[]),
        tool("get_selected_clips", "Read selected clip IDs", json!({}), &[]),
        tool("list_available_fx", "List built-in FX & transitions", json!({}), &[]),
        tool("list_tracks", "List all tracks in active sequence", json!({}), &[]),
        tool("add_track", "Add a track (Video/Adjustment/Audio/Midi/Subtitle)", json!({
            "kind": {"type": "string"},
            "name": {"type": "string"}
        }), &["kind"]),
        tool("delete_track", "Delete a track by ID", json!({
            "track_id": {"type": "string"},
            "force": {"type": "boolean"}
        }), &["track_id"]),
        tool("set_track_state", "Update track mute/solo/locked/visible", json!({
            "track_id": {"type": "string"},
            "muted": {"type": "boolean"},
            "solo": {"type": "boolean"},
            "locked": {"type": "boolean"},
            "visible": {"type": "boolean"}
        }), &["track_id"]),
        tool("split_clip", "Split a clip at timeline_ticks", json!({
            "clip_id": {"type": "string"},
            "split_ticks": {"type": "integer"}
        }), &["clip_id", "split_ticks"]),
        tool("move_or_trim_clip", "Move a clip to target_start_ticks", json!({
            "clip_id": {"type": "string"},
            "target_track_id": {"type": "string"},
            "target_start_ticks": {"type": "integer"}
        }), &["clip_id", "target_start_ticks"]),
        tool("delete_clip", "Delete a clip by ID", json!({
            "clip_id": {"type": "string"}
        }), &["clip_id"]),
        tool("set_clip_transform", "Set clip position, scale, rotation, anchor, crop", json!({
            "clip_id": {"type": "string"},
            "pos_x": {"type": "number"},
            "pos_y": {"type": "number"},
            "scale_x": {"type": "number"},
            "scale_y": {"type": "number"},
            "rotation_deg": {"type": "number"}
        }), &["clip_id"]),
        tool("set_clip_compositing", "Set clip opacity (0..1)", json!({
            "clip_id": {"type": "string"},
            "opacity": {"type": "number"}
        }), &["clip_id", "opacity"]),
        tool("set_clip_speed", "Set clip playback speed rate (0.1..10.0) & reversed", json!({
            "clip_id": {"type": "string"},
            "rate": {"type": "number"},
            "reversed": {"type": "boolean"}
        }), &["clip_id", "rate"]),
        tool("set_clip_color", "Set clip exposure/contrast/saturation/temperature", json!({
            "clip_id": {"type": "string"},
            "exposure": {"type": "number"},
            "contrast": {"type": "number"},
            "saturation": {"type": "number"},
            "temperature": {"type": "number"}
        }), &["clip_id"]),
        tool("add_or_update_keyframe", "Add or update a keyframe on a clip parameter", json!({
            "clip_id": {"type": "string"},
            "param": {"type": "string"},
            "time_ticks": {"type": "integer"},
            "value": {"type": "number"}
        }), &["clip_id", "param", "time_ticks", "value"]),
        tool("add_fx_to_clip", "Add a built-in FX (e.g. vignette, gaussian_blur) to a clip", json!({
            "clip_id": {"type": "string"},
            "fx_id": {"type": "string"}
        }), &["clip_id", "fx_id"]),
        tool("update_fx_params", "Update FX parameters on a clip", json!({
            "clip_id": {"type": "string"},
            "effect_id": {"type": "string"},
            "params": {"type": "object"}
        }), &["clip_id", "effect_id", "params"]),
        tool("remove_fx", "Remove an FX from a clip", json!({
            "clip_id": {"type": "string"},
            "effect_id": {"type": "string"}
        }), &["clip_id", "effect_id"]),
        tool("add_transition", "Add in/out transition to a clip", json!({
            "clip_id": {"type": "string"},
            "is_in": {"type": "boolean"},
            "kind": {"type": "string"},
            "duration_ticks": {"type": "integer"}
        }), &["clip_id", "kind"]),
        tool("trigger_ai_media_generation", "Enqueue async AI video/image/audio generation", json!({
            "prompt": {"type": "string"}
        }), &["prompt"]),
        tool("enqueue_media_encoder", "Enqueue active timeline to Media Encoder", json!({
            "preset_id": {"type": "string"}
        }), &[]),
    ]
}

fn parse_uuid(v: Option<&Value>, field: &str) -> Result<Uuid, String> {
    let s = v
        .and_then(|x| x.as_str())
        .ok_or_else(|| format!("missing string field '{field}'"))?;
    Uuid::parse_str(s).map_err(|_| format!("invalid UUID for '{field}': '{s}'"))
}

fn parse_fx_kind(fx_id: &str) -> Option<(BuiltinEffectKind, String)> {
    let lower = fx_id.trim().to_ascii_lowercase();
    for entry in builtin_fx_catalog() {
        if entry.id == lower {
            return Some((entry.kind, entry.name_en.to_string()));
        }
    }
    None
}

/// Validates and converts a single `PlannedToolAction` into an `EditCommand`,
/// returning a clear error message if arguments are invalid (for LLM self-correction).
pub fn build_command_for_action(
    action: &PlannedToolAction,
    project: &Project,
) -> Result<Box<dyn EditCommand>, String> {
    let args = &action.arguments;
    match action.tool_name.as_str() {
        "add_track" => {
            let kind_str = args
                .get("kind")
                .and_then(|v| v.as_str())
                .ok_or("missing 'kind'")?;
            let kind = match kind_str.to_ascii_lowercase().as_str() {
                "video" => TrackKind::Video,
                "adjustment" => TrackKind::Adjustment,
                "audio" => TrackKind::Audio,
                "midi" => TrackKind::Midi,
                "subtitle" => TrackKind::Subtitle,
                other => return Err(format!("unsupported track kind '{other}'")),
            };
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("New Track");
            Ok(Box::new(AddTrackCommand::new(name, kind)))
        }
        "delete_track" => {
            let tid: TrackId = parse_uuid(args.get("track_id"), "track_id")?;
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            Ok(Box::new(DeleteTrackCommand::new(tid, force)))
        }
        "set_track_state" => {
            let tid: TrackId = parse_uuid(args.get("track_id"), "track_id")?;
            let patch = TrackStatePatch {
                muted: args.get("muted").and_then(|v| v.as_bool()),
                solo: args.get("solo").and_then(|v| v.as_bool()),
                locked: args.get("locked").and_then(|v| v.as_bool()),
                visible: args.get("visible").and_then(|v| v.as_bool()),
                ..Default::default()
            };
            Ok(Box::new(SetTrackStateCommand::new(tid, patch)))
        }
        "split_clip" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let split_ticks = args
                .get("split_ticks")
                .and_then(|v| v.as_i64())
                .ok_or("missing integer 'split_ticks'")?;
            Ok(Box::new(SplitClipCommand::new(cid, split_ticks)))
        }
        "move_or_trim_clip" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let start = args
                .get("target_start_ticks")
                .and_then(|v| v.as_i64())
                .ok_or("missing 'target_start_ticks'")?;
            let target_track = args
                .get("target_track_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok())
                .or_else(|| {
                    project
                        .active_sequence()
                        .tracks
                        .iter()
                        .find(|t| t.clips.iter().any(|c| c.id == cid))
                        .map(|t| t.id)
                })
                .ok_or("clip not found")?;
            Ok(Box::new(MoveClipCommand::new(cid, target_track, start)))
        }
        "delete_clip" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            Ok(Box::new(DeleteClipCommand::new(cid)))
        }
        "set_clip_transform" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let mut next = project
                .active_sequence()
                .clip(cid)
                .ok_or("clip not found")?
                .transform
                .clone();
            if let Some(v) = args.get("pos_x").and_then(|x| x.as_f64()) {
                next.pos_x = v as f32;
            }
            if let Some(v) = args.get("pos_y").and_then(|x| x.as_f64()) {
                next.pos_y = v as f32;
            }
            if let Some(v) = args.get("scale_x").and_then(|x| x.as_f64()) {
                next.scale_x = (v as f32).clamp(0.05, 10.0);
            }
            if let Some(v) = args.get("scale_y").and_then(|x| x.as_f64()) {
                next.scale_y = (v as f32).clamp(0.05, 10.0);
            }
            if let Some(v) = args.get("rotation_deg").and_then(|x| x.as_f64()) {
                next.rotation_deg = v as f32;
            }
            Ok(Box::new(SetClipTransformFullCommand::new(cid, next)))
        }
        "set_clip_compositing" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let op = args
                .get("opacity")
                .and_then(|x| x.as_f64())
                .ok_or("missing 'opacity'")? as f32;
            if !(0.0..=1.0).contains(&op) {
                return Err(format!("opacity {op} out of range [0.0, 1.0]"));
            }
            let mut next = project
                .active_sequence()
                .clip(cid)
                .ok_or("clip not found")?
                .transform
                .clone();
            next.opacity = op;
            Ok(Box::new(SetClipTransformFullCommand::new(cid, next)))
        }
        "set_clip_speed" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let rate = args
                .get("rate")
                .and_then(|x| x.as_f64())
                .ok_or("missing 'rate'")? as f32;
            if !(0.1..=10.0).contains(&rate) {
                return Err(format!("speed rate {rate} out of range [0.1, 10.0]"));
            }
            let reversed = args
                .get("reversed")
                .and_then(|x| x.as_bool())
                .unwrap_or(false);
            Ok(Box::new(SetClipSpeedCommand::new(
                cid,
                ClipSpeedParams {
                    rate,
                    reversed,
                    ..Default::default()
                },
            )))
        }
        "set_clip_color" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let mut cg = project
                .active_sequence()
                .clip(cid)
                .ok_or("clip not found")?
                .transform
                .color_grade
                .clone();
            if let Some(v) = args.get("exposure").and_then(|x| x.as_f64()) {
                cg.exposure = (v as f32).clamp(-4.0, 4.0);
            }
            if let Some(v) = args.get("contrast").and_then(|x| x.as_f64()) {
                cg.contrast = (v as f32).clamp(-1.0, 1.0);
            }
            if let Some(v) = args.get("saturation").and_then(|x| x.as_f64()) {
                cg.saturation = (v as f32).clamp(0.0, 3.0);
            }
            if let Some(v) = args.get("temperature").and_then(|x| x.as_f64()) {
                cg.temperature = (v as f32).clamp(-1.0, 1.0);
            }
            Ok(Box::new(SetClipColorFullCommand::new(cid, cg)))
        }
        "add_or_update_keyframe" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let param = args
                .get("param")
                .and_then(|x| x.as_str())
                .ok_or("missing 'param'")?;
            let time_ticks = args
                .get("time_ticks")
                .and_then(|x| x.as_i64())
                .ok_or("missing 'time_ticks'")?;
            let val = args
                .get("value")
                .and_then(|x| x.as_f64())
                .ok_or("missing 'value'")? as f32;
            Ok(Box::new(UpsertClipKeyframeCommand::new(
                cid,
                param,
                time_ticks,
                val,
                InterpolationMode::Linear,
            )))
        }
        "add_fx_to_clip" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let fx_id = args
                .get("fx_id")
                .and_then(|x| x.as_str())
                .ok_or("missing 'fx_id'")?;
            let (kind, name) = parse_fx_kind(fx_id)
                .ok_or_else(|| format!("unknown fx_id '{fx_id}'"))?;
            Ok(Box::new(AddClipEffectCommand::new(
                cid,
                EffectInstance::new(kind, name),
            )))
        }
        "update_fx_params" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let eid = parse_uuid(args.get("effect_id"), "effect_id")?;
            let obj = args
                .get("params")
                .and_then(|x| x.as_object())
                .ok_or("missing 'params' object")?;
            let mut map = BTreeMap::new();
            for (k, v) in obj {
                if let Some(f) = v.as_f64() {
                    map.insert(k.clone(), f as f32);
                }
            }
            Ok(Box::new(UpdateClipEffectCommand::new(cid, eid, map)))
        }
        "remove_fx" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let eid = parse_uuid(args.get("effect_id"), "effect_id")?;
            Ok(Box::new(RemoveClipEffectCommand::new(cid, eid)))
        }
        "add_transition" => {
            let cid: ClipId = parse_uuid(args.get("clip_id"), "clip_id")?;
            let is_in = args.get("is_in").and_then(|x| x.as_bool()).unwrap_or(true);
            let kind_str = args
                .get("kind")
                .and_then(|x| x.as_str())
                .unwrap_or("cross_dissolve");
            let kind = match kind_str.to_ascii_lowercase().as_str() {
                "dip_to_black" => TransitionKind::DipToBlack,
                "dip_to_white" => TransitionKind::DipToWhite,
                "wipe" => TransitionKind::Wipe,
                "push_slide" => TransitionKind::PushSlide,
                _ => TransitionKind::CrossDissolve,
            };
            let dur = args
                .get("duration_ticks")
                .and_then(|x| x.as_i64())
                .unwrap_or(300_000);
            Ok(Box::new(SetClipTransitionCommand::new(
                cid,
                is_in,
                Some(ClipTransition {
                    kind,
                    duration_ticks: dur,
                }),
            )))
        }
        other => Err(format!("unknown or read-only tool '{other}'")),
    }
}

/// Executes all approved actions in a `PendingAiPlan` as a single atomic `CompositeCommand`
/// so one `Ctrl+Z` rolls back the entire AI turn.
pub fn execute_planned_actions_as_composite(
    plan: &PendingAiPlan,
    project: &mut Project,
    history: &mut UndoStack,
) -> Result<usize, String> {
    let mut cmds: Vec<Box<dyn EditCommand>> = Vec::new();
    for act in &plan.actions {
        if !act.approved {
            continue;
        }
        cmds.push(build_command_for_action(act, project)?);
    }
    if cmds.is_empty() {
        return Ok(0);
    }
    let count = cmds.len();
    let label = format!("AI: {}", plan.prompt.chars().take(36).collect::<String>());
    history
        .execute(project, Box::new(CompositeCommand::new(label, cmds)))
        .map_err(|e| e.to_string())?;
    Ok(count)
}

/// Executes read-only inspection tools against `project` so an LLM can inspect
/// sequence state in multi-turn tool-calling before emitting edit commands.
pub fn execute_read_only_tool(
    tool_name: &str,
    project: &Project,
    selected_clip: Option<ClipId>,
) -> Option<Value> {
    let seq = project.active_sequence();
    match tool_name {
        "get_timeline_summary" => Some(json!({
            "sequence_name": seq.name,
            "width": seq.width,
            "height": seq.height,
            "fps": seq.fps.as_f64(),
            "playhead_ticks": seq.playhead,
            "duration_ticks": seq.duration_ticks(),
            "track_count": seq.tracks.len(),
            "clip_count": seq.tracks.iter().map(|t| t.clips.len()).sum::<usize>(),
        })),
        "list_tracks" => {
            let tracks: Vec<Value> = seq
                .tracks
                .iter()
                .map(|t| {
                    let clips: Vec<Value> = t
                        .clips
                        .iter()
                        .map(|c| {
                            json!({
                                "clip_id": c.id.to_string(),
                                "name": c.name,
                                "start_ticks": c.timeline_start,
                                "duration_ticks": c.duration,
                            })
                        })
                        .collect();
                    json!({
                        "track_id": t.id.to_string(),
                        "name": t.name,
                        "kind": format!("{:?}", t.kind),
                        "visible": t.visible,
                        "muted": t.muted,
                        "solo": t.solo,
                        "locked": t.locked,
                        "clips": clips,
                    })
                })
                .collect();
            Some(Value::Array(tracks))
        }
        "get_selected_clips" => {
            let target = selected_clip.and_then(|id| seq.find_clip(id)).or_else(|| {
                seq.tracks
                    .iter()
                    .find_map(|t| t.clips.first().map(|c| (t.id, c)))
            });
            let arr: Vec<Value> = target
                .into_iter()
                .map(|(tid, c)| {
                    let effects: Vec<Value> = c
                        .effects
                        .iter()
                        .map(|e| {
                            json!({
                                "effect_id": e.id.to_string(),
                                "name": e.name,
                                "enabled": e.enabled,
                            })
                        })
                        .collect();
                    json!({
                        "clip_id": c.id.to_string(),
                        "name": c.name,
                        "track_id": tid.to_string(),
                        "start_ticks": c.timeline_start,
                        "duration_ticks": c.duration,
                        "effects": effects,
                    })
                })
                .collect();
            Some(Value::Array(arr))
        }
        "list_available_fx" => {
            let fx: Vec<Value> = builtin_fx_catalog()
                .iter()
                .map(|e| {
                    json!({
                        "id": e.id,
                        "name_en": e.name_en,
                        "name_zh": e.name_zh,
                    })
                })
                .collect();
            Some(Value::Array(fx))
        }
        _ => None,
    }
}
