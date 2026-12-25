//! Voitures cassées en ligne : chaque joueur a la même épave et les mêmes pièces sur la route
//! que le serveur, celui qui arrive après aussi, et un redémarrage la retrouve telle quelle.
//!
//! `cargo test -p server --test casse_en_ligne -- --nocapture`

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use glam::Vec3;
use se_ecs::entity::Entity;
use se_ecs::prelude::With;
use se_ecs::world::World;
use se_ecs::{Model3d, Transform3d};
use se_net::{MoveInput, NetId, Player, ServerConfig};
use se_vehicle::cabin::Cabin;
use se_vehicle::controls::drive_input;
use se_vehicle::damage::parts::usual_place;
use se_vehicle::damage::step::body_box;
use se_vehicle::damage::{Crash, Role, bent};
use se_vehicle::{
    BlackBox, Crashes, RealCarParams, Vehicle, VehicleDamage, VehicleDebris, VehicleKind,
    VehicleParams, VehicleState, enter_vehicle,
};
use serde_json::json;
use server::{GameServer, ServerSetup};

/// 20 Ko/s.
const LIMIT: u32 = 20 * 1024;
const STEP: Duration = Duration::from_millis(50);

fn berline() -> VehicleParams {
    VehicleParams::RealCar(RealCarParams::preset("berline").unwrap())
}

/// Dossier d'assets avec une berline dont chaque pièce porte son nom (en-tête `.glb` seul).
fn assets() -> PathBuf {
    static MADE: OnceLock<PathBuf> = OnceLock::new();
    MADE.get_or_init(|| {
        let (low, high) = body_box(&berline());
        let (mut nodes, mut meshes, mut accessors) = (Vec::new(), Vec::new(), Vec::new());
        for role in Role::ALL {
            let place = usual_place(role, low, high);
            let half = (place.high - place.low) * 0.5;
            nodes.push(json!({
                "name": role.name(), "mesh": meshes.len(),
                "translation": place.center().to_array()
            }));
            meshes.push(json!({
                "primitives": [{ "attributes": { "POSITION": accessors.len() } }]
            }));
            accessors.push(json!({ "min": (-half).to_array(), "max": half.to_array() }));
        }
        let list: Vec<usize> = (0..nodes.len()).collect();
        let text = json!({
            "scene": 0, "scenes": [{ "nodes": list }],
            "nodes": nodes, "meshes": meshes, "accessors": accessors
        })
        .to_string()
        .into_bytes();
        let mut glb = b"glTF".to_vec();
        for n in [2, 20 + text.len() as u32, text.len() as u32, 0x4E4F_534A] {
            glb.extend(n.to_le_bytes());
        }
        glb.extend(text);
        let dir = std::env::temp_dir().join(format!("se_casse_net_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("models")).unwrap();
        std::fs::write(dir.join("models/berline.glb"), glb).unwrap();
        // Un sol et un mur dont la face est à z = −30.
        std::fs::write(
            dir.join("mur.sescene"),
            r#"{ "version": 2, "entities": [
              { "components": { "Name": "sol",
                "Transform3d": { "translation": [0, -0.5, 0] },
                "Collider3d": { "shape": { "box": { "half_extents": [90, 0.5, 90] } } } } },
              { "components": { "Name": "mur",
                "Transform3d": { "translation": [12, 1.5, -31] },
                "Collider3d": { "shape": { "box": { "half_extents": [8, 1.5, 1] } } } } } ] }"#,
        )
        .unwrap();
        se_core::register_asset_root(dir.clone());
        dir
    })
    .clone()
}

struct Table {
    game: GameServer,
    config: ServerConfig,
    screens: Vec<NetSession>,
    /// Une seule horloge pour tous les clients, celle du serveur (voir `mur_200_morceaux.rs`).
    shown: Duration,
    beat: (u32, Instant),
}

impl Table {
    fn new() -> Self {
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            slots: 8,
            scene: Some(assets().join("mur.sescene")),
            player_model: Some("@capsule".into()),
            ..ServerConfig::default()
        };
        let game = GameServer::new(&config).unwrap();
        Self {
            game,
            config,
            screens: Vec::new(),
            shown: Duration::ZERO,
            beat: (0, Instant::now()),
        }
    }

    fn join(&mut self) {
        let to = self.game.net.local_addr().unwrap().to_string();
        let args = ["--connect", &to, "--headless"].map(str::to_owned);
        let mut options = NetOptions::parse(args).unwrap();
        options.assets = assets();
        options.resource_cache = Some(assets().join(format!("cache{}", self.screens.len())));
        self.screens.push(NetSession::new(options).unwrap());
    }

    /// Fait vivre la partie `seconds` du temps du serveur ; `input` conduit le premier joueur.
    /// Octets reçus par chaque joueur, seconde par seconde.
    fn live(&mut self, seconds: f32, input: MoveInput) -> Vec<u32> {
        let first = self.game.net.tick();
        let ticks = (seconds * 20.0) as u32;
        let limit = Instant::now() + Duration::from_secs(60);
        let mut rates = Vec::new();
        let mut last = 0;
        loop {
            self.game.poll();
            let done = self.game.net.tick() - first;
            let now = Instant::now();
            if self.beat.0 != first + done {
                self.beat = (first + done, now);
            }
            let within = (now - self.beat.1).min(STEP);
            let dt = (STEP * (first + done) + within).saturating_sub(self.shown);
            self.shown += dt;
            for (i, s) in self.screens.iter_mut().enumerate() {
                s.advance(dt, if i == 0 { input } else { MoveInput::default() });
            }
            if done / 20 > last {
                last = done / 20;
                let stats = self.game.net.viewer_stats(&self.game.engine.world);
                rates.push(stats.iter().map(|v| v.bytes_per_sec).max().unwrap_or(0));
            }
            if done >= ticks {
                return rates;
            }
            assert!(now < limit, "le serveur n'avance plus : {done} ticks");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    /// Berline posée en `at`, face au mur, lancée à `kmh`.
    fn car(&mut self, at: Vec3, kmh: f32) -> Entity {
        let v = kmh / 3.6;
        let state = VehicleState {
            position: at,
            velocity: Vec3::NEG_Z * v,
            speed: v,
            ..VehicleState::default()
        };
        let vehicle = Vehicle {
            params: berline(),
            // Le conducteur reste à bord : ces essais suivent sa prédiction.
            cabin: Cabin {
                eject_speed: Some(200.0),
                ..Cabin::default()
            },
            ..Vehicle::new(VehicleKind::Car)
        };
        let world = &mut self.game.engine.world;
        world
            .spawn((
                vehicle,
                Model3d::new("models/berline.glb"),
                state.transform(&Transform3d::IDENTITY),
                state,
            ))
            .id()
    }

    fn launch(&mut self, car: Entity, kmh: f32) {
        let mut state = self.game.engine.world.get_mut::<VehicleState>(car).unwrap();
        state.velocity = Vec3::NEG_Z * (kmh / 3.6);
        state.speed = kmh / 3.6;
    }

    /// Le client `screen` a exactement l'épave du serveur, donc la même forme.
    fn check_wreck(&mut self, screen: usize, car: Entity) {
        let world = &self.game.engine.world;
        let truth = world.get::<VehicleDamage>(car);
        let id = world.get::<NetId>(car).unwrap().0;
        let s = &self.screens[screen];
        let seen = s.net.mirror_entity(id).expect("voiture absente");
        // La boîte noire donne à chacun le même déroulé du choc.
        assert_eq!(
            s.engine.world.get::<BlackBox>(seen),
            world.get::<BlackBox>(car),
            "écran {screen}"
        );
        let seen = s.engine.world.get::<VehicleDamage>(seen);
        assert_eq!(seen, truth, "écran {screen}");
        let (Some(a), Some(b)) = (truth, seen) else {
            return;
        };
        let (low, high) = body_box(&berline());
        for i in 0..1000 {
            let k = Vec3::new((i % 10) as f32, (i / 10 % 10) as f32, (i / 100) as f32) / 9.0;
            let p = low + (high - low) * k;
            let center = (low + high) * 0.5;
            assert_eq!(bent(p, &a.dents, center), bent(p, &b.dents, center));
        }
    }

    /// Mêmes pièces tombées qu'au serveur ; renvoie le plus grand écart (m).
    fn check_pieces(&mut self, screen: usize) -> f32 {
        let truth = pieces(&mut self.game.engine.world);
        assert!(!truth.is_empty());
        let s = &mut self.screens[screen];
        let count = s
            .engine
            .world
            .query::<&VehicleDebris>()
            .iter(&s.engine.world)
            .count();
        assert_eq!(count, truth.len(), "écran {screen}");
        let mut worst = 0.0_f32;
        for (id, piece, place) in truth {
            let e = s.net.mirror_entity(id).expect("pièce absente");
            assert_eq!(s.engine.world.get::<VehicleDebris>(e), Some(&piece));
            let t = s.engine.world.get::<Transform3d>(e).unwrap();
            worst = worst.max(t.translation.distance(place.translation));
        }
        worst
    }
}

/// Pièces tombées : identifiant réseau, contenu, place.
fn pieces(world: &mut World) -> Vec<(u32, VehicleDebris, Transform3d)> {
    let mut query = world.query::<(&NetId, &VehicleDebris, &Transform3d)>();
    let mut all: Vec<_> = query
        .iter(world)
        .map(|(id, d, t)| (id.0, d.clone(), *t))
        .collect();
    all.sort_by_key(|p| p.0);
    all
}

fn ko(rates: &[u32]) -> String {
    let list: Vec<String> = rates
        .iter()
        .map(|r| format!("{:.1}", *r as f32 / 1024.0))
        .collect();
    list.join(" ")
}

#[test]
fn everyone_sees_the_same_wreck_and_a_repair_reaches_them() {
    let mut table = Table::new();
    table.join();
    table.join();
    table.live(3.0, MoveInput::default());
    let car = table.car(Vec3::new(12.0, 0.5, 0.0), 0.0);
    let id = table.screens[0].net.player().expect("joueur absent");
    let avatar = table.game.net.entity_of(id).unwrap();
    enter_vehicle(&mut table.game.engine.world, avatar, car, Some(0)).unwrap();
    let quiet = table.live(3.0, MoveInput::default());
    let quiet = *quiet.last().unwrap();
    // Pied au plancher sur 28 m, jusque dans le mur.
    table.launch(car, 60.0);
    let mut rates = table.live(3.0, drive_input(1, 0, 0));
    let hit = table.game.engine.world.get::<VehicleDamage>(car).cloned();
    let hit = hit.expect("la voiture n'a rien");
    println!(
        "épave : {} enfoncements, {} octets de JSON",
        hit.dents.len(),
        serde_json::to_value(&hit).unwrap().to_string().len()
    );
    assert!(!hit.dents.is_empty() && !hit.gone.is_none(), "{hit:?}");
    rates.extend(table.live(6.0, MoveInput::default()));
    let extra: i64 = rates.iter().map(|r| i64::from(*r) - i64::from(quiet)).sum();
    println!(
        "débit par joueur : {:.1} Ko/s avant, puis {} Ko/s ; le choc coûte {extra} octets",
        quiet as f32 / 1024.0,
        ko(&rates)
    );
    assert!(rates.iter().all(|r| *r < LIMIT), "{rates:?}");
    let fallen = pieces(&mut table.game.engine.world);
    let bytes: usize = fallen
        .iter()
        .map(|p| serde_json::to_value(&p.1).unwrap().to_string().len())
        .sum();
    println!("{} pièces tombées, {bytes} octets de JSON", fallen.len());
    for screen in 0..2 {
        table.check_wreck(screen, car);
        let gap = table.check_pieces(screen);
        println!("écran {screen} : pièces à {:.1} cm au pire", gap * 100.0);
        assert!(gap < 0.05, "{gap} m");
    }
    // Le conducteur prédit avec les mêmes dégâts que le serveur.
    let truth = *table.game.engine.world.get::<VehicleState>(car).unwrap();
    let mine = table.screens[0].vehicles.predicted_state().unwrap();
    assert!(truth.car.damage[0] > 0.3, "{:?}", truth.car.damage);
    for (a, b) in truth.car.damage.iter().zip(mine.car.damage) {
        assert!((a - b).abs() < 0.01, "{:?}", mine.car.damage);
    }
    assert_eq!(truth.car.burst, mine.car.burst);

    // Arrivé après la bataille.
    table.join();
    let late = table.live(4.0, MoveInput::default());
    println!("arrivée d'un troisième joueur : {} Ko/s", ko(&late));
    assert!(late.iter().all(|r| *r < LIMIT), "{late:?}");
    table.check_wreck(2, car);
    let gap = table.check_pieces(2);
    assert!(gap < 0.05, "{gap} m");

    // Réparée : la tôle redevient lisse partout, pour le conducteur aussi.
    let world = &mut table.game.engine.world;
    world.get_mut::<VehicleState>(car).unwrap().car = se_vehicle::CarState::default();
    table.live(1.5, MoveInput::default());
    assert!(table.game.engine.world.get::<VehicleDamage>(car).is_none());
    for screen in 0..3 {
        table.check_wreck(screen, car);
    }
    let mine = table.screens[0].vehicles.predicted_state().unwrap();
    assert!(mine.car.damage.iter().sum::<f32>() < 0.01);
}

/// Une épave garée ne coûte rien, même au milieu de voitures qui roulent encore.
#[test]
fn a_parked_wreck_costs_nothing() {
    let mut table = Table::new();
    table.join();
    table.live(3.0, MoveInput::default());
    let quiet = *table.live(2.0, MoveInput::default()).last().unwrap();
    for i in 0..3 {
        table.car(Vec3::new(8.0 + 4.0 * i as f32, 0.5, -10.0), 70.0);
    }
    let rates = table.live(4.0, MoveInput::default());
    println!("trois chocs : {} Ko/s", ko(&rates));
    assert!(rates.iter().all(|r| *r < LIMIT), "{rates:?}");
    let world = &mut table.game.engine.world;
    let wrecks = world
        .query_filtered::<Entity, With<VehicleDamage>>()
        .iter(world)
        .count();
    assert_eq!(wrecks, 3);
    table.live(6.0, MoveInput::default());
    let parked = *table.live(2.0, MoveInput::default()).last().unwrap();
    println!("avant {quiet} octets/s, avec trois épaves garées {parked} octets/s");
    assert!(parked < quiet + 100, "{quiet} puis {parked} octets/s");
}

/// Seize chocs en quatre secondes, de tous les côtés : l'épave la plus chargée qui soit, et
/// toutes ses pièces sur la route.
#[test]
fn a_battered_car_stays_under_the_limit() {
    let mut table = Table::new();
    table.join();
    table.live(3.0, MoveInput::default());
    let car = table.car(Vec3::new(12.0, 0.5, -10.0), 0.0);
    let quiet = *table.live(3.0, MoveInput::default()).last().unwrap();
    let mut rates = Vec::new();
    let mut json = 0;
    for i in 0..4 {
        for k in 0..4 {
            let a = (i * 4 + k) as f32 * 2.4;
            let (x, z) = (a.cos(), a.sin());
            let crash = Crash {
                at: Vec3::new(x * 0.9, 0.2, z * 2.2),
                push: Vec3::new(-x, 0.0, -z),
                energy: 45_000.0,
                jolt: 6.0,
                reach: (-0.3, 0.3),
                ..Crash::default()
            };
            table
                .game
                .engine
                .world
                .insert_resource(Crashes(vec![(car, crash)]));
            table.live(0.25, MoveInput::default());
            let damage = table.game.engine.world.get::<VehicleDamage>(car).unwrap();
            json += serde_json::to_value(damage).unwrap().to_string().len();
        }
        let stats = table.game.net.viewer_stats(&table.game.engine.world);
        rates.push(stats[0].bytes_per_sec);
    }
    rates.extend(table.live(6.0, MoveInput::default()));
    let damage = table.game.engine.world.get::<VehicleDamage>(car).unwrap();
    let dents = damage.dents.len();
    let extra: i64 = rates.iter().map(|r| i64::from(*r) - i64::from(quiet)).sum();
    let fallen = pieces(&mut table.game.engine.world);
    let bytes: usize = fallen
        .iter()
        .map(|p| serde_json::to_value(&p.1).unwrap().to_string().len())
        .sum();
    println!(
        "16 chocs, {dents} enfoncements : {json} octets de JSON pour l'épave, {bytes} pour ses {} \
         pièces ; {} octets par choc sur le réseau ; {} Ko/s",
        fallen.len(),
        extra / 16,
        ko(&rates)
    );
    assert!(dents > 6, "{dents}");
    assert!(rates.iter().all(|r| *r < LIMIT), "{rates:?}");
    table.check_wreck(0, car);
    let gap = table.check_pieces(0);
    assert!(gap < 0.05, "{gap} m");
}

/// L'épave et ses pièces survivent à l'arrêt du serveur, sans second choc, et se réparent.
#[test]
fn a_wreck_survives_a_restart_and_can_still_be_repaired() {
    let mut table = Table::new();
    table.car(Vec3::new(12.0, 0.5, -15.0), 80.0);
    for _ in 0..200 {
        table.game.tick();
    }
    let read = |world: &mut World| {
        let mut query = world.query_filtered::<Entity, With<Vehicle>>();
        let car = query.single(world).unwrap();
        (
            car,
            world.get::<VehicleDamage>(car).cloned(),
            *world.get::<VehicleState>(car).unwrap(),
        )
    };
    let (_, damage, state) = read(&mut table.game.engine.world);
    assert!(damage.as_ref().is_some_and(|d| !d.gone.is_none()));
    let fallen = |world: &mut World| {
        let mut all: Vec<(VehicleDebris, Transform3d)> =
            pieces(world).into_iter().map(|p| (p.1, p.2)).collect();
        all.sort_by_key(|p| p.0.part);
        all
    };
    let before = fallen(&mut table.game.engine.world);
    assert!(!before.is_empty());
    let dir = assets().join("sauvegarde");
    let Table { game, config, .. } = table;
    game.shutdown_for_update("mise à jour", &dir).unwrap();

    let setup = ServerSetup {
        restore: Some(&dir),
        ..ServerSetup::default()
    };
    let mut back = GameServer::with_setup(&config, setup).unwrap();
    assert!(back.restored);
    for ticks in [1, 100] {
        for _ in 0..ticks {
            back.tick();
        }
        let (_, now, there) = read(&mut back.engine.world);
        assert_eq!(now, damage, "après {ticks} ticks");
        assert_eq!(there.car.damage, state.car.damage);
        assert!(there.position.distance(state.position) < 0.02);
        let after = fallen(&mut back.engine.world);
        assert_eq!(after.len(), before.len());
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(a.0, b.0);
            let gap = a.1.translation.distance(b.1.translation);
            assert!(gap < 0.05, "{:?} à {gap} m après {ticks} ticks", a.0.part);
        }
    }
    let (car, ..) = read(&mut back.engine.world);
    let mut state = back.engine.world.get_mut::<VehicleState>(car).unwrap();
    state.car = se_vehicle::CarState::default();
    back.tick();
    assert!(back.engine.world.get::<VehicleDamage>(car).is_none());
    let mut players = back.engine.world.query::<&Player>();
    assert_eq!(players.iter(&back.engine.world).count(), 0);
}
