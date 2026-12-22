//! Validation phase 20 (partie automatisable) : cycle jour / nuit complet piloté par MCP
//! (`set_time_of_day` de l'environnement de la phase 22, `step`), sans précalcul ; ombres, ombres de contact, GI par sondes,
//! sonde de réflexion et lumières ponctuelles changent la capture et s'annulent avec `undo`.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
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
}

impl Session {
    fn new() -> Self {
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(assets(), TextureFilter::Linear),
        }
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

    fn ok(&mut self, tool: &str, args: Value) -> Vec<ToolContent> {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn screenshot(&mut self, name: &str) -> Option<ImageData> {
        let reply = match self.call("screenshot", json!({"width": 320, "height": 180})) {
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

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

fn different_pixels(a: &ImageData, b: &ImageData) -> usize {
    a.rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0.iter())
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 6))
        .count()
}

fn mean_luma(image: &ImageData) -> f32 {
    let px = image.rgba().as_chunks::<4>().0.iter();
    let n = px.len().max(1) as f32;
    px.map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]))
        .sum::<f32>()
        / n
}

fn scene() -> Session {
    let mut s = Session::new();
    s.ok("load_scene", json!({"path": "scenes/village3d.sescene"}));
    s.ok("set_render_quality", json!({"quality": "medium"}));
    s
}

#[test]
fn full_day_night_cycle_is_driven_by_mcp_without_precomputation() {
    let mut s = scene();
    let Some(before) = s.screenshot("jn_00_scene") else {
        return;
    };

    // Une journée complète, heure par heure (toutes les 3 h) : chaque image est calculée en
    // direct (soleil, lune, ombres, GI), aucune donnée précalculée.
    let mut shots = Vec::new();
    for hours in [0.0, 3.0, 6.0, 9.0, 12.0, 15.0, 18.0, 21.0, 24.0] {
        s.ok("set_time_of_day", json!({"hour": hours, "day_length": 0}));
        let image = s.screenshot(&format!("jn_{hours:02.0}h")).unwrap();
        shots.push((hours, mean_luma(&image), image));
    }
    let luma = |h: f32| shots.iter().find(|(x, _, _)| *x == h).unwrap().1;
    assert!(
        luma(12.0) > luma(0.0) * 1.5,
        "midi ({}) doit être nettement plus clair que minuit ({})",
        luma(12.0),
        luma(0.0)
    );
    assert!(luma(9.0) > luma(3.0) && luma(15.0) > luma(21.0));
    for pair in shots.windows(2) {
        let (h0, _, a) = &pair[0];
        let (h1, _, b) = &pair[1];
        // Deux heures de pleine nuit (soleil sous l'horizon) peuvent donner la même image.
        let night = |h: f32| !(4.0..=20.0).contains(&h);
        if *h1 < 24.0 && !(night(*h0) && night(*h1)) {
            assert!(
                different_pixels(a, b) > 500,
                "{h0} h → {h1} h : l'image doit changer"
            );
        }
    }
    // 24 h = 0 h : le cycle boucle.
    assert_eq!(different_pixels(&shots[0].2, &shots[8].2), 0);

    // L'état vit dans l'ECS (composant Environment) et get_environment le montre.
    let info = json_of(&s.ok("get_environment", json!({})));
    assert_eq!(info["day_length"], json!(0.0));

    // Le temps avance à pas fixe : journée de 24 s, 20 ticks = 1 s = 1 h.
    s.ok("set_time_of_day", json!({"hour": 11, "day_length": 24}));
    s.ok("pause", json!({}));
    s.ok("step", json!({"n": 20}));
    let info = json_of(&s.ok("get_environment", json!({})));
    let hours = info["time_of_day"].as_f64().unwrap();
    assert!((hours - 12.0).abs() < 0.01, "heure après 1 s : {hours}");

    // Erreur lisible.
    let err = s.call("set_time_of_day", json!({"hour": 30})).unwrap_err();
    assert!(err.contains("0 à 24"), "{err}");

    // Tout s'annule : retour exact à la scène de départ (environnement supprimé).
    for _ in 0..10 {
        s.ok("undo", json!({}));
    }
    let after = s.screenshot("jn_99_annule").unwrap();
    assert_eq!(
        different_pixels(&before, &after),
        0,
        "undo doit tout restaurer"
    );
}

#[test]
fn shadows_gi_reflections_and_point_lights_change_the_image() {
    let mut s = scene();
    // Sondes de la phase 20 : Lueur (phase 70, actif en « moyen ») les remplacerait.
    s.ok(
        "set_render_effect",
        json!({"effect": "lueur", "settings": {"enabled": false}}),
    );
    s.ok("set_time_of_day", json!({"hour": 16, "day_length": 0}));
    // Sans nuage : à l'ombre d'un cumulus, il n'y a plus d'ombres portées à voir.
    s.ok("set_sky", json!({"cumulus": 0, "stratus": 0, "cirrus": 0}));
    let Some(reference) = s.screenshot("ec_00_moyen") else {
        return;
    };
    for (effect, settings, min_pixels) in [
        ("shadows", json!({"enabled": false}), 2000),
        ("shadows", json!({"filter": "pcss", "softness": 1.0}), 200),
        // Avec les ombres portées, il ne reste que le pied des arbres et des objets : une zone
        // déjà à l'ombre n'est pas assombrie deux fois.
        ("contact_shadows", json!({"enabled": false}), 10),
        ("gi", json!({"enabled": false}), 2000),
        ("gi", json!({"intensity": 3.0}), 2000),
        ("reflections", json!({"enabled": false}), 50),
    ] {
        s.ok(
            "set_render_effect",
            json!({"effect": effect, "settings": settings}),
        );
        let name = format!("ec_{effect}_{}", settings.to_string().len());
        let image = s.screenshot(&name).unwrap();
        let changed = different_pixels(&reference, &image);
        assert!(
            changed >= min_pixels,
            "{effect} {settings} : seulement {changed} pixels changés"
        );
        s.ok("undo", json!({}));
        let back = s.screenshot(&format!("{name}_annule")).unwrap();
        assert_eq!(different_pixels(&reference, &back), 0, "{effect} : undo");
    }
    // Sans ombres portées, les ombres de contact se voient seules.
    let mut contact = |enabled: bool| {
        for (effect, on) in [("shadows", false), ("contact_shadows", enabled)] {
            s.ok(
                "set_render_effect",
                json!({"effect": effect, "settings": {"enabled": on}}),
            );
        }
        let image = s.screenshot(&format!("ec_contact_seul_{enabled}")).unwrap();
        for _ in 0..2 {
            s.ok("undo", json!({}));
        }
        image
    };
    let changed = different_pixels(&contact(true), &contact(false));
    assert!(
        changed >= 50,
        "ombres de contact seules : seulement {changed} pixels changés"
    );
    // Les réglages effectifs exposent les nouveaux effets.
    let info = json_of(&s.ok("get_render_settings", json!({})));
    for key in ["shadows", "contact_shadows", "gi", "reflections"] {
        assert!(info["effective"][key].is_object(), "{key} : {info}");
    }

    // Nuit : une torche (lumière ponctuelle avec ombres) éclaire la scène.
    s.ok("set_time_of_day", json!({"hour": 23}));
    let night = s.screenshot("ec_nuit").unwrap();
    s.ok(
        "create_entity",
        json!({"components": {
            "Name": "torche",
            "Transform3d": {"translation": [0.0, 2.0, 2.0]},
            "PointLight": {"intensity": 12, "range": 10}
        }}),
    );
    let lit = s.screenshot("ec_nuit_torche").unwrap();
    assert!(
        mean_luma(&lit) > mean_luma(&night) + 2.0,
        "la torche doit éclairer : {} → {}",
        mean_luma(&night),
        mean_luma(&lit)
    );
    s.ok("undo", json!({}));
    let back = s.screenshot("ec_nuit_annule").unwrap();
    assert_eq!(different_pixels(&night, &back), 0);
}
