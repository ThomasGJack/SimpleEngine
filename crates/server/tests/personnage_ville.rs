//! Phase 115 : 200 joueurs dans une ville, à 150 ms de latence (dans chaque sens). Aucun ne
//! traverse un mur et la prédiction n'est jamais corrigée de façon visible.

#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bevy_ecs::query::{Has, Without};
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_ecs::{Environment, Transform3d, WindBlocker};
use se_living_city::LivingCity;
use se_living_city::decor::Decor;
use se_net::{
    BUTTON_WALK_CROUCH, BUTTON_WALK_JUMP, ClientOptions, ClientState, LagSettings, MoveInput,
    NetClient, Player, PredictionStats, ServerConfig,
};
use se_physics::{Collider3d, Physics3d};
use se_walk::ClientCharacters;
use server::GameServer;

const PLAYERS: usize = 200;
/// Machines simulées : chacune a son décor et fait tourner sa part des clients.
const MACHINES: usize = 4;
/// Écart que personne ne voit : l'affichage le résorbe en quelques images.
const INVISIBLE: f32 = 0.01;

fn start() -> GameServer {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("ville_rp.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.slots = PLAYERS + 8;
    let city = LivingCity {
        size: [240.0, 240.0],
        walkers: 20,
        cars: 10,
        parked: 40,
        shops: 12,
        trees: 100,
        ..LivingCity::default()
    };
    let dir = std::env::temp_dir().join(format!("se_personnage_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let scene = dir.join("ville.sescene");
    let json = serde_json::json!({
        "version": 1,
        "entities": [{ "components": { "Name": "ville", "LivingCity": city } }]
    });
    std::fs::write(&scene, json.to_string()).unwrap();
    config.scene = Some(scene);
    GameServer::new(&config).unwrap()
}

/// Monde des obstacles vu par les clients : décor calculé d'après les réglages reçus, plus
/// les objets répliqués. Partagé par les clients d'une même machine.
fn obstacles(game: &mut GameServer) -> World {
    let mut world = World::new();
    world.insert_resource(Physics3d::default());
    let settings = game.city.as_ref().unwrap().plan.settings.clone();
    Decor::build(&mut world, &game.engine.registry, &settings).unwrap();
    let mut query = game
        .engine
        .world
        .query_filtered::<(&Transform3d, &Collider3d, Has<WindBlocker>), Without<Player>>();
    for (t, c, blocks_wind) in query.iter(&game.engine.world) {
        let mut object = world.spawn((*t, c.clone()));
        if blocks_wind {
            object.insert(WindBlocker {});
        }
    }
    // Le même vent que le serveur, comme dans le jeu.
    world.insert_resource(se_wind::WindConfig {
        trust_marks: true,
        ..se_wind::WindConfig::default()
    });
    let mut environment = game.engine.world.query::<&Environment>();
    world.spawn(*environment.single(&game.engine.world).unwrap());
    // Un client reçoit l'environnement et recalcule le même vent.
    if let Some(wind) = game.engine.world.get_resource::<se_wind::WindField>() {
        world.insert_resource(wind.clone());
    }
    ClientCharacters::mirror(&mut world);
    world
}

/// Marche au hasard, avec des sauts et des passages accroupis.
struct Pilot {
    rng: u32,
    input: MoveInput,
    until: Instant,
}

impl Pilot {
    fn new(seed: u32) -> Self {
        Self {
            rng: seed.wrapping_mul(7919),
            input: MoveInput::default(),
            until: Instant::now(),
        }
    }

    fn random(&mut self, n: u32) -> u32 {
        self.rng = self.rng.wrapping_add(0x9E37_79B9);
        let mut z = self.rng;
        z = (z ^ (z >> 16)).wrapping_mul(0x85EB_CA6B);
        z = (z ^ (z >> 13)).wrapping_mul(0xC2B2_AE35);
        (z ^ (z >> 16)) % n
    }

    fn decide(&mut self, now: Instant) -> MoveInput {
        if now >= self.until {
            let (x, y) = (self.random(3) as i8 - 1, self.random(3) as i8 - 1);
            let buttons = match self.random(6) {
                0 => BUTTON_WALK_JUMP,
                1 => BUTTON_WALK_CROUCH,
                _ => 0,
            };
            self.input = MoveInput::new(x, y).with_buttons(buttons);
            self.until = now + Duration::from_millis(u64::from(400 + self.random(2500)));
        }
        self.input
    }
}

/// Fait jouer les clients `ids` jusqu'à `stop`. Rend leurs mesures de prédiction.
fn machine(
    mut world: World,
    addr: SocketAddr,
    ids: std::ops::Range<usize>,
    connected: &AtomicUsize,
    stop: &AtomicBool,
) -> Vec<PredictionStats> {
    // Le joueur marche une fois la carte chargée, abris du vent compris.
    while {
        se_wind::refresh_field(&mut world);
        se_wind::is_settling(&world)
    } {
        std::thread::sleep(Duration::from_millis(4));
    }
    let characters = ClientCharacters::new();
    let mut players: Vec<(NetClient, Pilot)> = Vec::new();
    let mut last = Instant::now();
    let mut counted = 0;
    while !stop.load(Ordering::Relaxed) {
        // Arrivées étalées.
        for i in (ids.start + players.len()..ids.end).take(2) {
            let mut options = ClientOptions::new(addr, format!("Joueur {i}"));
            options.lag = LagSettings {
                latency: Duration::from_millis(150),
                ..LagSettings::default()
            };
            let mut net = NetClient::connect(options).unwrap();
            net.set_walker(characters.walker());
            players.push((net, Pilot::new(i as u32)));
        }
        let now = Instant::now();
        let dt = now - last;
        last = now;
        if let Some(sent) = players.iter().find_map(|(net, _)| net.environment()) {
            let mut environment = world.query::<&mut Environment>();
            *environment.single_mut(&mut world).unwrap() = sent;
        }
        se_wind::refresh_field(&mut world);
        characters.lend(&mut world, []);
        for (net, pilot) in &mut players {
            net.update(dt, pilot.decide(now));
        }
        characters.take_back(&mut world);
        let ready = players
            .iter()
            .filter(|(net, _)| net.state() == &ClientState::Connected)
            .count();
        connected.fetch_add(ready.saturating_sub(counted), Ordering::Relaxed);
        counted = counted.max(ready);
        std::thread::sleep(Duration::from_millis(4));
    }
    players.iter().map(|(net, _)| net.stats()).collect()
}

#[test]
fn deux_cents_joueurs_sans_mur_traverse_ni_correction_visible() {
    let mut game = start();
    // Les véhicules garés se posent d'abord : la copie des obstacles est faite une seule fois.
    while game.net.tick() < 40 {
        game.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    let worlds: Vec<World> = (0..MACHINES).map(|_| obstacles(&mut game)).collect();
    let addr = game.net.local_addr().unwrap();
    let footprints = {
        let plan = &game.city.as_ref().unwrap().plan;
        plan.city.building_footprints(&plan.kit)
    };
    let (connected, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
    let (mut checked, mut walked, mut airborne) = (0u64, 0.0f32, 0u64);
    let stats: Vec<PredictionStats> = std::thread::scope(|scope| {
        let share = PLAYERS / MACHINES;
        let machines: Vec<_> = worlds
            .into_iter()
            .enumerate()
            .map(|(m, world)| {
                let (connected, stop) = (&connected, &stop);
                scope.spawn(move || {
                    machine(world, addr, m * share..(m + 1) * share, connected, stop)
                })
            })
            .collect();
        let begin = Instant::now();
        let mut playing: Option<Instant> = None;
        let mut previous: Vec<Vec3> = Vec::new();
        let mut tick = 0;
        let mut problem = None;
        while problem.is_none() && playing.is_none_or(|t| t.elapsed() < Duration::from_secs(20)) {
            game.poll();
            if game.net.tick() != tick {
                tick = game.net.tick();
                let mut now_at = Vec::new();
                for info in game.net.viewers_info() {
                    let world = &game.engine.world;
                    let at = world.get::<Transform3d>(info.entity).unwrap().translation;
                    now_at.push(at);
                    checked += 1;
                    airborne += u64::from(at.y > 0.3);
                    let flat = Vec2::new(at.x, at.z);
                    let inside = footprints.iter().any(|b| b.contains(flat, 0.2));
                    if inside && at.y < 1.0 || !(-0.02..5.0).contains(&at.y) {
                        problem = Some(format!(
                            "{} est dans un mur ou sous le sol : {at}",
                            info.name
                        ));
                    }
                }
                if previous.len() == now_at.len() {
                    let steps = previous.iter().zip(&now_at);
                    walked += steps.map(|(a, b)| a.distance(*b)).sum::<f32>();
                }
                previous = now_at;
            }
            if playing.is_none() && connected.load(Ordering::Relaxed) == PLAYERS {
                playing = Some(Instant::now());
            }
            if playing.is_none() && begin.elapsed() > Duration::from_secs(60) {
                problem = Some(format!("{connected:?} joueurs connectés sur {PLAYERS}"));
            }
            std::thread::sleep(game.until_next_tick().min(Duration::from_millis(2)));
        }
        stop.store(true, Ordering::Relaxed);
        let stats = machines
            .into_iter()
            .flat_map(|m| m.join().unwrap())
            .collect();
        assert!(problem.is_none(), "{}", problem.unwrap_or_default());
        stats
    });
    let snapshots: u64 = stats.iter().map(|s| s.snapshots).sum();
    let corrections: u64 = stats.iter().map(|s| s.corrections).sum();
    let worst = stats.iter().map(|s| s.max_correction).fold(0.0, f32::max);
    println!(
        "{PLAYERS} joueurs, {walked:.0} m marchés, {checked} positions vérifiées ({airborne} en \
         saut), {snapshots} instantanés, {corrections} écarts > 1 mm, pire écart {:.1} mm, tick \
         {:.2} ms",
        worst * 1000.0,
        game.metrics().tick_ms_avg
    );
    assert!(walked > 5000.0, "joueurs bloqués : {walked} m");
    assert!(airborne > 200, "personne ne saute");
    assert!(worst < INVISIBLE, "correction visible : {worst} m");
}

/// Joueur de la page web, relié au serveur `addr`.
fn web_player(
    i: u32,
    addr: SocketAddr,
    lag: LagSettings,
) -> (se_web::WebSession, renet2_netcode::NetcodeClientTransport) {
    let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let auth = renet2_netcode::ClientAuthentication::Unsecure {
        socket_id: 0,
        server_addr: addr,
        client_id: 1000 + u64::from(i),
        user_data: None,
        protocol_id: se_net::NETCODE_PROTOCOL_ID,
    };
    let socket = se_net::lag::LaggySocket::new(udp, lag, Default::default()).unwrap();
    let clock = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let transport = renet2_netcode::NetcodeClientTransport::new(clock, auth, socket);
    (
        se_web::WebSession::new(format!("Web {i}"), false),
        transport.unwrap(),
    )
}

/// Un serveur en retard fait son tick dès qu'il a lu les arrivées. Le joueur doit quand même
/// recevoir la ville avant son avatar : il marcherait sinon sans sol ni murs.
#[test]
fn la_ville_arrive_avant_le_joueur_meme_si_le_serveur_est_en_retard() {
    let mut game = start();
    let addr = game.net.local_addr().unwrap();
    let (mut session, mut transport) = web_player(0, addr, LagSettings::default());
    let begin = Instant::now();
    let mut last = begin;
    while !session.is_ready() {
        assert!(
            begin.elapsed() < Duration::from_secs(30),
            "carte jamais prête : {:?}",
            session.state()
        );
        // Plus long qu'un tick : chaque relevé du réseau est suivi d'un tick.
        std::thread::sleep(Duration::from_millis(60));
        game.poll();
        for _ in 0..5 {
            let now = Instant::now();
            let dt = now - last;
            last = now;
            transport.update(dt, &mut session.client).unwrap();
            session.update(dt, MoveInput::default());
            transport.send_packets(&mut session.client).unwrap();
            if session.is_ready() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let own = session.view().into_iter().find(|e| e.own).unwrap();
    let [x, y] = own.position;
    assert!(
        session.ground(Vec3::new(x, 2.0, -y)).is_some(),
        "carte annoncée prête sans sol ni murs"
    );
}

/// Le client navigateur (même code que dans la page) marche, saute et se cogne dans la ville
/// avec les murs qu'il calcule lui-même.
#[test]
fn le_client_navigateur_predit_la_meme_marche() {
    let mut game = start();
    let addr = game.net.local_addr().unwrap();
    let lag = LagSettings {
        latency: Duration::from_millis(150),
        ..LagSettings::default()
    };
    let mut players: Vec<_> = (0..10u32)
        .map(|i| {
            let (session, transport) = web_player(i, addr, lag);
            (session, transport, Pilot::new(77 + i), false)
        })
        .collect();
    let begin = Instant::now();
    let mut last = begin;
    while begin.elapsed() < Duration::from_secs(20) {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        for (session, transport, pilot, checked) in &mut players {
            transport.update(dt, &mut session.client).unwrap();
            // Dès la carte prête, sans attendre : les premiers pas comptent aussi.
            let input = if session.is_ready() {
                if !*checked {
                    let own = session.view().into_iter().find(|e| e.own).unwrap();
                    let [x, y] = own.position;
                    let floor = session.ground(Vec3::new(x, 2.0, -y));
                    assert!(floor.is_some(), "carte annoncée prête sans sol ni murs");
                    *checked = true;
                }
                pilot.decide(now)
            } else {
                MoveInput::default()
            };
            let before = session.status().max_correction;
            session.update(dt, input);
            transport.send_packets(&mut session.client).unwrap();
            // Où, quand et dans quel état : de quoi comprendre un écart rare.
            let status = session.status();
            if status.max_correction > before.max(INVISIBLE) {
                println!(
                    "écart de {} m après {:.2} s, image de {dt:?}, tick serveur {} : {status:?}, \
                     entrée {input:?}, joueur {:?}",
                    status.max_correction,
                    begin.elapsed().as_secs_f32(),
                    game.net.tick(),
                    session
                        .view()
                        .into_iter()
                        .find(|e| e.own)
                        .map(|e| e.position)
                );
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    for (session, ..) in &players {
        let status = session.status();
        assert_eq!(status.state, se_web::SessionState::Connected);
        assert!(status.snapshots > 200, "{}", status.snapshots);
        assert!(
            status.max_correction < INVISIBLE,
            "navigateur : correction de {} m",
            status.max_correction
        );
    }
}
