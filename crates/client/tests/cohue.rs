//! **Validation phase 81 (Cohue)** : l'IA crée par MCP 1000 passants tous différents
//! (apparence, tenue, taille, carrure), ils se promènent avec la démarche « Allure
//! simplifié » (clip et vitesse de lecture d'après le déplacement, pied d'appui à la vitesse
//! du sol), et toute la foule est rendue sur le GPU (aucune pose CPU, LOD, imposteurs
//! recolorés) en quelques appels de dessin. La mesure de 60 FPS sur GPU moyen se fait avec
//! `cargo run -p client --release --example crowd -- --count 1000 --unique --bench 600`.
//!
//! Rendu GPU réel (lavapipe en CI). Sans GPU : la partie rendu est ignorée, sauf si
//! `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre `cohue_1000.png` et
//! `cohue_retouche.png`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = assets();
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
        rx.blocking_recv().unwrap()
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        let reply = self.call(tool, args).unwrap();
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap()
    }

    fn screenshot(&mut self, name: &str) -> Option<Vec<u8>> {
        let reply = match self.call("screenshot", json!({"width": 1280, "height": 720})) {
            Ok(reply) => reply,
            Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {err}");
                return None;
            }
            Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
        };
        let png = reply.into_iter().find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        })?;
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Some(png)
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn thousand_unique_characters_stroll_with_simplified_allure() {
    let mut engine = Engine::new(20.0).unwrap();
    se_anim::install_anim(&mut engine, assets(), true).unwrap();
    let mut session = Session {
        engine,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        capturer: Capturer::new(assets(), TextureFilter::Linear),
    };
    let created = session.json("crowd_spawn_unique", json!({"count": 1000, "seed": 81}));
    assert_eq!(created["count"], 1000, "{created}");

    // Tous différents : apparence (peau, cheveux, vêtements, taille, carrure) + tenue.
    let unique = session.json("crowd_uniqueness", json!({}));
    assert_eq!(unique["total"], 1000, "{unique}");
    assert_eq!(unique["unique"], 1000, "{unique}");

    // Démarche : 6 s de promenade.
    for _ in 0..120 {
        session.engine.tick();
    }
    let world = &mut session.engine.world;
    let mut query = world.query::<(
        &se_anim::Stroll,
        &se_anim::CrowdGait,
        &se_ecs::Animator,
        &se_ecs::Model3d,
    )>();
    let assets_root = assets();
    let skel = se_anim::load_skeleton_glb(&assets_root.join("models/personnage_lod0.glb")).unwrap();
    let walk =
        se_anim::natural_speed(&skel, &skel.clips[skel.clip_index("marche").unwrap()]).unwrap();
    let (mut walkers, mut idle, mut matched) = (0, 0, 0);
    let mut rates: Vec<f32> = Vec::new();
    for (stroll, gait, animator, _) in query.iter(world) {
        let moving =
            stroll.speed > 0.0 && (stroll.pause == 0.0 || stroll.time % 20.0 >= stroll.pause + 1.5);
        if stroll.speed == 0.0 {
            assert_eq!(animator.clip, "repos", "immobile : {gait:?}");
            idle += 1;
        } else if moving {
            assert_eq!(animator.clip, "marche", "{gait:?}");
            walkers += 1;
            rates.push(animator.speed);
            // Pas de glissement : le pied d'appui avance à la vitesse du sol.
            if animator.speed > 0.56 && animator.speed < 1.69 {
                let ground = walk * animator.speed;
                assert!(
                    (ground - gait.speed).abs() / gait.speed < 0.12,
                    "sol {ground} / marche {}",
                    gait.speed
                );
                matched += 1;
            }
        }
    }
    assert!(
        walkers > 500 && idle > 20,
        "{walkers} marcheurs, {idle} immobiles"
    );
    assert!(matched > walkers / 2, "{matched} / {walkers}");
    rates.sort_by(f32::total_cmp);
    assert!(
        rates[rates.len() - 1] - rates[0] > 0.3,
        "vitesses de lecture variées : {rates:?}"
    );

    // Rendu GPU : tout sur le chemin foule, quelques appels de dessin.
    let Some(_) = session.screenshot("cohue_1000") else {
        return;
    };
    let stats = session.json("crowd_stats", json!({}));
    println!("{stats}");
    assert_eq!(stats["total"], 1000, "{stats}");
    assert_eq!(
        stats["cpu_pose_samples"], 0,
        "aucune pose calculée sur le CPU"
    );
    assert!(stats["draw_calls"].as_u64().unwrap() <= 32, "{stats}");
    assert!(
        stats["per_level"][3].as_u64().unwrap() > 0,
        "imposteurs présents : {stats}"
    );

    // L'IA retouche une apparence, puis annule.
    let id = 1;
    let look = session.json(
        "crowd_look_set",
        json!({"id": id, "look": {"top": [0.9, 0.1, 0.1], "height": 1.15}}),
    );
    assert_eq!(look["height"], 1.15, "{look}");
    let err = session
        .call("crowd_look_set", json!({"id": id, "look": {"taille": 2}}))
        .unwrap_err();
    assert!(err.contains("height"), "{err}");
    session.screenshot("cohue_retouche");
    session.call("undo", json!({})).unwrap();
}
