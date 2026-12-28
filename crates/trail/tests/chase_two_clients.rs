//! Validation de la phase 85 : **une poursuite enregistrée, rejouée à l'identique sur deux
//! clients, avec un obstacle évité puis le trajet rejoint.**
//!
//! 1. Enregistrement : une voiture (physique `se_vehicle`) est conduite 12 s (accélère,
//!    tourne, tourne encore) ; `TrailRecorder` relève un échantillon par tick. Le trajet est
//!    écrit en `.setrail` puis relu depuis le disque.
//! 2. Relecture au serveur (vrais sockets UDP, 60 ms de latence par sens) : le fuyard
//!    rejoue le trajet en mode `exact`, le poursuivant le rejoue 2 s plus tard en mode
//!    `mixed`. Une voiture garée (`TrailObstacle`) apparaît sur le trajet après le passage
//!    du fuyard : le poursuivant s'écarte, la dépasse puis rejoint le trajet.
//! 3. Deux clients (Alice, Bob) affichent la poursuite : leurs trajectoires affichées sont
//!    comparées au même tick serveur (écart < 2 cm, le pas de quantification est 8 mm) et à
//!    la vérité du serveur.
//!
//! `cargo test -p se_trail --test chase_two_clients -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use glam::Vec3;
use se_command::EntityId;
use se_core::{Engine, FixedStep};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Transform3d};
use se_net::{
    ClientOptions, ClientState, LagSettings, MoveInput, NetClient, NetId, NetServer, Replicated,
    ReplicationRegistry, ServerConfig, from_plane,
};
use se_trail::{
    TrailFile, TrailKind, TrailLibrary, TrailMode, TrailObstacle, TrailPlayback, TrailRecorder,
    TrailStatus, finish_recording, trail_system,
};
use se_vehicle::{Vehicle, VehicleControls, VehicleKind, VehicleState};

const TRAIL: &str = "trails/poursuite.setrail";
const OBSTACLE_RADIUS: f32 = 1.6;

/// Étape 1 : une voiture conduite 12 s, enregistrée.
fn record_chase() -> TrailFile {
    let mut engine = Engine::new(20.0).unwrap();
    se_trail::install(&mut engine, std::path::Path::new(".")).unwrap();
    let state = VehicleState::at(Vec3::new(0.0, 0.5, 0.0), 0.0);
    let car = engine
        .world
        .spawn((
            EntityId(1),
            Vehicle::new(VehicleKind::Car),
            state,
            state.transform(&Transform3d::IDENTITY),
            TrailRecorder {
                trail: TRAIL.into(),
                name: "poursuite".into(),
                kind: TrailKind::Vehicle,
                ..TrailRecorder::default()
            },
        ))
        .id();
    for k in 0..240u32 {
        let steer = match k {
            80..110 => 1,
            150..175 => -1,
            _ => 0,
        };
        engine.world.entity_mut(car).insert(VehicleControls {
            horn: false,
            steer,
            throttle: 1,
            buttons: 0,
        });
        engine.tick();
    }
    let (rel, file) = finish_recording(&mut engine.world, car).unwrap();
    assert_eq!(rel, TRAIL);
    file
}

struct Server {
    net: NetServer,
    world: World,
    registry: ComponentRegistry,
    accumulator: Duration,
    last: Instant,
    /// Vérité du serveur : (tick réseau après envoi, fuyard, poursuivant).
    truth: Vec<(u32, Vec3, Vec3)>,
}

impl Server {
    fn addr(&self) -> SocketAddr {
        self.net.local_addr().unwrap()
    }

    fn position(&self, entity: Entity) -> Vec3 {
        self.world.get::<Transform3d>(entity).unwrap().translation
    }

    /// Une image (~8 ms) : serveur à 20 Hz (Sillage au pas fixe), clients à chaque image.
    /// Renvoie le nombre de ticks serveur faits.
    fn frame(&mut self, clients: &mut [&mut NetClient], watch: Option<(Entity, Entity)>) -> u32 {
        std::thread::sleep(Duration::from_millis(8));
        let now = Instant::now();
        let dt = now - self.last;
        self.last = now;
        self.net.receive(dt, &mut self.world);
        self.accumulator += dt;
        let step = Duration::from_millis(50);
        let mut ticks = 0;
        while self.accumulator >= step {
            self.accumulator -= step;
            self.net.apply_inputs(&mut self.world, step.as_secs_f32());
            trail_system(&mut self.world);
            self.net.assign_net_ids(&mut self.world);
            self.net.send(&mut self.world, &self.registry);
            if let Some((a, b)) = watch {
                let (pa, pb) = (self.position(a), self.position(b));
                self.truth.push((self.net.tick(), pa, pb));
            }
            ticks += 1;
        }
        for client in clients.iter_mut() {
            client.update(dt, MoveInput::default());
        }
        ticks
    }
}

fn client(addr: SocketAddr, name: &str) -> NetClient {
    let mut options = ClientOptions::new(addr, name);
    options.lag = LagSettings {
        latency: Duration::from_millis(60),
        jitter: Duration::ZERO,
        loss: 0.0,
    };
    NetClient::connect(options).unwrap()
}

fn net_id(world: &World, entity: Entity) -> u32 {
    world.get::<NetId>(entity).unwrap().0
}

/// Pose affichée (3D) d'une entité distante.
fn shown(client: &NetClient, id: u32) -> Option<Vec3> {
    let pose = client.display_pose(id)?;
    Some(from_plane(&Transform3d::IDENTITY, &pose.transform, pose.height).translation)
}

/// Trace affichée : (tick serveur affiché, position).
type Trace = Vec<(f64, Vec3)>;

/// Position d'une trace au tick `t` (interpolation linéaire), si `t` est couvert.
fn trace_at(trace: &Trace, t: f64) -> Option<Vec3> {
    let j = trace.partition_point(|(tt, _)| *tt < t);
    if j == 0 || j >= trace.len() {
        return None;
    }
    let (t0, p0) = trace[j - 1];
    let (t1, p1) = trace[j];
    let f = if t1 > t0 {
        ((t - t0) / (t1 - t0)) as f32
    } else {
        0.0
    };
    Some(p0.lerp(p1, f))
}

#[test]
fn recorded_chase_is_identical_on_two_clients_with_an_obstacle_avoided() {
    // 1. Enregistrement, écriture, relecture depuis le disque.
    let recorded = record_chase();
    let dir = std::env::temp_dir().join(format!("se_trail_chase_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("trails")).unwrap();
    std::fs::write(dir.join(TRAIL), recorded.to_json()).unwrap();
    let file = TrailFile::load(&dir.join(TRAIL)).unwrap();
    assert_eq!(file, recorded);
    println!(
        "trajet enregistré : {} échantillons, {:.1} s, {:.0} m, vitesse max {:.1} m/s",
        file.samples.len(),
        file.duration(),
        file.length(),
        file.samples.iter().map(|s| s.speed).fold(0.0, f32::max)
    );
    assert!(
        file.length() > 120.0,
        "trajet trop court : {} m",
        file.length()
    );

    // 2. Serveur 3D (vrais sockets), zone de visibilité large pour suivre toute la course.
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        aoi_cell_size: 400.0,
        player_model: Some("models/avatar.glb".into()),
        ..ServerConfig::default()
    };
    let mut world = World::new();
    world.insert_resource(FixedStep(0.05));
    world.insert_resource(TrailLibrary::new(&dir));
    let mut server = Server {
        net: NetServer::bind(&config, ReplicationRegistry::base()).unwrap(),
        world,
        registry: ComponentRegistry::with_base_components(),
        accumulator: Duration::ZERO,
        last: Instant::now(),
        truth: Vec::new(),
    };
    let start = file.samples[0].pos().as_vec3();
    let fugitive = server
        .world
        .spawn((
            EntityId(10),
            Replicated,
            Transform3d::from_xyz(start.x, start.y, start.z),
        ))
        .id();
    let pursuer = server
        .world
        .spawn((
            EntityId(11),
            Replicated,
            Transform3d::from_xyz(start.x, start.y, start.z + 6.0),
        ))
        .id();

    let mut alice = client(server.addr(), "Alice");
    let mut bob = client(server.addr(), "Bob");
    let begin = Instant::now();
    loop {
        server.frame(&mut [&mut alice, &mut bob], None);
        let ready = [&alice, &bob]
            .iter()
            .all(|c| c.state() == &ClientState::Connected && c.entities().len() >= 4);
        if ready && begin.elapsed() > Duration::from_millis(600) {
            break;
        }
        assert!(
            begin.elapsed() < Duration::from_secs(8),
            "connexion trop lente : {:?} / {:?}",
            alice.state(),
            bob.state()
        );
    }
    let (id_f, id_p) = (
        net_id(&server.world, fugitive),
        net_id(&server.world, pursuer),
    );

    // 3. La poursuite : fuyard tout de suite, poursuivant 2 s après, obstacle à mi-course.
    server
        .world
        .entity_mut(fugitive)
        .insert(TrailPlayback::new(TRAIL, TrailMode::Exact));
    let mid = file.samples[file.samples.len() / 2];
    let obstacle_at = mid.pos().as_vec3() + Vec3::new(0.4, 0.0, 0.0);
    let mut ticks = 0u32;
    let mut obstacle = None;
    let mut traces: [(Trace, Trace); 2] = Default::default();
    let mut min_gap = f32::MAX;
    let mut avoiding_seen = false;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        ticks += server.frame(&mut [&mut alice, &mut bob], Some((fugitive, pursuer)));
        if ticks >= 40 && server.world.get::<TrailPlayback>(pursuer).is_none() {
            server
                .world
                .entity_mut(pursuer)
                .insert(TrailPlayback::new(TRAIL, TrailMode::Mixed));
        }
        // Une voiture se gare sur le trajet juste après le passage du fuyard.
        if obstacle.is_none() && ticks as usize > file.samples.len() / 2 + 5 {
            obstacle = Some(
                server
                    .world
                    .spawn((
                        EntityId(12),
                        Replicated,
                        Transform3d::from_xyz(obstacle_at.x, obstacle_at.y, obstacle_at.z),
                        TrailObstacle {
                            radius: OBSTACLE_RADIUS,
                        },
                    ))
                    .id(),
            );
        }
        for (k, c) in [&alice, &bob].into_iter().enumerate() {
            if let (Some(t), Some(pf), Some(pp)) = (c.render_tick(), shown(c, id_f), shown(c, id_p))
            {
                traces[k].0.push((t, pf));
                traces[k].1.push((t, pp));
                if obstacle.is_some() {
                    min_gap = min_gap.min(pp.distance(obstacle_at));
                }
            }
        }
        if let Some(p) = server.world.get::<TrailPlayback>(pursuer) {
            avoiding_seen |= p.status == TrailStatus::Avoiding;
            if p.status == TrailStatus::Finished {
                // Laisse les clients afficher la fin (retard d'interpolation).
                for _ in 0..40 {
                    server.frame(&mut [&mut alice, &mut bob], Some((fugitive, pursuer)));
                }
                break;
            }
        }
        assert!(Instant::now() < deadline, "poursuite jamais terminée");
    }

    // Les deux relectures sont terminées, au bout du trajet.
    let end = file.samples.last().unwrap().pos().as_vec3();
    let play_f = server.world.get::<TrailPlayback>(fugitive).unwrap().clone();
    let play_p = server.world.get::<TrailPlayback>(pursuer).unwrap().clone();
    assert_eq!(play_f.status, TrailStatus::Finished);
    assert_eq!(play_p.status, TrailStatus::Finished);
    assert!(
        avoiding_seen,
        "le poursuivant n'a jamais contourné l'obstacle"
    );
    assert_eq!(play_p.avoided, 1);
    let end_p = server.position(pursuer);
    assert!(
        end_p.distance(end) < 0.05,
        "trajet pas rejoint : fin à {end_p}, attendu {end}"
    );

    // Le fuyard a refait l'enregistrement tick pour tick (serveur).
    for (k, s) in file.samples.iter().enumerate() {
        let found = server
            .truth
            .iter()
            .any(|(_, f, _)| f.distance(s.pos().as_vec3()) < 1e-5);
        assert!(found, "échantillon {k} jamais rejoué à l'identique");
    }

    // 4. Les deux clients affichent la même poursuite, au même tick serveur.
    let mut compared = 0usize;
    let mut max_diff = 0.0f32;
    for which in 0..2 {
        let (a, b) = if which == 0 {
            (&traces[0].0, &traces[1].0)
        } else {
            (&traces[0].1, &traces[1].1)
        };
        for (t, pa) in a {
            if let Some(pb) = trace_at(b, *t) {
                max_diff = max_diff.max(pa.distance(pb));
                compared += 1;
            }
        }
    }
    // Et ce qu'ils affichent est la vérité du serveur au tick affiché (cellule AOI large :
    // les entités restent « proches », mises à jour à 20 Hz et non 10 Hz).
    let truth_p: Trace = server
        .truth
        .iter()
        .map(|(t, _, p)| (f64::from(*t), *p))
        .collect();
    let truth_error = traces[0]
        .1
        .iter()
        .chain(&traces[1].1)
        .filter_map(|(t, p)| trace_at(&truth_p, *t).map(|q| p.distance(q)))
        .fold(0.0f32, f32::max);
    let min_shown_gap = min_gap;
    println!(
        "{compared} images comparées : écart Alice / Bob max {:.1} mm ; écart avec le serveur {:.1} mm ; poursuivant passé à {:.2} m du centre de l'obstacle (rayon {OBSTACLE_RADIUS} m) ; arrivée à {:.3} m du bout du trajet",
        max_diff * 1000.0,
        truth_error * 1000.0,
        min_shown_gap,
        end_p.distance(end)
    );
    assert!(compared > 300, "trop peu d'images comparées : {compared}");
    assert!(max_diff < 0.02, "les deux clients divergent : {max_diff} m");
    assert!(
        truth_error < 0.05,
        "écart avec le serveur : {truth_error} m"
    );
    assert!(
        min_shown_gap > OBSTACLE_RADIUS + 1.0,
        "le poursuivant a traversé l'obstacle : {min_shown_gap} m"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
