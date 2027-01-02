//! Banc de charge de la physique 3D (phase 117) : beaucoup de corps, dont une partie en
//! mouvement, avancés par le vrai monde physique du moteur.
//!
//! Lancé par l'exemple `banc_physique` et par l'outil MCP `physics_load`. L'empreinte finale
//! ([`LoadReport::fingerprint`]) prouve qu'un calcul sur 1 ou N fils donne le même résultat.

use glam::Vec3;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use serde::Serialize;

use crate::{
    BodyKind, Collider3d, ColliderShape3d, ContactKnocks, Physics3d, Physics3dConfig, RigidBody3d,
};

/// Durée d'un tick du moteur (s).
const TICK: f32 = 0.05;
/// Caisses d'un bac brassé.
const PER_BIN: usize = 100;
/// Caisses d'une pile au repos.
const PER_STACK: usize = 5;
/// Écart (m) entre deux bacs.
const BIN_STEP: f32 = 12.0;
/// Demi-largeur (m) d'un bac.
const BIN_HALF: f32 = 2.5;

/// Ce qu'il faut simuler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadScene {
    /// Corps dynamiques en tout.
    pub bodies: usize,
    /// Dont brassés sans arrêt, dans des bacs de 100 où tourne une pale. Les autres sont des
    /// piles de caisses qui s'endorment.
    pub active: usize,
    /// Ticks de mise en place, non mesurés : les piles se posent et s'endorment.
    pub warmup: usize,
    /// Ticks mesurés.
    pub ticks: usize,
    /// Relève aussi les chocs et les frottements, comme dans un jeu qui a du son. Ils comptent
    /// dans l'empreinte.
    pub sounds: bool,
}

impl Default for LoadScene {
    fn default() -> Self {
        Self {
            bodies: 20_000,
            active: 5_000,
            warmup: 60,
            ticks: 60,
            sounds: false,
        }
    }
}

/// Mesures d'une exécution.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoadReport {
    /// Fils demandés (0 : automatique).
    pub threads: usize,
    /// Fils utilisés au dernier tick.
    pub threads_used: usize,
    /// Le dernier tick est passé par le solveur de SimpleEngine.
    pub own_solver: bool,
    /// Corps rigides.
    pub bodies: usize,
    /// Corps éveillés au dernier tick.
    pub active_bodies: usize,
    /// Entités relues dans la scène au dernier tick.
    pub synced: usize,
    /// Corps réécrits dans la scène au dernier tick.
    pub written_back: usize,
    /// Durée médiane d'un tick (ms).
    pub median_ms: f32,
    /// 95 % des ticks sont plus courts (ms).
    pub p95_ms: f32,
    /// Durée du tick le plus long (ms).
    pub max_ms: f32,
    /// Part médiane de la lecture de la scène (ms).
    pub sync_ms: f32,
    /// Part médiane du calcul (ms).
    pub step_ms: f32,
    /// Part médiane de l'écriture dans la scène (ms).
    pub write_back_ms: f32,
    /// Empreinte de l'état de tous les corps, au bit près.
    pub fingerprint: String,
}

/// Simule `scene` avec les réglages `config`.
#[must_use]
pub fn run(scene: &LoadScene, config: &Physics3dConfig) -> LoadReport {
    let mut world = World::new();
    let mut physics = Physics3d::default();
    let (bodies, paddles) = spawn(&mut world, scene);
    if scene.sounds {
        world.init_resource::<ContactKnocks>();
    }
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut samples: Vec<[f32; 4]> = Vec::with_capacity(scene.ticks);
    for tick in 0..scene.warmup + scene.ticks {
        for (i, paddle) in paddles.iter().enumerate() {
            if let Some(mut t) = world.get_mut::<Transform3d>(*paddle) {
                // Un demi-tour par seconde environ, chaque pale décalée des autres.
                t.rotation.y = (tick as f32 * 8.0 + i as f32 * 37.0) % 360.0;
            }
        }
        physics.step(&mut world, TICK, *config);
        if let Some(mut heard) = world.get_resource_mut::<ContactKnocks>() {
            for k in heard.take() {
                mix(&mut hash, k.position);
                mix(&mut hash, Vec3::new(k.speed, k.impulse, k.mass));
            }
            for r in heard.rubs() {
                mix(&mut hash, r.position);
                mix(&mut hash, Vec3::new(r.slip, r.roll, r.force));
            }
        }
        if tick >= scene.warmup {
            let s = physics.stats();
            samples.push([
                s.sync_ms + s.step_ms + s.write_back_ms,
                s.sync_ms,
                s.step_ms,
                s.write_back_ms,
            ]);
        }
    }
    let sorted = |column: usize| {
        let mut v: Vec<f32> = samples.iter().map(|s| s[column]).collect();
        v.sort_by(f32::total_cmp);
        v
    };
    let at = |v: &[f32], part: f32| {
        let last = v.len().saturating_sub(1);
        v.get((last as f32 * part).round() as usize)
            .copied()
            .unwrap_or(0.0)
    };
    let total = sorted(0);
    let stats = physics.stats();
    LoadReport {
        threads: config.threads,
        threads_used: stats.threads,
        own_solver: stats.own_solver,
        bodies: stats.bodies,
        active_bodies: stats.active_bodies,
        synced: stats.synced,
        written_back: stats.written_back,
        median_ms: at(&total, 0.5),
        p95_ms: at(&total, 0.95),
        max_ms: at(&total, 1.0),
        sync_ms: at(&sorted(1), 0.5),
        step_ms: at(&sorted(2), 0.5),
        write_back_ms: at(&sorted(3), 0.5),
        fingerprint: format!("{:016x}", fingerprint(&world, &bodies, hash)),
    }
}

/// Ajoute `v` à une empreinte FNV-1a, au bit près.
fn mix(hash: &mut u64, v: Vec3) {
    for x in v.to_array() {
        for byte in x.to_bits().to_le_bytes() {
            *hash = (*hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Continue `hash` avec les poses et les vitesses de `entities`.
fn fingerprint(world: &World, entities: &[Entity], mut hash: u64) -> u64 {
    let mut add = |v: Vec3| mix(&mut hash, v);
    for e in entities {
        if let (Some(t), Some(b)) = (world.get::<Transform3d>(*e), world.get::<RigidBody3d>(*e)) {
            add(t.translation);
            add(t.rotation);
            add(b.velocity);
            add(b.angular_velocity);
        }
    }
    hash
}

fn cuboid(half: Vec3) -> Collider3d {
    Collider3d::new(ColliderShape3d::Box { half_extents: half })
}

/// Pose la scène. Renvoie les corps dynamiques et les pales.
fn spawn(world: &mut World, scene: &LoadScene) -> (Vec<Entity>, Vec<Entity>) {
    let mut bodies = Vec::with_capacity(scene.bodies);
    let mut paddles = Vec::new();
    let fixed = |world: &mut World, at: Vec3, half: Vec3| {
        world.spawn((
            Transform3d::from_xyz(at.x, at.y, at.z),
            RigidBody3d::new(BodyKind::Fixed),
            cuboid(half),
        ));
    };
    fixed(
        world,
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(2000.0, 1.0, 2000.0),
    );
    let active = scene.active.min(scene.bodies);
    let bins = active.div_ceil(PER_BIN);
    let columns = (bins as f32).sqrt().ceil().max(1.0) as usize;
    for bin in 0..bins {
        let center = Vec3::new(
            (bin % columns) as f32 * BIN_STEP,
            0.0,
            (bin / columns) as f32 * BIN_STEP,
        );
        for (x, z) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let out = Vec3::new(x, 0.0, z) * (BIN_HALF + 0.25);
            let half = if x == 0.0 {
                Vec3::new(BIN_HALF + 0.5, 3.0, 0.25)
            } else {
                Vec3::new(0.25, 3.0, BIN_HALF + 0.5)
            };
            fixed(world, center + out + Vec3::Y * 3.0, half);
        }
        paddles.push(
            world
                .spawn((
                    Transform3d::from_xyz(center.x, 0.6, center.z),
                    RigidBody3d::new(BodyKind::Kinematic),
                    cuboid(Vec3::new(2.2, 0.4, 0.15)),
                ))
                .id(),
        );
        for i in 0..PER_BIN.min(active - bin * PER_BIN) {
            let (layer, cell) = (i / 16, i % 16);
            let at = center
                + Vec3::new(
                    (cell % 4) as f32 * 1.1 - 1.65,
                    1.5 + layer as f32 * 0.7,
                    (cell / 4) as f32 * 1.1 - 1.65,
                );
            bodies.push(crate_at(world, at, 0.2 + (i % 5) as f32 * 0.02));
        }
    }
    // Piles au repos, derrière les bacs.
    let resting = scene.bodies - active;
    let columns = 100;
    for i in 0..resting {
        let (stack, level) = (i / PER_STACK, i % PER_STACK);
        let at = Vec3::new(
            (stack % columns) as f32 * 2.0,
            0.25 + level as f32 * 0.5,
            -10.0 - (stack / columns) as f32 * 2.0,
        );
        bodies.push(crate_at(world, at, 0.25));
    }
    (bodies, paddles)
}

fn crate_at(world: &mut World, at: Vec3, half: f32) -> Entity {
    let collider = Collider3d {
        density: 500.0,
        ..cuboid(Vec3::splat(half))
    };
    world
        .spawn((
            Transform3d::from_xyz(at.x, at.y, at.z),
            RigidBody3d::new(BodyKind::Dynamic),
            collider,
        ))
        .id()
}
