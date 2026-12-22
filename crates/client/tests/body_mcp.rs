//! Phase 127 par MCP, sans réglage : « le garde tient une épée, ouvre la porte à la poignée,
//! regarde son ami et pose la main sur la table ». Captures avec `SE_SHOT_DIR=dossier`.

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

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    assets: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.assets.clone();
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
                ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }

    /// Capture : sans GPU, sautée, sauf si `SE_REQUIRE_GPU=1`.
    fn shot(&mut self, name: &str, eye: [f32; 3], look_at: [f32; 3]) {
        let Ok(dir) = std::env::var("SE_SHOT_DIR") else {
            return;
        };
        let args = json!({"width": 1280, "height": 720, "eye": eye, "look_at": look_at});
        match self.call("screenshot", args) {
            Ok(reply) => {
                for c in reply {
                    if let ToolContent::Png(png) = c {
                        std::fs::create_dir_all(&dir).unwrap();
                        std::fs::write(PathBuf::from(&dir).join(format!("{name}.png")), png)
                            .unwrap();
                    }
                }
            }
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("capture ignorée (pas de GPU) : {e}");
            }
            Err(e) => panic!("GPU requis : {e}"),
        }
    }

    fn create(&mut self, components: Value) -> u64 {
        self.ok("create_entity", json!({ "components": components }));
        let name = components["Name"].as_str().unwrap().to_owned();
        self.id_of(&name)
    }

    fn id_of(&mut self, name: &str) -> u64 {
        let world = &mut self.engine.world;
        let mut q = world.query::<(&se_command::EntityId, &se_ecs::Name)>();
        q.iter(world).find(|(_, n)| n.0 == name).unwrap().0.0
    }

    fn component(&mut self, id: u64, name: &str) -> Value {
        let e = se_command::entity_by_id(&mut self.engine.world, se_command::EntityId(id)).unwrap();
        self.engine
            .registry
            .get(&self.engine.world, e, name)
            .unwrap()
            .unwrap_or(Value::Null)
    }
}

fn session() -> Session {
    let assets = std::env::temp_dir().join(format!(
        "se_phase127_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(assets.join("models")).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
    std::fs::copy(
        source.join("personnage.glb"),
        assets.join("models/personnage.glb"),
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_nav::install_nav(&mut engine).unwrap();
    se_anim::install_anim(&mut engine, assets.clone(), true).unwrap();
    Session {
        engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
        assets,
    }
}

fn person(name: &str, at: [f32; 3], yaw: f32) -> Value {
    json!({
        "Name": name,
        "Transform3d": {"translation": at, "rotation": [0, yaw, 0]},
        "Model3d": {"model": "models/personnage.glb"},
        "Allure": {},
    })
}

#[test]
fn a_guard_holds_opens_looks_and_touches() {
    let mut s = session();
    s.create(json!({ "Name": "soleil",
        "DirectionalLight": { "direction": [-0.5, -1.0, -0.4], "intensity": 3.0 } }));
    // La porte crée aussi le cube des murs et du sol.
    let door = s.ok(
        "nav_door_add",
        json!({"position": [0, 0, -3], "motion": "swing"}),
    )["id"]
        .as_u64()
        .unwrap();
    let block = |name: &str, at: [f32; 3], size: [f32; 3], tint: [f32; 4]| {
        json!({
            "Name": name,
            "Transform3d": {"translation": at, "scale": size},
            "Model3d": {"model": "models/building/cube.glb", "tint": tint},
            "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}
        })
    };
    s.create(block(
        "sol",
        [0.0, -0.05, -3.0],
        [14.0, 0.1, 14.0],
        [0.35, 0.37, 0.36, 1.0],
    ));
    for (name, x) in [("mur gauche", -3.25), ("mur droit", 3.25)] {
        s.create(block(
            name,
            [x, 1.3, -3.0],
            [5.5, 2.6, 0.16],
            [0.75, 0.73, 0.68, 1.0],
        ));
    }
    let table = s.create(block(
        "table",
        [1.6, 0.5, -6.2],
        [1.2, 1.0, 0.7],
        [0.45, 0.28, 0.14, 1.0],
    ));
    let guard = s.create(person("garde", [0.0, 0.0, 0.0], 0.0));
    let friend = s.create(person("ami", [-1.8, 0.0, -5.6], 120.0));

    // « Donne une épée au garde. » Aucun modèle à fournir.
    let sword = s.ok("anim_hold_item", json!({"id": guard}))["item"]
        .as_u64()
        .unwrap();
    assert!(s.assets.join("models/epee.glb").exists());
    s.ok("step", json!({"n": 3}));
    s.shot("1_epee_en_main", [1.5, 1.5, -1.9], [0.1, 1.0, 0.0]);

    // « Il va de l'autre côté de la porte. »
    s.ok("nav_build", json!({"min": [-6, -9], "max": [6, 3]}));
    s.ok(
        "set_component",
        json!({"id": guard, "name": "NavAgent", "value": {}}),
    );
    s.ok(
        "crowd_goto",
        json!({"destination": [0.9, 0, -5.3], "ids": [guard], "spread": [0, 0]}),
    );
    let mut touched_while_opening = 0;
    let mut opened_untouched = 0;
    let mut photographed = false;
    let mut widest = 0.0f64;
    let mut nearest_tip = f32::MAX;
    for _ in 0..240 {
        s.ok("step", json!({"n": 1}));
        let open = s.component(door, "NavDoor")["open"].as_f64().unwrap();
        let body = s.ok("body_state", json!({"id": guard}));
        // La main droite tient l'épée : c'est la gauche qui ouvre.
        let touching = body["pose"]["left"]["touching"] == true;
        // Porte fermée : la lame reste du bon côté du battant.
        if widest < 0.02 {
            let held: se_ecs::Transform3d =
                serde_json::from_value(s.component(sword, "Transform3d")).unwrap();
            let tip = held.matrix().transform_point3(glam::Vec3::Y * 0.82).z;
            nearest_tip = nearest_tip.min(tip + 3.0);
        }
        if open > 0.0 && open < 0.35 && widest <= open {
            if touching {
                touched_while_opening += 1;
            } else {
                opened_untouched += 1;
            }
        }
        widest = widest.max(open);
        if !photographed && touching && open > 0.15 {
            photographed = true;
            s.shot("2_main_sur_la_poignee", [2.0, 1.6, -1.0], [0.1, 1.0, -2.9]);
        }
    }
    println!("porte : {touched_while_opening} ticks main posée, {opened_untouched} sans");
    println!("pointe de l'épée à {nearest_tip:.3} m du milieu de la porte");
    assert!(
        nearest_tip > 0.0,
        "la lame traverse la porte : {nearest_tip}"
    );
    assert!(widest > 0.95, "porte ouverte à {widest}");
    assert!(
        touched_while_opening >= 3 && opened_untouched == 0,
        "{touched_while_opening} / {opened_untouched}"
    );
    let at = s.component(guard, "Transform3d");
    assert!(at["translation"][2].as_f64().unwrap() < -5.0, "{at}");
    assert_eq!(s.component(guard, "Reach"), Value::Null, "main relâchée");
    assert_eq!(s.component(door, "NavDoor")["open"], 0.0, "porte refermée");

    // « Il regarde son ami et pose la main sur la table. »
    s.ok("anim_look_at", json!({"id": guard, "target": friend}));
    s.ok("anim_look_at", json!({"id": friend, "target": guard}));
    let mut turned = s.component(guard, "Transform3d");
    turned["rotation"] = json!([0, -40, 0]);
    s.ok(
        "set_component",
        json!({"id": guard, "name": "Transform3d", "value": turned}),
    );
    s.ok(
        "anim_reach",
        json!({"id": guard, "target": table, "hand": "gauche"}),
    );
    s.ok("step", json!({"n": 30}));
    let body = s.ok("body_state", json!({"id": guard}));
    println!("{body}");
    s.shot("3_regard_et_table", [-1.4, 1.9, -8.6], [0.4, 1.0, -5.5]);
    assert_eq!(body["pose"]["left"]["touching"], true, "{body}");
    let excess = body["anatomy"]["worst_excess_deg"].as_f64().unwrap();
    assert!(
        excess < 10.0,
        "bras tordu de {excess}° : {}",
        body["anatomy"]
    );
    assert_eq!(body["held"][0]["item"], sword);

    // Tout s'annule, tout se relâche, et les erreurs guident.
    s.ok("anim_reach", json!({"id": guard, "release": true}));
    s.ok("undo", json!({}));
    assert_ne!(s.component(guard, "Reach"), Value::Null);
    s.ok("anim_hold_item", json!({"id": guard, "release": true}));
    assert_eq!(s.component(sword, "Parent"), Value::Null);
    let e = s
        .call("anim_hold_item", json!({"id": guard, "bone": "queue"}))
        .unwrap_err();
    assert!(e.contains("main_droite"), "{e}");
    let e = s.call("anim_reach", json!({"id": guard})).unwrap_err();
    assert!(e.contains("target"), "{e}");
    let _ = std::fs::remove_dir_all(&s.assets);
}

/// Pousse le gardien dans l'escalier et vérifie toute la chute, jusqu'à ce qu'il soit debout.
fn falls_downstairs(s: &mut Session, guard: u64, speed: f64) {
    // Aucun ragdoll avant la première poussée.
    let known = s.call("ragdoll_state", json!({"id": guard})).is_ok();
    let falls = if known {
        s.ok("ragdoll_state", json!({"id": guard}))["falls"]
            .as_u64()
            .unwrap()
    } else {
        0
    };
    s.ok(
        "ragdoll_push",
        json!({"id": guard, "velocity": [speed, 0, 0]}),
    );
    let shots = speed == -3.2;
    let mut worst = 0.0f64;
    let mut inside: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut lowest = f64::MAX;
    let mut lying: Vec<(i32, glam::Vec3)> = Vec::new();
    for tick in 0..500 {
        s.ok("step", json!({"n": 1}));
        let state = s.ok("ragdoll_state", json!({"id": guard}));
        let name = state["state"].as_str().unwrap().to_owned();
        let body = s.ok("body_state", json!({"id": guard}));
        let anatomy = &body["anatomy"];
        lowest = lowest.min(anatomy["mass_center"][1].as_f64().unwrap());
        // Au premier tick, l'écran montre encore l'animation : la physique vient de naître.
        if name != "standing" && tick > 0 {
            worst = worst.max(anatomy["worst_excess_deg"].as_f64().unwrap());
            if !anatomy["over_limit"].as_array().unwrap().is_empty() {
                println!("{tick} {name} {}", anatomy["over_limit"]);
            }
            for b in anatomy["in_scenery"].as_array().unwrap() {
                inside.push(format!("{tick} {name} {b}"));
            }
        }
        if name == "down" {
            let center = serde_json::from_value::<glam::Vec3>(anatomy["mass_center"].clone());
            lying.push((tick, center.unwrap()));
        }
        if seen.last() != Some(&name) {
            println!(
                "tick {tick} : {name}, {}",
                s.component(guard, "Transform3d")
            );
            seen.push(name.clone());
        }
        let (eye, target) = ([-4.8, 1.5, 1.0], [-2.3, 1.75, 6.1]);
        match tick {
            16 if shots => s.shot("5_chute", eye, target),
            24 if shots => s.shot("6_chute", eye, target),
            _ => {}
        }
        if shots && name == "down" && seen.len() > 2 && state["timer"].as_f64().unwrap() > 0.9 {
            s.shot("7_au_sol", eye, target);
        }
        let up = state["timer"].as_f64().unwrap();
        if shots && name == "getting_up" && (up - 1.5).abs() < 0.026 {
            s.shot("8_se_releve", eye, target);
        }
        if name == "standing" && state["falls"].as_u64().unwrap() > falls {
            s.ok("step", json!({"n": 5}));
            if shots {
                s.shot("9_debout", eye, target);
            }
            break;
        }
    }
    println!(
        "poussée {speed} : butées dépassées d'au plus {worst:.2}°, dans le décor : {inside:?}"
    );
    println!("centre de masse descendu à {lowest:.2} m, états : {seen:?}");
    assert_eq!(seen.last().unwrap(), "standing", "poussée {speed}");
    assert!(seen.iter().any(|x| x == "falling") && seen.iter().any(|x| x == "getting_up"));
    assert!(
        lowest < 2.2,
        "il n'est pas tombé dans l'escalier : {lowest} m"
    );
    assert!(
        worst < 2.0,
        "poussée {speed} : articulation dépassée de {worst}°"
    );
    assert!(inside.is_empty(), "poussée {speed} : {inside:?}");
    let still = lying
        .windows(2)
        // Au sol deux fois de suite, il a bougé entre les deux.
        .filter(|w| w[1].0 == w[0].0 + 1)
        .map(|w| w[1].1.distance(w[0].1))
        .fold(0.0, f32::max);
    assert!(
        still < 0.005,
        "le corps bouge au repos : {still} m par tick"
    );
}

/// « Crée un immeuble avec un escalier, meuble-le, puis fais tomber le gardien dans l'escalier
/// après lui avoir fait ouvrir la porte. »
#[test]
fn a_guard_opens_a_door_falls_downstairs_and_gets_up() {
    let mut s = session();
    s.create(json!({ "Name": "soleil",
        "DirectionalLight": { "direction": [-0.4, -1.0, 0.5], "intensity": 3.0 } }));
    let tower = s.ok(
        "nav_tower_create",
        json!({"position": [0, 0, 0], "floors": 1}),
    );
    let room: [f32; 3] = serde_json::from_value(tower["floors"][1]["room_center"].clone()).unwrap();
    // Escalier du fond : il descend vers −X, de x = 0,66 à −4,1, entre z = 5,5 et 6,8.
    let block = |name: &str, at: [f32; 3], size: [f32; 3], tint: [f32; 4]| {
        json!({
            "Name": name,
            "Transform3d": {"translation": at, "scale": size},
            "Model3d": {"model": "models/building/cube.glb", "tint": tint},
            "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}
        })
    };
    let wood = [0.45, 0.28, 0.14, 1.0];
    s.create(block("commode", [-4.9, 0.5, 6.5], [0.9, 0.8, 0.5], wood));
    s.create(block("coffre", [-2.55, 1.35, 6.62], [0.5, 0.45, 0.3], wood));
    let mut stool = block("tabouret", [-4.7, 0.3, 5.6], [0.35, 0.4, 0.35], wood);
    stool["RigidBody3d"] = json!({"kind": "dynamic"});
    stool["Collider3d"]["density"] = json!(120.0);
    s.create(stool);
    let guard = s.create(person("gardien", room, 180.0));

    s.ok("nav_build", json!({"min": [-10, -9], "max": [10, 9]}));
    s.ok(
        "set_component",
        json!({"id": guard, "name": "NavAgent", "value": {}}),
    );
    s.ok(
        "crowd_goto",
        json!({"destination": [1.15, 3.1, 6.15], "ids": [guard], "spread": [0, 0]}),
    );
    let doors: Vec<u64> = {
        let world = &mut s.engine.world;
        let mut q = world.query::<(&se_command::EntityId, &se_nav::NavDoor)>();
        q.iter(world).map(|(id, _)| id.0).collect()
    };
    let mut touched = 0;
    let mut arrived = false;
    for tick in 0..600 {
        s.ok("step", json!({"n": 1}));
        let opening = doors.iter().any(|d| {
            let open = s.component(*d, "NavDoor")["open"].as_f64().unwrap();
            open > 0.0 && open < 0.35
        });
        if opening {
            let body = s.ok("body_state", json!({"id": guard}));
            let hand = |side: &str| body["pose"][side]["touching"] == true;
            if hand("left") || hand("right") {
                touched += 1;
                if touched == 1 {
                    s.shot("4_porte_de_l_etage", [room[0], 4.7, 0.0], [3.0, 4.0, 2.2]);
                }
            }
        }
        let at = &s.component(guard, "Transform3d")["translation"];
        let (x, z) = (at[0].as_f64().unwrap(), at[2].as_f64().unwrap());
        if (x - 1.15).abs() < 0.25 && (z - 6.15).abs() < 0.25 {
            println!("en haut de l'escalier au tick {tick}");
            arrived = true;
            break;
        }
    }
    assert!(arrived, "{}", s.component(guard, "Transform3d"));
    assert!(touched > 0, "porte ouverte sans la main");
    // Il s'arrête, se tourne vers l'escalier et tombe.
    s.call(
        "crowd_goto",
        json!({"destination": [1.0, 3.1, 6.15], "ids": [guard], "spread": [0, 0]}),
    )
    .unwrap();
    s.ok("step", json!({"n": 15}));
    s.ok("remove_component", json!({"id": guard, "name": "NavAgent"}));
    // Une poussée à peine différente change toute la chute : chacune doit bien finir.
    let top = s.component(guard, "Transform3d");
    for speed in [-3.2, -3.0, -3.1, -3.15, -3.199, -3.21, -3.25] {
        s.ok(
            "set_component",
            json!({"id": guard, "name": "Transform3d", "value": top}),
        );
        s.ok("step", json!({"n": 5}));
        falls_downstairs(&mut s, guard, speed);
    }
    // « Lâche-le de 24 mètres au-dessus du toit » : en l'air, son centre de masse suit la gravité à 2 % près.
    let mut high = s.component(guard, "Transform3d");
    high["translation"] = json!([0.0, 30.0, 0.0]);
    s.ok(
        "set_component",
        json!({"id": guard, "name": "Transform3d", "value": high}),
    );
    s.ok("step", json!({"n": 1}));
    s.ok(
        "ragdoll_push",
        json!({"id": guard, "velocity": [2.5, 0, 0.5]}),
    );
    s.ok("step", json!({"n": 3}));
    let heights: Vec<f64> = (0..21)
        .map(|_| {
            s.ok("step", json!({"n": 1}));
            let body = s.ok("body_state", json!({"id": guard}));
            body["anatomy"]["mass_center"][1].as_f64().unwrap()
        })
        .collect();
    let speed = |i: usize| (heights[i + 1] - heights[i]) / 0.05;
    let gravity = (speed(19) - speed(0)) / (19.0 * 0.05);
    println!("accélération en l'air : {gravity:.3} m/s²");
    assert!((gravity + 9.81).abs() < 0.02 * 9.81, "{gravity}");
    // Le réglage de la masse s'annule comme le reste.
    s.ok("ragdoll_settings", json!({"id": guard, "mass": 110}));
    assert_eq!(s.component(guard, "ActiveRagdoll")["mass"], 110.0);
    s.ok("undo", json!({}));
    assert_eq!(s.component(guard, "ActiveRagdoll")["mass"], 75.0);
    let e = s
        .call("ragdoll_settings", json!({"id": guard, "mass": 0}))
        .unwrap_err();
    assert!(e.contains("5 à 500"), "{e}");
    let _ = std::fs::remove_dir_all(&s.assets);
}

/// « Le garde me suit des yeux quand il me voit, et se retourne vers un bruit. »
#[test]
fn a_guard_looks_at_what_he_sees_and_hears() {
    let mut s = session();
    let guard = s.create(person("garde", [0.0, 0.0, 0.0], 0.0));
    s.ok(
        "senses_set",
        json!({"id": guard, "range": 20, "notice_seconds": 0.2}),
    );
    let gaze = |s: &mut Session| s.ok("body_state", json!({"id": guard}))["pose"]["gaze"].clone();
    s.ok("step", json!({"n": 10}));
    assert_eq!(s.component(guard, "LookAt"), Value::Null, "rien à regarder");

    // Un joueur devant lui, à sa droite : la tête le suit.
    let mut hero = person("joueur", [2.0, 0.0, -4.0], 0.0);
    hero["Player"] = json!({});
    let hero = s.create(hero);
    s.ok("step", json!({"n": 40}));
    let look = s.component(guard, "LookAt");
    assert_eq!(look["target"], json!(hero), "{look}");
    let right = gaze(&mut s);
    assert!(right["weight"].as_f64().unwrap() > 0.95, "{right}");
    let yaw = right["yaw"].as_f64().unwrap();
    assert!(
        (yaw.abs() - 26.6).abs() < 3.0,
        "atan(2/4) attendu : {right}"
    );
    let mut moved = s.component(hero, "Transform3d");
    moved["translation"] = json!([-2.0, 0.0, -4.0]);
    s.ok(
        "set_component",
        json!({"id": hero, "name": "Transform3d", "value": moved}),
    );
    s.ok("step", json!({"n": 40}));
    let left = gaze(&mut s)["yaw"].as_f64().unwrap();
    assert!((left + yaw).abs() < 3.0, "{yaw} puis {left}");

    // Un regard demandé passe avant ; sans regard ni joueur, la tête revient.
    s.ok(
        "anim_look_at",
        json!({"id": guard, "point": [0.0, 1.5, -5.0]}),
    );
    s.ok("step", json!({"n": 40}));
    assert!(gaze(&mut s)["yaw"].as_f64().unwrap().abs() < 2.0);
    s.ok("anim_look_at", json!({"id": guard, "stop": true}));
    s.ok("delete_entity", json!({"id": hero, "confirm": true}));
    s.ok("step", json!({"n": 500}));
    assert_eq!(s.component(guard, "LookAt"), Value::Null, "calmé");
    assert!(gaze(&mut s).is_null() || gaze(&mut s)["weight"].as_f64().unwrap() < 0.05);

    // Un bruit sur le côté.
    s.ok(
        "senses_noise",
        json!({"position": [3.0, 0.0, -3.0], "loudness": 90}),
    );
    s.ok("step", json!({"n": 20}));
    let look = s.component(guard, "LookAt");
    assert_eq!(look["auto"], json!(true), "{look}");
    assert!(gaze(&mut s)["weight"].as_f64().unwrap() > 0.8);
    s.ok("senses_set", json!({"id": guard, "gaze": false}));
    s.ok("step", json!({"n": 2}));
    assert_eq!(s.component(guard, "LookAt"), Value::Null, "regard coupé");
    let _ = std::fs::remove_dir_all(&s.assets);
}
