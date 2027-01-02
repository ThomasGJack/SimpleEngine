//! Validation de la phase 131 : l'exemple `examples/arene` se joue à la souris ou à la
//! manette, quatre joueurs jouent sur un même écran, et l'IA refait un tel jeu par MCP.
//!
//! Les captures demandent un GPU (matériel ou logiciel) ; sans GPU elles sont ignorées, sauf
//! si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR` les enregistre.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use client::capture::Capturer;
use client::game_io::GameIo;
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{Name, Transform3d};
use se_input::gilrs::{Axis, Button};
use se_input::{MouseButton, PhysicalInput};
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter, ViewRect};
use se_script::{Data, LogLevel, ScriptHost, register_script_component, run_scripts};
use serde_json::{Value, json};

const TICK: Duration = Duration::from_millis(50);

fn arena() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/arene/assets")
}

struct Game {
    engine: Engine,
    io: GameIo,
}

impl Game {
    fn new() -> Self {
        let mut engine = engine(&arena().join("scripts"));
        engine
            .load_scene(arena().join("scenes/arene.sescene"))
            .unwrap();
        let io = GameIo::load(&mut engine.world, &arena());
        Self { engine, io }
    }

    fn tick(&mut self) {
        self.io.before_ticks(&mut self.engine.world, TICK);
        self.engine.run_ticks(1);
        assert_no_error(&self.engine);
    }

    /// Un tick, regard immédiat compris.
    fn look_tick(&mut self) {
        self.io.before_ticks(&mut self.engine.world, TICK);
        self.io.sample_look(&mut self.engine.world);
        self.engine.run_ticks(1);
        se_camera::live::settle(&mut self.engine.world);
        assert_no_error(&self.engine);
    }

    fn state(&mut self, player: u8) -> (Vec3, serde_json::Map<String, Value>) {
        let id = find(&mut self.engine, &format!("Joueur {player}"));
        let place = self.engine.world.get::<Transform3d>(id).unwrap();
        (
            place.translation,
            self.engine.world.get::<Data>(id).unwrap().0.clone(),
        )
    }

    /// Angles qu'il reste à tourner (droite, haut) pour viser `target`.
    fn aim_error(&mut self, player: u8, target: Vec3) -> (f32, f32) {
        let (place, data) = self.state(player);
        let to = target - Vec3::new(place.x, 1.6, place.z);
        let yaw = (-to.x).atan2(-to.z).to_degrees();
        let pitch = to.y.atan2(to.x.hypot(to.z)).to_degrees();
        let angle = |key: &str| data[key].as_f64().unwrap() as f32;
        let turn = (angle("yaw") - yaw + 180.0).rem_euclid(360.0) - 180.0;
        (turn, pitch - angle("pitch"))
    }

    fn position(&mut self, name: &str) -> Vec3 {
        let id = find(&mut self.engine, name);
        self.engine
            .world
            .get::<Transform3d>(id)
            .unwrap()
            .translation
    }

    fn score(&mut self, player: u8) -> i64 {
        self.state(player).1["score"].as_i64().unwrap()
    }
}

fn engine(scripts: &Path) -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(scripts.to_path_buf(), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    engine
}

fn find(engine: &mut Engine, name: &str) -> se_ecs::entity::Entity {
    let mut query = engine.world.query::<(se_ecs::entity::Entity, &Name)>();
    query
        .iter(&engine.world)
        .find(|(_, n)| n.0 == name)
        .unwrap_or_else(|| panic!("entité « {name} » introuvable"))
        .0
}

fn assert_no_error(engine: &Engine) {
    let host = engine.world.get_non_send::<ScriptHost>().unwrap();
    if let Some(log) = host.logs.since(0).find(|l| l.level == LogLevel::Error) {
        panic!("{log}");
    }
}

/// Le script de l'exemple tourne sa caméra lui-même : avec `CameraLook`, l'image montre le geste
/// du joueur sans attendre le tick, souris pas encore lue comprise.
#[test]
fn the_view_follows_the_mouse_between_two_ticks() {
    let mut game = Game::new();
    for _ in 0..3 {
        game.look_tick();
    }
    let camera = find(&mut game.engine, "Caméra joueur 1");
    let pose = |game: &Game| *game.engine.world.get::<Transform3d>(camera).unwrap();
    let still = pose(&game);
    let first = |game: &mut Game, right: f32| {
        let players = game.io.players_mut().unwrap();
        players.first_mut().move_mouse(right, 0.0);
    };
    first(&mut game, 200.0);
    game.io
        .before_ticks(&mut game.engine.world, Duration::from_millis(7));
    first(&mut game, 100.0);
    game.io.sample_look(&mut game.engine.world);
    game.io
        .show_look(&mut game.engine.world, Duration::ZERO, 0.4);
    let seen = game.engine.world.get::<se_core::ShownPose>(camera);
    let seen = seen.unwrap().now;
    assert!(
        (seen.rotation.y - still.rotation.y).abs() > 20.0,
        "{seen:?}"
    );
    assert_eq!(pose(&game), still);
    game.look_tick();
    let after = pose(&game);
    assert!((seen.position() - after.position()).length() < 2e-3);
    assert!(
        (seen.rotation - after.rotation).length() < 2e-2,
        "{seen:?} {after:?}"
    );
}

#[test]
fn shooter_is_played_with_the_mouse() {
    let mut game = Game::new();
    game.tick();
    assert!(game.io.wants_mouse_capture(&game.engine.world), "visée");
    // Marcher et viser en même temps : la cible bouge, la souris la suit, un clic la touche.
    let start = game.state(1).0;
    let forward = PhysicalInput::Key("KeyW".into());
    game.io.input_mut().unwrap().press(forward.clone());
    for _ in 0..10 {
        game.tick();
    }
    game.io.input_mut().unwrap().release(&forward);
    let walked = start.distance(game.state(1).0);
    assert!((walked - 3.0).abs() < 0.4, "{walked} m en une demi-seconde");
    for _ in 0..40 {
        let target = game.position("cible 1");
        let (right, up) = game.aim_error(1, target);
        let input = game.io.input_mut().unwrap();
        input.move_mouse(right / 0.1, -up / 0.1);
        input.press(PhysicalInput::MouseButton(MouseButton::Left));
        game.tick();
        let input = game.io.input_mut().unwrap();
        input.release(&PhysicalInput::MouseButton(MouseButton::Left));
        game.tick();
        if game.score(1) > 0 {
            break;
        }
    }
    assert!(game.score(1) >= 1, "aucune cible touchée à la souris");

    // Échap ouvre le menu : la souris est rendue, les commandes de tir ne répondent plus.
    let escape = PhysicalInput::Key("Escape".into());
    game.io.input_mut().unwrap().press(escape.clone());
    game.tick();
    game.io.input_mut().unwrap().release(&escape);
    game.tick();
    assert!(!game.io.wants_mouse_capture(&game.engine.world), "menu");
    let shots = game.state(1).1["shots"].clone();
    game.io
        .input_mut()
        .unwrap()
        .press(PhysicalInput::MouseButton(MouseButton::Left));
    for _ in 0..10 {
        game.tick();
    }
    assert_eq!(game.state(1).1["shots"], shots);
}

#[test]
fn fire_key_is_changed_in_game_and_kept() {
    let user = std::env::temp_dir().join(format!("se_arene_touches_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&user);
    let mut game = Game::new();
    game.io.set_user_dir(&mut game.engine.world, user.clone());
    let tap = |game: &mut Game, key: &str| {
        let key = PhysicalInput::Key(key.into());
        game.io.input_mut().unwrap().press(key.clone());
        game.tick();
        game.io.input_mut().unwrap().release(&key);
        game.tick();
    };
    // Menu, « T : touche de tir », puis F : le tir passe de la souris à F.
    for key in ["Escape", "KeyT", "KeyF", "Escape"] {
        tap(&mut game, key);
    }
    tap(&mut game, "KeyF");
    assert_eq!(game.state(1).1["shots"], json!(1));

    // Au lancement suivant, le choix est toujours là.
    let mut again = Game::new();
    again.io.set_user_dir(&mut again.engine.world, user.clone());
    tap(&mut again, "KeyF");
    assert_eq!(again.state(1).1["shots"], json!(1));
    std::fs::remove_dir_all(user).unwrap();
}

#[test]
fn shooter_is_played_with_a_gamepad() {
    let mut game = Game::new();
    game.io.players_mut().unwrap().pad_connected(0);
    aim_and_fire(&mut game, 0, 1, |game| game.position("cible 2"));
    assert!(game.score(1) >= 1, "aucune cible touchée à la manette");
}

/// Vise au stick droit et tire à la gâchette, comme un joueur : 8 secondes au plus.
fn aim_and_fire(game: &mut Game, pad: usize, player: u8, target: impl Fn(&mut Game) -> Vec3) {
    let before = game.score(player);
    for _ in 0..160 {
        let at = target(game);
        let (right, up) = game.aim_error(player, at);
        // 160 °/s à fond : 8° par tick ; le stick compense sa zone morte.
        let stick = |error: f32| {
            let wanted = (error / 8.0).clamp(-1.0, 1.0);
            if wanted.abs() < 0.01 {
                0.0
            } else {
                wanted.signum() * (0.2 + wanted.abs() * 0.8)
            }
        };
        let players = game.io.players_mut().unwrap();
        players.pad_axis(pad, Axis::RightStickX, stick(right));
        players.pad_axis(pad, Axis::RightStickY, stick(up));
        players.pad_button(pad, Button::RightTrigger2, right.abs() < 2.0);
        game.tick();
        if game.score(player) > before {
            break;
        }
    }
    let players = game.io.players_mut().unwrap();
    players.pad_axis(pad, Axis::RightStickX, 0.0);
    players.pad_axis(pad, Axis::RightStickY, 0.0);
    players.pad_button(pad, Button::RightTrigger2, false);
    game.tick();
}

fn capture(capturer: &mut Capturer, engine: &mut Engine, name: &str) -> Option<ImageData> {
    let request = ScreenshotRequest {
        width: 1280,
        height: 720,
        center: None,
        view_height: None,
        eye: None,
        look_at: None,
    };
    match capturer.capture(engine, &request) {
        Ok(png) => Some(keep(&png, name)),
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            None
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    }
}

fn keep(png: &[u8], name: &str) -> ImageData {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), png).unwrap();
    }
    ImageData::from_png_bytes(png, name).unwrap()
}

/// Part des pixels d'une vue dont la couleur (rouge, vert, bleu) convient.
fn share(image: &ImageData, rect: ViewRect, matches: impl Fn(i32, i32, i32) -> bool) -> f32 {
    let (x, y, w, h) = rect.pixels((image.width(), image.height()));
    let found = (y..y + h)
        .flat_map(|row| (x..x + w).map(move |column| (row, column)))
        .filter(|(row, column)| {
            let i = ((row * image.width() + column) * 4) as usize;
            let [r, g, b] = [0, 1, 2].map(|c| i32::from(image.rgba()[i + c]));
            matches(r, g, b)
        })
        .count();
    found as f32 / (w * h) as f32
}

#[test]
fn four_players_share_one_screen() {
    let mut game = Game::new();
    for pad in 0..4 {
        game.io.players_mut().unwrap().pad_connected(pad);
    }
    // Trois joueurs rejoignent la partie avec F2.
    for _ in 0..3 {
        let join = PhysicalInput::Key("F2".into());
        game.io.input_mut().unwrap().press(join.clone());
        game.tick();
        game.io.input_mut().unwrap().release(&join);
        game.tick();
    }
    game.tick();
    assert_eq!(game.io.players_mut().unwrap().count(), 4);
    let before: Vec<Vec3> = (1..=4).map(|p| game.state(p).0).collect();
    // Chaque manette ne fait bouger que son joueur.
    for pad in 0..4 {
        let players = game.io.players_mut().unwrap();
        players.pad_axis(pad, Axis::LeftStickX, 1.0);
        for _ in 0..4 {
            game.tick();
        }
        let players = game.io.players_mut().unwrap();
        players.pad_axis(pad, Axis::LeftStickX, 0.0);
        game.tick();
        for (i, start) in before.iter().enumerate() {
            let moved = start.distance(game.state(i as u8 + 1).0) > 0.5;
            assert_eq!(moved, i <= pad, "manette {pad}, joueur {}", i + 1);
        }
    }
    // Le joueur 1 élimine le joueur 2 : trois tirs, un point.
    aim_and_fire(&mut game, 0, 1, |game| {
        game.state(2).0 + Vec3::new(0.0, 0.4, 0.0)
    });
    assert_eq!(game.score(1), 1);
    assert!(game.state(2).1["lives"].as_i64().unwrap() <= 0);

    // Le joueur 2 revient, les joueurs 3 et 4 regardent le centre : quatre vues différentes.
    for _ in 0..50 {
        game.tick();
    }
    let mut capturer = Capturer::new(arena(), TextureFilter::Linear);
    let Some(image) = capture(&mut capturer, &mut game.engine, "arene_4_joueurs") else {
        return;
    };
    let rects = ViewRect::layout(4);
    // Le joueur 1 voit le joueur 2, bleu.
    assert!(
        share(&image, rects[0], |r, g, b| b > r + 60 && b > g + 30) > 0.0005,
        "joueur 2 visible"
    );
    let views: Vec<Vec<u8>> = rects
        .iter()
        .map(|r| {
            let (x, y, w, h) = r.pixels((image.width(), image.height()));
            (y..y + h)
                .flat_map(|row| {
                    let start = ((row * image.width() + x) * 4) as usize;
                    image.rgba()[start..start + (w * 4) as usize].to_vec()
                })
                .collect()
        })
        .collect();
    for a in 0..4 {
        for b in a + 1..4 {
            let same = views[a]
                .iter()
                .zip(&views[b])
                .filter(|(x, y)| x == y)
                .count();
            assert!(same < views[a].len() * 9 / 10, "vues {a} et {b} identiques");
        }
    }
}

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
        let capturer = &mut self.capturer;
        let mut shot = |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: Some(&mut shot),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                ToolContent::Json(v) => Some(v.clone()),
                ToolContent::Png(_) => None,
            })
            .unwrap_or_default()
    }
}

/// Script que l'IA écrit pour chaque joueur du critère.
const SCRIPT: &str = r#"--!strict
function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    local t = entity.get(self, "Transform3d")
    local p: number = d.player
    d.yaw -= input.motion("look_left", "look_right", p)
    local yaw = math.rad(d.yaw)
    local ahead = input.axis("move_back", "move_forward", p) * 5 * dt
    t.translation[1] -= math.sin(yaw) * ahead
    t.translation[3] -= math.cos(yaw) * ahead
    if input.just_pressed("fire", p) then
        for _, id in world.query("Data", "Transform3d") do
            local target = entity.get(id, "Data")
            if target.points then
                local c = entity.get(id, "Transform3d").translation
                local x, z = c[1] - t.translation[1], c[3] - t.translation[3]
                local along = -x * math.sin(yaw) - z * math.cos(yaw)
                local aside = math.abs(x * math.cos(yaw) - z * math.sin(yaw))
                if along > 0 and aside < 0.6 then
                    d.score += target.points
                    entity.delete(id)
                    break
                end
            end
        end
    end
    entity.set(self, "Data", d)
    entity.set(self, "Transform3d", t)
    local camera = entity.get(d.camera, "Transform3d")
    camera.translation = { t.translation[1], 1.6, t.translation[3] }
    camera.rotation = { 0, d.yaw, 0 }
    entity.set(d.camera, "Transform3d", camera)
end
"#;

/// « Fais un jeu de tir à quatre sur le même écran » : rien que des outils MCP.
#[test]
fn ai_builds_a_four_player_shooter_by_mcp() {
    let assets = std::env::temp_dir().join(format!("se_arene_mcp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(assets.join("scripts")).unwrap();
    let mut s = Session {
        engine: engine(&assets.join("scripts")),
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
        assets: assets.clone(),
    };
    s.ok(
        "apply_input_preset",
        json!({ "preset": "shooter", "context": "partie" }),
    );
    let setup = s.ok("setup_local_players", json!({ "players": 4 }));
    let cameras: Vec<u64> = setup["players"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["camera"].as_u64().unwrap())
        .collect();
    assert_eq!(cameras.len(), 4);
    s.ok(
        "write_script",
        json!({ "path": "joueur.luau", "source": SCRIPT }),
    );
    let cube = |tint: [f32; 4]| json!({ "model": "@cube", "tint": tint });
    s.ok(
        "create_entity",
        json!({ "components": { "Name": "soleil", "DirectionalLight": {} } }),
    );
    s.ok(
        "create_entity",
        json!({ "components": { "Name": "sol", "Model3d": cube([0.4, 0.45, 0.4, 1.0]),
            "Transform3d": { "translation": [0, -0.1, 0], "scale": [40, 0.2, 40] } } }),
    );
    let places = [
        (-3.0, 6.0, 0.0),
        (3.0, 6.0, 0.0),
        (-3.0, -6.0, 180.0),
        (3.0, -6.0, 180.0),
    ];
    let mut players = Vec::new();
    for (i, (x, z, yaw)) in places.into_iter().enumerate() {
        let id = s.ok(
            "create_entity",
            json!({ "components": {
                "Name": format!("joueur {}", i + 1), "Script": { "path": "joueur.luau" },
                "Data": { "player": i + 1, "yaw": yaw, "score": 0, "camera": cameras[i] },
                "Transform3d": { "translation": [x, 0.7, z] } } }),
        );
        players.push(id["id"].as_u64().unwrap());
        // Une cible par joueur, à 90° sur sa droite.
        let side = if z > 0.0 { 4.0 } else { -4.0 };
        s.ok(
            "create_entity",
            json!({ "components": {
                "Name": format!("cible {}", i + 1), "Data": { "points": 1 },
                "Model3d": cube([0.95, 0.7, 0.1, 1.0]),
                "Transform3d": { "translation": [x + side, 1.6, z] } } }),
        );
    }
    // Les vues suivent leurs joueurs dès le premier tick.
    s.ok("step", json!({ "ticks": 1 }));
    let listed = s.ok("list_input_actions", json!({}));
    assert_eq!(listed["players"].as_array().unwrap().len(), 4);
    assert_eq!(listed["settings"]["players"], json!(4));

    let err = s
        .call("press_action", json!({ "actions": ["fire"], "player": 5 }))
        .unwrap_err();
    assert!(err.contains("joueur 5") && err.contains('4'), "{err}");

    for (i, id) in players.iter().enumerate() {
        let player = i + 1;
        s.ok(
            "press_action",
            json!({ "actions": ["look_right"], "motion": 90, "ticks": 10, "player": player }),
        );
        if i == 0 {
            if let Ok(png) = s.call("screenshot", json!({ "width": 1280, "height": 720 })) {
                let Some(ToolContent::Png(png)) =
                    png.iter().find(|c| matches!(c, ToolContent::Png(_)))
                else {
                    panic!("pas d'image");
                };
                let image = keep(png, "arene_mcp");
                let rects = ViewRect::layout(4);
                assert!(
                    share(&image, rects[0], |r, g, b| r > b + 50 && g > b + 40) > 0.02,
                    "cible au centre"
                );
            } else {
                assert_ne!(std::env::var("SE_REQUIRE_GPU").as_deref(), Ok("1"));
            }
        }
        s.ok(
            "press_action",
            json!({ "actions": ["fire"], "player": player }),
        );
        let entity = s.ok("get_component", json!({ "id": id, "name": "Data" }));
        let text = entity.to_string();
        assert!(text.contains("\"score\":1"), "joueur {player} : {text}");
    }
    assert_no_error(&s.engine);

    // La mise en place des joueurs s'annule en une fois.
    let before = s.ok("setup_local_players", json!({ "players": 2 }));
    assert_eq!(before["removed_views"], json!(2));
    s.ok("undo", json!({}));
    let after = s.ok("list_input_actions", json!({}));
    assert_eq!(after["settings"]["players"], json!(4));
    std::fs::remove_dir_all(assets).unwrap();
}
