//! Longue partie agitée : pertes, coupures, arrivées et départs, objets créés, supprimés,
//! attachés, cassés, brûlés et bousculés sans cesse. Une fois le calme revenu, chaque joueur doit
//! voir exactement le monde du serveur.
//!
//! Même graine, même agitation ; `SE_AGITATION` : secondes d'agitation (20 par défaut).
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use glam::{Quat, Vec3};
use se_ecs::{Name, Parent, Transform3d};
use se_net::{
    ClientOptions, LagSettings, LinkSwitch, MoveInput, NetClient, NetId, Player, Replicated,
    ReplicationRegistry, ServerConfig,
};
use serde_json::{Value, json};
use server::GameServer;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.roll(10_000) as f32 / 10_000.0
    }
}

struct Seat {
    net: NetClient,
    world: World,
    link: LinkSwitch,
    back: Option<Instant>,
    leaves: Option<Instant>,
}

fn join(game: &GameServer, name: &str, dice: &mut Dice) -> Seat {
    let mut options = ClientOptions::new(game.net.local_addr().unwrap(), name);
    let link = LinkSwitch::default();
    options.link = Some(link.clone());
    options.lag = LagSettings {
        latency: Duration::from_millis(20 + dice.roll(60)),
        jitter: Duration::from_millis(30),
        loss: 0.05,
    };
    Seat {
        net: NetClient::connect(options).unwrap(),
        world: World::new(),
        link,
        back: None,
        leaves: None,
    }
}

/// Composants que l'agitation pose, change et retire.
fn random_component(dice: &mut Dice) -> (&'static str, Value) {
    match dice.roll(17) {
        0 => (
            "PointLight",
            json!({"intensity": dice.range(1.0, 50.0), "range": 6.0}),
        ),
        1 => ("SmokeFire", json!({"power": dice.range(5.0, 900.0)})),
        2 => (
            "Material3d",
            json!({"base_color": [dice.range(0.0, 1.0), 0.5, 0.2, 1.0]}),
        ),
        3 => ("WindSource", json!({"speed": dice.range(1.0, 9.0)})),
        4 => ("ParticleEmitter", json!({"rate": dice.range(1.0, 90.0)})),
        5 => (
            "AudioEmitter",
            json!({"sound": "audio/pluie.ogg", "volume": dice.range(0.1, 1.0)}),
        ),
        6 => (
            "Health",
            json!({"current": dice.range(1.0, 99.0), "max": 100.0}),
        ),
        8 | 9 => (
            "RealMaterial",
            json!({"material": match dice.roll(3) {
                0 => "oak",
                1 => "steel",
                _ => "ice",
            }}),
        ),
        10 | 11 => ("HeatSource", json!({"power": 40_000.0, "flame": true})),
        12 => (
            "GasVolume",
            json!({"size": [1.0, 1.0, 1.0], "temperature": dice.range(280.0, 600.0)}),
        ),
        13 => (
            "LiquidTank",
            json!({"size": [1.0, 1.0, 1.0], "layers": [
                {"liquid": "water", "volume": dice.range(0.1, 0.9)}
            ]}),
        ),
        14 => ("WetFilm", json!({"liquid": "water"})),
        15 => (
            "Planting",
            json!({"area": [6.0, 4.0], "plants": [{"species": "wheat", "density": 2.0}]}),
        ),
        7 => ("Water", json!({"size": [dice.range(1.0, 9.0), 3.0]})),
        _ => (
            "Model3d",
            json!({"model": if dice.roll(2) == 0 { "@cube" } else { "@sphere" }}),
        ),
    }
}

fn things(world: &mut World) -> Vec<Entity> {
    let mut list: Vec<(u32, Entity)> = world
        .query_filtered::<(Entity, &NetId), (With<Replicated>, With<Shaken>)>()
        .iter(world)
        .map(|(e, id)| (id.0, e))
        .collect();
    list.sort_unstable();
    list.into_iter().map(|(_, e)| e).collect()
}

/// Objet que l'agitation peut toucher.
#[derive(Component)]
struct Shaken;

fn shake(game: &mut GameServer, dice: &mut Dice, made: &mut u32) {
    let registry = game.engine.registry.clone();
    let world = &mut game.engine.world;
    let all = things(world);
    let pick =
        |dice: &mut Dice| (!all.is_empty()).then(|| all[dice.roll(all.len() as u64) as usize]);
    match dice.roll(12) {
        0..=2 if all.len() < 120 => {
            *made += 1;
            let at = Vec3::new(
                dice.range(-70.0, 70.0),
                dice.range(0.5, 6.0),
                dice.range(-70.0, 70.0),
            );
            let mut e = world.spawn((
                Name::new(format!("objet {made}")),
                Transform3d::from_xyz(at.x, at.y, at.z),
                Replicated,
                Shaken,
            ));
            let half = dice.range(0.2, 0.6);
            for (name, value) in [
                ("Model3d", json!({"model": "@cube"})),
                (
                    "Collider3d",
                    json!({"shape": {"box": {"half_extents": [half, half, half]}}}),
                ),
            ] {
                registry.insert(&mut e, name, value).unwrap();
            }
            if dice.roll(2) == 0 {
                registry.insert(&mut e, "RigidBody3d", json!({})).unwrap();
            } else if dice.roll(3) == 0 {
                registry.insert(&mut e, "Breakable", json!({})).unwrap();
            }
        }
        3 => {
            if let Some(e) = pick(dice) {
                world.despawn(e);
            }
        }
        4..=6 => {
            if let Some(e) = pick(dice) {
                let (name, value) = random_component(dice);
                registry
                    .insert(&mut world.entity_mut(e), name, value)
                    .unwrap();
            }
        }
        7 => {
            if let Some(e) = pick(dice) {
                let (name, _) = random_component(dice);
                let _ = registry.remove(&mut world.entity_mut(e), name);
            }
        }
        8 => {
            if let Some(e) = pick(dice)
                && let Some(mut t) = world.get_mut::<Transform3d>(e)
            {
                t.rotation = Vec3::new(
                    dice.range(-80.0, 80.0),
                    dice.range(-179.0, 179.0),
                    dice.range(-179.0, 179.0),
                );
                if dice.roll(3) == 0 {
                    t.scale = Vec3::splat(dice.range(0.5, 2.0));
                }
            }
        }
        9 => {
            if let (Some(a), Some(b)) = (pick(dice), pick(dice))
                && se_ecs::root_of(world, b) != se_ecs::root_of(world, a)
                && world.get::<se_physics::RigidBody3d>(a).is_none()
            {
                let _ = se_ecs::attach(world, a, b, None);
            }
        }
        10 => {
            if let Some(e) = pick(dice) {
                world.entity_mut(e).remove::<Parent>();
            }
        }
        _ => {
            if let Some(e) = pick(dice)
                && let Some(mut t) = world.get_mut::<Transform3d>(e)
            {
                t.translation += Vec3::new(dice.range(-60.0, 60.0), 0.0, dice.range(-60.0, 60.0));
            }
        }
    }
}

/// Pose de chaque objet répliqué du serveur.
type Poses = std::collections::BTreeMap<u32, (Vec3, Quat)>;

fn poses(world: &mut World) -> Poses {
    world
        .query_filtered::<(&NetId, &Transform3d), With<Replicated>>()
        .iter(world)
        .map(|(id, t)| (id.0, (t.translation, t.quat())))
        .collect()
}

/// Écarts entre ce que voit un joueur et le monde du serveur.
///
/// Les objets encore en mouvement sont ignorés : le client les montre
/// volontairement avec un peu de retard.
fn differences(game: &mut GameServer, seat: &Seat, before: &Poses) -> Vec<String> {
    let Some(me) = seat.net.player() else {
        return vec!["pas d'avatar".into()];
    };
    let registry = game.engine.registry.clone();
    let world = &mut game.engine.world;
    // Un avatar affiché n'a ni capsule ni le même clip : le client l'anime lui-même.
    let avatars: Vec<u32> = world
        .query_filtered::<&NetId, With<Player>>()
        .iter(world)
        .map(|id| id.0)
        .collect();
    let truth: Vec<(u32, Entity)> = world
        .query_filtered::<(Entity, &NetId), With<Replicated>>()
        .iter(world)
        .map(|(e, id)| (id.0, e))
        .collect();
    let mirror: std::collections::BTreeMap<u32, Entity> = seat.net.mirror_entities().collect();
    let mut out = Vec::new();
    for id in mirror.keys() {
        if !truth.iter().any(|(t, _)| t == id) {
            out.push(format!("{id} : fantôme, supprimé au serveur"));
        }
    }
    for (id, entity) in truth {
        if !game.net.knows(me, id) || avatars.contains(&id) {
            continue;
        }
        let Some(shown) = mirror.get(&id) else {
            out.push(format!("{id} : jamais apparu"));
            continue;
        };
        for name in registry.names() {
            if !game.net.replicates(name) || ["Transform", "Transform3d", "Parent"].contains(&name)
            {
                continue;
            }
            let read = |world: &World, e| {
                let mut v = registry.get(world, e, name).ok().flatten();
                if let Some(v) = &mut v {
                    ReplicationRegistry::strip_local(name, v);
                }
                v
            };
            let (right, seen) = (read(world, entity), read(&seat.world, *shown));
            if right != seen {
                out.push(format!(
                    "{id} {name} : {right:?} au serveur, {seen:?} affiché"
                ));
            }
        }
        let (Some(right), Some(seen)) = (
            world.get::<Transform3d>(entity),
            seat.world.get::<Transform3d>(*shown),
        ) else {
            continue;
        };
        if before.get(&id).is_none_or(|(at, turn)| {
            at.distance(right.translation) > 0.002
                || turn.angle_between(right.quat()).to_degrees() > 0.1
        }) {
            continue;
        }
        let gap = right.translation.distance(seen.translation);
        let turn = right.quat().angle_between(seen.quat()).to_degrees();
        let parent = world.get::<Parent>(entity).is_some();
        if gap > 0.03 || turn > 1.5 || right.scale.distance(seen.scale) > 0.01 {
            out.push(format!(
                "{id} (attaché : {parent}) : écart {gap:.3} m, {turn:.1}°, {right:?} / {seen:?}"
            ));
        }
    }
    out
}

fn step(game: &mut GameServer, seats: &mut [Seat], last: &mut Instant) {
    game.poll();
    let now = Instant::now();
    let dt = now - *last;
    *last = now;
    for seat in seats {
        if seat.back.is_some_and(|t| now > t) {
            seat.link.set_up(true);
            seat.back = None;
        }
        seat.net.update(dt, MoveInput::default());
        seat.net.sync_world(&mut seat.world, &game.engine.registry);
    }
    std::thread::sleep(Duration::from_millis(2));
}

#[test]
fn after_a_hectic_game_everyone_sees_the_same_world() {
    let seconds = std::env::var("SE_AGITATION")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let dir = std::env::temp_dir().join(format!("se-agitation-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let scene = dir.join("scene.sescene");
    // Une année en deux minutes : saisons, neige et météo changent pendant la partie.
    let ground = json!({"version": 2, "entities": [
        {"components": {
            "Name": "sol",
            "Transform3d": {"translation": [0.0, -0.5, 0.0]},
            "Collider3d": {"shape": {"box": {"half_extents": [200.0, 0.5, 200.0]}}},
        }},
        {"components": {
            "Name": "ciel",
            "Environment": {"year": {"seconds_per_day": 0.3}},
            "Climate": {},
            "LivingSky": {},
        }},
    ]});
    std::fs::write(&scene, ground.to_string()).unwrap();
    let config = ServerConfig {
        port: 0,
        scene: Some(scene),
        player_model: Some("@capsule".into()),
        ..ServerConfig::default()
    };
    let mut game = GameServer::new(&config).unwrap();
    let mut dice = Dice(
        std::env::var("SE_GRAINE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0x5E_142),
    );
    let (mut made, mut names, mut last) = (0, 0, Instant::now());
    let mut seats: Vec<Seat> = Vec::new();
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut next = Instant::now();
    while Instant::now() < end {
        step(&mut game, &mut seats, &mut last);
        if Instant::now() < next {
            continue;
        }
        next = Instant::now() + Duration::from_millis(40);
        for _ in 0..2 {
            shake(&mut game, &mut dice, &mut made);
        }
        if seats.len() < 5 && dice.roll(12) == 0 {
            names += 1;
            let mut seat = join(&game, &format!("joueur {names}"), &mut dice);
            // Le premier reste jusqu'au bout.
            if names > 1 {
                seat.leaves = Some(Instant::now() + Duration::from_millis(500 + dice.roll(9000)));
            }
            seats.push(seat);
        }
        seats.retain(|s| s.leaves.is_none_or(|t| Instant::now() < t));
        if !seats.is_empty() && dice.roll(60) == 0 {
            let i = dice.roll(seats.len() as u64) as usize;
            seats[i].link.set_up(false);
            seats[i].back = Some(Instant::now() + Duration::from_millis(300 + dice.roll(3500)));
        }
    }
    // Le calme : tout arrive, tout se pose, la date s'arrête (les plantes poussent chaque jour).
    let world = &mut game.engine.world;
    for mut sky in world.query::<&mut se_ecs::Environment>().iter_mut(world) {
        if let Some(year) = &mut sky.year {
            year.seconds_per_day = 0.0;
        }
    }
    let calm = Instant::now() + Duration::from_secs(25);
    let mut wrong = Vec::new();
    while Instant::now() < calm {
        let before = poses(&mut game.engine.world);
        let pause = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < pause {
            step(&mut game, &mut seats, &mut last);
        }
        wrong = seats
            .iter()
            .flat_map(|s| {
                let name = s.net.player().unwrap_or_default();
                differences(&mut game, s, &before)
                    .into_iter()
                    .map(move |d| format!("joueur {name} : {d}"))
            })
            .collect();
        if wrong.is_empty() && seats.iter().all(|s| s.back.is_none()) {
            break;
        }
    }
    println!(
        "{made} objets créés, {} restants, {names} arrivées, {} joueurs à la fin",
        things(&mut game.engine.world).len(),
        seats.len()
    );
    let faults = game.engine.disabled_systems();
    assert!(
        faults.is_empty(),
        "systèmes arrêtés en pleine partie : {faults:?}"
    );
    wrong.truncate(12);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
