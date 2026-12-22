//! Validation de la phase 125 (animation qui agit) : **un coup d'épée blesse à la bonne image
//! et avance le personnage, à l'identique sur deux clients.**
//!
//! Vrai serveur, deux vrais clients UDP (Alice, Bob) avec leur monde miroir, et une IA en HTTP
//! MCP qui part d'une phrase simple : `pantin_from_text` « il donne un coup d'épée », puis
//! `anim_play_emote` sur le garde. Aucun script, aucun réglage. Autour du garde :
//! - `cible`, devant, trop loin sans le pas du coup : c'est le déplacement du clip qui la met
//!   à portée ;
//! - `dos`, derrière lui, et `abri`, devant mais derrière un mur : jamais blessés.
//!
//! Vérifié : la blessure tombe au tick où le clip atteint l'image de l'impact ; les deux
//! clients voient au même tick la même place et la même pose, et le même événement ; aucun
//! pied posé ne glisse. Puis l'IA fait frapper l'avatar d'Alice, qui garde la touche
//! « avancer » enfoncée : le clip seul la déplace, et elle se voit là où les autres la voient.
//!
//! `SE_SHOT_DIR=dossier` écrit trois images du coup vu par Alice.
//! `cargo test -p server --test sword_net -- --nocapture`

#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_anim::{
    AnimAssets, AnimEvents, Emote, advance_local, entity_joint_positions, held_transforms,
    register_anim_components,
};
use se_combat::Health;
use se_command::CommandHistory;
use se_ecs::{Animator, ComponentRegistry, MoveLock, Name, Transform3d};
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

use common::Ai;

const CLIP: &str = "anim/coup.seclip";

fn sources() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Assets du test : le personnage et une petite scène, dans un dossier à lui.
fn assets() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_sword_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["scenes", "models", "anim"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    for model in ["personnage.glb", "sol.glb"] {
        let from = sources().join("models").join(model);
        std::fs::copy(from, dir.join("models").join(model)).unwrap();
    }
    let person = |name: &str, x: f32, z: f32, yaw: f32| {
        json!({ "components": {
            "Name": name,
            "Transform3d": { "translation": [x, 0.0, z], "rotation": [0.0, yaw, 0.0] },
            "Model3d": { "model": "models/personnage.glb" },
            "Animator": { "clip": "repos" },
            "Health": { "current": 100.0, "max": 100.0 },
        }})
    };
    let boxed = |name: &str, at: [f32; 3], half: [f32; 3]| {
        json!({ "components": {
            "Name": name,
            "Transform3d": { "translation": at },
            "Collider3d": { "shape": { "box": { "half_extents": half } } },
        }})
    };
    let mut ground = boxed("sol", [0.0, -0.01, 0.0], [30.0, 0.01, 30.0]);
    ground["components"]["Model3d"] = json!({ "model": "models/sol.glb" });
    let scene = json!({ "version": 1, "entities": [
        { "components": { "Name": "soleil",
            "DirectionalLight": { "direction": [-0.5, -1.0, -0.6], "intensity": 3.0 } } },
        ground,
        person("garde", 0.0, 0.0, 0.0),
        person("cible", 0.0, -2.2, 180.0),
        person("dos", 0.0, 1.0, 0.0),
        person("abri", 1.1, -1.7, 180.0),
        boxed("mur", [0.65, 1.0, -1.2], [0.4, 1.0, 0.05]),
    ]});
    std::fs::write(dir.join("scenes/coup.sescene"), scene.to_string()).unwrap();
    dir
}

fn named(world: &mut World, name: &str) -> Option<Entity> {
    let mut q = world.query::<(Entity, &Name)>();
    q.iter(world).find(|(_, n)| n.0 == name).map(|(e, _)| e)
}

fn place(world: &World, e: Entity) -> Vec3 {
    world.get::<Transform3d>(e).unwrap().translation
}

/// Ce qu'un client affiche à un tick : place, articulations dans le monde.
struct Frame {
    tick: f64,
    at: Vec3,
    joints: Vec<Vec3>,
}

#[derive(Default)]
struct Seen {
    frames: Vec<Frame>,
    /// Tick affiché quand la vie de la cible baisse.
    wounded_at: Option<f64>,
}

impl Seen {
    fn observe(&mut self, world: &mut World, who: &str, tick: f64) {
        if self.wounded_at.is_none()
            && let Some(target) = named(world, "cible")
            && world
                .get::<Health>(target)
                .is_some_and(|h| h.current < h.max)
        {
            self.wounded_at = Some(tick);
        }
        let Some(e) = named(world, who) else { return };
        if world.get::<Transform3d>(e).is_none() {
            return;
        }
        let Some(joints) = entity_joint_positions(world, e) else {
            return;
        };
        let mut joints: Vec<Vec3> = joints.into_iter().map(|(_, p)| p).collect();
        // Pointe de l'épée tenue : comparée comme une articulation de plus.
        for (item, t) in held_transforms(world, 0.0) {
            if se_ecs::parent_of(world, item) == Some(e) {
                joints.push(t.matrix().transform_point3(Vec3::Y * 0.82));
            }
        }
        if self.frames.last().is_none_or(|f| f.tick < tick) {
            self.frames.push(Frame {
                tick,
                at: place(world, e),
                joints,
            });
        }
    }

    /// Image au tick `tick`, entre deux images affichées proches (< 1 tick).
    fn at(&self, tick: f64) -> Option<(Vec3, Vec<Vec3>)> {
        let next = self.frames.partition_point(|f| f.tick < tick);
        let (a, b) = (
            self.frames.get(next.checked_sub(1)?)?,
            self.frames.get(next)?,
        );
        if b.tick - a.tick > 0.4 {
            return None;
        }
        let x = ((tick - a.tick) / (b.tick - a.tick)) as f32;
        let joints = a.joints.iter().zip(&b.joints);
        Some((
            a.at.lerp(b.at, x),
            joints.map(|(p, q)| p.lerp(*q, x)).collect(),
        ))
    }
}

/// Plus grand écart entre les deux clients dans `[from, to]` ticks : (place, articulation,
/// images comparées).
fn gap(a: &Seen, b: &Seen, from: f64, to: f64) -> (f32, f32, usize) {
    let (mut place, mut joint, mut n) = (0.0_f32, 0.0_f32, 0);
    for f in a.frames.iter().filter(|f| f.tick >= from && f.tick <= to) {
        let Some((at, joints)) = b.at(f.tick) else {
            continue;
        };
        place = place.max(at.distance(f.at));
        for (p, q) in f.joints.iter().zip(&joints) {
            joint = joint.max(p.distance(*q));
        }
        n += 1;
    }
    (place, joint, n)
}

/// Machine figée plus longtemps que le retard d'affichage : l'écran a passé l'instant du coup avant
/// d'en recevoir les places, on ne peut plus comparer.
const FROZEN: Duration = Duration::from_millis(100);

#[test]
fn sword_strike_wounds_and_advances_identically_on_two_clients() {
    for _ in 0..4 {
        match strike(FROZEN) {
            None => return,
            Some(gap) => eprintln!("machine figée {gap:?} pendant le coup : on recommence"),
        }
    }
    assert_eq!(strike(Duration::MAX), None);
}

/// Joue et vérifie la scène. Rien n'est vérifié, et l'arrêt est renvoyé, si la machine s'est figée
/// plus de `frozen` entre deux tours de boucle.
fn strike(frozen: Duration) -> Option<Duration> {
    let assets = assets();
    let mut config = ServerConfig::load(sources().join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.scene = Some(assets.join("scenes/coup.sescene"));
    let mut game = GameServer::new(&config).unwrap();
    let mut mcp_config = McpConfig::with_client("claude-code");
    mcp_config.port = 0;
    let token = mcp_config.clients[0].token.clone();
    let server = McpServer::start_http_with_tools(mcp_config, server_tool_defs()).unwrap();
    let mcp_addr = server.addr().unwrap();
    game.mcp = Some(ServerMcp {
        server,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root: assets.clone(),
    });
    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = ["Alice", "Bob"]
        .iter()
        .map(|name| NetClient::connect(ClientOptions::new(udp, *name)).unwrap())
        .collect();
    let mut registry = ComponentRegistry::with_base_components();
    register_anim_components(&mut registry).unwrap();
    se_combat::register_components(&mut registry).unwrap();
    let mut mirrors: Vec<World> = (0..2)
        .map(|_| {
            let mut w = World::new();
            w.insert_resource(AnimAssets::new(assets.clone()));
            w
        })
        .collect();

    let (tx, rx) = mpsc::channel::<(&'static str, Value)>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp_addr, token);
        let start = Instant::now();
        while ai.call("list_players", json!({"bots": false}))["total"] != 2 {
            assert!(start.elapsed() < Duration::from_secs(10), "joueurs absents");
            thread::sleep(Duration::from_millis(100));
        }
        thread::sleep(Duration::from_millis(400));
        let made = ai.call_text(
            "pantin_from_text",
            json!({"path": CLIP, "model": "models/personnage.glb", "text": "il donne un coup d'épée"}),
        );
        tx.send(("clip", json!(made))).unwrap();
        for who in ["garde", "Alice"] {
            let found = ai.call("query_entities", json!({"name_contains": who}));
            let id = found["entities"][0]["id"].as_u64().unwrap();
            // Une vraie épée en main (phase 127).
            let held = ai.call("anim_hold_item", json!({"id": id}));
            assert!(held["item"].as_u64().is_some(), "{held}");
            ai.call_text("anim_play_emote", json!({"id": id, "clip": CLIP}));
            thread::sleep(Duration::from_millis(1900));
            let log = ai.call("anim_events", json!({"id": id, "name": "hit"}));
            tx.send((who, log)).unwrap();
        }
    });

    let shot_dir = std::env::var("SE_SHOT_DIR").ok().map(PathBuf::from);
    let mut seen: Vec<Seen> = (0..2).map(|_| Seen::default()).collect();
    let mut seen_alice: Vec<Seen> = (0..2).map(|_| Seen::default()).collect();
    let mut replies: Vec<(&str, Value)> = Vec::new();
    let mut alice_path: Vec<(u64, bool, Vec3)> = Vec::new();
    let mut last = Instant::now();
    let mut longest = Duration::ZERO;
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ai.is_finished() {
        game.poll();
        let world = &mut game.engine.world;
        let tick = world.resource::<se_core::Tick>().0;
        let mut alice_locked = false;
        if let Some(alice) = named(world, "Alice") {
            alice_locked = world.get::<MoveLock>(alice).is_some();
            if alice_path.last().is_none_or(|(t, ..)| *t < tick) {
                alice_path.push((tick, alice_locked, place(world, alice)));
            }
        }
        let now = Instant::now();
        let dt = now - last;
        last = now;
        longest = longest.max(dt);
        for (i, (p, mirror)) in players.iter_mut().zip(mirrors.iter_mut()).enumerate() {
            // Alice appuie sur « avancer » (en travers du coup) dès que le clip la tient.
            let input = MoveInput::new(i8::from(i == 0 && alice_locked), 0);
            p.update(dt, input);
            p.sync_world(mirror, &registry);
            let Some(tick) = p.display_tick() else {
                continue;
            };
            advance_local(mirror, dt.as_secs_f32(), Some(tick));
            seen[i].observe(mirror, "garde", tick);
            seen_alice[i].observe(mirror, "Alice", tick);
        }
        while let Ok(v) = rx.try_recv() {
            replies.push(v);
        }
        assert!(Instant::now() < deadline, "test trop long : {replies:?}");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    if longest > frozen {
        return Some(longest);
    }
    replies.extend(rx.try_iter());
    for (who, r) in &replies {
        println!("IA ({who}) : {r}");
    }

    // La blessure : bon tick, bon personnage, une seule fois.
    let log = &replies[1].1;
    assert_eq!(log["events"].as_array().unwrap().len(), 1, "{log}");
    let hit = &log["events"][0];
    let wounds = log["wounds"].as_array().unwrap();
    assert_eq!(wounds.len(), 1, "seule la cible est blessée : {log}");
    assert_eq!(wounds[0]["health_left"], 75.0);
    assert_eq!(wounds[0]["tick"], hit["tick"], "blessé au tick de l'impact");
    assert!((hit["time"].as_f64().unwrap() - 0.5).abs() < 1e-3);
    let hit_tick = hit["tick"].as_f64().unwrap();
    let world = &mut game.engine.world;
    let healths: Vec<f32> = ["garde", "cible", "dos", "abri"]
        .iter()
        .map(|n| {
            let e = named(world, n).unwrap();
            world.get::<Health>(e).unwrap().current
        })
        .collect();
    assert_eq!(healths, [100.0, 75.0, 100.0, 100.0]);

    // Le pas : le garde a vraiment avancé, et le serveur l'a lâché.
    let guard = named(world, "garde").unwrap();
    let end = place(world, guard);
    assert!((end.z + 0.9).abs() < 0.01 && end.x.abs() < 1e-3, "{end}");
    assert!(world.get::<MoveLock>(guard).is_none() && world.get::<Emote>(guard).is_none());

    // Même place, même pose, même événement chez les deux clients.
    {
        let (place_gap, joint_gap, n) = gap(&seen[0], &seen[1], hit_tick - 12.0, hit_tick + 14.0);
        println!("garde : {n} images comparées, écart place {place_gap:e} m, pose {joint_gap:e} m");
        assert!(n > 100, "{n}");
        assert!(place_gap < 2e-3 && joint_gap < 5e-3);
        for (mirror, s) in mirrors.iter_mut().zip(&seen) {
            let held = held_transforms(mirror, 0.0).len();
            assert_eq!(held, 2, "chaque client voit les deux épées");
            println!(
                "cible blessée à l'écran au tick {:?}, impact {hit_tick}",
                s.wounded_at
            );
        }
        for (mirror, s) in mirrors.iter().zip(&seen) {
            let events: Vec<_> = mirror
                .resource::<AnimEvents>()
                .since(0)
                .filter(|e| e.event == "hit")
                .collect();
            assert_eq!(events.len(), 2, "un coup chacun : {events:?}");
            assert!((events[0].time - 0.5).abs() < 1e-3);
            let server = hit["position"][2].as_f64().unwrap() as f32;
            assert!((events[0].position[2] - server).abs() < 0.03, "{events:?}");
            println!(
                "fin affichée {} / serveur {end}",
                s.frames.last().unwrap().at
            );
            assert!(s.frames.last().unwrap().at.distance(end) < 2e-3);
        }

        // Alice : le clip seul la déplace, et elle se voit comme Bob la voit.
        let first = alice_path.iter().position(|(_, l, _)| *l).unwrap();
        let after = alice_path.iter().rposition(|(_, l, _)| *l).unwrap() + 1;
        let step = alice_path[after].2 - alice_path[first - 1].2;
        println!("Alice : pas du coup {step}");
        assert!((step.length() - 0.9).abs() < 0.02, "{step}");
        // Avant l'impact, Alice peut avoir commencé à marcher : elle n'apprend le coup qu'un
        // aller plus tard, et l'écart se résorbe en quelques ticks.
        let hit = replies[2].1["events"][0]["tick"].as_f64().unwrap();
        let end = alice_path[after].0 as f64;
        let (place_gap, joint_gap, n) = gap(&seen_alice[0], &seen_alice[1], hit - 1.0, end);
        println!("Alice : {n} images comparées, écart place {place_gap:e} m, pose {joint_gap:e} m");
        assert!(n > 50 && place_gap < 0.01 && joint_gap < 0.01);
    }
    if let Some(dir) = &shot_dir {
        // Après coup (le rendu logiciel bloquerait la boucle) : place vue par Alice et pose du
        // clip à trois instants.
        let e = named(&mut mirrors[0], "garde").unwrap();
        for (name, t) in [("1_arme", 0.3), ("2_impact", 0.5), ("3_fin", 0.95)] {
            let (at, _) = seen[0].at(hit_tick + (t - 0.5) * 20.0).unwrap();
            mirrors[0].get_mut::<Transform3d>(e).unwrap().translation = at;
            let mut animator = Animator::new(CLIP);
            animator.time = t as f32;
            animator.speed = 0.0;
            mirrors[0].entity_mut(e).insert(animator);
            shoot(&mut mirrors[0], &assets, dir, name);
        }
    }
    let _ = std::fs::remove_dir_all(&assets);
    None
}

/// Capture de l'écran d'Alice (monde miroir), de profil.
fn shoot(mirror: &mut World, assets: &Path, dir: &Path, name: &str) {
    let mut engine = se_core::Engine::new(20.0).unwrap();
    register_anim_components(&mut engine.registry).unwrap();
    std::mem::swap(&mut engine.world, mirror);
    let request = se_mcp::ScreenshotRequest {
        width: 1280,
        height: 720,
        center: None,
        view_height: None,
        eye: Some([-3.4, 1.5, -2.6]),
        look_at: Some([0.0, 0.9, -1.1]),
    };
    let mut capturer =
        client::capture::Capturer::new(assets.to_path_buf(), se_render::TextureFilter::Linear);
    let png = capturer.capture(&mut engine, &request);
    std::mem::swap(&mut engine.world, mirror);
    match png {
        Ok(png) => {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(format!("{name}.png")), png).unwrap();
        }
        Err(e) => println!("capture impossible : {e}"),
    }
}
