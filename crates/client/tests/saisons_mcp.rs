//! Validation phase 162, uniquement par MCP : une forêt traverse les quatre saisons sans saut
//! visible, un champ privé d'eau dépérit et le même arrosé donne une récolte, une zone quittée
//! puis retrouvée après 30 jours est dans l'état d'un calcul continu, un million de plantes
//! coûte moins d'une milliseconde par tick, les animaux naissent et un lac gelé porte.
//! Rendu GPU réel ; sans GPU : images ignorées, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{HerdMember, PlantLife, Transform3d};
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
    capturer: Capturer,
    root: PathBuf,
}

impl Session {
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
        let errors = se_gameplay::install(
            &mut engine,
            se_gameplay::GameplayConfig::new(root.join("resources")),
        )
        .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        se_liquid::install_liquids(&mut engine);
        se_heat::install_heat(&mut engine);
        se_script::register_script_component(&mut engine.registry).unwrap();
        let mut s = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        // Même préréglage sur toutes les machines.
        s.ok("set_render_quality", json!({"quality": "low"}));
        s
    }

    fn ground(&mut self) {
        self.ok(
            "create_entity",
            json!({"components": {
                "Name": "sol",
                "Model3d": {"model": "@plan"},
                "Material3d": {"base_color": [0.075, 0.09, 0.03, 1.0], "roughness": 0.95},
                "Transform3d": {"translation": [0, 0, 0], "scale": [3000, 1, 3000]}
            }}),
        );
    }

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

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let reply = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .map(|v: Value| v.get("result").cloned().unwrap_or(v))
            .unwrap_or(Value::Null)
    }

    /// Capture ; `None` sans GPU.
    fn shot(
        &mut self,
        name: &str,
        (w, h): (u32, u32),
        eye: [f32; 3],
        look: [f32; 3],
    ) -> Option<ImageData> {
        let args = json!({ "width": w, "height": h, "eye": eye, "look_at": look });
        let reply = match self.call("screenshot", args) {
            Ok(reply) => reply,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return None;
            }
            Err(e) => panic!("{name} : {e}"),
        };
        let png = reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes.clone()),
                _ => None,
            })
            .unwrap();
        if let (Ok(dir), false) = (std::env::var("SE_SHOT_DIR"), name.is_empty()) {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    }

    /// Part du sol blanchie par la neige.
    fn snow(&mut self) -> f32 {
        let world = &mut self.engine.world;
        let mut q = world.query::<&se_ecs::Environment>();
        q.iter(world).next().map_or(0.0, |e| e.snow)
    }

    fn player(&mut self, x: f32) -> u64 {
        self.ok(
            "create_entity",
            json!({"components": {
                "Player": {"name": "Ana"}, "Transform3d": {"translation": [x, 0, 0]}
            }}),
        )["id"]
            .as_u64()
            .unwrap()
    }
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("nombre attendu : {v}"))
}

/// Écart moyen entre deux images (0 à 255).
fn gap(a: &ImageData, b: &ImageData) -> f64 {
    let sum: u64 = a
        .rgba()
        .iter()
        .zip(b.rgba())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    sum as f64 / a.rgba().len() as f64
}

/// « Fais une forêt et montre-moi une année en accéléré. »
#[test]
fn a_forest_goes_through_the_four_seasons_without_a_jump() {
    let mut s = Session::new();
    s.ground();
    // Une année en 6 minutes : un jour par seconde.
    s.ok(
        "season_set",
        json!({"climate": "continental", "month": 5, "day": 20, "year_minutes": 6.1}),
    );
    s.ok("set_time_of_day", json!({"hour": 12, "day_length": 0}));
    let forest = s.ok(
        "plants_create",
        json!({"kind": "forest", "width": 160, "seed": 4}),
    );
    assert!(number(&forest["plants"]) > 300.0, "{forest}");
    let (eye, look) = ([0.0, 7.0, 104.0], [0.0, 7.0, 0.0]);
    let day = 20u64;
    let small = |s: &mut Session| s.shot("", (240, 135), eye, look);
    let (mut days, mut fades, mut year) = ((0.0f64, 0u64), (0.0f64, 0u32), 0.0);
    let mut last: Option<ImageData> = None;
    // Tous les 6 jours, deux images à un jour d'écart, soit une seconde. La neige tombe ou
    // fond plus vite : on compare alors deux ticks qui se suivent, au plus fort du changement.
    let mut snow = s.snow();
    for step in 0..61u64 {
        for _ in 0..day * 5 {
            s.engine.run_ticks(1);
            let before = std::mem::replace(&mut snow, s.snow());
            assert!((snow - before).abs() < 0.011, "neige : {before} à {snow}");
            if (snow - before).abs() > 0.009 && fades.1 < 6 {
                let Some(a) = small(&mut s) else { return };
                s.engine.run_ticks(1);
                snow = s.snow();
                let b = small(&mut s).unwrap();
                fades = (fades.0.max(gap(&a, &b)), fades.1 + 1);
            }
        }
        let Some(eve) = small(&mut s) else { return };
        let start = snow;
        s.engine.run_ticks(day);
        snow = s.snow();
        let name = match step {
            7 => "ete",
            25 => "automne",
            39 => "hiver",
            58 => "printemps",
            _ => "",
        };
        if !name.is_empty() {
            s.shot(name, (1280, 720), eye, look);
            eprintln!("{name} : {}", s.ok("season_state", json!({})));
        }
        let image = small(&mut s).unwrap();
        let g = gap(&eve, &image);
        if (snow - start).abs() < 0.02 && g > days.0 {
            days = (g, step * 6);
        }
        if let Some(last) = &last {
            year += gap(last, &image);
        }
        last = Some(image);
    }
    eprintln!(
        "écart maximal d'un jour à l'autre : {days:?} ; d'un tick à l'autre pendant que la neige \
         change : {fades:?} ; somme de l'année {year:.0}"
    );
    assert!(year > 60.0, "la forêt change au fil de l'année : {year}");
    // Un jour dure ici une seconde, soit 60 images en jeu : 16 niveaux sur 255 pour une nuit de
    // gel qui fait tomber un dixième des feuilles, moins d'un niveau d'une image à l'autre.
    assert!(days.0 < 16.0, "saut visible : {days:?}");
    assert!(fades.1 > 0 && fades.0 < 4.0, "neige brutale : {fades:?}");
}

/// « Un champ de maïs sans pluie, le même arrosé. »
#[test]
fn a_dry_field_dies_and_a_watered_one_gives_a_harvest() {
    let mut s = Session::new();
    s.ground();
    s.ok(
        "season_set",
        json!({"climate": "mediterranean", "rain": 60, "month": 5, "year_minutes": 60}),
    );
    s.ok("set_time_of_day", json!({"hour": 11, "day_length": 0}));
    let field = |s: &mut Session, x: f32, irrigation: f32| {
        s.ok(
            "plants_create",
            json!({
                "kind": "field", "species": ["corn"], "x": x, "width": 40,
                "irrigation": irrigation, "soil": "sand"
            }),
        )["entity"]
            .clone()
    };
    let dry = field(&mut s, -24.0, 0.0);
    let wet = field(&mut s, 24.0, 7.0);
    // On récolte le jour où c'est mûr.
    for _ in 0..30 {
        s.ok("season_skip", json!({"days": 6}));
        s.engine.run_ticks(5);
        let state = s.ok("plants_state", json!({"entity": wet}));
        if state["species"][0]["stage"] == "ripe" {
            break;
        }
    }
    s.shot("champs", (1280, 720), [0.0, 9.0, 40.0], [0.0, 1.0, 0.0]);
    let (a, b) = (
        s.ok("plants_state", json!({"entity": dry})),
        s.ok("plants_state", json!({"entity": wet})),
    );
    eprintln!("sec : {a}\narrosé : {b}");
    let first = number(&a["species"][0]["plants"]);
    assert!(first < number(&b["species"][0]["plants"]) * 0.2, "{a}");
    assert_eq!(b["species"][0]["stage"], "ripe", "{b}");
    let harvest = s.ok("plants_harvest", json!({"entity": wet}));
    let tons_per_ha = number(&harvest["total_kg"]) / 1000.0 / 0.16;
    eprintln!("récolte : {harvest}, soit {tons_per_ha:.1} t/ha");
    // Maïs irrigué : 8 à 14 t/ha dans les bonnes régions.
    assert!((6.0..18.0).contains(&tons_per_ha), "{harvest}");
    let after = s.ok("plants_state", json!({"entity": wet}));
    assert_eq!(number(&after["species"][0]["plants"]), 0.0, "{after}");
    s.ok("undo", json!({}));
    let back = s.ok("plants_state", json!({"entity": wet}));
    assert!(number(&back["species"][0]["harvest_kg"]) > 0.0, "{back}");
}

/// « Mets le feu à la pinède, en plein été, avec du vent. »
#[test]
fn a_forest_fire_runs_with_the_wind_then_a_command_stops_it() {
    let mut s = Session::new();
    s.ground();
    s.ok(
        "season_set",
        json!({"climate": "mediterranean", "month": 8, "day": 10, "year_minutes": 5000}),
    );
    s.ok("set_time_of_day", json!({"hour": 15, "day_length": 0}));
    s.ok("set_wind", json!({"x": 9, "z": 0}));
    let forest = s.ok(
        "plants_create",
        json!({"kind": "forest", "width": 180, "seed": 4}),
    )["entity"]
        .clone();
    s.engine.run_ticks(20);
    let before = s.ok("plants_state", json!({"entity": forest}));
    eprintln!("avant : {before}");
    let lit = s.ok(
        "plants_ignite",
        json!({"entity": forest, "x": -70, "z": 0, "radius": 6}),
    );
    assert!(number(&lit["fire_risk"]["burns_percent"]) > 90.0, "{lit}");
    s.engine.run_ticks(20 * 60);
    let during = s.ok("plants_state", json!({"entity": forest}));
    eprintln!("pendant : {during}");
    assert!(number(&during["fire"]["burnt_percent"]) > 1.0, "{during}");
    assert!(number(&during["fire"]["power_mw"]) > 1.0, "{during}");
    // Des flammes de 30 m demandent une minute par image sans carte graphique.
    let seen = std::env::var("SE_SHOT_DIR").is_ok();
    let (eye, look) = ([105.0, 34.0, 75.0], [10.0, 10.0, 0.0]);
    if seen {
        s.shot("incendie", (960, 540), eye, look);
        s.ok("set_time_of_day", json!({"hour": 20.7, "day_length": 0}));
        s.shot("incendie-soir", (960, 540), eye, look);
        s.ok("set_time_of_day", json!({"hour": 15, "day_length": 0}));
    }
    s.ok("plants_extinguish", json!({"entity": forest}));
    let after = s.ok("plants_state", json!({"entity": forest}));
    assert!(after["fire"].is_null(), "{after}");
    // La liste donne d'abord les arbres.
    let trees = |v: &Value| number(&v["species"][0]["plants"]);
    assert!(trees(&after) < trees(&before), "{after}");
    s.engine.run_ticks(100);
    assert!(s.ok("plants_state", json!({"entity": forest}))["fire"].is_null());
    if seen {
        s.shot("apres-incendie", (1280, 720), eye, look);
        let (eye, look) = ([-20.0, 27.0, 50.0], [-25.0, 6.0, 0.0]);
        s.shot("arbres-brules", (1280, 720), eye, look);
    }
}

/// Une zone quittée puis retrouvée après 30 jours.
#[test]
fn coming_back_after_30_days_is_like_never_leaving() {
    let run = |leaves: bool| {
        let mut s = Session::new();
        s.ok(
            "season_set",
            json!({"month": 4, "day": 10, "year_minutes": 6.1}),
        );
        let forest = s.ok("plants_create", json!({"kind": "forest", "width": 300}));
        let player = s.player(0.0);
        let go = |s: &mut Session, x: f32| {
            s.ok(
                "set_component",
                json!({"id": player, "name": "Transform3d",
                       "value": {"translation": [x, 0, 0]}}),
            );
        };
        s.engine.run_ticks(40);
        if leaves {
            go(&mut s, 20_000.0);
        }
        s.engine.run_ticks(20 * 30);
        if leaves {
            let state = s.ok("season_state", json!({}));
            assert!(number(&state["zones_waiting"]) > 20.0, "{state}");
            go(&mut s, 0.0);
        }
        s.engine.run_ticks(20);
        let id = forest["entity"].as_u64().unwrap();
        let entity =
            se_gameplay::find_entity(&mut s.engine.world, se_command::EntityId(id)).unwrap();
        s.engine.world.get::<PlantLife>(entity).unwrap().clone()
    };
    let (stayed, left) = (run(false), run(true));
    assert_eq!(stayed, left);
    let green: f32 = stayed.zones[0].cohorts.iter().map(|c| c.leaves).sum();
    assert!(
        green > 1.0,
        "les feuilles sont sorties entre-temps : {green}"
    );
}

/// Plus d'un million de plantes, une année en 30 minutes : d'abord avec les réglages de départ
/// (loin du joueur, les zones attendent son retour), puis toutes calculées chaque jour.
#[test]
fn a_million_plants_cost_less_than_a_millisecond() {
    let full = !cfg!(debug_assertions);
    for (side, radius) in [
        (if full { 4000 } else { 800 }, 300),
        (if full { 1700 } else { 400 }, 2000),
    ] {
        let mut s = Session::new();
        s.ok(
            "season_set",
            json!({"year_minutes": 30, "active_radius": radius}),
        );
        let forest = s.ok(
            "plants_create",
            json!({"kind": "forest", "width": side, "density": 3}),
        );
        s.player(0.0);
        s.engine.run_ticks(50);
        let state = s.ok("season_state", json!({}));
        let ticks = 3000;
        let start = std::time::Instant::now();
        s.engine.run_ticks(ticks);
        let ms = start.elapsed().as_secs_f64() * 1000.0 / ticks as f64;
        eprintln!(
            "{} plantes, rayon {radius} m : {ms:.3} ms par tick, {state}",
            forest["plants"]
        );
        if full {
            assert!(number(&forest["plants"]) > 1e6);
            assert!(ms < 1.0, "{ms} ms par tick");
        }
    }
}

/// « Mets un troupeau et une meute ; en hiver, je veux marcher sur le lac. »
#[test]
fn animals_live_and_a_frozen_lake_bears_a_walker() {
    let mut s = Session::new();
    s.ground();
    s.ok(
        "season_set",
        json!({"climate": "boreal", "month": 5, "year_minutes": 30}),
    );
    s.ok("set_time_of_day", json!({"hour": 13, "day_length": 0}));
    s.ok("plants_create", json!({"kind": "meadow", "width": 400}));
    let deer = s.ok(
        "animals_add",
        json!({"species": "deer", "count": 20, "z": -60}),
    )["entity"]
        .clone();
    let lake = s.ok(
        "create_entity",
        json!({"components": {
            "Name": "lac",
            "Water": {"size": [60, 60], "depth": 4, "wave_height": 0.1},
            "Transform3d": {"translation": [0, 0.3, 60]}
        }}),
    )["id"]
        .clone();
    s.player(0.0);
    s.engine.run_ticks(60);
    let members = |s: &mut Session| {
        let mut q = s.engine.world.query::<(&HerdMember, &Transform3d)>();
        q.iter(&s.engine.world)
            .map(|(m, t)| (m.index, t.translation))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let first = members(&mut s);
    assert_eq!(first.len(), 20, "tout le groupe est visible");
    let mid = first.values().sum::<glam::Vec3>() / first.len() as f32;
    s.shot(
        "cerfs",
        (1280, 720),
        [mid.x, 3.0, mid.z + 16.0],
        [mid.x, 0.5, mid.z],
    );
    s.engine.run_ticks(200);
    let then = members(&mut s);
    let moved = first
        .iter()
        .filter(|(i, p)| then.get(i).is_some_and(|q| q.distance(**p) > 1.0))
        .count();
    assert!(moved > 8, "{moved} animaux ont marché");

    // Jusqu'à la fin du mois de janvier.
    for _ in 0..27 {
        s.ok("season_skip", json!({"days": 10}));
        s.engine.run_ticks(5);
    }
    let group = s.ok("animals_state", json!({"entity": deer}));
    eprintln!("{group}");
    assert!(number(&group["groups"][0]["born"]) >= 3.0, "{group}");
    let state = s.ok("season_state", json!({}));
    eprintln!("{state}");
    assert_eq!(state["ice"][0]["water"], lake);
    assert_eq!(state["ice"][0]["walkable"], true, "{state}");
    s.shot("lac_gele", (1280, 720), [0.0, 4.0, 22.0], [0.0, 0.0, 60.0]);
    // Une caisse posée sur la glace y reste ; au dégel, elle passe au travers.
    let crate_ = s.ok(
        "create_entity",
        json!({"components": {
            "Name": "caisse",
            "Transform3d": {"translation": [0, 1.4, 60]},
            "RigidBody3d": {"kind": "dynamic"},
            "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "density": 2000.0}
        }}),
    )["id"]
        .as_u64()
        .unwrap();
    let height = |s: &mut Session| {
        let e = se_gameplay::find_entity(&mut s.engine.world, se_command::EntityId(crate_));
        s.engine
            .world
            .get::<Transform3d>(e.unwrap())
            .unwrap()
            .translation
            .y
    };
    s.engine.run_ticks(60);
    let y = height(&mut s);
    assert!((y - 0.8).abs() < 0.1, "posée sur la glace : {y}");
    for _ in 0..13 {
        s.ok("season_skip", json!({"days": 10}));
        s.engine.run_ticks(5);
    }
    s.engine.run_ticks(60);
    let state = s.ok("season_state", json!({}));
    assert_eq!(state["ice"].as_array().unwrap().len(), 0, "{state}");
    let y = height(&mut s);
    assert!(y < 0.0, "la glace a fondu : {y}");
}
