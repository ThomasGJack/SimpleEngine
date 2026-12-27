//! Phase 171 : « fais-moi un jeu de course avec 8 voitures sur une île », puis cinq retouches
//! en langage courant, uniquement par les outils MCP. Le jeu a un menu, une course de trois
//! tours, des adversaires, un classement et des sons ; l'IA termine la course ; tout s'annule.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{ImageData, TextureFilter};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    assets: PathBuf,
    capturer: Capturer,
    png: Option<Vec<u8>>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_race::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
            root,
            assets,
            png: None,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let size = client::game_ui::ui_size((1280, 720));
        let assets = self.assets.clone();
        // Ce que fait la boucle du client avant chaque appel.
        for line in client::race_view::headless_ui(
            &mut self.engine.world,
            &self.engine.registry,
            &assets,
            size,
        ) {
            assert!(line.starts_with("UI en jeu"), "{line}");
        }
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, r: &se_mcp::ScreenshotRequest| capturer.capture(engine, r);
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
        let content = rx.try_recv().unwrap()?;
        let mut out = Value::Null;
        for c in content {
            match c {
                ToolContent::Text(t) => {
                    // Un résumé en clair suit parfois le résultat.
                    match serde_json::from_str(&t) {
                        Ok(v) => out = v,
                        Err(_) if out.is_null() => out = Value::String(t),
                        Err(_) => {}
                    }
                }
                ToolContent::Json(v) => out = v,
                ToolContent::Png(p) => self.png = Some(p),
            }
        }
        client::race_view::headless_ui(
            &mut self.engine.world,
            &self.engine.registry,
            &assets,
            size,
        );
        Ok(out)
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_sentence_and_five_tweaks_give_a_complete_game() {
    let mut rig = Rig::new("race_mcp");
    let made = rig.ok(
        "race_create",
        json!({ "description": "fais-moi un jeu de course avec 8 voitures sur une île" }),
    );
    assert_eq!(made["game"]["cars"].as_array().unwrap().len(), 8);
    assert_eq!(made["game"]["laps"], 3);
    assert_eq!(made["test_drive"]["finished"], true);

    // Cinq retouches, telles que l'IA les traduit.
    // « Ma voiture : une petite sportive jaune, facile à conduire. »
    rig.ok(
        "race_cars",
        json!({ "car": 0, "style": "sportive", "color": "jaune", "handling": "facile" }),
    );
    // « Le circuit est trop court, et je veux plus de virages. »
    let track = rig.ok("race_track", json!({ "length": 1700, "twisty": 0.7 }));
    assert_eq!(track["test_drive"]["finished"], true, "{track}");
    // « Mets un coucher de soleil. »
    rig.ok("race_scenery", json!({ "time_of_day": 17.6 }));
    // « Les autres sont trop forts. »
    rig.ok("race_rules", json!({ "difficulty": "facile" }));
    // « Ma voiture doit gronder comme une vieille américaine, avec des pétarades. »
    rig.ok(
        "race_cars",
        json!({ "car": 0, "engine": { "preset": "muscle", "crackle": 0.9 } }),
    );
    let wrong = rig.call("race_cars", json!({ "car": 0, "engine": "fusée" }));
    assert!(wrong.is_err_and(|e| e.contains("muscle") && e.contains("berline")));
    let mine = |rig: &mut Rig| {
        let world = &mut rig.engine.world;
        world
            .query::<(&se_command::EntityId, &se_race::RaceCar)>()
            .iter(world)
            .find(|(_, c)| c.slot == 0 && !c.traffic)
            .map(|(id, _)| id.0)
            .unwrap()
    };
    let id = mine(&mut rig);
    let sound = rig.ok("vehicle_sound", json!({ "id": id }));
    assert_eq!(sound["sound"]["cylinders"], 8, "{sound}");
    assert_eq!(sound["deduced"], false, "{sound}");
    for check in sound["checks"].as_array().unwrap() {
        let (want, found) = (
            check["firing_hz"].as_f64().unwrap(),
            check["found"]["hz"].as_f64().unwrap(),
        );
        assert!((found / want - 1.0).abs() < 0.03, "{check}");
    }
    // Réglé par l'identifiant, le bruit reste celui de la voiture après une autre retouche.
    rig.ok(
        "vehicle_sound",
        json!({ "id": id, "settings": { "muffler": 0.9 }, "preview": "captures/moteur.wav" }),
    );
    assert!(rig.assets.join("captures/moteur.wav").is_file());
    rig.ok("race_cars", json!({ "car": 1, "name": "Zoé" }));
    let id = mine(&mut rig);
    let sound = rig.ok("vehicle_sound", json!({ "id": id }));
    assert_eq!(sound["sound"]["muffler"], 0.9, "{sound}");
    assert_eq!(sound["sound"]["crackle"], 0.9, "{sound}");
    rig.ok("vehicle_sound", json!({ "id": id, "auto": true }));
    let id = mine(&mut rig);
    let sound = rig.ok("vehicle_sound", json!({ "id": id }));
    assert_eq!(sound["deduced"], true, "{sound}");
    // « Mets plus de fumée à mes pneus » : gardé après une autre retouche.
    let tyres = rig.ok(
        "vehicle_tyres",
        json!({ "id": id, "smoke": 2.0, "preview": "captures/derapage.wav", "ground": "gravier" }),
    );
    assert_eq!(tyres["wheels"].as_array().map(Vec::len), Some(4), "{tyres}");
    assert_eq!(tyres["effects"]["smoke"], 2.0, "{tyres}");
    assert!(rig.assets.join("captures/derapage.wav").is_file());
    let check = |ground: &str| {
        let all = tyres["checks"].as_array().unwrap();
        all.iter().find(|c| c["ground"] == ground).unwrap()["note_above_noise_db"]
            .as_f64()
            .unwrap()
    };
    assert!(check("enrobe") > check("herbe") + 6.0, "{tyres}");
    rig.ok("race_cars", json!({ "car": 1, "name": "Lou" }));
    let id = mine(&mut rig);
    let tyres = rig.ok("vehicle_tyres", json!({ "id": id }));
    assert_eq!(tyres["effects"]["smoke"], 2.0, "{tyres}");
    let wrong = rig.call("vehicle_tyres", json!({ "id": id, "smoke": 9 }));
    assert!(wrong.is_err_and(|e| e.contains("smoke")));
    // Redemander la même chose n'est pas une erreur.
    rig.ok("vehicle_tyres", json!({ "id": id, "smoke": 2.0 }));
    rig.ok("vehicle_tyres", json!({ "id": id, "auto": true }));
    let id = mine(&mut rig);
    let tyres = rig.ok("vehicle_tyres", json!({ "id": id, "auto": true }));
    assert_eq!(tyres["effects"]["smoke"], 1.0, "{tyres}");
    // « Mets-lui un V8 6,2 L froid avec double sortie sport » : la course garde le moteur (phase 219).
    let v8 = json!({ "id": id, "describe": "un V8 6,2 L froid avec double sortie sport" });
    let fitted = rig.ok("vehicle_engine", v8);
    assert_eq!(fitted["engine"], "V8 6,2 L", "{fitted}");
    assert!(fitted["note"].is_string() && fitted["celsius"].as_i64() < Some(40));
    // Dans une voiture réaliste, la puissance aussi.
    rig.ok("race_cars", json!({ "car": 1, "handling": "realiste" }));
    let world = &mut rig.engine.world;
    let rival = world
        .query::<(&se_command::EntityId, &se_race::RaceCar)>()
        .iter(world)
        .find(|(_, c)| c.slot == 1 && !c.traffic)
        .map(|(id, _)| id.0)
        .unwrap();
    let fitted = rig.ok(
        "vehicle_engine",
        json!({ "id": rival, "describe": "un V8 6,2 L de 500 ch" }),
    );
    assert_eq!(fitted["power_ch"], 500.0, "{fitted}");
    rig.ok("race_cars", json!({ "car": 1, "name": "Zoé" }));
    let id = mine(&mut rig);
    let kept = rig.ok("vehicle_engine", json!({ "id": id }));
    assert_eq!(kept["engine"], "V8 6,2 L", "{kept}");
    // « Appelle-le Turbo Island. »
    rig.ok("race_rules", json!({ "title": "Turbo Island" }));

    // Avant tout tick, le menu montre déjà le jeu tel qu'il est réglé.
    let title = rig.ok("ui_get", json!({ "key": "course.title" }));
    assert!(title.to_string().contains("Turbo Island"), "{title}");
    let level = rig.ok("ui_get", json!({ "key": "race.difficulty" }));
    assert!(
        level["value"].to_string().contains("Tranquilles"),
        "{level}"
    );

    // Menu : les boutons du joueur lancent la partie.
    let ui = rig.ok("ui_list", json!({}));
    assert!(ui.to_string().contains("course_menu"), "{ui}");
    rig.ok("ui_click", json!({ "key": "race.play" }));
    let status = rig.ok("race_status", json!({}));
    assert_eq!(status["race"]["phase"], "compte à rebours", "{status}");
    assert_eq!(status["game"]["title"], "Turbo Island");
    assert_eq!(status["game"]["cars"][0]["color"], "#f2b01e");
    assert_eq!(status["road_up_to_date"], true);
    // Le compteur est à l'écran.
    rig.ok("step", json!({ "n": 2 }));
    let hud = rig.ok("ui_get", json!({ "key": "course.lap" }));
    assert!(hud["value"].to_string().contains("Tour 1 / 3"), "{hud}");

    // Les huit moteurs s'entendent sur la grille.
    let heard = rig.ok("audio_record", json!({ "secs": 1.0 }));
    assert!(heard["sources"].as_u64().unwrap() >= 8, "{heard}");
    let loud = |v: &Value| {
        v.as_array()
            .unwrap()
            .iter()
            .any(|l| l.as_f64() > Some(-45.0))
    };
    assert!(loud(&heard["left_db"]), "{heard}");

    // L'IA termine la course : trois tours, huit classés.
    let end = rig.ok("race_control", json!({ "action": "finish" }));
    assert_eq!(end["phase"], "terminée", "{end}");
    let standings = end["standings"].as_array().unwrap();
    assert_eq!(standings.len(), 8);
    let result = rig.ok("ui_get", json!({ "key": "course.result" }));
    assert!(!result["value"].to_string().is_empty(), "{result}");
    rig.ok("screenshot", json!({ "width": 640, "height": 360 }));
    let image = ImageData::from_png_bytes(&rig.png.take().unwrap(), "course").unwrap();
    assert_eq!((image.width(), image.height()), (640, 360));

    // Projet complet sur le disque : écrans, sons, commandes, serveur.
    for file in [
        "jeu.seproj",
        "assets/scenes/course.sescene",
        "assets/course.seserver",
        "assets/input.toml",
        "assets/ui/course_menu.seui",
        "assets/audio/race/musique.wav",
    ] {
        assert!(rig.root.join(file).is_file(), "{file} manque");
    }
    let project = se_build::ProjectFile::load(&rig.root.join("jeu.seproj")).unwrap();
    assert_eq!(project.name, "Turbo Island");
    assert_eq!(project.executable_name(), "TurboIsland");
    assert!(project.multiplayer.unwrap().menu);
    let menu = std::fs::read_to_string(rig.assets.join("ui/course_menu.seui")).unwrap();
    assert!(menu.contains("Turbo Island"));
    // La scène enregistrée se rouvre telle quelle.
    rig.ok("race_control", json!({ "action": "menu" }));
    let mut engine = Engine::new(20.0).unwrap();
    se_race::install(&mut engine).unwrap();
    engine
        .load_scene(rig.assets.join("scenes/course.sescene"))
        .unwrap();
    assert!(!se_race::scene::is_stale(&mut engine.world));

    // La dernière retouche s'annule.
    rig.ok("undo", json!({}));
    let status = rig.ok("race_status", json!({}));
    assert_ne!(status["game"]["title"], "Turbo Island");
}

#[test]
fn mistakes_are_explained_and_change_nothing() {
    let mut rig = Rig::new("race_mcp_erreurs");
    let e = rig
        .call("race_track", json!({ "length": 900 }))
        .unwrap_err();
    assert!(e.contains("race_create"), "{e}");
    rig.ok(
        "race_create",
        json!({ "description": "contre la montre dans le désert, 1 tour" }),
    );
    let before = rig.ok("race_status", json!({}));
    let e = rig
        .call("race_create", json!({ "description": "autre chose" }))
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    let e = rig
        .call("race_track_point", json!({ "index": 99 }))
        .unwrap_err();
    assert!(e.contains("0 à"), "{e}");
    let e = rig
        .call("race_cars", json!({ "color": "arc-en-ciel" }))
        .unwrap_err();
    assert!(e.contains("rouge"), "{e}");
    let e = rig.call("race_rules", json!({ "tours": 3 })).unwrap_err();
    assert!(e.contains("laps"), "{e}");
    let e = rig
        .call("race_track", json!({ "points": [[0, 0, 0], [5, 0, 0]] }))
        .unwrap_err();
    assert!(!e.is_empty());
    assert_eq!(before, rig.ok("race_status", json!({})));

    // Un point se déplace, s'ajoute et se retire.
    let count = before["points"].as_array().unwrap().len();
    rig.ok(
        "race_track_point",
        json!({ "index": 2, "offset": [6, 1, 0], "width": 13 }),
    );
    rig.ok("race_track_point", json!({ "index": 2, "action": "add" }));
    let now = rig.ok("race_status", json!({}));
    assert_eq!(now["points"].as_array().unwrap().len(), count + 1);
    assert_eq!(now["points"][2]["width"], 13.0);
    rig.ok(
        "race_track_point",
        json!({ "index": 3, "action": "remove" }),
    );
    let now = rig.ok("race_status", json!({}));
    assert_eq!(now["points"].as_array().unwrap().len(), count);
    assert_eq!(now["road_up_to_date"], true);
    // Un tracé dessiné à la main, sur mesure.
    rig.ok(
        "race_track",
        json!({ "points": [[0, 2, 0], [120, 4, 0], [180, 6, 80], [100, 5, 160], [-20, 3, 120]] }),
    );
    let drive = rig.ok("race_test_drive", json!({ "tune": true }));
    assert_eq!(drive["finished"], true, "{drive}");
}

/// Demandes de débutant qui laissaient un jeu bancal : une course sans adversaires, un titre qui
/// ment, un joueur en ligne sans voiture, un tracé dessiné sous la mer.
#[test]
fn a_changed_mind_keeps_the_game_coherent() {
    let mut rig = Rig::new("race_mcp_avis");
    let slots = |rig: &Rig| {
        let text = std::fs::read_to_string(rig.assets.join("course.seserver")).unwrap();
        let line = text.lines().find_map(|l| l.strip_prefix("slots = "));
        line.unwrap().parse::<usize>().unwrap()
    };
    let made = rig.ok(
        "race_create",
        json!({ "description": "contre la montre en forêt, 1 tour, circuit de 600 m" }),
    );
    assert_eq!(made["players"], 1);
    assert_eq!(made["notes"], json!([]));

    // « En fait je veux une course. »
    rig.ok("race_rules", json!({ "mode": "course" }));
    let game = rig.ok("race_status", json!({}))["game"].clone();
    assert_eq!(game["cars"].as_array().unwrap().len(), 8);
    assert_eq!(game["title"], "Grand Prix de la forêt");
    assert_eq!(slots(&rig), 4);
    // « Et avec la police aux trousses. »
    rig.ok("race_rules", json!({ "mode": "poursuite" }));
    let game = rig.ok("race_status", json!({}))["game"].clone();
    assert_eq!(game["cars"][1]["style"], "police");
    assert_ne!(game["cars"][0]["style"], "police");
    rig.ok("race_rules", json!({ "mode": "course" }));
    let game = rig.ok("race_status", json!({}))["game"].clone();
    assert_ne!(game["cars"][1]["style"], "police");
    // « Juste deux voitures. »
    rig.ok("race_cars", json!({ "count": 2 }));
    assert_eq!(slots(&rig), 2);
    rig.ok("race_cars", json!({ "car": "Joueur", "color": "rose" }));
    // Un mot règle la suspension ; un mot inconnu liste les choix.
    rig.ok(
        "race_cars",
        json!({ "car": "Joueur", "suspension": "souple" }),
    );

    // Réglages fins, à la main puis d'un fichier de véhicule.
    let tuning = |rig: &mut Rig| rig.ok("race_status", json!({}))["game"]["cars"][0].clone();
    let easy = rig.call(
        "race_cars",
        json!({ "handling": "facile", "tuning": { "mass": 1200 } }),
    );
    assert!(easy.unwrap_err().contains("realiste"));
    rig.ok(
        "race_cars",
        json!({ "handling": "realiste", "tuning": { "mass": 1200, "power_kw": 300 } }),
    );
    rig.ok("race_cars", json!({ "tuning": { "power_kw": null } }));
    assert_eq!(tuning(&mut rig)["tuning"], json!({ "mass": 1200.0 }));
    let unknown = rig.call("race_cars", json!({ "tuning": { "masse": 1 } }));
    assert!(unknown.unwrap_err().contains("mass"));
    let file = "version = 2\nname = \"Essai\"\n[params.real_car]\nmass = 1111.0\n";
    std::fs::write(rig.assets.join("essai.sevehicle"), file).unwrap();
    rig.ok("race_cars", json!({ "vehicle": "essai.sevehicle" }));
    assert_eq!(tuning(&mut rig)["tuning"]["mass"], 1111.0);
    assert!(
        rig.call("race_cars", json!({ "vehicle": "absent.sevehicle" }))
            .is_err()
    );

    // Un carré dessiné à plat, puis posé sur une île.
    let square = json!([[0, 0, 0], [100, 0, 0], [100, 0, 100], [0, 0, 100]]);
    rig.ok("race_track", json!({ "points": square }));
    rig.ok("race_scenery", json!({ "landscape": "ile" }));
    let status = rig.ok("race_status", json!({}));
    assert_eq!(status["game"]["title"], "Grand Prix de l'île");
    assert!(status["points"][0]["position"][1].as_f64().unwrap() >= 2.0);
    assert_eq!(status["road_up_to_date"], true);
    rig.ok("race_track", json!({ "points": square }));
    assert_eq!(rig.ok("race_test_drive", json!({}))["finished"], true);
    assert!(rig.call("race_rules", json!({ "title": " " })).is_err());
}

#[test]
fn bikes_and_boats_are_one_sentence_away() {
    let mut rig = Rig::new("race_mcp_engins");
    let styles = |rig: &mut Rig| -> Vec<String> {
        let mut q = rig.engine.world.query::<&se_vehicle::Vehicle>();
        q.iter(&rig.engine.world)
            .map(|v| format!("{:?}", v.params.kind()))
            .collect()
    };
    let water = |rig: &mut Rig| {
        se_race::systems::race_world(&mut rig.engine.world)
            .unwrap()
            .water
    };

    let made = rig.ok(
        "race_create",
        json!({ "description": "une course de 6 motos en montagne" }),
    );
    assert_eq!(styles(&mut rig), ["Moto"; 6], "{made}");
    assert!(!water(&mut rig));

    // « Finalement, des bateaux » : tout le monde change, et le circuit passe sur l'eau.
    let boats = rig.ok("race_cars", json!({ "car": "all", "style": "bateau" }));
    assert_eq!(styles(&mut rig), ["Boat"; 6], "{boats}");
    assert!(water(&mut rig));
    let game = rig.ok("race_status", json!({}))["game"].clone();
    assert_eq!(game["title"], "Régate à moteur de la montagne");
    let drive = rig.ok("race_test_drive", json!({}));
    assert_eq!(drive["finished"], true, "{drive}");

    // Annuler rend les motos et la route.
    rig.ok("undo", json!({}));
    assert_eq!(styles(&mut rig), ["Moto"; 6]);
    assert!(!water(&mut rig));

    // Une partie de jet-skis jouée jusqu'au bout par l'IA, vue sur une image.
    rig.ok(
        "race_create",
        json!({ "description": "une course de 4 jet-skis en un tour à la plage", "confirm": true }),
    );
    let end = rig.ok("race_control", json!({ "action": "finish" }));
    assert_eq!(end["phase"], "terminée", "{end}");
    assert_eq!(end["standings"].as_array().unwrap().len(), 4);
    rig.ok("screenshot", json!({}));
    assert!(rig.png.take().is_some_and(|png| png.len() > 20_000));
}
