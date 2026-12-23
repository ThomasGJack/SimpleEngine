//! Critère de la phase 155 rejoué par MCP : une maison branchée, un câble trop fin qui fait sauter
//! le fusible, le même sans bonne protection qui met le feu, une coupure de quartier, un choc
//! arrêté par le disjoncteur différentiel, la foudre ; puis annulation, erreurs et lumière.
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
        se_liquid::install_liquids(&mut engine);
        se_heat::install_heat(&mut engine);
        se_electric::install_electricity(&mut engine);
        se_combat::register_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_destruction::install_physics_with_destruction(
            &mut engine,
            se_physics::Physics3dConfig::default(),
        );
        let root =
            std::env::temp_dir().join(format!("se-electric155-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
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

    fn shot(&mut self, name: &str, eye: Value, at: Value, [width, height]: [u32; 2]) -> ImageData {
        let args = json!({ "width": width, "height": height, "eye": eye, "look_at": at });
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

    fn object(&mut self, material: &str, at: [f32; 3], size: [f32; 3]) -> u64 {
        let id = self.create(json!({
            "Name": material,
            "Transform3d": { "translation": at, "scale": size },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
        }));
        self.json("matter_apply", json!({ "id": id, "material": material }));
        id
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

    fn step(&mut self, seconds: f32) {
        // L'outil avance de 10 000 ticks au plus.
        let mut left = (seconds * 20.0) as u32;
        while left > 0 {
            let n = left.min(10_000);
            self.call("step", json!({ "n": n })).unwrap();
            left -= n;
        }
    }

    /// `false` : pas de GPU, la partie rendu est ignorée.
    fn gpu(&mut self) -> bool {
        self.capturer = Some(Capturer::new(self.root.clone(), TextureFilter::Nearest));
        match self.call("screenshot", json!({ "width": 64, "height": 64 })) {
            Ok(_) => true,
            Err(e) => {
                assert!(
                    std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                    "GPU requis (SE_REQUIRE_GPU=1) : {e}"
                );
                eprintln!("rendu ignoré : {e}");
                false
            }
        }
    }

    fn device(&mut self, args: Value) -> u64 {
        self.json("electric_device", args)["id"].as_u64().unwrap()
    }

    fn cable(&mut self, args: Value) -> u64 {
        self.json("electric_cable", args)["id"].as_u64().unwrap()
    }

    /// Mesures d'un appareil ou d'un câble.
    fn measure(&mut self, id: u64) -> Value {
        let state = self.json("electric_state", json!({ "id": id }));
        ["devices", "cables"]
            .iter()
            .filter_map(|k| state[k].as_array())
            .flatten()
            .find(|row| row["id"] == id)
            .unwrap_or_else(|| panic!("{id} absent de {state}"))
            .clone()
    }
}

#[test]
fn a_thin_cable_blows_the_fuse_and_the_repair_brings_the_light_back() {
    let mut s = Session::new("fuse");
    let source = s.device(json!({ "kind": "generator", "watts": 10_000 }));
    let fuse = s.device(json!({ "kind": "fuse", "amps": 32, "position": [1, 0, 0] }));
    let heater = s.device(json!({ "kind": "heater", "watts": 6900, "position": [6, 0, 0] }));
    s.cable(json!({ "from": source, "to": fuse, "section": 10 }));
    let thin = s.cable(json!({ "from": fuse, "to": heater, "section": 1 }));
    s.step(2.0);
    let cold = s.measure(thin)["celsius"].as_f64().unwrap();
    assert!(s.measure(heater)["watts"].as_f64().unwrap() > 5000.0);
    s.step(30.0);
    let warm = s.measure(thin)["celsius"].as_f64().unwrap();
    assert!(warm > cold + 40.0, "{cold} → {warm} °C");
    s.step(600.0);
    let (blown, wire) = (s.measure(fuse), s.measure(thin));
    println!("{blown}\n{wire}");
    assert_eq!(blown["fault"], "overload");
    assert_eq!(wire["insulated"], false, "la gaine a fondu");
    assert_eq!(s.measure(heater)["amps"], 0.0);

    // Bon câble et fusible neuf : tout remarche, et rien ne saute.
    s.cable(json!({ "id": thin, "section": 6, "insulated": true }));
    s.device(json!({ "id": fuse, "repair": true }));
    s.step(600.0);
    let fault = s.measure(fuse)["fault"].clone();
    assert!(fault.is_null(), "{fault}");
    assert!(s.measure(heater)["watts"].as_f64().unwrap() > 5000.0);
    s.call("undo", json!({})).unwrap();
    s.step(1.0);
    assert!(!s.measure(fuse)["fault"].is_null(), "annulé");
}

#[test]
fn a_breaker_cuts_its_street_and_saves_whoever_touches_a_bare_wire() {
    let mut s = Session::new("street");
    let source = s.device(json!({ "kind": "generator" }));
    let mut lamps = Vec::new();
    let mut breakers = Vec::new();
    for street in 0..2 {
        let z = f64::from(street) * 10.0;
        let breaker =
            s.device(json!({ "kind": "breaker", "differential": 30, "position": [1, 1, z] }));
        s.cable(json!({ "from": source, "to": breaker, "section": 6 }));
        let mut last = breaker;
        for i in 0..3 {
            let lamp = s.device(json!({ "kind": "lamp", "position": [4 + 4 * i, 1, z] }));
            s.cable(json!({ "from": last, "to": lamp, "insulated": i != 1 }));
            lamps.push(lamp);
            last = lamp;
        }
        breakers.push(breaker);
    }
    s.step(0.5);
    let lit = |s: &mut Session| -> Vec<bool> {
        lamps
            .iter()
            .map(|l| s.measure(*l)["level"].as_f64().unwrap() > 0.9)
            .collect()
    };
    assert_eq!(lit(&mut s), [true; 6]);
    s.device(json!({ "id": breakers[0], "closed": false }));
    s.step(0.5);
    assert_eq!(lit(&mut s), [false, false, false, true, true, true]);

    // Quelqu'un attrape le fil nu de la seconde rue.
    let person = s.create(json!({ "Transform3d": { "translation": [6, 0, 10.2] },
        "Health": { "current": 100, "max": 100 } }));
    s.step(2.0);
    assert_eq!(s.measure(breakers[1])["fault"], "leak");
    assert_eq!(lit(&mut s), [false; 6]);
    let health = s.components(person)["Health"]["current"].as_f64().unwrap();
    assert!(health > 80.0, "{health}");
}

#[test]
fn mistakes_are_explained() {
    let mut s = Session::new("errors");
    let lamp = s.device(json!({ "kind": "lamp" }));
    let iron = s.object("steel", [0.0, 0.0, 8.0], [1.0; 3]);
    let wood = s.create(json!({ "Transform3d": { "translation": [0, 0, 5] } }));
    for (tool, args, word) in [
        ("electric_device", json!({}), "kind"),
        ("electric_device", json!({ "kind": "lampe" }), "possibles"),
        (
            "electric_device",
            json!({ "kind": "lamp", "volts": -3 }),
            "volts",
        ),
        ("electric_device", json!({ "id": lamp, "amps": 3 }), "amps"),
        (
            "electric_device",
            json!({ "id": 999, "closed": true }),
            "999",
        ),
        ("electric_cable", json!({ "from": lamp }), "to"),
        (
            "electric_cable",
            json!({ "from": lamp, "to": lamp }),
            "même borne",
        ),
        ("electric_cable", json!({ "from": lamp, "to": 999 }), "999"),
        (
            "electric_cable",
            json!({ "from": lamp, "to": wood }),
            "métal",
        ),
        (
            "electric_cable",
            json!({ "from": lamp, "to": iron, "material": "wood_oak_white_white" }),
            "conduit",
        ),
        ("electric_magnet", json!({ "tesla": 9 }), "1.6"),
        ("electric_strike", json!({}), "position"),
    ] {
        let error = s
            .call(tool, args.clone())
            .err()
            .unwrap_or_else(|| panic!("{tool} {args} accepté"));
        assert!(error.contains(word), "{tool} {args} : {error}");
    }
}

/// Lumière moyenne d'une image.
fn mean(image: &ImageData) -> f64 {
    let sum: u64 = image
        .rgba()
        .chunks(4)
        .flat_map(|p| &p[..3])
        .map(|c| u64::from(*c))
        .sum();
    sum as f64 / (image.rgba().len() / 4 * 3) as f64
}

#[test]
fn the_picture_follows_the_current() {
    a_lit_room("low");
}

#[test]
fn the_picture_follows_the_current_in_medium_quality() {
    a_lit_room("medium");
}

/// Une carte graphique récente prend cette qualité d'elle-même.
#[test]
fn the_picture_follows_the_current_in_high_quality() {
    a_lit_room("high");
}

fn a_lit_room(quality: &str) {
    let mut s = Session::new(&format!("picture-{quality}"));
    s.json("set_render_quality", json!({ "quality": quality }));
    // Une pièce la nuit : sol, mur, ampoule au bout de son câble, interrupteur.
    s.create(json!({ "Environment": { "time_of_day": 0.0 } }));
    s.object("concrete", [0.0, -0.05, 0.0], [12.0, 0.1, 12.0]);
    s.object("concrete", [0.0, 1.5, -3.0], [12.0, 3.0, 0.1]);
    let source = s.device(json!({ "kind": "generator", "position": [-3, 0.3, -1] }));
    let switch =
        s.device(json!({ "kind": "switch", "closed": false, "position": [-1.5, 1, -2.9] }));
    let lamp = s.device(
        json!({ "kind": "lamp", "lamp": "filament", "watts": 100, "position": [0.8, 2, -1.5] }),
    );
    s.cable(json!({ "from": source, "to": switch }));
    let cable = s.cable(json!({ "from": switch, "to": lamp, "length": 3.2 }));
    if !s.gpu() {
        return;
    }
    let shot = |s: &mut Session, name: &str| {
        s.step(0.5);
        s.shot(
            &format!("{name}_{quality}"),
            json!([1.5, 1.7, 3.5]),
            json!([-0.5, 1.1, -2.0]),
            [960, 540],
        )
    };
    let off = shot(&mut s, "piece_eteinte");
    s.device(json!({ "id": switch, "closed": true }));
    let on = shot(&mut s, "piece_allumee");
    println!(
        "{quality} : éteinte {:.1}, allumée {:.1}",
        mean(&off),
        mean(&on)
    );
    assert!(mean(&on) > 2.0 * mean(&off), "{quality}");
    // Tension trop basse : la lampe à filament rougit et faiblit.
    s.device(json!({ "id": source, "volts": 90 }));
    let dim = shot(&mut s, "tension_basse");
    let warmth = |i: &ImageData| {
        // Le mur autour de la lampe, sans le ciel bleu.
        let sum = |c: usize| -> f64 {
            (0..100 * 100)
                .map(|n| (550 + n % 100, 130 + n / 100))
                .map(|(x, y)| f64::from(i.rgba()[(y * 960 + x) * 4 + c]))
                .sum()
        };
        sum(0) / sum(2).max(1.0)
    };
    assert!(
        mean(&dim) < mean(&on) && warmth(&dim) > warmth(&on),
        "{quality}"
    );
    s.cable(json!({ "id": cable, "cut": true }));
    let cut = shot(&mut s, "cable_coupe");
    assert!(mean(&cut) < 1.2 * mean(&off), "{quality}");
}

/// Un lampadaire du catalogue transformé en lampe : son abat-jour s'éteint avec le courant.
#[test]
fn a_furniture_lamp_goes_dark_without_current() {
    for quality in ["low", "medium", "high"] {
        let mut s = Session::new(&format!("shade-{quality}"));
        s.json("set_render_quality", json!({ "quality": quality }));
        s.create(json!({ "Environment": { "time_of_day": 0.0 } }));
        let lamp = s.create(json!({
            "Transform3d": { "translation": [0, 0, 0] },
            "Model3d": { "model": "@lampadaire" }
        }));
        s.device(json!({ "id": lamp, "kind": "lamp", "watts": 12 }));
        let source = s.device(json!({ "kind": "generator", "position": [-6, 0, 0] }));
        s.cable(json!({ "from": source, "to": lamp }));
        if !s.gpu() {
            return;
        }
        let shade = |s: &mut Session, name: &str| {
            s.step(0.5);
            let name = format!("{name}_{quality}");
            let near = s.shot(&name, json!([0, 1.5, 0.8]), json!([0, 1.5, 0]), [160, 90]);
            // Le milieu de l'abat-jour, sans le ciel autour.
            let at = (45 * 160 + 80) * 4;
            near.rgba()[at..at + 3]
                .iter()
                .map(|c| f64::from(*c))
                .sum::<f64>()
        };
        let on = shade(&mut s, "abat_jour_allume");
        s.device(json!({ "id": source, "on": false }));
        let off = shade(&mut s, "abat_jour_eteint");
        println!("{quality} : allumé {on:.1}, éteint {off:.1}");
        assert!(on > 3.0 * off, "{quality} : {on} / {off}");
    }
}

/// Une boule lumineuse qui porte sa lumière, comme un débutant la fait : éclairée ou éteinte, la
/// pièce doit changer autant dans chaque qualité.
#[test]
fn a_glowing_ball_lights_the_room_around_it() {
    for quality in ["low", "medium", "high"] {
        let mut s = Session::new(&format!("ball-{quality}"));
        s.json("set_render_quality", json!({ "quality": quality }));
        s.create(json!({ "Environment": { "time_of_day": 0.0 } }));
        s.object("concrete", [0.0, -0.05, 0.0], [12.0, 0.1, 12.0]);
        s.object("concrete", [0.0, 1.5, -3.0], [12.0, 3.0, 0.1]);
        if !s.gpu() {
            return;
        }
        let shot = |s: &mut Session, name: &str| {
            let name = format!("{name}_{quality}");
            s.shot(
                &name,
                json!([1.5, 1.7, 3.5]),
                json!([-0.5, 1.1, -2.0]),
                [480, 270],
            )
        };
        let off = shot(&mut s, "sans_boule");
        s.create(json!({
            "Transform3d": { "translation": [0.5, 1.2, -1.0], "scale": [0.4, 0.4, 0.4] },
            "Model3d": { "model": "@sphere" },
            "Material3d": { "base_color": [1, 1, 1, 1], "emissive": [6, 5, 4] },
            "PointLight": { "intensity": 8 }
        }));
        let on = shot(&mut s, "boule");
        println!("{quality} : sans {:.1}, avec {:.1}", mean(&off), mean(&on));
        assert!(mean(&on) > 2.0 * mean(&off), "{quality}");
    }
}

#[test]
fn lightning_lights_the_scene() {
    let mut s = Session::new("bolt");
    s.create(json!({ "Environment": { "time_of_day": 21.0, "weather": "cloudy" } }));
    s.object("concrete", [0.0, -0.5, 0.0], [400.0, 1.0, 400.0]);
    s.object("oak", [0.0, 5.0, 0.0], [0.6, 10.0, 0.6]);
    if !s.gpu() {
        return;
    }
    let (eye, at) = (json!([25, 3, 45]), json!([0, 22, 0]));
    let before = s.shot("avant_la_foudre", eye.clone(), at.clone(), [960, 540]);
    s.json("electric_strike", json!({ "position": [3, 0, 0] }));
    s.step(0.05);
    let flash = s.shot("foudre", eye, at, [960, 540]);
    println!("avant {:.1}, éclair {:.1}", mean(&before), mean(&flash));
    assert!(mean(&flash) > 1.3 * mean(&before));
    let strike = s.json("electric_state", json!({}))["last_strike"].clone();
    assert!(
        !strike["ignited"].as_array().unwrap().is_empty(),
        "{strike}"
    );
}

/// « Fais passer un orage sur l'arbre » : la foudre de l'orage le frappe et l'allume.
#[test]
fn a_storm_asked_by_mcp_sets_a_tree_on_fire() {
    let mut s = Session::new("storm");
    s.create(json!({ "Environment": { "time_of_day": 21.0, "weather": "cloudy" } }));
    s.object("concrete", [0.0, -0.5, 0.0], [2000.0, 1.0, 2000.0]);
    let oak = s.object("oak", [0.0, 15.0, 0.0], [0.8, 30.0, 0.8]);
    s.json(
        "add_weather",
        json!({
            "kind": "storm", "x": 0, "z": 0, "to_x": 1, "to_z": 0, "speed": 0, "radius": 200,
            "rain": 0, "lightning": 120, "minutes": 0, "grown": true
        }),
    );
    let struck = |s: &mut Session| s.json("electric_state", json!({}))["last_strike"].clone();
    // Pas à pas jusqu'au coup qui frappe l'arbre.
    let mut strike = json!(null);
    for _ in 0..1200 {
        s.step(0.05);
        strike = struck(&mut s);
        if strike["target"] == json!(oak) {
            break;
        }
    }
    println!("{strike}");
    assert_eq!(strike["target"], json!(oak), "l'arbre n'est jamais frappé");
    assert_eq!(strike["ignited"], json!([oak]));
    if s.gpu() {
        let size = [960, 540];
        let near = s.shot("orage_arbre", json!([40, 3, 70]), json!([0, 30, 0]), size);
        let far = s.shot(
            "orage_loin",
            json!([1500, 40, 2000]),
            json!([0, 450, 0]),
            size,
        );
        s.step(1.0);
        let after = s.shot(
            "orage_apres",
            json!([1500, 40, 2000]),
            json!([0, 450, 0]),
            size,
        );
        println!(
            "près {:.1}, à 2,5 km {:.2}, une seconde après {:.2}",
            mean(&near),
            mean(&far),
            mean(&after)
        );
        assert!(mean(&far) > mean(&after));
    }
    // Le résultat reste lisible une fois l'éclair effacé.
    s.json("remove_weather", json!({}));
    s.step(2.0);
    assert!(struck(&mut s)["at"].is_array());
}
