//! Validation phase 74 (Alliage) : l'IA crée « voiture rouge vernie, rouillée sur le bas,
//! couverte de poussière » par MCP et la vérifie par capture.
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
            json!({"width": 480, "height": 270, "eye": [4.6, 1.4, 0.0], "look_at": [0, 0.45, 0]}),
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

fn saturation(c: [f32; 3]) -> f32 {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    (max - min) / max.max(1.0)
}

/// Validation phase 74 : voiture rouge vernie, rouillée sur le bas, poussiéreuse, créée
/// par MCP à partir du texte ; comparée par capture à la même voiture rouge sans couches.
#[test]
fn ai_creates_red_varnished_rusty_dusty_car_through_mcp() {
    let mut s = session();
    stage(&mut s);
    let car = s.create(json!({
        "Name": "voiture",
        "Model3d": {"model": "models/vehicles/car.glb"},
        "Transform3d": {"translation": [0, 0.5, 0]}
    }));
    // Référence : la même voiture, rouge, sans couches.
    s.call("material_from_text", json!({"id": car, "text": "rouge"}))
        .unwrap();
    let Some(plain) = first_shot(&mut s, "voiture_rouge") else {
        return;
    };

    let reply = s
        .call(
            "layered_material_from_text",
            json!({"id": car, "text": "voiture rouge vernie, rouillée sur le bas, couverte de poussière"}),
        )
        .unwrap();
    let text = format!("{reply:?}");
    assert!(
        text.contains("varnish") && text.contains("rust") && text.contains("dust"),
        "{text}"
    );
    let layered = s.shot("voiture_vernie_rouillee_poussiereuse").unwrap();

    // Zones de la carrosserie (vue de côté) : bas de caisse et flanc haut.
    let (x, low, high) = (130..350, 160..178, 118..136);
    let plain_low = region_stats(&plain, x.clone(), low.clone());
    let plain_high = region_stats(&plain, x.clone(), high.clone());
    let lay_low = region_stats(&layered, x.clone(), low);
    let lay_high = region_stats(&layered, x, high);
    eprintln!(
        "rouge bas {plain_low:?} haut {plain_high:?} ; couches bas {lay_low:?} haut {lay_high:?}"
    );
    // Bas : rouille orangée → plus de vert par rapport au rouge que la peinture rouge.
    let ratio = |c: [f32; 3]| c[1] / c[0].max(1.0);
    assert!(
        ratio(lay_low) > ratio(plain_low) + 0.08,
        "le bas devrait être rouillé (orangé) : {lay_low:?} contre {plain_low:?}"
    );
    // Haut : voile de poussière → couleur moins saturée que le rouge pur, toujours rougeâtre.
    assert!(
        saturation(lay_high) < saturation(plain_high) - 0.08,
        "le haut devrait être poussiéreux (moins saturé) : {lay_high:?} contre {plain_high:?}"
    );
    assert!(
        lay_high[0] > lay_high[2],
        "le rouge doit rester visible : {lay_high:?}"
    );

    // Couches modifiées une à une : sans la poussière, le haut redevient saturé.
    let reply = s
        .call(
            "set_material_layers",
            json!({"id": car, "layers": [
                {"kind": "varnish"},
                {"kind": "rust", "mask": "bottom", "scale": 0.35, "amount": 0.85}
            ]}),
        )
        .unwrap();
    let text = format!("{reply:?}");
    assert!(text.contains("rust") && !text.contains("dust"), "{text}");
    let no_dust = s.shot("voiture_sans_poussiere").unwrap();
    let nd_high = region_stats(&no_dust, 130..350, 118..136);
    assert!(
        saturation(nd_high) > saturation(lay_high) + 0.05,
        "sans poussière le haut doit être plus saturé : {nd_high:?} contre {lay_high:?}"
    );

    // Annulable : undo remet la poussière.
    s.call("undo", json!({})).unwrap();
    // Erreurs lisibles.
    let err = s
        .call(
            "set_material_layers",
            json!({"id": car, "layers": [{"kind": "paillettes"}]}),
        )
        .unwrap_err();
    assert!(err.contains("varnish") && err.contains("bottom"), "{err}");
    let err = s
        .call(
            "set_material_layers",
            json!({"id": car, "layers": [{"kind": "rust", "mask": "bottom", "scale": 3.0}]}),
        )
        .unwrap_err();
    assert!(err.contains("part de la hauteur"), "{err}");
}
