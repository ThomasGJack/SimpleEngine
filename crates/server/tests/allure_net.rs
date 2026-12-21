//! Validation de la phase 79 (Allure, motion matching) : **un personnage qui court, tourne
//! et s'arrête sans glisser ni pose cassée, de façon identique sur deux clients en réseau.**
//!
//! Vrai serveur (scène `assets/scenes/allure79.sescene` : sol, PNJ `personnage.glb` avec
//! `Allure`), deux vrais clients UDP (Alice, Bob) avec leur monde miroir, et une IA en HTTP
//! MCP : `allure_database` → `allure_move` (course vers −Z) → `allure_move` (virage à 90°,
//! vers +X) → `allure_move` (arrêt) → `allure_state`.
//!
//! Le serveur cherche les poses et déplace le PNJ par son pied d'appui ; il réplique les
//! têtes de lecture (ancrées sur des ticks) et les pieds épinglés. Vérifié :
//! - côté serveur, à chaque tick : aucun pied posé ne glisse (< 2 cm), os jamais étirés
//!   (longueurs des clips d'origine), pose finie ;
//! - les deux clients reçoivent exactement la même suite de clips, de fondus et de pieds
//!   épinglés, et calculent au même tick la même pose (< 0,1 mm) ;
//! - le PNJ finit arrêté (« repos »), tourné vers +X, au même endroit chez tous.
//!
//! `SE_SHOT_DIR=dossier` écrit le virage vu par Alice (GPU réel).
//! `cargo test -p server --test allure_net -- --nocapture`

#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Mat4, Vec3};
use se_anim::{
    Allure, AllureTrack, AnimAssets, LocalPose, advance_local, evaluate_entity,
    register_anim_components,
};
use se_command::CommandHistory;
use se_ecs::{ComponentRegistry, Name, Transform3d};
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

use common::Ai;

const MODEL: &str = "models/personnage.glb";

/// Condition d'arrivée d'une étape du trajet, d'après la position (x, z) du PNJ.
type Reached = dyn Fn((f64, f64)) -> bool;

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn npc(world: &mut World) -> Option<(Entity, Allure, Transform3d)> {
    let mut q = world.query::<(Entity, &Name, &Allure, &Transform3d)>();
    q.iter(world)
        .find(|(_, n, _, _)| n.0 == "pnj")
        .map(|(e, _, a, t)| (e, a.clone(), *t))
}

/// Ce que voit un client : suite des états répliqués d'Allure.
#[derive(Default, Debug)]
struct Seen {
    tracks: Vec<(AllureTrack, [Option<[f32; 3]>; 2])>,
    final_root: Option<Vec3>,
    final_yaw: f32,
}

fn observe(world: &mut World, seen: &mut Seen) {
    let Some((_, a, t)) = npc(world) else {
        return;
    };
    let state = (a.track.clone(), a.locks);
    if seen.tracks.last() != Some(&state) && a.track.current.is_some() {
        seen.tracks.push(state);
    }
    seen.final_root = Some(t.translation);
    seen.final_yaw = t.rotation.y;
}

/// Contrôles du serveur, à chaque nouveau tick.
struct Checks {
    ranges: Vec<(f32, f32)>,
    feet: [usize; 2],
    starts: [Option<Vec3>; 2],
    worst_slip: f32,
    last_tick: u64,
    clips: Vec<String>,
}

impl Checks {
    fn new(world: &World) -> Self {
        let skeleton = world.resource::<AnimAssets>().skeleton(MODEL).unwrap();
        let mut ranges = vec![(f32::MAX, f32::MIN); skeleton.nodes.len()];
        for clip in &skeleton.clips {
            for k in 0..=40 {
                let g = LocalPose::sample(&skeleton, clip, clip.duration * k as f32 / 40.0, true)
                    .globals(&skeleton, Mat4::IDENTITY);
                for (i, r) in ranges.iter_mut().enumerate() {
                    if let Some(p) = skeleton.nodes[i].parent {
                        let l = (g[i].w_axis - g[p].w_axis).truncate().length();
                        *r = (r.0.min(l), r.1.max(l));
                    }
                }
            }
        }
        Self {
            ranges,
            feet: [
                skeleton.node_index("pied.G").unwrap(),
                skeleton.node_index("pied.D").unwrap(),
            ],
            starts: [None; 2],
            worst_slip: 0.0,
            last_tick: u64::MAX,
            clips: Vec::new(),
        }
    }

    fn server_tick(&mut self, world: &mut World) {
        let tick = world.resource::<se_core::Tick>().0;
        if tick == self.last_tick {
            return;
        }
        self.last_tick = tick;
        let Some((e, allure, _)) = npc(world) else {
            return;
        };
        if self.clips.last().map(String::as_str) != Some(allure.current_clip()) {
            self.clips.push(allure.current_clip().to_owned());
        }
        let pose = evaluate_entity(world, e, 0.0, None).unwrap();
        for (i, node) in pose.skeleton.nodes.iter().enumerate() {
            assert!(pose.globals[i].is_finite(), "pose invalide");
            if let Some(p) = node.parent {
                let l = (pose.globals[i].w_axis - pose.globals[p].w_axis)
                    .truncate()
                    .length();
                let (lo, hi) = self.ranges[i];
                assert!(
                    l > lo - 2e-3 && l < hi + 2e-3,
                    "os « {} » cassé : {l} hors de [{lo}, {hi}]",
                    node.name
                );
            }
        }
        for (f, start) in self.feet.iter().zip(self.starts.iter_mut()) {
            let p = pose.globals[*f].w_axis.truncate();
            if p.y < 0.086 {
                let s = *start.get_or_insert(p);
                self.worst_slip = self
                    .worst_slip
                    .max(Vec3::new(p.x - s.x, 0.0, p.z - s.z).length());
            } else {
                *start = None;
            }
        }
    }
}

#[test]
fn npc_runs_turns_and_stops_identically_on_two_clients() {
    let mut config = ServerConfig::load(assets().join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.scene = Some(assets().join("scenes/allure79.sescene"));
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
        assets_root: assets(),
    });
    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = ["Alice", "Bob"]
        .iter()
        .map(|name| NetClient::connect(ClientOptions::new(udp, *name)).unwrap())
        .collect();
    let mut registry = ComponentRegistry::with_base_components();
    register_anim_components(&mut registry).unwrap();
    let mut mirrors: Vec<World> = (0..2)
        .map(|_| {
            let mut w = World::new();
            w.insert_resource(AnimAssets::new(assets()));
            w
        })
        .collect();
    let mut checks = Checks::new(&game.engine.world);

    let (tx, rx) = mpsc::channel::<Value>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp_addr, token);
        let start = Instant::now();
        loop {
            let list = ai.call("list_players", json!({"bots": false}));
            if list["total"] == 2 {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "joueurs absents");
            thread::sleep(Duration::from_millis(100));
        }
        thread::sleep(Duration::from_millis(500));
        let db = ai.call("allure_database", json!({"model": MODEL}));
        tx.send(db).unwrap();
        let found = ai.call("query_entities", json!({"name_contains": "pnj"}));
        let id = found["entities"][0]["id"].as_u64().unwrap();
        // Course vers −Z sur 4 m, virage vers +X sur 3 m, arrêt (distances lues par
        // `allure_state` : le test ne dépend pas de la vitesse de la machine).
        let position = |ai: &mut Ai| {
            let s = ai.call("allure_state", json!({"id": id}));
            let p = &s["position"];
            (p[0].as_f64().unwrap(), p[2].as_f64().unwrap())
        };
        let legs: [([f32; 3], &Reached); 3] = [
            ([0.0, 0.0, -2.3], &|(_, z)| z < -4.0),
            ([2.3, 0.0, 0.0], &|(x, _)| x > 3.0),
            ([0.0, 0.0, 0.0], &|_| true),
        ];
        for (velocity, reached) in legs {
            let text = ai.call_text("allure_move", json!({"id": id, "velocity": velocity}));
            tx.send(json!(text)).unwrap();
            let start = Instant::now();
            while !reached(position(&mut ai)) {
                assert!(
                    start.elapsed() < Duration::from_secs(30),
                    "trajet trop long"
                );
                thread::sleep(Duration::from_millis(100));
            }
        }
        let start = Instant::now();
        loop {
            let state = ai.call("allure_state", json!({"id": id}));
            if state["clip"] == "repos" && state["blend_weight"] == 1.0 {
                thread::sleep(Duration::from_millis(600));
                tx.send(ai.call("allure_state", json!({"id": id}))).unwrap();
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "pas arrêté : {state}"
            );
            thread::sleep(Duration::from_millis(200));
        }
    });

    let mut replies = Vec::new();
    let mut last = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut seen: Vec<Seen> = (0..2).map(|_| Seen::default()).collect();
    let mut done_at: Option<Instant> = None;
    let shot_dir = std::env::var("SE_SHOT_DIR").ok().map(PathBuf::from);
    let mut shots = 0;
    let mut worst_pose_gap = 0.0_f32;
    let mut compared = 0;
    loop {
        game.poll();
        checks.server_tick(&mut game.engine.world);
        let now = Instant::now();
        let dt = now - last;
        last = now;
        for ((p, mirror), s) in players
            .iter_mut()
            .zip(mirrors.iter_mut())
            .zip(seen.iter_mut())
        {
            p.update(dt, MoveInput::default());
            p.sync_world(mirror, &registry);
            advance_local(mirror, dt.as_secs_f32(), p.display_tick());
            observe(mirror, s);
        }
        // Même pose au même tick chez les deux clients (quand ils ont reçu le même état).
        if let (Some((_, a, _)), Some((_, b, _))) = (npc(&mut mirrors[0]), npc(&mut mirrors[1]))
            && a.track == b.track
            && a.track.current.is_some()
        {
            let assets = mirrors[0].resource::<AnimAssets>();
            let skeleton = assets.skeleton(MODEL).unwrap();
            let clips = |name: &str| assets.clip(MODEL, name).ok();
            let tick = a.display_tick.min(b.display_tick);
            let pa = a
                .pose_at(tick, &skeleton, &clips)
                .globals(&skeleton, Mat4::IDENTITY);
            let pb = b
                .pose_at(tick, &skeleton, &clips)
                .globals(&skeleton, Mat4::IDENTITY);
            for (x, y) in pa.iter().zip(&pb) {
                worst_pose_gap = worst_pose_gap.max((x.w_axis - y.w_axis).length());
            }
            compared += 1;
        }
        while let Ok(v) = rx.try_recv() {
            replies.push(v);
        }
        if let Some(dir) = &shot_dir
            && let Some((_, a, t)) = npc(&mut mirrors[0])
        {
            let due = match shots {
                0 => a.current_clip() == "course" && t.translation.z < -2.0,
                1 => {
                    let yaw = (t.rotation.y + 180.0).rem_euclid(360.0) - 180.0;
                    yaw < -20.0 && yaw > -88.0
                }
                2 => replies.len() == 5,
                _ => false,
            };
            if due {
                let name = ["allure_course", "allure_virage", "allure_arret"][shots];
                shoot(&mut mirrors[0], dir, name, t.translation);
                shots += 1;
            }
        }
        if replies.len() == 5 && done_at.is_none() {
            done_at = Some(Instant::now());
        }
        if ai.is_finished() && done_at.is_some_and(|t| t.elapsed() > Duration::from_millis(600)) {
            break;
        }
        assert!(Instant::now() < deadline, "test trop long : {seen:?}");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    // Une capture sur le rendu logiciel bloque la boucle plusieurs secondes : les clients
    // peuvent alors se reconnecter (sans incidence sur ce qui est vérifié ici).
    if shot_dir.is_none() {
        for p in &players {
            assert_eq!(p.state(), &ClientState::Connected);
        }
    }
    let (_, server_allure, server_t) = npc(&mut game.engine.world).unwrap();
    println!("IA (allure_database) : {}", replies[0]);
    for r in &replies[1..4] {
        println!("IA : {r}");
    }
    println!("IA (allure_state) : {}", replies[4]);
    println!(
        "serveur : clips {:?}, {} transitions, fin {} lacet {:.1}°, pire glissement d'un pied posé {:.4} m",
        checks.clips,
        server_allure.track.transitions,
        server_t.translation,
        server_t.rotation.y,
        checks.worst_slip
    );
    for (name, s) in ["Alice", "Bob"].iter().zip(&seen) {
        println!(
            "{name} : {} états reçus, fin {:?} lacet {:.1}°",
            s.tracks.len(),
            s.final_root,
            s.final_yaw
        );
    }
    println!("poses comparées : {compared}, écart max {worst_pose_gap:e} m");
    assert!(replies[0]["frames"].as_u64().unwrap() > 100);
    assert!(
        checks.clips.iter().any(|c| c == "course"),
        "{:?}",
        checks.clips
    );
    assert_eq!(checks.clips.last().map(String::as_str), Some("repos"));
    assert!(
        checks.worst_slip < 0.02,
        "pied qui glisse : {} m",
        checks.worst_slip
    );
    assert_eq!(replies[4]["clip"], "repos");
    assert!(
        (server_t.rotation.y + 90.0).abs() < 2.0,
        "{}",
        server_t.rotation.y
    );
    assert!(
        server_t.translation.z < -4.0 && server_t.translation.x > 3.0,
        "{}",
        server_t.translation
    );
    assert_eq!(
        seen[0].tracks, seen[1].tracks,
        "les deux clients voient la même chose"
    );
    assert!(seen[0].tracks.len() >= 4, "{:?}", seen[0].tracks);
    assert!(compared > 50, "{compared}");
    assert!(
        worst_pose_gap < 1e-4,
        "poses différentes : {worst_pose_gap}"
    );
    for s in &seen {
        let root = s.final_root.unwrap();
        assert!(
            root.distance(server_t.translation) < 0.02,
            "client {root} ≠ serveur {}",
            server_t.translation
        );
        assert_eq!(s.tracks.last().map(|t| &t.0), Some(&server_allure.track));
    }
}

/// Capture de l'écran d'Alice (monde miroir), caméra qui suit le PNJ.
fn shoot(mirror: &mut World, dir: &std::path::Path, name: &str, at: Vec3) {
    let mut engine = se_core::Engine::new(20.0).unwrap();
    register_anim_components(&mut engine.registry).unwrap();
    std::mem::swap(&mut engine.world, mirror);
    let request = se_mcp::ScreenshotRequest {
        width: 1280,
        height: 720,
        center: None,
        view_height: None,
        eye: Some([at.x + 3.0, 1.8, at.z + 3.0]),
        look_at: Some([at.x, 0.9, at.z]),
    };
    let mut capturer = client::capture::Capturer::new(assets(), se_render::TextureFilter::Linear);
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
