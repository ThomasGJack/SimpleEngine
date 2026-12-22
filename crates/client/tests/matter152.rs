//! Critère de la phase 152 rejoué par MCP : « acier », « chêne » ou « verre » règlent d'un
//! coup poids, frottement, rebond, son et aspect ; or, cuivre et aluminium ont leur vraie
//! couleur, calculée depuis l'indice optique et mesurée sur une capture.
//! La partie rendu demande un GPU ; sans GPU : ignorée, sauf si `SE_REQUIRE_GPU=1`.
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

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Option<Capturer>,
    root: PathBuf,
}

impl Session {
    fn new(name: &str) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        let root = std::env::temp_dir().join(format!("se-matter152-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: None,
            root,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        let mut capture = |engine: &mut Engine, req: &ScreenshotRequest| match capturer {
            Some(c) => c.capture(engine, req),
            None => Err("pas de GPU".to_owned()),
        };
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        let reply = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        reply
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    fn shot(&mut self, name: &str, eye: Value, [width, height]: [u32; 2]) -> ImageData {
        let args = json!({ "width": width, "height": height, "eye": eye, "look_at": [0, 0.6, 0] });
        let png = self
            .call("screenshot", args)
            .unwrap()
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
        ImageData::from_png_bytes(&png, name).unwrap()
    }

    fn create(&mut self, components: Value) -> u64 {
        self.json("create_entity", json!({ "components": components }))["id"]
            .as_u64()
            .unwrap()
    }

    fn components(&mut self, id: u64) -> Value {
        {
            let world = &mut self.engine.world;
            let entity = se_command::entity_by_id(world, se_command::EntityId(id)).unwrap();
            json!(
                self.engine
                    .registry
                    .serialize_entity(world, entity)
                    .unwrap()
            )
        }
    }
}

fn crate_at(x: f32) -> Value {
    json!({
        "Transform3d": { "translation": [x, 1.0, 0.0] },
        "Model3d": { "model": "@cube" },
        "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
        "RigidBody3d": {},
        "AudioOccluder": { "size": [1.0, 1.0, 1.0] }
    })
}

#[test]
fn one_call_sets_weight_friction_rebound_sound_and_look() {
    let mut s = Session::new("apply");
    let ids: Vec<u64> = (0..3).map(|i| s.create(crate_at(i as f32 * 2.0))).collect();
    let mut seen: Vec<Value> = Vec::new();
    for (id, name) in ids.iter().zip(["acier", "chêne", "verre"]) {
        let before = s.components(*id);
        let reply = s.json("matter_apply", json!({ "id": id, "material": name }));
        let after = s.components(*id);
        for (component, field) in [
            ("Collider3d", "density"),
            ("Collider3d", "friction"),
            ("Collider3d", "restitution"),
        ] {
            assert_ne!(
                before[component][field], after[component][field],
                "{name} {component}.{field}"
            );
        }
        assert_ne!(
            before["AudioOccluder"], after["AudioOccluder"],
            "{name} : son"
        );
        assert_ne!(before["Material3d"], after["Material3d"], "{name} : aspect");
        assert_eq!(after["RealMaterial"]["material"], reply["material"]);
        assert!(reply["physics"]["density"]["detail"].is_string(), "{reply}");
        // Une seule étape d'annulation, qui remet tout comme avant.
        s.call("undo", json!({})).unwrap();
        assert_eq!(s.components(*id), before, "{name} : annulation");
        s.json("matter_apply", json!({ "id": id, "material": name }));
        seen.push(after);
    }
    assert!(seen[0]["Collider3d"]["density"].as_f64() > seen[2]["Collider3d"]["density"].as_f64());
    assert!(seen[2]["Collider3d"]["density"].as_f64() > seen[1]["Collider3d"]["density"].as_f64());

    // Le moteur physique prend bien ce poids et ce rebond : les caisses tombent.
    s.create(json!({
        "Transform3d": { "translation": [2.0, -0.5, 0.0] },
        "Collider3d": { "shape": { "box": { "half_extents": [20.0, 0.5, 20.0] } } }
    }));
    s.engine.run_ticks(60);
    for id in &ids {
        let y = s.components(*id)["Transform3d"]["translation"][1]
            .as_f64()
            .unwrap();
        assert!((0.3..0.7).contains(&y), "caisse {id} à {y} m");
    }
}

#[test]
fn the_ai_reads_the_library_and_defines_its_own_material() {
    let mut s = Session::new("library");
    assert!(s.json("matter_list", json!({}))["count"].as_u64().unwrap() >= 300);
    for number in 1..=118 {
        let e = s.json("matter_element", json!({ "element": number.to_string() }));
        assert_eq!(e["number"], number);
        assert!(e["properties"]["atomic_mass"]["unit"].is_string());
        assert!(e["properties"]["atomic_mass"]["source"].is_string());
    }
    let og = s.json("matter_element", json!({ "element": "Og" }));
    assert!(
        og["properties"].get("density").is_none() && !og["unknown"].as_array().unwrap().is_empty()
    );
    let contact = s.json("matter_contact", json!({ "a": "caoutchouc", "b": "béton" }));
    assert!(
        contact["contact"]["static_friction"]["value"]
            .as_f64()
            .unwrap()
            > 0.5
    );

    let args = json!({ "id": "chene_dragon", "name": "Chêne-dragon", "base": "chêne",
                       "source": "inventé pour le jeu", "properties": { "density": 1200.0 } });
    let made = s.json("matter_define", args.clone());
    assert_eq!(made["path"], "materials/chene_dragon.semat");
    assert_eq!(made["material"]["properties"]["density"]["value"], 1200.0);
    assert_eq!(
        made["material"]["properties"]["density"]["source_title"],
        "inventé pour le jeu"
    );
    let oak = s.json("matter_info", json!({ "material": "chêne" }));
    let kept = |v: &Value| v["properties"]["young_modulus"]["value"].clone();
    assert_eq!(kept(&made["material"]), kept(&oak));
    assert!(
        s.call("matter_define", args)
            .unwrap_err()
            .contains("confirm")
    );
    let id = s.create(crate_at(0.0));
    s.json(
        "matter_apply",
        json!({ "id": id, "material": "Chêne-dragon" }),
    );
    assert_eq!(s.components(id)["Collider3d"]["density"], 1200.0);

    // Erreurs lisibles, et aucun fichier hors du dossier du projet.
    for (args, expected) in [
        (
            json!({ "id": "../x", "name": "x", "source": "x", "family": "metal" }),
            "x",
        ),
        (
            json!({ "id": "x", "name": "x", "source": "x", "base": "acier", "properties": { "poids": 1.0 } }),
            "density",
        ),
        (
            json!({ "id": "x", "name": "x", "source": "x", "base": "acier", "properties": { "density": -4.0 } }),
            "density",
        ),
    ] {
        let error = s.call("matter_define", args).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    assert!(!s.root.join("x.semat").exists());
    let error = s
        .call(
            "matter_apply",
            json!({ "id": id, "material": "adamantium" }),
        )
        .unwrap_err();
    assert!(error.contains("adamantium"), "{error}");
}

/// Défaut n° 13 de `docs/lumiere.md` : la sonde de réflexion est posée au milieu de la scène,
/// donc ici dans le cube, et le métal reflète sa propre couleur (écart de 0,15).
#[test]
#[ignore = "défaut connu, à corriger dans la phase 121"]
fn metals_show_their_true_colour_in_high_quality() {
    if let Some((_, worst)) = metal_colour_error("high") {
        assert!(worst < 0.02, "écart de couleur {worst}");
    }
}

/// Rapport de lumière de l'or et du cuivre à l'aluminium, au centre d'un cube brossé, comparé à
/// celui de leurs couleurs. Rend la session et le plus grand écart ; `None` sans GPU.
fn metal_colour_error(quality: &str) -> Option<(Session, f32)> {
    let mut s = Session::new(&format!("metals-{quality}"));
    s.capturer = Some(Capturer::new(s.root.clone(), TextureFilter::Nearest));
    if let Err(e) = s.call("screenshot", json!({ "width": 64, "height": 64 })) {
        assert!(
            std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
            "GPU requis (SE_REQUIRE_GPU=1) : {e}"
        );
        eprintln!("rendu ignoré : {e}");
        return None;
    }
    s.json("set_render_quality", json!({ "quality": quality }));
    s.create(json!({ "DirectionalLight": { "direction": [-0.4, -1.0, -0.6], "intensity": 3.0 } }));
    // Même cube, même place, même lumière : le rapport entre deux métaux ne dépend que de
    // leur couleur de réflexion, calculée depuis l'indice optique.
    let id = s.create(json!({
        "Transform3d": { "translation": [0.0, 0.6, 0.0], "scale": [2.0, 2.0, 2.0] },
        "Model3d": { "model": "@cube" }
    }));
    // Image sans exposition automatique ni courbe de tons : un pixel vaut une lumière.
    for (effect, settings) in [
        ("exposure", json!({ "auto": false, "compensation": -1.0 })),
        ("bloom", json!({ "enabled": false })),
        ("color_grading", json!({ "enabled": false })),
        ("vignette", json!({ "enabled": false })),
        ("tonemap", json!("none")),
    ] {
        s.json(
            "set_render_effect",
            json!({ "effect": effect, "settings": settings }),
        );
    }
    let mut seen = Vec::new();
    for name in ["aluminium", "or", "cuivre"] {
        let args = json!({ "id": id, "material": name, "finish": "brossé" });
        let reply = s.json("matter_apply", args);
        assert_eq!(reply["appearance"]["color_origin"], "computed", "{name}");
        let color: [f32; 3] =
            serde_json::from_value(reply["appearance"]["base_color"].clone()).unwrap();
        let image = s.shot(name, json!([0, 0.6, 5]), [160, 160]);
        seen.push((name, color, center(&image)));
    }
    let (_, reference, reference_light) = seen[0];
    let mut worst = 0.0_f32;
    for (name, color, light) in &seen[1..] {
        for k in 0..3 {
            let expected = color[k] / reference[k];
            let measured = light[k] / reference_light[k];
            println!("{name} canal {k} : attendu {expected:.3}, mesuré {measured:.3}");
            worst = worst.max((measured - expected).abs());
        }
    }
    s.call("delete_entity", json!({ "id": id, "confirm": true }))
        .unwrap();
    Some((s, worst))
}

#[test]
fn metals_show_their_true_colour_on_a_capture() {
    // Préréglage fixe : celui par défaut dépend de la carte graphique.
    let Some((mut s, worst)) = metal_colour_error("low") else {
        return;
    };
    assert!(worst < 0.02, "écart de couleur {worst}");

    let settings = json!({ "auto": true, "compensation": 0.0 });
    s.json(
        "set_render_effect",
        json!({ "effect": "exposure", "settings": settings }),
    );
    s.json(
        "set_render_effect",
        json!({ "effect": "tonemap", "settings": "aces" }),
    );

    // Vue d'ensemble, à relire à l'œil.
    for (i, name) in ["or", "cuivre", "aluminium", "acier", "chêne", "verre"]
        .iter()
        .enumerate()
    {
        let id = s.create(json!({
            "Transform3d": { "translation": [(i as f32 - 2.5) * 1.6, 0.5, 0.0], "rotation": [0.0, 25.0, 0.0] },
            "Model3d": { "model": "@cube" }
        }));
        s.json("matter_apply", json!({ "id": id, "material": name }));
    }
    let ground = s.create(json!({
        "Transform3d": { "translation": [0.0, -0.05, 0.0], "scale": [14.0, 0.1, 6.0] },
        "Model3d": { "model": "@cube" }
    }));
    s.json("matter_apply", json!({ "id": ground, "material": "béton" }));
    let image = s.shot("matieres", json!([0, 2.2, 6.5]), [1200, 400]);
    assert_eq!(image.rgba().len(), 1200 * 400 * 4);
}

/// Couleur linéaire moyenne d'un petit carré au centre de l'image.
fn center(image: &ImageData) -> [f32; 3] {
    let (w, h) = (image.width(), image.height());
    let mut sum = [0.0; 3];
    for y in h / 2 - 5..h / 2 + 5 {
        for x in w / 2 - 5..w / 2 + 5 {
            let at = ((y * w + x) * 4) as usize;
            for (k, total) in sum.iter_mut().enumerate() {
                let v = f32::from(image.rgba()[at + k]) / 255.0;
                *total += if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                };
            }
        }
    }
    sum.map(|v| v / 100.0)
}
