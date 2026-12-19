//! Phase 59 : outils cinématique / photo / replay sans GPU (capture factice en PNG).

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_command::{CommandHistory, EntityId, entity_by_id};
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    shots: Vec<ScreenshotRequest>,
}

fn fake_png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([180, 90, 40, 255]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

impl Session {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("se_cine_tools_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            root,
            shots: Vec::new(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let shots = &mut self.shots;
        let mut capture = |_: &mut Engine, req: &ScreenshotRequest| {
            shots.push(*req);
            Ok(fake_png(req.width, req.height))
        };
        let root = self.root.clone();
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn x_of(&mut self, id: u64) -> f32 {
        let e = entity_by_id(&mut self.engine.world, EntityId(id)).unwrap();
        self.engine
            .world
            .get::<se_ecs::Transform>(e)
            .unwrap()
            .translation
            .x
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn text(content: &[ToolContent]) -> String {
    content
        .iter()
        .filter_map(|c| match c {
            ToolContent::Text(t) => Some(t.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn exists(p: &Path) -> bool {
    p.exists()
}

#[test]
fn cinematic_keys_preview_export_and_readable_errors() {
    let mut s = Session::new("cine");
    s.call(
        "create_entity",
        json!({"components": {"Name": "balle", "Transform": {"translation": [0, 0]}}}),
    )
    .unwrap();
    s.call(
        "cine_create",
        json!({"path": "cine/a.secine", "duration": 4, "fps": 5}),
    )
    .unwrap();
    let err = s
        .call(
            "cine_create",
            json!({"path": "cine/a.secine", "duration": 4}),
        )
        .unwrap_err();
    assert!(err.contains("confirmation requise"), "{err}");

    s.call(
        "cine_add_key",
        json!({"path": "cine/a.secine", "keys": [
            {"target": "balle", "component": "Transform", "field": "translation", "t": 0, "value": [0, 0]},
            {"target": "balle", "component": "Transform", "field": "translation", "t": 4, "value": [8, 0], "ease": "smoothstep"},
            {"camera": "center", "t": 0, "value": [0, 0]},
            {"camera": "view_height", "t": 0, "value": 10},
            {"event": "départ", "t": 0.1}
        ]}),
    )
    .unwrap();
    let err = s
        .call("cine_add_key", json!({"path": "cine/a.secine", "target": "balle", "component": "Transform", "t": 1, "value": 1, "ease": "rebond"}))
        .unwrap_err();
    assert!(err.contains("courbes : linear, ease_in"), "{err}");
    let err = s
        .call("cine_add_key", json!({"path": "cine/a.secine", "target": "fantome", "component": "Transform", "field": "translation", "t": 1, "value": [1, 1]}))
        .unwrap();
    // La clé est acceptée ; l'erreur arrive à l'évaluation, avec la liste des entités.
    assert!(text(&err).contains("clé(s) ajoutée(s)"));
    let err = s
        .call("cine_preview", json!({"path": "cine/a.secine", "t": 2}))
        .unwrap_err();
    assert!(
        err.contains("entité « fantome » introuvable ; entités nommées : balle (1)"),
        "{err}"
    );

    // Retire la piste fautive en réécrivant le fichier (annulation de la dernière clé).
    s.call("undo", json!({})).unwrap();
    let list = s.call("cine_list", json!({})).unwrap();
    assert!(text(&list).contains("cine/a.secine"));

    let shot = s
        .call(
            "cine_preview",
            json!({"path": "cine/a.secine", "t": 2, "width": 64, "height": 32}),
        )
        .unwrap();
    assert!(matches!(shot[0], ToolContent::Png(_)));
    assert_eq!(s.shots.last().unwrap().center, Some([0.0, 0.0]));
    assert!(s.x_of(1).abs() < 1e-6, "aperçu sans effet durable");

    let out = s
        .call("cine_export_video", json!({"path": "cine/a.secine", "output": "videos/a.avi", "width": 32, "height": 16, "mp4": false, "grain": 0.2}))
        .unwrap();
    let info = se_cine::inspect_avi(&std::fs::read(s.path("videos/a.avi")).unwrap()).unwrap();
    assert_eq!((info.frames, info.fps, info.width), (20, 5, 32));
    assert!(text(&out).contains("\"départ\""), "{}", text(&out));
    assert!(s.x_of(1).abs() < 1e-6, "monde restauré après l'export");
    // L'export est annulable (le fichier disparaît).
    s.call("undo", json!({})).unwrap();
    assert!(!exists(&s.path("videos/a.avi")));

    let photo = s.call("photo_save", json!({"output": "photos/p.png", "width": 40, "height": 20, "center": [1, 2], "view_height": 5, "monochrome": true})).unwrap();
    assert!(matches!(photo[0], ToolContent::Png(_)));
    let img = image::open(s.path("photos/p.png")).unwrap().to_rgba8();
    let p = img.get_pixel(20, 10);
    assert!(p[0] == p[1] && p[1] == p[2], "noir et blanc : {p:?}");
}

#[test]
fn replay_records_continuously_then_seeks_with_undo() {
    let mut s = Session::new("replay");
    s.call(
        "create_entity",
        json!({"components": {"Name": "balle", "Transform": {"translation": [0, 0]}}}),
    )
    .unwrap();
    s.call("pause", json!({})).unwrap();
    s.call("replay_record", json!({"path": "replays/r.sereplay"}))
        .unwrap();
    let err = s
        .call("replay_record", json!({"path": "replays/r2.sereplay"}))
        .unwrap_err();
    assert!(err.contains("déjà en cours"), "{err}");
    for x in 1..=5 {
        s.call(
            "set_component",
            json!({"id": 1, "name": "Transform", "value": {"translation": [x, 0]}}),
        )
        .unwrap();
        s.call("step", json!({"n": 1})).unwrap();
    }
    s.call("create_entity", json!({"components": {"Name": "tard"}}))
        .unwrap();
    s.call("step", json!({"n": 1})).unwrap();
    let stop = s.call("replay_stop", json!({})).unwrap();
    assert!(text(&stop).contains("6 tick(s)"), "{}", text(&stop));

    let info = s
        .call("cine_list", json!({"path": "replays/r.sereplay"}))
        .unwrap();
    assert!(
        text(&info).contains("\"entities_at_end\": 2"),
        "{}",
        text(&info)
    );

    // Tick 2 : x = 3, l'entité « tard » n'existe pas encore.
    s.call(
        "replay_play",
        json!({"path": "replays/r.sereplay", "tick": 2}),
    )
    .unwrap();
    assert!((s.x_of(1) - 3.0).abs() < 1e-6);
    assert!(entity_by_id(&mut s.engine.world, EntityId(2)).is_err());
    let err = s
        .call(
            "replay_play",
            json!({"path": "replays/r.sereplay", "tick": 99}),
        )
        .unwrap_err();
    assert!(err.contains("ticks 0 à 5"), "{err}");
    // Undo : retour à l'état d'avant le saut.
    s.call("undo", json!({})).unwrap();
    assert!((s.x_of(1) - 5.0).abs() < 1e-6);
    assert!(entity_by_id(&mut s.engine.world, EntityId(2)).is_ok());

    // Enregistrement synchrone de N ticks.
    let rec = s
        .call(
            "replay_record",
            json!({"path": "replays/r.sereplay", "ticks": 10, "confirm": true}),
        )
        .unwrap();
    assert!(text(&rec).contains("10 tick(s)"), "{}", text(&rec));
}
