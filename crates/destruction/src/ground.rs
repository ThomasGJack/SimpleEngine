//! Débris et navigation (phase 160) : un morceau posé barre le passage ou se franchit comme une
//! marche, un trou dans un mur devient un chemin, et déblayer rouvre la voie.

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use glam::{Quat, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::Transform3d;
use se_nav::{LooseSolids, NavSolid};
use se_physics::Collider3d;

use crate::components::{Rubble, RubbleShards};
use crate::step::{Fallen, Ruins};

/// Ticks entre deux passages : reconstruire une tuile du navmesh coûte plus que regarder.
const EVERY: u32 = 10;
/// Un débris qui a bougé de moins que cela (m) depuis le passage précédent est posé.
const STILL: f32 = 0.03;
/// Rotation (cosinus du demi-angle) au-delà de laquelle un débris a bougé : 6°.
const TURNED: f32 = 0.9986;
/// Taille (m) sous laquelle un débris ne gêne personne.
const SMALL: f32 = 0.12;
/// Numéro donné à un élément entier tombé, après ceux des morceaux.
const WHOLE: u16 = u16::MAX;

/// Débris vus au passage précédent.
#[derive(Resource, Default)]
struct Footing {
    tick: u32,
    seen: BTreeMap<u64, Pose>,
}

struct Pose {
    at: Vec3,
    turn: Quat,
    /// Posé dans le navmesh.
    laid: bool,
}

pub(crate) fn install(engine: &mut Engine) {
    engine.world.init_resource::<Footing>();
    engine.world.init_resource::<LooseSolids>();
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("debris_navigation", |world, _| {
            world.insert_resource(Footing::default());
            world.insert_resource(LooseSolids::default());
        });
    engine.add_fixed_systems(follow_debris.after(crate::step::after_physics));
}

fn key(id: EntityId, part: u16) -> u64 {
    (id.0 << 16) | u64::from(part)
}

type Whole<'a> = (&'a EntityId, &'a Transform3d, &'a Collider3d);

fn follow_debris(
    mut footing: ResMut<Footing>,
    mut solids: ResMut<LooseSolids>,
    ruins: Res<Ruins>,
    broken: Query<(Entity, &EntityId, &Transform3d, &Rubble, &RubbleShards)>,
    fallen: Query<Whole<'_>, (With<Fallen>, Without<Rubble>)>,
) {
    footing.tick = footing.tick.wrapping_add(1);
    if !footing.tick.is_multiple_of(EVERY)
        || (broken.is_empty() && fallen.is_empty() && footing.seen.is_empty())
    {
        return;
    }
    let mut now: Vec<(u64, Vec3, Quat, Vec3)> = Vec::new();
    for (entity, id, t, rubble, shards) in &broken {
        let Some(pattern) = ruins.pattern(entity) else {
            continue;
        };
        let turn = t.quat();
        let center = t.translation + turn * rubble.offset;
        let origin = se_ecs::local_origin(t.position()).as_vec3();
        let mut add = |part: usize, at: Vec3, turn: Quat| {
            let Some(shard) = pattern.shards.get(part) else {
                return;
            };
            let (low, high) = shard.shape.bounds();
            let half = (high - low) * 0.5;
            if part < usize::from(WHOLE) && half.max_element() * 2.0 > SMALL {
                let middle = at + turn * ((low + high) * 0.5);
                now.push((key(*id, part as u16), middle, turn, half));
            }
        };
        for part in (0..pattern.shards.len()).filter(|i| shards.held(*i)) {
            add(part, center + turn * pattern.shards[part].center, turn);
        }
        for s in &shards.loose {
            let q = Quat::from_array(s.rotation).normalize();
            add(usize::from(s.shard), origin + s.position, q);
        }
    }
    for (id, t, collider) in &fallen {
        let shape = collider.shape.scaled(t.scale);
        let (low, high) = shape.bounds();
        let turn = t.quat();
        let middle = collider.offset * t.scale + (low + high) * 0.5;
        now.push((
            key(*id, WHOLE),
            t.translation + turn * middle,
            turn,
            (high - low) * 0.5,
        ));
    }
    let mut before = std::mem::take(&mut footing.seen);
    for (key, at, turn, half) in now {
        let old = before.remove(&key);
        let still = old
            .as_ref()
            .is_some_and(|o| o.at.distance(at) < STILL && o.turn.dot(turn).abs() > TURNED);
        let pose = match old {
            // Déjà posé : sa première place reste, un tas qui se tasse ne refait pas le navmesh.
            Some(old) if still && old.laid => old,
            old => {
                if still {
                    let solid = NavSolid {
                        center: at,
                        half,
                        rotation: turn,
                    };
                    solids.set(key, Some(solid));
                } else if old.is_some_and(|o| o.laid) {
                    solids.set(key, None);
                }
                Pose {
                    at,
                    turn,
                    laid: still,
                }
            }
        };
        footing.seen.insert(key, pose);
    }
    // Déblayé, réparé ou retiré du monde.
    for (key, old) in before {
        if old.laid {
            solids.set(key, None);
        }
    }
}
