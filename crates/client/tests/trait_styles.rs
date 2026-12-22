//! Validation phase 76 (Trait) : une même scène rendue en 4 styles réglés par MCP
//! (cel, hachures, aquarelle, encre), puis une scène qui mélange PBR et objets stylisés.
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
            json!({"width": 480, "height": 270, "eye": [0.0, 3.2, 8.5], "look_at": [0, 0.8, 0]}),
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

fn luma(p: &[u8]) -> f32 {
    0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])
}

/// Écart moyen de luminance entre pixels voisins (traits, grain).
fn busyness(image: &ImageData) -> f32 {
    let w = image.width() as usize;
    let px = image.rgba();
    let (mut sum, mut n) = (0.0f64, 0.0f64);
    for y in 0..image.height() as usize {
        for x in 1..w {
            let a = luma(&px[(y * w + x) * 4..]);
            let b = luma(&px[(y * w + x - 1) * 4..]);
            sum += f64::from((a - b).abs());
            n += 1.0;
        }
    }
    (sum / n) as f32
}

/// Part des pixels d'une zone en deux tons gris (papier ou encre) : très sombres
/// ou très clairs, et sans couleur.
fn two_tone(image: &ImageData, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> f32 {
    let w = image.width() as usize;
    let (mut hits, mut n) = (0usize, 0usize);
    for row in y {
        for col in x.clone() {
            let p = &image.rgba()[(row * w + col) * 4..];
            let chroma = p[..3].iter().max().copied().unwrap_or(0)
                - p[..3].iter().min().copied().unwrap_or(0);
            let l = luma(p);
            hits += usize::from(chroma < 40 && !(70.0..=185.0).contains(&l));
            n += 1;
        }
    }
    hits as f32 / n as f32
}

fn diff(a: &ImageData, b: &ImageData) -> f32 {
    let mut sum = 0.0f64;
    for (p, q) in a.rgba().iter().zip(b.rgba()) {
        sum += f64::from((i32::from(*p) - i32::from(*q)).unsigned_abs());
    }
    (sum / a.rgba().len() as f64) as f32
}

/// Validation phase 76 : 4 styles sur la même scène, puis PBR et styles mélangés.
#[test]
fn same_scene_in_four_styles_and_mixed_with_pbr_through_mcp() {
    let mut s = session();
    // Préréglage fixe : celui par défaut dépend de la carte graphique.
    s.call("set_render_quality", json!({ "quality": "low" }))
        .unwrap();
    stage(&mut s);
    let car = s.create(json!({
        "Name": "voiture",
        "Model3d": {"model": "models/vehicles/car.glb", "tint": [0.8, 0.15, 0.1, 1.0]},
        "Transform3d": {"translation": [-1.6, 0.5, 0], "rotation": [0, 25, 0]}
    }));
    let barrel = s.create(json!({
        "Name": "tonneau",
        "Model3d": {"model": "models/tonneau.glb"},
        "Transform3d": {"translation": [1.8, 0.0, 0.5], "scale": [1.6, 1.6, 1.6]}
    }));
    let crate_id = s.create(json!({
        "Name": "caisse",
        "Model3d": {"model": "@cube", "tint": [0.2, 0.45, 0.85, 1.0]},
        "Transform3d": {"translation": [0.3, 0.6, -1.4], "scale": [1.2, 1.2, 1.2]}
    }));
    let Some(pbr) = first_shot(&mut s, "trait_pbr") else {
        return;
    };
    let mut shots = Vec::new();
    for style in ["toon", "hatching", "watercolor", "ink"] {
        let reply = s
            .call(
                "set_object_style",
                json!({"style": style, "all": true, "outline": 0.02}),
            )
            .unwrap();
        assert!(format!("{reply:?}").contains(style));
        let image = s.shot(&format!("trait_{style}")).unwrap();
        println!(
            "{style} : agitation {:.2}, écart au PBR {:.1}",
            busyness(&image),
            diff(&image, &pbr)
        );
        shots.push((style, image));
    }
    // Quatre images nettement différentes entre elles et du PBR.
    for (i, (a, ia)) in shots.iter().enumerate() {
        // Le cel-shading garde les couleurs : seule la lumière change (aplats).
        let min = if *a == "toon" { 1.5 } else { 6.0 };
        assert!(
            diff(ia, &pbr) > min,
            "{a} trop proche du PBR : {}",
            diff(ia, &pbr)
        );
        for (b, ib) in &shots[i + 1..] {
            assert!(
                diff(ia, ib) > 5.0,
                "{a} et {b} trop proches : {}",
                diff(ia, ib)
            );
        }
    }
    let busy = |name: &str| busyness(&shots.iter().find(|(n, _)| *n == name).unwrap().1);
    // Hachures : traits serrés, bien plus « agités » que les aplats du cel-shading.
    assert!(
        busy("hatching") > busy("toon") * 1.5,
        "hachures trop lisses"
    );
    // Encre : les objets et le sol sont en deux tons gris (papier et encre). On
    // regarde la zone des objets, pas le ciel qui n'est pas stylisé.
    let ink = &shots[3].1;
    let tt = two_tone(ink, 140..340, 100..190);
    let tt_pbr = two_tone(&pbr, 140..340, 100..190);
    println!(
        "encre : {:.0} % de pixels en deux tons (PBR : {:.0} %)",
        tt * 100.0,
        tt_pbr * 100.0
    );
    assert!(
        tt > 0.85 && tt > tt_pbr + 0.3,
        "l'encre devrait être en deux tons : {tt} (PBR : {tt_pbr})"
    );

    // Scène mixte : tout en PBR sauf la caisse à l'encre et le tonneau en aquarelle.
    s.call(
        "set_object_style",
        json!({"style": "pbr", "all": true, "outline": 0.0}),
    )
    .unwrap();
    let back_to_pbr = s.shot("trait_retour_pbr").unwrap();
    assert!(
        diff(&back_to_pbr, &pbr) < 2.0,
        "le retour au PBR doit redonner l'image PBR"
    );
    s.call(
        "set_object_style",
        json!({"style": "ink", "id": crate_id, "outline": 0.03}),
    )
    .unwrap();
    s.call(
        "set_object_style",
        json!({"style": "watercolor", "id": barrel}),
    )
    .unwrap();
    let mixed = s.shot("trait_mixte").unwrap();
    // La voiture (rouge, à gauche) reste en PBR ; la caisse passe à l'encre, le tonneau à l'aquarelle.
    let car_pbr = region_stats(&pbr, 175..235, 155..182);
    let car_mixed = region_stats(&mixed, 175..235, 155..182);
    println!("voiture PBR {car_pbr:?} / mixte {car_mixed:?}");
    assert!(
        (0..3).all(|k| (car_pbr[k] - car_mixed[k]).abs() < 6.0),
        "la voiture doit rester en PBR"
    );
    assert!(diff(&mixed, &pbr) > 1.0, "la scène mixte doit changer");
    let _ = car;

    // Style décrit en texte, et erreurs lisibles.
    let reply = s
        .call(
            "material_from_text",
            json!({"id": car, "text": "aquarelle rouge"}),
        )
        .unwrap();
    assert!(format!("{reply:?}").contains("watercolor"));
    let err = s
        .call("set_object_style", json!({"style": "pastel", "all": true}))
        .unwrap_err();
    assert!(err.contains("hatching") && err.contains("ink"), "{err}");
    let err = s
        .call("set_object_style", json!({"style": "ink"}))
        .unwrap_err();
    assert!(err.contains("all"), "{err}");
}
