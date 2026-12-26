//! Phase 175 : réglage automatique demandé par MCP, mesuré sur une petite scène, gardé dans un
//! fichier, appliqué au rendu, derrière les choix du joueur.
//!
//! Demande un GPU (matériel ou logiciel) ; sans GPU le test est ignoré, sauf si `SE_REQUIRE_GPU=1`.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use client::auto_tune::{AutoTuner, set_dir, store};
use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{AutoTune, RenderInfo};
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

const SCENE: &str = "scenes/essai.sescene";

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    assets: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.assets.clone();
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = rx.blocking_recv().unwrap()?;
        Ok(content
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Json(v) => Some(v),
                ToolContent::Png(_) => None,
            })
            .unwrap_or_default())
    }

    /// Réglages de la dernière image, après une capture.
    fn drawn(&mut self) -> Result<Value, String> {
        self.call("screenshot", json!({ "width": 96, "height": 54 }))?;
        Ok(self.engine.world.resource::<RenderInfo>().effective.clone())
    }

    fn tune(&mut self, tuner: &mut AutoTuner) -> Value {
        let started = Instant::now();
        loop {
            tuner.step(&mut self.engine, Some((96, 54)));
            let status = self.call("auto_tune_status", json!({})).unwrap();
            if status["running"].is_null() && status["waiting"] == json!(false) {
                eprintln!("réglage en {:.1} s", started.elapsed().as_secs_f32());
                return status;
            }
            assert!(started.elapsed() < Duration::from_secs(400), "{status}");
        }
    }
}

fn scene() -> Value {
    json!({ "version": 1, "entities": [
        { "components": {
            "Name": "caméra",
            "Transform3d": { "translation": [0.0, 1.6, 4.0] },
            "Camera3d": { "fov": 60.0, "target": [0.0, 0.8, 0.0] } } },
        { "components": { "Name": "soleil", "DirectionalLight": {
            "direction": [-0.4, -1.0, -0.6], "intensity": 3.0 } } },
        { "components": { "Name": "tonneau", "Transform3d": {},
            "Model3d": { "model": "models/tonneau.glb" } } },
        { "components": { "Name": "rendu", "RenderSettings": { "ssr": { "enabled": false } } } }
    ] })
}

fn session(dir: &Path) -> Session {
    let assets = dir.join("assets");
    std::fs::create_dir_all(assets.join("scenes")).unwrap();
    std::fs::create_dir_all(assets.join("models")).unwrap();
    let engine_assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    std::fs::copy(
        engine_assets.join("models/tonneau.glb"),
        assets.join("models/tonneau.glb"),
    )
    .unwrap();
    std::fs::write(assets.join(SCENE), scene().to_string()).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    engine.load_scene(assets.join(SCENE)).unwrap();
    se_script_api::start_scenes(
        &mut engine.world,
        &engine.registry,
        &assets,
        Some(&assets.join(SCENE)),
        None,
    );
    Session {
        engine,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        capturer: Capturer::new(&assets, TextureFilter::Linear),
        assets,
    }
}

#[test]
fn the_game_is_tuned_by_mcp_kept_and_applied() {
    let dir = std::env::temp_dir().join(format!("se-reglage-auto-{}", std::process::id()));
    let mut s = session(&dir);
    let error = s.call("auto_tune", json!({})).unwrap_err();
    assert!(error.contains("éditeur"), "{error}");

    let player = dir.join("joueur");
    assert_eq!(set_dir(&mut s.engine.world, &player, true), None);
    let assets = s.assets.clone();
    let mut tuner = AutoTuner::new(&mut s.engine.world, &assets);
    if let Err(e) = s.drawn() {
        assert_ne!(std::env::var("SE_REQUIRE_GPU").as_deref(), Ok("1"), "{e}");
        eprintln!("test GPU ignoré : {e}");
        return;
    }
    let error = s.call("auto_tune", json!({ "fps": 2 })).unwrap_err();
    assert!(error.contains("10 à 500"), "{error}");
    s.call("auto_tune", json!({ "scenes": ["absente"] }))
        .unwrap();
    let status = s.tune(&mut tuner);
    let error = status["error"].as_str().unwrap();
    assert!(error.contains(SCENE), "{error}");

    // Une carte simulée par le processeur ne tient rien : peu de temps suffit pour tout traverser.
    let view = json!({ "eye": [0, 1.6, 4], "look_at": [0, 0.8, 0] });
    s.call(
        "auto_tune",
        json!({ "fps": 500, "seconds": 12, "width": 96, "height": 54, "views": [view] }),
    )
    .unwrap();
    let error = s.call("auto_tune", json!({})).unwrap_err();
    assert!(error.contains("en cours"), "{error}");
    let status = s.tune(&mut tuner);
    assert_eq!(status["error"], Value::Null, "{status}");
    let found = &status["report"]["scenes"][0];
    eprintln!("{found:#}");
    assert_eq!(found["scene"], json!(SCENE));
    assert_eq!(found["presets"].as_object().unwrap().len(), 4);
    assert!(!found["why"].as_array().unwrap().is_empty());
    assert_eq!(status["kept"][0]["scene"], json!(SCENE));

    // Le fichier se relit, et ses réglages sont ceux de l'image.
    let kept = store::Store::load(&player.join(store::TUNED_FILE)).unwrap();
    let entry = &kept.scenes[SCENE];
    let quality = serde_json::to_value(entry.settings.quality).unwrap();
    let drawn = s.drawn().unwrap();
    assert_eq!(drawn["quality"], quality);
    assert_eq!(drawn["ssr"]["enabled"], json!(false), "choix du créateur");

    // Une nouvelle partie les retrouve ; le jeu lui-même n'a pas changé.
    let mut again = session(&dir);
    set_dir(&mut again.engine.world, &player, true);
    assert_eq!(again.drawn().unwrap(), drawn);
    let mut creator = session(&dir);
    set_dir(&mut creator.engine.world, &player, false);
    let plain = creator.drawn().unwrap();

    // Oublier rend la qualité du jeu.
    s.call("auto_tune_stop", json!({ "forget": true })).unwrap();
    tuner.step(&mut s.engine, None);
    assert!(!player.join(store::TUNED_FILE).exists());
    assert_eq!(s.engine.world.resource::<AutoTune>().kept, None);
    assert_eq!(s.drawn().unwrap(), plain);
    std::fs::remove_dir_all(&dir).unwrap();
}
