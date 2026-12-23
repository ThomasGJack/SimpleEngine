//! Validation phase 113 : à 100 km du centre du monde, l'image est la même qu'au centre et ne
//! tremble pas quand la caméra avance d'un millimètre à la fois.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures pour les regarder.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use glam::DVec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{Camera3d, Parent, Transform3d};
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter};
use serde_json::{Value, json};

/// 100 km à l'est et 100 km au nord, sur un pas de l'origine de l'image.
const FAR: DVec3 = DVec3::new(100_352.0, 0.0, -100_352.0);

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
}

impl Session {
    fn new() -> Self {
        let engine = Engine::new(20.0).unwrap();
        let mut session = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(assets(), TextureFilter::Linear),
        };
        session
            .call("load_scene", json!({"path": "scenes/village3d.sescene"}))
            .unwrap();
        session
    }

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

    /// Déplace toute la scène de `offset`.
    fn shift(&mut self, offset: DVec3) {
        let world = &mut self.engine.world;
        let mut placed =
            world.query_filtered::<&mut Transform3d, bevy_ecs::query::Without<Parent>>();
        for mut transform in placed.iter_mut(world) {
            let position = transform.position() + offset;
            transform.set_position(position);
        }
        for mut camera in world.query::<&mut Camera3d>().iter_mut(world) {
            camera.target = camera.target.map(|t| (t.as_dvec3() + offset).as_vec3());
        }
    }

    fn screenshot(&mut self, name: &str, args: Value) -> Option<ImageData> {
        let reply = match self.call("screenshot", args) {
            Ok(reply) => reply,
            Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {err}");
                return None;
            }
            Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
        };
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
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    }
}

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Pixels dont une couleur change de plus de `levels` niveaux sur 255.
fn different_pixels(a: &ImageData, b: &ImageData, levels: u8) -> usize {
    a.rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > levels))
        .count()
}

#[test]
fn the_image_is_the_same_100_km_away() {
    let size = json!({"width": 480, "height": 270});
    let mut near = Session::new();
    let Some(expected) = near.screenshot("centre", size.clone()) else {
        return;
    };
    let mut seen_from = |name: &str, offset: DVec3| {
        let mut moved = Session::new();
        moved.shift(offset);
        let seen = moved.screenshot(name, size.clone()).unwrap();
        (
            different_pixels(&expected, &seen, 4),
            different_pixels(&expected, &seen, 24),
        )
    };
    // Le bord d'une ombre dépend de sa place dans la grille des cartes d'ombre : il change d'un
    // rien dès qu'une scène est déplacée, même de cinq centimètres. Aucune forme, elle, ne bouge :
    // à 100 km, il ne change pas davantage que tout près (une forme décalée d'un pixel en
    // changerait des milliers).
    let near = [(0.05, 0.02), (3.0, -5.0)]
        .map(|(x, z)| seen_from("a_cote", DVec3::new(x, 0.0, z)))
        .into_iter()
        .fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
    let (soft, hard) = seen_from("loin", FAR);
    println!("pixels changés : {soft} et {hard} nettement à 100 km, {near:?} tout près");
    assert!(
        hard <= near.1 + 10,
        "{hard} pixels nettement différents à 100 km, {near:?} tout près"
    );
    assert!(soft < 1300, "{soft} pixels différents sur 129 600 à 100 km");
}

#[test]
fn a_slow_camera_does_not_shake_100_km_away() {
    // La caméra avance de 1 mm par image. Sans origine locale, elle resterait sur place puis
    // sauterait de 8 mm.
    let run = |mut session: Session, name: &str| {
        let mut before: Option<ImageData> = None;
        let mut changes = Vec::new();
        for step in 0..4 {
            let world = &mut session.engine.world;
            let mut camera = world.query::<(&mut Transform3d, &mut Camera3d)>();
            let (mut transform, mut camera) = camera.single_mut(world).unwrap();
            if step == 0 {
                camera.target = None;
                transform.rotation = glam::Vec3::new(-22.0, 40.0, 0.0);
            }
            let position = transform.position() + DVec3::new(0.001, 0.0, 0.0);
            transform.set_position(position);
            let size = json!({"width": 240, "height": 135});
            let image = session.screenshot(&format!("{name}-{step}"), size)?;
            if let Some(before) = &before {
                changes.push(different_pixels(before, &image, 2));
            }
            before = Some(image);
        }
        Some(changes)
    };
    let mut far = Session::new();
    far.shift(FAR);
    let Some(near) = run(Session::new(), "centre") else {
        return;
    };
    let far = run(far, "loin").unwrap();
    println!("pixels changés par image : {near:?} au centre, {far:?} à 100 km");
    for (n, f) in near.iter().zip(&far) {
        assert!(*f <= n + 40, "l'image tremble : {far:?} contre {near:?}");
    }
}
