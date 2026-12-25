//! Remorques, wagons, tourelle et segments de bras : des entités sans identifiant, posées
//! chaque pas d'après le véhicule. Elles ne s'enregistrent pas et ne voyagent pas sur le
//! réseau : chaque programme les refait depuis le plan et l'état du véhicule.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, EulerRot, Quat, Vec3};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Model3d, Transform3d};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, CollisionLayer, RigidBody3d};

use super::rail::{Rail, Rails};
use super::state::LandState;
use super::{arm, trailer};
use crate::components::Vehicle;
use crate::machine::Built;
use crate::params::VehicleParams;
use crate::solid::{any, kept};
use crate::state::VehicleState;

/// Modèle du tas de terre porté par un godet.
pub(crate) const HEAP_MODEL: &str = "@atelier/terre";

/// Partie du véhicule qui bouge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitKind {
    /// Remorque.
    Trailer(usize),
    /// Véhicule d'un train, 1 pour le premier wagon.
    Car(usize),
    /// Tourelle.
    Turret,
    /// Segment de bras.
    Link(usize),
    /// Terre dans le godet ou devant la lame.
    Soil,
}

/// Partie affichée à part.
#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    /// Ce qu'elle est.
    pub kind: UnitKind,
    /// Modèle 3D (`@atelier/…`).
    pub model: String,
    /// Coin bas de sa structure (repère de son plan).
    pub low: Vec3,
    /// Coin haut de sa structure.
    pub high: Vec3,
}

/// Posé sur l'entité d'une partie mobile.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleUnit {
    /// Véhicule.
    pub vehicle: Entity,
    /// Rang dans [`super::Land::units`].
    pub index: usize,
}

impl Built {
    /// Position et orientation de chaque partie mobile, le véhicule étant en `position`.
    #[must_use]
    pub fn unit_poses(
        &self,
        position: Vec3,
        rotation: Quat,
        s: &LandState,
        rails: &[Arc<Rail>],
    ) -> Vec<(Vec3, Quat)> {
        let land = &self.land;
        if land.units.is_empty() {
            return Vec::new();
        }
        let tows = trailer::poses(&land.trailers, &s.tows, position, rotation, land.hook);
        let cars = land.train.as_ref().map_or_else(Vec::new, |train| {
            let known = rails.iter().find(|r| r.id == s.rail.rail);
            // Vu de loin, un train se retrouve sur sa voie par sa locomotive.
            let state = if known.is_some() && s.rail.at.is_finite() {
                Some(s.rail)
            } else {
                train.seen(rails, known, position, rotation, &s.rail)
            };
            let poses = state.map_or_else(Vec::new, |state| train.poses(rails, &state));
            if poses.is_empty() {
                train.in_line(position, rotation)
            } else {
                poses
            }
        });
        let (cab, links) = land
            .arm
            .as_ref()
            .map_or_else(|| (arm::Frame::REST, Vec::new()), |a| a.frames(&s.arm));
        let moved = |f: &arm::Frame| (position + rotation * f.at, rotation * f.rotation);
        let rest = (position, rotation);
        land.units
            .iter()
            .map(|u| match u.kind {
                UnitKind::Trailer(i) => tows.get(i).copied().unwrap_or(rest),
                UnitKind::Car(i) => cars.get(i).copied().unwrap_or(rest),
                UnitKind::Turret => moved(&cab),
                UnitKind::Link(i) => links.get(i).map_or(rest, &moved),
                UnitKind::Soil => {
                    land.arm
                        .as_ref()
                        .and_then(|a| a.heap(&s.arm))
                        .map_or(rest, |(at, turn)| {
                            let (yaw, ..) = (rotation * turn).to_euler(EulerRot::YXZ);
                            (position + rotation * at, Quat::from_rotation_y(yaw))
                        })
                }
            })
            .collect()
    }
}

fn transform(from: DVec3, (at, q): (Vec3, Quat)) -> Transform3d {
    let (yaw, pitch, roll) = q.to_euler(EulerRot::YXZ);
    let mut place = Transform3d {
        rotation: Vec3::new(pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees()),
        ..Transform3d::IDENTITY
    };
    place.set_position(from + at.as_dvec3());
    place
}

/// Crée, pose et retire les parties mobiles de tous les véhicules. `shown` donne l'état
/// affiché de ceux que ce programme ne simule pas.
pub(super) fn sync_units(world: &mut World, shown: &HashMap<Entity, LandState>) {
    let rails = world.get_resource::<Rails>().cloned().unwrap_or_default();
    type Carrier = (
        Entity,
        &'static Vehicle,
        &'static Transform3d,
        Option<&'static VehicleState>,
    );
    let mut wanted: Vec<(Entity, Arc<Built>, Vec<Transform3d>)> =
        kept::<Carrier, (), _>(world, |query, world| {
            query
                .iter(world)
                .filter_map(|(e, v, t, s)| {
                    let VehicleParams::Built(b) = &v.params else {
                        return None;
                    };
                    if b.land.units.is_empty() {
                        return None;
                    }
                    let state = shown
                        .get(&e)
                        .copied()
                        .or_else(|| s.map(|s| s.land))
                        .unwrap_or_default();
                    // Mesurées depuis le véhicule, donc exactes loin du centre du monde. Seul un train
                    // se place dans le repère du monde, celui de sa voie.
                    let (from, near) = if b.land.train.is_some() {
                        (DVec3::ZERO, t.translation)
                    } else {
                        (t.position(), Vec3::ZERO)
                    };
                    let poses = b.unit_poses(near, t.quat(), &state, &rails.0);
                    let mut places: Vec<Transform3d> =
                        poses.into_iter().map(|p| transform(from, p)).collect();
                    for (place, unit) in places.iter_mut().zip(&b.land.units) {
                        if unit.kind == UnitKind::Soil {
                            let arm = b.land.arm.as_ref();
                            place.scale = arm.map_or(Vec3::ONE, |a| a.heap_size(&state.arm));
                        }
                    }
                    Some((e, b.clone(), places))
                })
                .collect()
        });
    if wanted.is_empty() && !any::<VehicleUnit>(world) {
        return;
    }
    let mut have: HashMap<(Entity, usize), Entity> = world
        .query::<(Entity, &VehicleUnit)>()
        .iter(world)
        .map(|(e, u)| ((u.vehicle, u.index), e))
        .collect();
    if wanted.is_empty() && have.is_empty() {
        return;
    }
    wanted.sort_unstable_by_key(|(e, _, _)| *e);
    for (vehicle, built, poses) in wanted {
        for (index, (unit, pose)) in built.land.units.iter().zip(poses).enumerate() {
            let Some(entity) = have.remove(&(vehicle, index)) else {
                let mut e = world.spawn((
                    VehicleUnit { vehicle, index },
                    Model3d::new(unit.model.clone()),
                    pose,
                ));
                if unit.kind != UnitKind::Soil {
                    e.insert((collider(unit), RigidBody3d::new(BodyKind::Kinematic)));
                }
                continue;
            };
            let mut e = world.entity_mut(entity);
            if e.get::<Transform3d>() != Some(&pose) {
                e.insert(pose);
            }
            if e.get::<Model3d>().is_none_or(|m| m.model != unit.model) {
                e.insert(Model3d::new(unit.model.clone()));
                if unit.kind == UnitKind::Soil {
                    e.remove::<(Collider3d, RigidBody3d)>();
                } else {
                    e.insert((collider(unit), RigidBody3d::new(BodyKind::Kinematic)));
                }
            }
        }
    }
    let mut left: Vec<Entity> = have.into_values().collect();
    left.sort_unstable();
    for entity in left {
        world.despawn(entity);
    }
}

fn collider(unit: &Unit) -> Collider3d {
    let size = (unit.high - unit.low).max(Vec3::splat(0.1));
    Collider3d::new(ColliderShape3d::Box {
        half_extents: size * 0.5,
    })
    .in_layer(CollisionLayer::Vehicle)
    .at_offset((unit.low + unit.high) * 0.5)
}
