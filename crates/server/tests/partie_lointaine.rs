//! Phase 113 : une vraie partie à 100 km du centre du monde, à côté de la même au centre. Le
//! monde est bâti par MCP pendant que deux vrais clients jouent : l'un conduit, l'autre marche.
//! Le serveur est ensuite sauvé, relancé, et les joueurs reviennent où ils étaient.
//!
//! `cargo test -p server --test partie_lointaine -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Duration;

use bevy_ecs::entity::Entity;
use client::capture::Capturer;
use client::net_game::{NetOptions, NetSession};
use glam::{DVec3, Vec2, Vec3};
use se_command::CommandHistory;
use se_ecs::{EntityId, Name, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientState, MoveInput, ServerConfig};
use se_persist::{BatchSaver, MemoryStore};
use se_render::{ImageData, TextureFilter};
use serde_json::{Value, json};
use server::{GameServer, Persistence, ServerSetup};

/// Un nombre entier de fois la distance (1 024 m) où les rafales se répètent.
const FAR: DVec3 = DVec3::new(100_352.0, 0.0, -100_352.0);
const TICK: Duration = Duration::from_millis(50);
/// Images affichées par tick.
const FRAMES: u32 = 3;

struct Party {
    origin: DVec3,
    game: GameServer,
    players: Vec<NetSession>,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

/// Ce que montre l'écran d'un joueur pour un objet suivi.
#[derive(Debug, Default, Clone)]
struct Shown {
    /// Déplacement à chaque image.
    steps: Vec<Vec3>,
    last: Option<DVec3>,
}

impl Shown {
    fn see(&mut self, at: DVec3) {
        if let Some(last) = self.last {
            self.steps.push((at - last).as_vec3());
        }
        self.last = Some(at);
    }

    /// Tremblement moyen (m) : ce qui change d'une image à l'autre dans le déplacement.
    fn shake(&self) -> f32 {
        let turns = self.steps.windows(2).map(|w| (w[1] - w[0]).length());
        turns.sum::<f32>() / self.steps.len().max(1) as f32
    }
}

impl Party {
    fn at(&self, x: f64, y: f64, z: f64) -> Value {
        json!((self.origin + DVec3::new(x, y, z)).to_array())
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (request, reply) = McpRequest::new("ia", tool, args);
        let mut context = ToolContext {
            engine: &mut self.game.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut context, request);
        let content = reply
            .blocking_recv()
            .unwrap()
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        match content.into_iter().next() {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        }
    }

    /// Un tick du serveur et les images des joueurs entre deux.
    fn tick(&mut self, inputs: &[MoveInput], mut each: impl FnMut(&mut [NetSession])) {
        self.game.net.receive(TICK, &mut self.game.engine.world);
        self.game.tick();
        for _ in 0..FRAMES {
            for (player, input) in self.players.iter_mut().zip(inputs) {
                player.advance(TICK / FRAMES, *input);
            }
            each(&mut self.players);
        }
        std::thread::sleep(Duration::from_millis(3));
    }

    fn play(&mut self, seconds: f32, inputs: &[MoveInput]) {
        for _ in 0..(seconds * 20.0) as u32 {
            self.tick(inputs, |_| {});
        }
    }

    fn avatar(&self, player: usize) -> Entity {
        let id = self.players[player].net.player().unwrap();
        self.game.net.entity_of(id).unwrap()
    }

    /// Place d'un joueur : sur le serveur, puis sur son propre écran.
    fn both(&self, player: usize) -> (DVec3, DVec3) {
        let world = &self.game.engine.world;
        let there = world.get::<Transform3d>(self.avatar(player)).unwrap();
        let here = self.players[player].player_position_exact().unwrap();
        (there.position() - self.origin, here - self.origin)
    }

    fn named(world: &mut bevy_ecs::world::World, name: &str) -> Option<DVec3> {
        let mut q = world.query::<(&Name, &Transform3d)>();
        q.iter(world)
            .find(|(n, _)| n.0 == name)
            .map(|(_, t)| t.position())
    }
}

fn start(
    config: &ServerConfig,
    store: &MemoryStore,
    restore: Option<&std::path::Path>,
) -> GameServer {
    let saver = BatchSaver::new(store.clone(), Duration::from_millis(200)).unwrap();
    GameServer::with_setup(
        config,
        ServerSetup {
            restore,
            persistence: Some(Persistence::new(saver, "memory")),
            ..ServerSetup::default()
        },
    )
    .unwrap()
}

/// L'écran du premier joueur, vu d'en haut (`None` sans GPU).
fn picture(p: &mut Party) -> Option<ImageData> {
    let place = |x, y, z| Some((p.origin + DVec3::new(x, y, z)).as_vec3().to_array());
    let request = se_mcp::ScreenshotRequest {
        width: 480,
        height: 270,
        center: None,
        view_height: None,
        eye: place(14.0, 7.0, 12.0),
        look_at: place(-6.0, 0.0, -14.0),
    };
    let mut capturer = Capturer::new(p.assets.clone(), TextureFilter::Linear);
    match capturer.capture(&mut p.players[0].engine, &request) {
        Ok(png) => {
            if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
                std::fs::create_dir_all(&dir).unwrap();
                let name = format!("partie-{}.png", p.origin.x as i64);
                std::fs::write(PathBuf::from(dir).join(name), &png).unwrap();
            }
            Some(ImageData::from_png_bytes(&png, "partie").unwrap())
        }
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("image non comparée, pas de GPU : {e}");
            None
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    }
}

/// Bilan d'une partie, mesuré depuis `origin`.
#[derive(Debug)]
struct Report {
    /// Fin du trajet : voiture, marcheur, caisse.
    ends: Vec<DVec3>,
    /// Écart au repos entre l'écran du premier joueur et le serveur (m).
    gaps: Vec<(String, f64)>,
    /// Tremblement à l'écran du premier joueur : lui-même, l'autre joueur, l'habitant.
    shakes: Vec<f32>,
    /// Plus grande correction de la prédiction de chacun (m).
    corrections: Vec<f32>,
    /// Débit le plus haut vers les deux joueurs (Ko/s).
    kilobytes: f64,
    /// Durée moyenne d'un tick du serveur (ms).
    tick_ms: f64,
    /// Morceaux de la vitre et du mur, à la fin.
    broken: Vec<Value>,
    /// Le conducteur est de nouveau au volant après le redémarrage.
    drives_again: bool,
    /// Déplacement de chacun pendant le redémarrage (m).
    moved_by_restart: Vec<f64>,
}

const SEEN: [&str; 6] = ["caisse", "bouée", "ballon", "vitre", "voiture", "habitant"];

fn party(origin: DVec3) -> (Report, Option<ImageData>) {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let root = std::env::temp_dir().join(format!(
        "se-partie-{}-{}",
        origin.x as i64,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let scene = root.join("monde.sescene");
    let ground = json!({ "version": 2, "entities": [{ "components": {
        "Name": "sol",
        "Transform3d": { "translation": (origin - DVec3::Y * 0.5).to_array() },
        "Collider3d": { "shape": { "box": { "half_extents": [120, 0.5, 120] } }, "layer": "building" }
    }}, { "components": {
        "Name": "herbe", "Model3d": { "model": "@cube" }, "Transform3d": {
            "translation": (origin - DVec3::Y * 0.5).to_array(), "scale": [240, 1, 240] }
    }}]});
    std::fs::write(&scene, ground.to_string()).unwrap();
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    config.scene = Some(scene);
    config.spawn = Vec2::new(origin.x as f32, -origin.z as f32);
    config.respawn_mode = se_net::RespawnMode::LastPosition;
    config.player_model = Some(
        assets
            .join("models/personnage.glb")
            .to_string_lossy()
            .into(),
    );
    config.character = Some(json!({}));
    let store = MemoryStore::new();
    let game = start(&config, &store, None);
    let address = game.net.local_addr().unwrap().to_string();
    let mut p = Party {
        origin,
        game,
        players: Vec::new(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets,
    };
    let still = [MoveInput::default(); 2];
    // L'un après l'autre : chacun garde la même place d'arrivée d'une partie à l'autre.
    for name in ["Ana", "Bob"] {
        let args = [
            ("--connect", address.clone()),
            ("--name", name.to_owned()),
            ("--assets", p.assets.to_string_lossy().into_owned()),
            (
                "--resource-cache",
                root.join(name).to_string_lossy().into_owned(),
            ),
        ];
        let args = args.into_iter().flat_map(|(k, v)| [k.to_owned(), v]);
        let options = NetOptions::parse(args).unwrap();
        p.players.push(NetSession::new(options).unwrap());
        p.play(1.5, &still);
        let player = p.players.last().unwrap();
        assert_eq!(player.net.state(), &ClientState::Connected);
    }
    // L'IA bâtit le monde pendant la partie.
    p.call(
        "create_entity",
        json!({ "components": { "Name": "soleil", "DirectionalLight": {
            "direction": [-0.5, -1.0, -0.4], "shadows": true } } }),
    );
    let at = p.at(6.0, 0.6, 4.0);
    p.call(
        "create_entity",
        json!({ "components": { "Name": "caisse", "RigidBody3d": {}, "Model3d": { "model": "@cube" },
            "Transform3d": { "translation": at, "rotation": [3, 20, 0] },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } }, "density": 200 } } }),
    );
    let at = p.at(-30.0, 0.8, 0.0);
    p.call(
        "liquid_surface",
        json!({ "name": "bassin", "position": at, "size": [20, 20], "depth": 0.8 }),
    );
    let at = p.at(-30.0, 1.2, 0.0);
    p.call(
        "create_entity",
        json!({ "components": { "Name": "bouée", "RigidBody3d": {}, "Model3d": { "model": "@sphere" },
            "Transform3d": { "translation": at },
            "Collider3d": { "shape": { "sphere": { "radius": 0.4 } }, "density": 300 } } }),
    );
    let at = p.at(10.0, 1.0, -10.0);
    p.call(
        "gas_volume",
        json!({ "name": "ballon", "kind": "balloon", "gas": "hélium", "position": at }),
    );
    let at = p.at(0.0, 0.0, -15.0);
    let pane = p.call(
        "destruction_object",
        json!({ "kind": "pane", "name": "vitre", "position": at, "size": [2, 2, 0.01] }),
    )["id"]
        .clone();
    let at = p.at(-5.0, 0.0, -25.0);
    let wall = p.call(
        "destruction_object",
        json!({ "kind": "wall", "name": "mur", "position": at, "size": [4, 3, 0.2] }),
    )["id"]
        .clone();
    let at = p.at(20.0, 0.0, 20.0);
    let car = p.call(
        "vehicle_spawn",
        json!({ "preset": "berline", "position": at, "name": "voiture" }),
    )["id"]
        .clone();
    p.call("nav_build", json!({}));
    let at = p.at(-10.0, 0.0, 10.0);
    p.call(
        "create_entity",
        json!({ "components": { "Name": "habitant", "Model3d": { "model": "models/personnage.glb" },
            "Transform3d": { "translation": at }, "NavAgent": {
                "destination": p.at(-10.0, 0.0, -40.0), "speed": 1.4 } } }),
    );
    p.call("season_set", json!({ "climate": "temperate", "month": 6 }));
    p.play(1.0, &still);
    let ana = p.avatar(0);
    let ana = p.game.engine.world.get::<EntityId>(ana).unwrap().0;
    p.call("vehicle_enter", json!({ "id": car, "passenger": "Ana" }));
    p.play(1.0, &still);

    // Ana conduit, Bob marche ; on regarde l'écran d'Ana.
    let other = p.players[1].net.player().unwrap();
    let mut shown = vec![Shown::default(); 3];
    let mut kilobytes = 0.0f64;
    for tick in 0..160u32 {
        let steer = [0, 1, 0, -1][(tick / 30) as usize % 4];
        let drive = if tick < 120 { 1 } else { -1 };
        let walk = [(1, 0), (0, 1), (-1, 0), (0, -1)][(tick / 40) as usize % 4];
        if tick == 60 {
            p.call("destruction_hit", json!({ "id": pane }));
            let hit = json!({ "id": wall, "mass": 500, "speed": 25 });
            p.call("destruction_hit", hit);
        }
        let shown = &mut shown;
        p.tick(
            &[MoveInput::new(steer, drive), MoveInput::new(walk.0, walk.1)],
            |players| {
                let ana = &mut players[0];
                shown[0].see(ana.player_position_exact().unwrap());
                shown[1].see(ana.net.display_pose(other).unwrap().feet());
                if let Some(at) = Party::named(&mut ana.engine.world, "habitant") {
                    shown[2].see(at);
                }
            },
        );
        kilobytes = kilobytes.max(p.game.metrics().kb_total);
    }
    p.play(4.0, &still);
    let mut gaps = Vec::new();
    for name in SEEN {
        let server = Party::named(&mut p.game.engine.world, name);
        let screen = Party::named(&mut p.players[0].engine.world, name);
        let gap = match (server, screen) {
            (Some(a), Some(b)) => a.distance(b),
            _ => f64::NAN,
        };
        gaps.push((name.to_owned(), gap));
    }
    for k in 0..2 {
        let (server, screen) = p.both(k);
        gaps.push((format!("joueur {k}"), server.distance(screen)));
    }
    let end =
        |p: &mut Party, name: &str| Party::named(&mut p.game.engine.world, name).unwrap() - origin;
    let ends = vec![
        end(&mut p, "voiture"),
        p.both(1).0,
        end(&mut p, "caisse"),
        end(&mut p, "habitant"),
    ];
    let corrections = p
        .players
        .iter()
        .map(|c| c.net.stats().max_correction)
        .collect();

    let tick_ms = p.game.metrics().tick_ms_avg;
    let broken = [&pane, &wall]
        .map(|id| p.call("destruction_state", json!({ "id": id }))["broken"][0].take())
        .into();

    let image = picture(&mut p);

    // Sauvegarde, arrêt, relance sur le même port : les joueurs reviennent seuls.
    let before: Vec<DVec3> = (0..2).map(|k| p.both(k).0).collect();
    let save = root.join("sauvegarde");
    std::fs::create_dir_all(&save).unwrap();
    p.game.shutdown_for_update("mise à jour", &save).unwrap();
    p.game = start(&config, &store, Some(&save));
    assert!(p.game.restored);
    for _ in 0..600 {
        p.tick(&still, |_| {});
        let back = p
            .players
            .iter()
            .all(|c| c.net.state() == &ClientState::Connected && c.net.reconnects() == 1);
        if back {
            break;
        }
    }
    p.play(2.0, &still);
    let moved_by_restart = (0..2).map(|k| p.both(k).0.distance(before[k])).collect();
    let ana = p.avatar(0);
    let seated = p.game.engine.world.get::<se_vehicle::Seated>(ana);
    let drives_again = seated.is_some_and(|s| json!(s.vehicle) == car && s.seat == 0);
    let _ = std::fs::remove_dir_all(&root);
    let report = Report {
        ends,
        gaps,
        shakes: shown.iter().map(Shown::shake).collect(),
        corrections,
        kilobytes,
        tick_ms,
        broken,
        drives_again,
        moved_by_restart,
    };
    (report, image)
}

#[test]
fn la_partie_a_cent_kilometres_vaut_celle_du_centre() {
    let (near, expected) = party(DVec3::ZERO);
    let (far, seen) = party(FAR);
    println!("centre : {near:#?}\nloin : {far:#?}");
    for (name, (a, b)) in ["voiture", "marcheur", "caisse", "habitant"]
        .iter()
        .zip(near.ends.iter().zip(&far.ends))
    {
        // Le réseau est réel : un paquet peut servir une entrée un tick plus tard.
        let gap = a.distance(*b);
        assert!(gap < 0.5, "{name} : fin à {gap} m de celle du centre");
    }
    let walked = far.ends[3].distance(DVec3::new(-10.0, 0.0, 10.0));
    assert!(walked > 5.0, "l'habitant n'a fait que {walked} m");
    for ((name, a), (_, b)) in near.gaps.iter().zip(&far.gaps) {
        assert!(
            (a - b).abs() < 0.05,
            "{name} : écran à {b} m, {a} au centre"
        );
    }
    for (k, (a, b)) in near.shakes.iter().zip(&far.shakes).enumerate() {
        assert!(*b < a * 1.5 + 0.0005, "image {k} : tremble de {b} m, {a}");
    }
    // Le marcheur n'est jamais corrigé (monter en voiture déplace le conducteur d'un coup).
    assert!(far.corrections[1] < 0.05, "{:?}", far.corrections);
    assert!(far.kilobytes < near.kilobytes * 1.25 + 2.0, "débit loin");
    assert!(far.tick_ms < near.tick_ms * 2.0 + 2.0, "tick loin");
    for (a, b) in near.broken.iter().zip(&far.broken) {
        assert!(a["pieces"].as_u64().unwrap() > 50, "{a}");
        for count in ["pieces", "held", "loose"] {
            assert_eq!(a[count], b[count], "{count}");
        }
    }
    if let (Some(a), Some(b)) = (expected, seen) {
        // Sous l'horizon : les nuages dépendent du lieu, c'est voulu.
        const SKY: usize = 480 * 90;
        let pixels = a.rgba().as_chunks::<4>().0.iter();
        let hard = pixels
            .zip(b.rgba().as_chunks::<4>().0)
            .skip(SKY)
            .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 24))
            .count();
        println!("{hard} pixels nettement différents sur 86 400");
        assert!(hard < 650, "{hard} pixels nettement différents à 100 km");
    }
    // Après le redémarrage : au volant, et le marcheur là où il était (place en f32 : 8 mm).
    for party in [&near, &far] {
        assert!(party.drives_again, "le conducteur n'est plus au volant");
        assert!(party.moved_by_restart[1] < 0.01, "marcheur déplacé");
    }
}
