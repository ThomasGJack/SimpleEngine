//! Petits jeux 2D créés par le MCP comme le ferait un débutant, puis joués : menus, pause,
//! niveaux, parties enregistrées et reprises « le lendemain » dans un autre programme.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use client::game_io::GameIo;
use client::game_ui::{self, GameUi};
use glam::Vec2;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::ComponentRegistry;
use se_input::gilrs::{Axis, Button};
use se_input::{PhysicalInput, TouchLayout};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_physics::{PhysicsConfig, add_physics_systems};
use se_script::{ScriptHost, register_script_component, run_scripts};
use se_script_api::creator::PlayerData;
use se_ui::UiFlow;
use serde_json::{Value, json};
use winit::event::TouchPhase;

const TICK: Duration = Duration::from_millis(50);

/// Le héros compte le temps, retient un objet par son numéro et marche.
const HERO: &str = r#"--!strict
function on_start(self: number)
    local d = entity.get(self, "Data")
    for _, id in world.query("Name") do
        if entity.get(id, "Name") == "coffre" then d.cible = id end
    end
    entity.set(self, "Data", d)
    timer.every(1, "tic")
    physics.set_gravity({ 0, -3 })
end
function tic(self: number)
    local d = entity.get(self, "Data")
    d.temps += 1
    entity.set(self, "Data", d)
end
function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    t.translation[1] += input.axis("gauche", "droite") * 4 * dt
    entity.set(self, "Transform", t)
    if input.just_pressed("pause") then ui.open("pause") end
end
"#;

/// Le menu reçoit ses boutons, et compte ce qu'il reçoit.
const MENU: &str = r#"--!strict
function on_start(self: number)
    ui.open("titre")
end
function on_ui_action(self: number, action: string, screen: string)
    local d = entity.get(self, "Data")
    d.clics += 1
    entity.set(self, "Data", d)
    if action == "jouer" then
        ui.close()
        scene.load("niveau1")
    elseif action == "continuer" then
        save.load("partie-1")
    end
end
"#;

fn folder(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("se_jeux2d_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["assets/scenes", "assets/scripts", "assets/ui"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    root
}

/// Le jeu lancé, avec les outils de l'IA.
struct Game {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
}

impl Game {
    /// Lance le jeu du dossier `root` sur `scene`, s'il en a une.
    fn launch(root: &Path, scene: Option<&str>) -> Self {
        let assets = root.join("assets");
        let mut engine = Engine::new(20.0).unwrap();
        register_script_component(&mut engine.registry).unwrap();
        se_script_api::install(&mut engine).unwrap();
        let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        add_physics_systems(&mut engine, PhysicsConfig::default());
        let mut player = PlayerData::default();
        player.set_dir(root.join("parties"));
        engine.world.insert_resource(player);
        let (loaded, messages) = game_ui::load_flow(&mut engine.world, &assets, None);
        assert!(loaded, "{messages:?}");
        GameIo::load(&mut engine.world, &assets).before_ticks(&mut engine.world, TICK);
        if let Some(scene) = scene {
            let path = assets.join(scene);
            engine.load_scene(&path).unwrap();
            se_command::assign_ids(&mut engine.world, &engine.registry);
            se_script_api::start_scenes(
                &mut engine.world,
                &engine.registry,
                &assets,
                Some(&path),
                None,
            );
        }
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            root: root.to_owned(),
        }
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let (request, mut rx) = McpRequest::new("test", tool, args.clone());
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root.join("assets"),
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = rx.try_recv().unwrap();
        content
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Json(v) => Some(v),
                ToolContent::Png(_) => None,
            })
            .unwrap_or_default()
    }

    fn id(&mut self, name: &str) -> Option<u64> {
        let all = self.ok("query_entities", json!({ "name_contains": name }));
        all["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .and_then(|e| e["id"].as_u64())
    }

    fn get(&mut self, name: &str, component: &str) -> Value {
        let id = self.id(name).unwrap_or_else(|| panic!("« {name} » absent"));
        self.ok("get_component", json!({ "id": id, "name": component }))
    }

    fn x(&mut self) -> f64 {
        self.get("heros", "Transform")["translation"][0]
            .as_f64()
            .unwrap()
    }

    fn stack(&self) -> Vec<String> {
        self.engine.world.get_non_send::<UiFlow>().unwrap().stack()
    }

    fn click(&mut self, key: &str) {
        self.ok("ui_click", json!({ "key": key }));
        self.engine.run_ticks(3);
    }

    fn errors(&mut self) -> String {
        self.ok("get_logs", json!({}))["scripts"].to_string()
    }
}

fn screen(name: &str, extra: Value, buttons: &[(&str, &str)]) -> Value {
    let buttons: Vec<Value> = buttons
        .iter()
        .map(|(id, action)| json!({ "type": "button", "id": id, "text": id, "action": action }))
        .collect();
    let mut doc = json!({ "version": 1, "name": name,
        "root": { "type": "panel", "children": buttons } });
    doc.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    json!({ "screen": doc })
}

/// Le jeu d'un débutant : un menu, deux niveaux, une pause, écrits par les outils.
fn build(name: &str) -> PathBuf {
    let root = folder(name);
    std::fs::write(
        root.join("assets/input.toml"),
        "version = 1\n[actions]\ngauche = [\"Key:ArrowLeft\", \"PadAxis:LeftStickX-\"]\n\
         droite = [\"Key:ArrowRight\", \"PadAxis:LeftStickX+\"]\npause = [\"Key:Escape\"]\n",
    )
    .unwrap();
    let mut g = Game::launch(&root, None);
    let titre = [("jouer", "jouer"), ("continuer", "continuer")];
    g.ok(
        "ui_write_screen",
        screen("titre", json!({ "back": "none" }), &titre),
    );
    g.ok(
        "ui_write_screen",
        screen(
            "pause",
            json!({ "overlay": true, "pause": true }),
            &[
                ("reprendre", "back"),
                ("suite", "scene:niveau2"),
                ("recommencer", "scene_restart"),
            ],
        ),
    );
    g.ok(
        "write_script",
        json!({ "path": "heros.luau", "source": HERO }),
    );
    g.ok(
        "write_script",
        json!({ "path": "menu.luau", "source": MENU }),
    );
    let entity = |g: &mut Game, components: Value| {
        g.ok("create_entity", json!({ "components": components }));
    };
    let clear = |g: &mut Game| {
        for name in ["menu", "coffre", "heros"] {
            while let Some(id) = g.id(name) {
                g.ok("delete_entity", json!({ "id": id, "confirm": true }));
            }
        }
    };
    let at = |x: f32| json!({ "translation": [x, 0] });
    entity(
        &mut g,
        json!({ "Name": "menu", "Transform": at(0.0), "Data": { "clics": 0 },
            "Script": { "path": "menu.luau" } }),
    );
    g.ok("save_scene", json!({ "path": "scenes/menu.sescene" }));
    for (scene, x) in [("niveau1", 0.0), ("niveau2", 5.0)] {
        clear(&mut g);
        entity(&mut g, json!({ "Name": "coffre", "Transform": at(9.0) }));
        entity(
            &mut g,
            json!({ "Name": "heros", "Transform": at(x), "Data": { "temps": 0 },
                "Script": { "path": "heros.luau" } }),
        );
        g.ok(
            "save_scene",
            json!({ "path": format!("scenes/{scene}.sescene") }),
        );
    }
    root
}

const MENU_SCENE: Option<&str> = Some("scenes/menu.sescene");

#[test]
fn a_saved_game_resumes_the_next_day_where_it_was() {
    let root = build("reprise");
    let mut g = Game::launch(&root, MENU_SCENE);
    g.engine.run_ticks(2);
    assert_eq!(g.stack(), ["titre"]);
    // Partie avancée pas à pas par une IA : le script reçoit le clic, une seule fois.
    g.ok("ui_click", json!({ "key": "continuer" }));
    g.ok("step", json!({ "n": 1 }));
    assert_eq!(g.get("menu", "Data")["clics"], 1);
    g.click("jouer");
    assert!(g.stack().is_empty(), "ui.close ferme le menu ouvert seul");
    g.ok(
        "press_action",
        json!({ "actions": ["droite"], "ticks": 20 }),
    );
    g.engine.run_ticks(15);
    // Bouton « scene:niveau2 », sans script.
    g.ok("ui_open", json!({ "screen": "pause" }));
    g.click("suite");
    assert!(g.stack().is_empty());
    assert!((g.x() - 5.0).abs() < 1e-3);
    g.ok(
        "press_action",
        json!({ "actions": ["droite"], "ticks": 20 }),
    );
    g.engine.run_ticks(5);
    let (x, data, coffre) = (g.x(), g.get("heros", "Data"), g.id("coffre"));
    assert_eq!(data["cible"].as_u64(), coffre);
    g.ok(
        "save_write",
        json!({ "slot": "partie-1", "data": { "vies": 2 } }),
    );
    assert!(g.errors().contains("[]"), "{}", g.errors());
    drop(g);

    // Le lendemain : autre programme, le menu, « Continuer ».
    let mut g = Game::launch(&root, MENU_SCENE);
    g.engine.run_ticks(7);
    g.click("continuer");
    assert!(
        g.stack().is_empty(),
        "le menu ne reste pas devant la partie"
    );
    assert!((g.x() - x).abs() < 1e-3);
    let again = g.get("heros", "Data");
    assert_eq!(again["temps"], data["temps"]);
    assert_eq!(again["cible"].as_u64(), g.id("coffre"), "la cible est là");
    let gravity = g.engine.world.resource::<PhysicsConfig>().gravity;
    assert!((gravity.y + 3.0).abs() < 1e-5, "{gravity}");
    g.engine.run_ticks(20);
    let later = g.get("heros", "Data")["temps"].as_f64().unwrap();
    assert!((later - data["temps"].as_f64().unwrap() - 1.0).abs() < 1e-9);
    // Recommencer : le niveau 2, celui de la partie, pas le menu.
    g.ok("ui_open", json!({ "screen": "pause" }));
    g.click("recommencer");
    assert!((g.x() - 5.0).abs() < 1e-3);
    assert_eq!(g.get("heros", "Data")["temps"], 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_new_scene_starts_like_a_new_launch() {
    let root = build("scene");
    let mut g = Game::launch(&root, Some("scenes/niveau1.sescene"));
    let project = g.engine.world.resource::<PhysicsConfig>().gravity;
    g.engine.run_ticks(2);
    assert!((g.engine.world.resource::<PhysicsConfig>().gravity.y + 3.0).abs() < 1e-5);
    // La gravité de ce niveau ne suit pas dans le menu.
    se_script_api::ui::report_events(
        &mut g.engine.world,
        &[se_ui::FlowEvent::Action {
            action: "scene:menu".into(),
            screen: "pause".into(),
            widget: None,
        }],
    );
    g.engine.run_ticks(3);
    assert!(g.id("menu").is_some());
    assert_eq!(g.engine.world.resource::<PhysicsConfig>().gravity, project);
    // Une scène ouverte par l'outil devient celle qu'on recommence.
    g.ok("load_scene", json!({ "path": "scenes/niveau2.sescene" }));
    g.engine.run_ticks(2);
    g.ok("ui_open", json!({ "screen": "pause" }));
    g.click("recommencer");
    assert!((g.x() - 5.0).abs() < 1e-3);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_pause_menu_stops_the_game_and_keeps_its_keys() {
    let root = build("pause");
    let assets = root.join("assets");
    let mut g = Game::launch(&root, Some("scenes/niveau1.sescene"));
    g.engine.world.remove_non_send::<UiFlow>();
    let (ui, _) = GameUi::load(&mut g.engine.world, &assets, None);
    let mut window = Window {
        ui: ui.unwrap(),
        io: GameIo::load(&mut g.engine.world, &assets),
        registry: g.engine.registry.clone(),
    };
    window.frame(&mut g);
    window.key("ArrowRight", true);
    window.frame(&mut g);
    window.frame(&mut g);
    let x = g.x();
    assert!(x > 0.1, "le héros marche : {x}");
    // Échap ouvre la pause et ne la referme pas dans la même image.
    window.key("Escape", true);
    window.frame(&mut g);
    assert_eq!(g.stack(), ["pause"]);
    window.key("Escape", false);
    let (x, data) = (g.x(), g.get("heros", "Data"));
    for _ in 0..30 {
        window.frame(&mut g);
    }
    assert!((g.x() - x).abs() < 1e-6, "le jeu est arrêté");
    assert_eq!(g.get("heros", "Data"), data, "les minuteries aussi");
    // Échap reprend. La flèche tenue pendant tout le menu ne compte qu'une fois relâchée.
    window.key("Escape", true);
    window.frame(&mut g);
    assert!(g.stack().is_empty());
    window.key("Escape", false);
    window.frame(&mut g);
    window.frame(&mut g);
    assert!(g.stack().is_empty());
    assert!((g.x() - x).abs() < 1e-6);
    window.key("ArrowRight", false);
    window.frame(&mut g);
    window.key("ArrowRight", true);
    window.frame(&mut g);
    assert!(g.x() > x);
    window.key("ArrowRight", false);
    window.frame(&mut g);
    // À la manette : A sur « Reprendre », stick tenu, puis relâché.
    g.ok("ui_open", json!({ "screen": "pause" }));
    window.frame(&mut g);
    window.stick(1.0);
    window.frame(&mut g);
    window.pad(Button::South, true);
    window.frame(&mut g);
    assert!(g.stack().is_empty());
    window.pad(Button::South, false);
    let x = g.x();
    window.frame(&mut g);
    window.frame(&mut g);
    assert!((g.x() - x).abs() < 1e-6, "stick encore tenu depuis le menu");
    window.stick(0.0);
    window.frame(&mut g);
    window.stick(1.0);
    window.frame(&mut g);
    assert!(g.x() > x);
    window.stick(0.0);
    window.frame(&mut g);
    // Au doigt : un bouton relié à Start parle aux écrans du jeu, comme sur une manette.
    let layout = "version = 1\n[[control]]\nkind = \"button\"\nat = [0.5, 0.1]\nlabel = \"Pause\"\nbinding = \"Pad:Start\"\n";
    let layout = TouchLayout::from_toml_str(layout, Path::new("touch.toml")).unwrap();
    window.io.touch.use_layout(layout);
    g.ok("ui_open", json!({ "screen": "pause" }));
    window.frame(&mut g);
    assert_eq!(g.stack(), ["pause"]);
    let finger = Vec2::new(640.0, 72.0);
    window
        .io
        .touch
        .handle(1, TouchPhase::Started, finger, (1280, 720), false);
    window.frame(&mut g);
    assert!(g.stack().is_empty(), "le doigt fait « retour »");
    let _ = std::fs::remove_dir_all(root);
}

/// Ce que fait la fenêtre du jeu à chaque image : un tick, puis l'interface.
struct Window {
    ui: GameUi,
    io: GameIo,
    registry: ComponentRegistry,
}

impl Window {
    fn key(&mut self, name: &str, down: bool) {
        let input = PhysicalInput::Key(name.to_owned());
        for state in [self.ui.input_mut(), self.io.input_mut().unwrap()] {
            if down {
                state.press(input.clone());
            } else {
                state.release(&input);
            }
        }
    }

    fn pad(&mut self, button: Button, down: bool) {
        for state in [self.ui.input_mut(), self.io.input_mut().unwrap()] {
            state.handle_pad_button(button, down);
        }
    }

    fn stick(&mut self, right: f32) {
        for state in [self.ui.input_mut(), self.io.input_mut().unwrap()] {
            state.set_axis(Axis::LeftStickX, right);
        }
    }

    fn frame(&mut self, g: &mut Game) {
        self.io.before_ticks(&mut g.engine.world, TICK);
        g.engine.tick();
        self.io.after_ticks(&mut g.engine.world);
        self.ui.use_touch(&self.io.take_touched());
        self.ui.frame(
            &mut g.engine.world,
            &self.registry,
            (1280, 720),
            None,
            false,
        );
    }
}
