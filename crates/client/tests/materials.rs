//! Validation phase 23 : matériaux étendus, décalques, particules GPU et styles de rendu,
//! pilotés uniquement par MCP ; une capture par étape.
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

fn region_stats(
    image: &ImageData,
    x: std::ops::Range<usize>,
    y: std::ops::Range<usize>,
) -> [f32; 3] {
    let w = image.width() as usize;
    let mut sum = [0.0f64; 3];
    let mut n = 0.0;
    for row in y {
        for col in x.clone() {
            let p = &image.rgba()[(row * w + col) * 4..][..3];
            for k in 0..3 {
                sum[k] += f64::from(p[k]);
            }
            n += 1.0;
        }
    }
    sum.map(|v| (v / n) as f32)
}

/// Validation phase 23 : l'IA crée « métal rouillé » et « feu magique bleu » par MCP,
/// écrit un shader de lave, puis essaie les styles de rendu ; captures vérifiées.
#[test]
fn ai_creates_rusty_metal_and_blue_magic_fire_through_mcp() {
    let root = std::env::temp_dir().join(format!("se_phase23_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut s = session();
    s.root = root.clone();
    s.capturer = Capturer::new(root.clone(), TextureFilter::Linear);
    stage(&mut s);
    let cube = s.create(json!({
        "Name": "caisse",
        "Model3d": {"model": "@cube"},
        "Transform3d": {"translation": [-1.4, 0.75, 0], "scale": [1.5, 1.5, 1.5]}
    }));
    let reply = s
        .call(
            "material_from_text",
            json!({"id": cube, "text": "métal rouillé"}),
        )
        .unwrap();
    assert!(format!("{reply:?}").contains("rouille"));
    s.call(
        "effect_from_text",
        json!({"text": "feu magique bleu", "position": [0.3, 0.05, 1.2]}),
    )
    .unwrap();
    // Mot inconnu : erreur lisible.
    let err = s
        .call("effect_from_text", json!({"text": "licorne"}))
        .unwrap_err();
    assert!(err.contains("aucun mot reconnu"), "{err}");

    // Shader de surface : erreur avec ligne, puis version valide écrite et utilisée.
    let bad = s
        .call(
            "check_shader",
            json!({"source": "fn surface(s: Surface) -> Surface {\n  return t;\n}"}),
        )
        .unwrap();
    assert!(
        format!("{reply:?}{bad:?}").contains("\\\"line\\\": 2"),
        "{bad:?}"
    );
    s.call(
        "write_shader",
        json!({"path": "shaders/lave.wgsl", "source": se_shader::EXAMPLE}),
    )
    .unwrap();
    let lava = s.create(json!({
        "Name": "rocher de lave",
        "Model3d": {"model": "@cube"},
        "Transform3d": {"translation": [1.6, 0.5, 0.5]},
        "Material3d": {"shader": "shaders/lave.wgsl"}
    }));
    assert!(lava > 0);
    s.call("pause", json!({})).unwrap();
    let Some(image) = first_shot(&mut s, "phase23_materiaux") else {
        return;
    };
    // Rouille : orangé (rouge > bleu) et variée sur la face du cube.
    let rust = region_stats(&image, 150..210, 120..180);
    assert!(rust[0] > rust[2] + 15.0, "rouille pas orangée : {rust:?}");
    // Feu bleu : au-dessus de l'émetteur, bleu dominant et lumineux.
    let fire = region_stats(&image, 225..270, 100..160);
    assert!(
        fire[2] > fire[0] && fire[2] > 150.0,
        "feu pas bleu : {fire:?}"
    );
    // Lave : rouge/orange émissif.
    let hot = region_stats(&image, 300..340, 150..190);
    assert!(hot[0] > hot[2], "lave pas chaude : {hot:?}");

    let mut previous = mean(&image);
    for style in ["toon", "ps1", "painted"] {
        s.call("set_render_style", json!({"style": style})).unwrap();
        let shot = s.shot(&format!("phase23_style_{style}")).unwrap();
        let m = mean(&shot);
        let d: f32 = (0..3).map(|k| (m[k] - previous[k]).abs()).sum();
        let px: usize = shot
            .rgba()
            .iter()
            .zip(image.rgba())
            .filter(|(a, b)| a.abs_diff(**b) > 24)
            .count();
        // Seuil abaissé avec le pipeline HDR (phase 19) : l'anticrénelage adoucit déjà les
        // bords, donc le style « peint » en change un peu moins (≈ 1800 px sur 480×270 avec
        // lavapipe, ≈ 1430 sur une RTX 5070 Ti sous Windows, phase 103).
        assert!(
            px > 1000,
            "style {style} sans effet visible ({px} px, écart {d})"
        );
        previous = m;
    }
    s.call("set_render_style", json!({"style": "realistic"}))
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn materials_particles_decals_and_styles_render() {
    let mut s = session();
    stage(&mut s);
    s.create(json!({
        "Name": "cube rouillé",
        "Model3d": {"model": "@cube"},
        "Transform3d": {"translation": [-1.4, 0.75, 0], "scale": [1.5, 1.5, 1.5]},
        "Material3d": {"base_color": [0.55, 0.56, 0.58, 1], "metallic": 1, "roughness": 0.35,
                       "pattern": "rust", "pattern_amount": 0.55, "pattern_scale": 3}
    }));
    s.create(json!({
        "Name": "verre",
        "Model3d": {"model": "@cube"},
        "Transform3d": {"translation": [1.4, 0.75, 0]},
        "Material3d": {"shading": "glass", "base_color": [0.6, 0.8, 1.0, 1], "opacity": 0.3,
                       "outline": 0.03, "outline_color": [0, 0, 0]}
    }));
    s.create(json!({
        "Name": "tache",
        "Transform3d": {"translation": [0, 0, 1.5]},
        "Decal3d": {"size": [2, 2, 2], "shape": "scorch"}
    }));
    s.create(json!({
        "Name": "feu bleu",
        "Transform3d": {"translation": [0, 0.1, 1.5]},
        "ParticleEmitter": {"rate": 400, "shape": "disk", "radius": 0.3, "gravity": [0, 1.5, 0],
                            "direction": [0, 1, 0], "turbulence": 1.0,
                            "color_start": [0.2, 0.5, 1.0, 1], "color_end": [0.1, 0.1, 0.9, 0],
                            "intensity": 3.0}
    }));
    s.call("pause", json!({})).unwrap();
    let Some(real) = first_shot(&mut s, "materiaux") else {
        return;
    };
    let [r, g, b] = mean(&real);
    eprintln!("moyenne {r} {g} {b}");
    let env = s.create(json!({"Name": "style", "RenderStyle": {"style": "toon"}}));
    let toon = s.shot("style_toon").unwrap();
    for style in ["ps1", "painted"] {
        s.call(
            "set_component",
            json!({"id": env, "name": "RenderStyle", "value": {"style": style}}),
        )
        .unwrap();
        s.shot(&format!("style_{style}")).unwrap();
    }
    let d: f32 = (0..3)
        .map(|k| (mean(&real)[k] - mean(&toon)[k]).abs())
        .sum();
    eprintln!("écart toon {d}");
}
