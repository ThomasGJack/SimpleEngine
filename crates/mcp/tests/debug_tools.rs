//! Phase 63 : l'IA profile, vérifie le rendu (golden), détecte une régression et lit un
//! crash uniquement par les outils MCP.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::Transform;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use serde_json::{Value, json};

/// Capture logicielle : un carré blanc de 4×4 pixels par entité (`Transform`, 1 m = 4 px).
fn fake_capture(engine: &mut Engine, req: &ScreenshotRequest) -> Result<Vec<u8>, String> {
    let mut img =
        image::RgbaImage::from_pixel(req.width, req.height, image::Rgba([20, 20, 30, 255]));
    let mut q = engine.world.query::<&Transform>();
    for t in q.iter(&engine.world) {
        let cx = req.width as f32 / 2.0 + t.translation.x * 4.0;
        let cy = req.height as f32 / 2.0 - t.translation.y * 4.0;
        for dx in 0..4 {
            for dy in 0..4 {
                let (x, y) = ((cx as i32 + dx) as u32, (cy as i32 + dy) as u32);
                if x < req.width && y < req.height {
                    img.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
                }
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn call_full(&mut self, tool: &str, args: Value) -> Result<(String, usize), String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let mut capture = fake_capture;
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap().map(|content| {
            let pngs = content
                .iter()
                .filter(|c| matches!(c, ToolContent::Png(_)))
                .count();
            let text = content
                .into_iter()
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    ToolContent::Json(v) => Some(v.to_string()),
                    ToolContent::Png(_) => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            (text, pngs)
        })
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<String, String> {
        self.call_full(tool, args).map(|(t, _)| t)
    }
}

#[test]
fn ai_drives_debug_tools_through_mcp() {
    let base = std::env::temp_dir().join(format!("se_mcp_debug_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let assets = base.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    let mut rig = Rig {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        assets,
    };
    let id = rig
        .call(
            "create_entity",
            json!({"components": {"Name": "caisse", "Transform": {"translation": [2, 1]}}}),
        )
        .unwrap();
    assert!(id.contains("\"id\""), "{id}");

    // Profileur : sans boucle de jeu, on simule deux images notées par l'application.
    rig.call("profile_start", json!({})).unwrap();
    let profiler = rig
        .engine
        .world
        .resource::<se_debug::ProfilerHandle>()
        .clone();
    for _ in 0..2 {
        profiler.begin_frame();
        {
            let _s = profiler.scope("logique");
        }
        profiler.record_gpu(Some(0.5));
        profiler.end_frame();
    }
    let stats = rig.call("profile_stop", json!({})).unwrap();
    assert!(
        stats.contains("logique") && stats.contains("2 image(s)"),
        "{stats}"
    );
    assert!(
        rig.call("gpu_timings", json!({}))
            .unwrap()
            .contains("0.500 ms")
    );
    let export = rig
        .call("export_profile", json!({"name": "essai"}))
        .unwrap();
    assert!(export.contains("profiles/essai.json"), "{export}");
    let trace: Value =
        serde_json::from_str(&std::fs::read_to_string(base.join("profiles/essai.json")).unwrap())
            .unwrap();
    assert!(trace["traceEvents"].as_array().unwrap().len() > 3);
    // Annulable comme toute commande.
    rig.call("undo", json!({})).unwrap();
    assert!(!base.join("profiles/essai.json").exists());

    // Golden : référence, contrôle identique, puis entité déplacée → différence + diff.
    let (_, pngs) = rig
        .call_full(
            "golden_capture",
            json!({"name": "scene", "width": 64, "height": 48}),
        )
        .unwrap();
    assert_eq!(pngs, 1);
    assert!(base.join("golden/scene.png").is_file());
    let shots = se_mcp::golden_shots(&base).unwrap();
    assert_eq!(shots.len(), 1);
    assert_eq!((shots[0].request.width, shots[0].request.height), (64, 48));
    assert!(shots[0].scene.is_file());
    let again = rig
        .call("golden_capture", json!({"name": "scene"}))
        .unwrap_err();
    assert!(again.contains("confirm"), "{again}");
    let (ok, pngs) = rig
        .call_full("golden_check", json!({"name": "scene"}))
        .unwrap();
    assert!(ok.contains("conforme"), "{ok}");
    assert_eq!(pngs, 0);
    rig.call(
        "set_component",
        json!({"id": 1, "name": "Transform", "value": {"translation": [-3, -2]}}),
    )
    .unwrap();
    let (bad, pngs) = rig
        .call_full("golden_check", json!({"name": "scene"}))
        .unwrap();
    assert!(
        bad.contains("DIFFÉRENT") && bad.contains("32 pixel"),
        "{bad}"
    );
    assert_eq!(pngs, 1, "l'image de diff est renvoyée à l'IA");
    assert!(base.join("golden/scene.diff.png").is_file());
    let missing = rig
        .call("golden_check", json!({"name": "autre"}))
        .unwrap_err();
    assert!(missing.contains("scene"), "{missing}");

    // Perf : référence par ticks, puis contrôle sans régression.
    let made = rig
        .call("perf_baseline", json!({"name": "ticks", "ticks": 50}))
        .unwrap();
    assert!(made.contains("perf/ticks.seperf"), "{made}");
    let check = rig
        .call(
            "perf_check",
            json!({"name": "ticks", "ticks": 50, "threshold_pct": 1000}),
        )
        .unwrap();
    assert!(check.contains("aucune régression"), "{check}");
    // Régression artificielle : la référence est rendue 100 fois plus rapide.
    let path = base.join("perf/ticks.seperf");
    let mut baseline = se_debug::PerfBaseline::load(&path).unwrap();
    for m in baseline.metrics.values_mut() {
        m.mean_ms = (m.mean_ms / 100.0).max(1e-6);
    }
    let mut slow_engine_samples = baseline.clone();
    for m in slow_engine_samples.metrics.values_mut() {
        m.mean_ms += 1.0;
    }
    baseline.save(&path).unwrap();
    let report = se_debug::PerfReport::compare(&baseline, &slow_engine_samples, 15.0);
    assert!(!report.passed && report.summary().contains("tick"));

    // Crash : rapport écrit par le crochet, relu par l'IA.
    let crashes = base.join("crashes");
    se_debug::crash::install("editor", "0.1.0", &crashes);
    let report = se_debug::crash::build_report("boum".into(), Some("main.rs:1:1".into()));
    se_debug::crash::write_report_to(&crashes, &report).unwrap();
    let list = rig.call("list_crashes", json!({})).unwrap();
    assert!(list.contains("boum"), "{list}");
    let file = se_debug::crash::list_crashes(&crashes)[0].file.clone();
    let read = rig.call("read_crash", json!({"file": file})).unwrap();
    assert!(
        read.contains("main.rs:1:1") && read.contains("backtrace"),
        "{read}"
    );

    let _ = std::fs::remove_dir_all(base);
}
