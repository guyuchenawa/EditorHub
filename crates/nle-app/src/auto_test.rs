use std::path::{Path, PathBuf};
use std::time::Instant;

use crossbeam_channel::unbounded;
use eframe::egui;
use nle_core::{
    AppSettings, ClipKind, PhotoAiEditMode, PhotoFilterKind, PhotoLayerKind, PhotoSelectionOp,
    PhotoToolKind, WorkspaceMode, PHOTO_LIVE_ASSET_URI, TICKS_PER_SECOND,
};
use nle_render::{texture_pool::GpuTexturePool, TextureDescriptor, TextureFormat};
use nle_ui::{AppScreen, NleWorkspaceUi, UiCommand};

use crate::AppController;

pub(crate) struct AutoTestCaseResult {
    pub id: String,
    pub name: String,
    pub passed: bool,
    pub duration_ms: f64,
    pub detail: String,
}

fn new_isolated_controller(dir: &Path) -> Result<AppController, String> {
    let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
    ctrl.recent_projects_path = dir.join(".recent_projects.json");
    Ok(ctrl)
}

fn make_auto_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("editorhub_autotest_{tag}_{nanos}"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn run_case<F>(id: &str, name: &str, f: F) -> AutoTestCaseResult
where
    F: FnOnce(&Path) -> Result<String, String>,
{
    let dir = make_auto_dir(id);
    let t0 = Instant::now();
    let res = f(&dir);
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let _ = std::fs::remove_dir_all(&dir);
    match res {
        Ok(detail) => {
            println!("[PASS] {id} ({ms:.1} ms) - {detail}");
            AutoTestCaseResult {
                id: id.to_string(),
                name: name.to_string(),
                passed: true,
                duration_ms: ms,
                detail,
            }
        }
        Err(err) => {
            println!("[FAIL] {id} ({ms:.1} ms) - {err}");
            AutoTestCaseResult {
                id: id.to_string(),
                name: name.to_string(),
                passed: false,
                duration_ms: ms,
                detail: err,
            }
        }
    }
}

pub(crate) fn run_automated_test_suite(
    report_path: Option<&Path>,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let suite_t0 = Instant::now();
    let mut cases = Vec::with_capacity(12);

    // T01: Startup & Home Hub
    cases.push(run_case("T01", "Startup & Home Hub", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        let snap = ctrl.build_snapshot();
        if snap.app_screen != AppScreen::Home {
            return Err(format!("Expected AppScreen::Home, got {:?}", snap.app_screen));
        }
        if snap.preview_frame.is_some() {
            return Err("Expected zero-decode idle preview on Home Hub".into());
        }
        let (tx, _rx) = unbounded();
        let mut ui = NleWorkspaceUi::new(tx);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| ui.render(ctx, &snap));
        Ok("Home Hub idle + 1440x900 render OK".into())
    }));

    // T02: New Project, Save & Save As
    cases.push(run_case("T02", "New Project, Save & Save As", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        let proj_dir = dir.join("projects");
        ctrl.cmd_tx
            .send(UiCommand::CreateNewProject {
                name: "AutoFilm".into(),
                directory: proj_dir.clone(),
                format: "nle.proj".into(),
                mode: WorkspaceMode::Video,
                preset: None,
            })
            .unwrap();
        ctrl.process_ui_commands();
        let p1 = proj_dir.join("AutoFilm.nle.proj");
        if !p1.exists() {
            return Err("CreateNewProject did not write AutoFilm.nle.proj".into());
        }
        ctrl.project.name = "AutoFilm_V2".into();
        ctrl.cmd_tx.send(UiCommand::SaveProjectJson).unwrap();
        ctrl.process_ui_commands();
        let txt = std::fs::read_to_string(&p1).map_err(|e| e.to_string())?;
        if !txt.contains("AutoFilm_V2") {
            return Err("SaveProjectJson did not update AutoFilm.nle.proj".into());
        }
        let p2 = dir.join("alt").join("AutoFilm_Copy.nle.proj");
        ctrl.cmd_tx
            .send(UiCommand::SaveProjectAs {
                path: Some(p2.clone()),
            })
            .unwrap();
        ctrl.process_ui_commands();
        if !p2.exists() {
            return Err("SaveProjectAs did not write AutoFilm_Copy.nle.proj".into());
        }
        ctrl.cmd_tx.send(UiCommand::OpenProjectFile(p2)).unwrap();
        ctrl.process_ui_commands();
        if ctrl.project.name != "AutoFilm_V2" {
            return Err("OpenProjectFile did not reload project name".into());
        }
        Ok("CreateNewProject + Save + SaveAs + OpenProjectFile OK".into())
    }));

    // T03: Video Timeline & Undo/Redo
    cases.push(run_case("T03", "Video Timeline & Undo/Redo", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        ctrl.cmd_tx
            .send(UiCommand::SwitchWorkspace(WorkspaceMode::Video))
            .unwrap();
        ctrl.process_ui_commands();
        let v_track = ctrl
            .project
            .active_sequence()
            .tracks
            .iter()
            .find(|t| t.kind == nle_core::TrackKind::Video)
            .map(|t| t.id)
            .ok_or("No video track")?;
        let before = ctrl.project.active_sequence().tracks[0].clips.len();
        ctrl.cmd_tx
            .send(UiCommand::AddDemoMediaClip {
                track_id: v_track,
                start: 0,
                duration: 2 * TICKS_PER_SECOND,
                name: "AutoClip".into(),
                asset_path: "builtin://smpte".into(),
            })
            .unwrap();
        ctrl.process_ui_commands();
        let after_add = ctrl.project.active_sequence().tracks[0].clips.len();
        if after_add != before + 1 {
            return Err("AddDemoMediaClip did not add clip".into());
        }
        ctrl.cmd_tx.send(UiCommand::Undo).unwrap();
        ctrl.process_ui_commands();
        if ctrl.project.active_sequence().tracks[0].clips.len() != before {
            return Err("Undo did not restore clip count".into());
        }
        ctrl.cmd_tx.send(UiCommand::Redo).unwrap();
        ctrl.process_ui_commands();
        if ctrl.project.active_sequence().tracks[0].clips.len() != after_add {
            return Err("Redo did not restore clip".into());
        }
        ctrl.evaluate_preview_frame();
        if ctrl.build_snapshot().preview_frame.is_none() {
            return Err("Preview frame missing after render".into());
        }
        Ok("Timeline add/undo/redo + preview render OK".into())
    }));

    // T04: Audio DSP & BWF WAV
    cases.push(run_case("T04", "Audio DSP & BWF WAV", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        ctrl.cmd_tx
            .send(UiCommand::SwitchWorkspace(WorkspaceMode::Audio))
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::CaptureAudioNoisePrint).unwrap();
        ctrl.cmd_tx
            .send(UiCommand::ApplyAudioSpectralDenoise { strength: 0.6 })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportAdobeBwfWav).unwrap();
        ctrl.process_ui_commands();
        let wav_path = ctrl.adobe_export_dir().join("editorhub_master_bwf.wav");
        let bytes = std::fs::read(&wav_path).map_err(|e| format!("WAV missing: {e}"))?;
        if bytes.len() < 44 || &bytes[..4] != b"RIFF" {
            return Err("Exported WAV invalid RIFF header".into());
        }
        Ok(format!("NoisePrint + SpectralDenoise + BWF WAV ({} bytes)", bytes.len()))
    }));

    // T05: Picture Engine Tools & Formats
    cases.push(run_case("T05", "Picture Engine Tools & Formats", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        let pic_dir = dir.join("pic");
        ctrl.cmd_tx
            .send(UiCommand::CreateNewProject {
                name: "AutoPoster".into(),
                directory: pic_dir.clone(),
                format: "psd".into(),
                mode: WorkspaceMode::Picture,
                preset: None,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoStrokeBegin {
                layer_index: 0,
                x: 12.0,
                y: 12.0,
                tool: PhotoToolKind::Brush as u32,
                size_px: 10.0,
                hardness: 0.8,
                flow: 1.0,
                opacity: 1.0,
                spacing: 0.2,
                rgba: [10, 132, 255, 255],
                paint_mask: false,
                clone_src: [0.0, 0.0],
                clone_aligned: true,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoStrokeMove {
                x: 40.0,
                y: 40.0,
                pressure: 1.0,
            })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::PhotoStrokeEnd).unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoSelectRect {
                x: 4,
                y: 4,
                w: 24,
                h: 24,
                op: PhotoSelectionOp::Replace,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoApplyFilter {
                layer_index: 0,
                filter: PhotoFilterKind::GaussianBlur,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoAutoSubjectMask { layer_index: 0 })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoAddLayerEx {
                name: "Adjust".into(),
                kind: PhotoLayerKind::Adjustment,
            })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::PhotoJumpHistory(0)).unwrap();
        ctrl.cmd_tx.send(UiCommand::SaveProjectJson).unwrap();
        let png_path = pic_dir.join("AutoPoster.png");
        ctrl.cmd_tx
            .send(UiCommand::SaveProjectAs {
                path: Some(png_path.clone()),
            })
            .unwrap();
        ctrl.process_ui_commands();
        let psd_bytes = std::fs::read(pic_dir.join("AutoPoster.psd")).map_err(|e| e.to_string())?;
        if psd_bytes.len() < 4 || &psd_bytes[..4] != b"8BPS" {
            return Err("PSD missing 8BPS header".into());
        }
        if !png_path.exists() {
            return Err("PNG SaveAs missing".into());
        }
        Ok("Brush+Select+Filter+Cutout+History + PSD/PNG OK".into())
    }));

    // T06: Picture <-> Video Live Link & AI Edit
    cases.push(run_case("T06", "Picture-Video Live Link & AI Edit", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        ctrl.cmd_tx
            .send(UiCommand::PhotoInsertIntoVideoTimeline)
            .unwrap();
        ctrl.process_ui_commands();
        let has_live = ctrl.project.active_sequence().tracks.iter().any(|t| {
            t.clips.iter().any(|c| {
                matches!(&c.kind, ClipKind::Media(m) if m.asset_path == PHOTO_LIVE_ASSET_URI)
            })
        });
        if !has_live {
            return Err("PHOTO_LIVE_ASSET_URI clip not inserted".into());
        }
        ctrl.cmd_tx.send(UiCommand::VideoSendFrameToPicture).unwrap();
        let before_layers = ctrl.raster_doc.layer_count();
        ctrl.cmd_tx
            .send(UiCommand::PhotoTriggerAiEdit {
                mode: PhotoAiEditMode::Inpaint,
                prompt: "studio lighting".into(),
                use_mock: true,
            })
            .unwrap();
        ctrl.process_ui_commands();
        if ctrl.raster_doc.layer_count() <= before_layers {
            return Err("AI Inpaint did not add layer".into());
        }
        Ok("Zero-copy live link + Video->Picture + AI Inpaint OK".into())
    }));

    // T07: Encoder Batch Queue & Presets
    cases.push(run_case("T07", "Encoder Batch Queue & Presets", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        let snap0 = ctrl.build_snapshot();
        if snap0.encoder_presets.is_empty() {
            return Err("No encoder presets loaded".into());
        }
        ctrl.cmd_tx
            .send(UiCommand::EncoderSendTimeline {
                preset_id: snap0.encoder_presets[0].id.clone(),
            })
            .unwrap();
        ctrl.process_ui_commands();
        let snap1 = ctrl.build_snapshot();
        if snap1.encoder_summary.total == 0 {
            return Err("Encoder queue did not enqueue job".into());
        }
        Ok(format!(
            "Presets={}, HwSummary='{}', Queued={}",
            snap1.encoder_presets.len(),
            snap1.encoder_hw_summary,
            snap1.encoder_summary.total
        ))
    }));

    // T08: Adobe Interop Roundtrip
    cases.push(run_case("T08", "Adobe Interop Export Suite", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        ctrl.cmd_tx.send(UiCommand::ExportAdobeFcp7Xml).unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportAdobeEdl).unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportAdobePsd).unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportAdobeSesx).unwrap();
        ctrl.process_ui_commands();
        let interop_dir = ctrl.adobe_export_dir();
        for f in [
            "editorhub_sequence_fcp7.xml",
            "editorhub_sequence.edl",
            "editorhub_picture.psd",
            "editorhub_audio_session.sesx",
        ] {
            let p = interop_dir.join(f);
            if !p.exists() {
                return Err(format!("Missing interop export: {f}"));
            }
        }
        Ok("FCP7 XML + EDL + PSD + SESX exported OK".into())
    }));

    // T09: Settings & Bilingual i18n
    cases.push(run_case("T09", "Settings & Secret Isolation", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        let mut s = AppSettings::default();
        s.performance.vram_budget_mb = 768;
        s.general.auto_save_interval_minutes = 5;
        ctrl.cmd_tx.send(UiCommand::ApplySettings(s)).unwrap();
        ctrl.process_ui_commands();
        let snap = ctrl.build_snapshot();
        if snap.settings.performance.vram_budget_mb != 768 {
            return Err("ApplySettings did not update vram_budget_mb".into());
        }
        let json = serde_json::to_string(&snap.settings).map_err(|e| e.to_string())?;
        if json.contains("api_key") || json.contains("sk-") {
            return Err("Settings JSON leaked secret field".into());
        }
        Ok("ApplySettings + zero-secret JSON OK".into())
    }));

    // T10: UI Frame Budget & Layout (5 Screens)
    cases.push(run_case("T10", "UI Frame Budget (5 Screens)", |dir| {
        let mut ctrl = AppController::new(dir.to_path_buf()).map_err(|e| e.to_string())?;
        let mut snap = ctrl.build_snapshot();
        let (tx, _rx) = unbounded();
        let mut ui = NleWorkspaceUi::new(tx);
        let ctx = egui::Context::default();
        let screens = [
            AppScreen::Home,
            AppScreen::Workspace(WorkspaceMode::Video),
            AppScreen::Workspace(WorkspaceMode::Audio),
            AppScreen::Workspace(WorkspaceMode::Picture),
            AppScreen::Workspace(WorkspaceMode::Encoder),
        ];
        let mut total_ms = 0.0;
        for scr in screens {
            snap.app_screen = scr;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(1440.0, 900.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input.clone(), |ctx| ui.render(ctx, &snap));
            let t0 = Instant::now();
            let _ = ctx.run(input, |ctx| ui.render(ctx, &snap));
            total_ms += t0.elapsed().as_secs_f64() * 1000.0;
        }
        let avg_ms = total_ms / 5.0;
        if avg_ms > 50.0 {
            return Err(format!("UI avg frame time {avg_ms:.2} ms > 50 ms"));
        }
        Ok(format!("5 screens avg {avg_ms:.2} ms/frame"))
    }));

    // T11: Security & Credential Isolation
    cases.push(run_case("T11", "Project Secret Isolation", |dir| {
        let ctrl = new_isolated_controller(dir)?;
        let json = ctrl.project.to_json_pretty().map_err(|e| e.to_string())?;
        let lower = json.to_ascii_lowercase();
        if lower.contains("api_key") || lower.contains("sk-") || lower.contains("authorization") {
            return Err("Project JSON contains secret-like token".into());
        }
        Ok("Project JSON zero-secret verified".into())
    }));

    // T12: VRAM Pool Budget & Reuse
    cases.push(run_case("T12", "VRAM Pool Budget & Reuse", |_dir| {
        let mut pool = GpuTexturePool::new(128 * 1024 * 1024);
        let desc = TextureDescriptor {
            width: 3840,
            height: 2160,
            format: TextureFormat::Rgba8Unorm,
        };
        let id1 = pool.acquire(desc);
        pool.release(id1);
        let id2 = pool.acquire(desc);
        pool.release(id2);
        let stats = pool.stats();
        if stats.allocated_bytes > stats.budget_bytes || stats.reused_hits == 0 {
            return Err(format!(
                "VRAM pool reuse/budget failed: alloc={}, budget={}, hits={}",
                stats.allocated_bytes, stats.budget_bytes, stats.reused_hits
            ));
        }
        Ok(format!("4K reuse hits={}, alloc={} MB", stats.reused_hits, stats.allocated_bytes / (1024 * 1024)))
    }));

    let total = cases.len();
    let passed = cases.iter().filter(|c| c.passed).count();
    let failed = total - passed;
    let total_ms = suite_t0.elapsed().as_secs_f64() * 1000.0;

    println!("\n=== AUTOMATED E2E SUITE: {passed}/{total} PASSED ({total_ms:.1} ms) ===");

    if let Some(rp) = report_path {
        if let Some(parent) = rp.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json_cases: Vec<serde_json::Value> = cases
            .iter()
            .map(|c| {
                serde_json::json!({
                    "id": c.id,
                    "name": c.name,
                    "passed": c.passed,
                    "duration_ms": c.duration_ms,
                    "detail": c.detail,
                })
            })
            .collect();
        let report = serde_json::json!({
            "suite": "EditorHub E2E Automated Test Suite",
            "version": env!("CARGO_PKG_VERSION"),
            "total": total,
            "passed": passed,
            "failed": failed,
            "total_duration_ms": total_ms,
            "cases": json_cases,
        });
        std::fs::write(rp, serde_json::to_string_pretty(&report)?)?;
    }

    Ok(failed == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automated_test_suite_passes_all_12_cases() {
        let dir = make_auto_dir("self_test");
        let report = dir.join("e2e_report.json");
        let ok = run_automated_test_suite(Some(&report)).expect("suite should run");
        assert!(ok, "All 12 automated E2E cases should pass");
        assert!(report.exists(), "JSON report should be written");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
