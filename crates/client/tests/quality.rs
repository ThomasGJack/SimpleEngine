//! Validation phase 24 : agrandissement FSR 1, résolution dynamique et ray tracing,
//! pilotés uniquement par MCP. Le ray tracing s'active sur un GPU compatible et se coupe
//! proprement ailleurs (erreur lisible pour le path tracing).
//! Rendu GPU réel ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter};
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
    root: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.root.clone();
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

    fn create(&mut self, components: Value) -> u64 {
        let reply = self
            .call("create_entity", json!({ "components": components }))
            .unwrap();
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => v["id"].as_u64(),
                ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok()?["id"].as_u64(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    fn shot(&mut self, name: &str) -> Result<ImageData, String> {
        let reply = self.call(
            "screenshot",
            json!({"width": 480, "height": 270, "eye": [0, 2.5, 7], "look_at": [0, 1, 0]}),
        )?;
        let png = reply
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes),
                _ => None,
            })
            .unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Ok(ImageData::from_png_bytes(&png, name).unwrap())
    }
}

fn mean(image: &ImageData) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    for p in image.rgba().as_chunks::<4>().0 {
        for k in 0..3 {
            sum[k] += f64::from(p[k]);
        }
    }
    let n = (image.rgba().len() / 4) as f64;
    sum.map(|s| (s / n) as f32)
}

fn session() -> Session {
    Session {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        capturer: Capturer::new(assets(), TextureFilter::Linear),
        root: assets(),
    }
}

fn first_shot(s: &mut Session, name: &str) -> Option<ImageData> {
    match s.shot(name) {
        Ok(image) => Some(image),
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            None
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    }
}

/// Sol + lumière : base commune des scènes de test.
fn stage(s: &mut Session) {
    s.create(json!({
        "Name": "sol",
        "Model3d": {"model": "@plan", "tint": [0.35, 0.35, 0.37, 1.0]},
        "Transform3d": {"translation": [0, 0, 0], "scale": [40, 1, 40]}
    }));
    s.create(json!({
        "Name": "soleil",
        "DirectionalLight": {"direction": [-0.4, -1.0, -0.5], "intensity": 3.0}
    }));
}

fn json_of(reply: &[ToolContent]) -> Value {
    reply
        .iter()
        .find_map(|c| match c {
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok(),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

fn save(name: &str, reply: &[ToolContent]) -> ImageData {
    let png = reply
        .iter()
        .find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes.clone()),
            _ => None,
        })
        .unwrap();
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
    }
    ImageData::from_png_bytes(&png, name).unwrap()
}

/// Validation phase 24 : l'IA lit les capacités du GPU, règle FSR 1 et la résolution
/// dynamique, demande les ombres ray tracées et une capture en path tracing ;
/// tout est annulable et le ray tracing se coupe proprement sans GPU compatible.
#[test]
fn ai_sets_fsr_and_ray_tracing_through_mcp() {
    let mut s = session();
    stage(&mut s);
    s.create(json!({
        "Name": "caisse",
        "Model3d": {"model": "@cube", "tint": [0.8, 0.3, 0.25, 1.0]},
        "Transform3d": {"translation": [0, 0.75, 0], "scale": [1.5, 1.5, 1.5]}
    }));
    let Some(full) = first_shot(&mut s, "q24_pleine") else {
        return;
    };

    let caps = json_of(&s.call("get_render_capabilities", json!({})).unwrap());
    assert!(caps["gpu"].is_string(), "{caps}");
    assert_eq!(
        caps["upscalers"],
        json!(["off", "bilinear", "fsr", "temporal"]),
        "{caps}"
    );
    let ray_query = caps["ray_traced_shadows"].as_bool().unwrap();
    let path_tracing = caps["path_tracing"].as_bool().unwrap();

    // FSR 1 à 50 % : image toujours éclairée et proche de la pleine résolution.
    let reply = s
        .call(
            "set_upscaling",
            json!({"upscaler": "fsr", "render_scale": 0.5, "sharpness": 0.9}),
        )
        .unwrap();
    assert_eq!(json_of(&reply)["render_quality"]["upscaler"], "fsr");
    let fsr = s.shot("q24_fsr50").unwrap();
    let (a, b) = (mean(&full), mean(&fsr));
    for k in 0..3 {
        assert!(
            (a[k] - b[k]).abs() < 12.0,
            "FSR change trop l'image : {a:?} / {b:?}"
        );
    }
    // Valeur hors bornes : erreur lisible, rien ne change.
    let err = s
        .call(
            "set_upscaling",
            json!({"upscaler": "fsr", "render_scale": 3}),
        )
        .unwrap_err();
    assert!(err.contains("render_scale"), "{err}");
    let err = s
        .call("set_upscaling", json!({"upscaler": "dlss"}))
        .unwrap_err();
    assert!(err.contains("fsr"), "{err}");
    // Résolution dynamique.
    let reply = s
        .call(
            "set_upscaling",
            json!({"upscaler": "fsr", "target_fps": 60, "min_scale": 0.5}),
        )
        .unwrap();
    assert_eq!(json_of(&reply)["render_quality"]["target_fps"], 60.0);

    // Ombres ray tracées : actives seulement si le GPU le permet.
    let reply = json_of(
        &s.call("set_raytracing", json!({"mode": "shadows"}))
            .unwrap(),
    );
    assert_eq!(reply["active"].as_bool(), Some(ray_query), "{reply}");
    let rt = s.shot("q24_rt_ombres").unwrap();
    assert!(
        mean(&rt)[0] > 40.0,
        "rendu RT trop sombre : {:?}",
        mean(&rt)
    );

    // Path tracing : image éclairée, ou erreur explicite sans ray tracing matériel.
    let reply = s.call(
        "screenshot_path_traced",
        json!({"width": 480, "height": 270, "eye": [0, 2.5, 7], "look_at": [0, 1, 0],
               "samples": 16, "bounces": 1}),
    );
    match reply {
        Ok(content) => {
            assert!(path_tracing, "path tracing réussi alors que annoncé absent");
            let traced = save("q24_path_tracing", &content);
            assert!(mean(&traced)[0] > 40.0, "{:?}", mean(&traced));
        }
        Err(err) => {
            assert!(!path_tracing, "path tracing annoncé mais en échec : {err}");
            assert!(err.contains("indisponible"), "{err}");
        }
    }
    // La capture suivante reste classique.
    s.shot("q24_apres").unwrap();

    // Annulation : retour au réglage précédent (pas d'ombres RT).
    s.call("undo", json!({})).unwrap();
    let caps = json_of(&s.call("get_render_capabilities", json!({})).unwrap());
    assert_eq!(caps["render_quality"]["raytracing"], "auto", "{caps}");
    eprintln!(
        "{} : ombres RT {ray_query}, path tracing {path_tracing}",
        caps["gpu"]
    );
}
