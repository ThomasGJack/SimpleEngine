//! Chocs et frottements relevés pendant la simulation (phase 130), pour en faire des sons.
//!
//! Rien n'est relevé tant que la ressource [`ContactKnocks`] n'existe pas : un serveur sans
//! son n'en paie pas le prix.

use std::collections::{BTreeMap, HashMap};

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use glam::Vec3;
use rapier3d::prelude as rp;
use serde::Serialize;

use crate::physics3d::from_v;

/// Changement de vitesse sous lequel un choc ne s'entend pas (m/s).
const MIN_KNOCK: f32 = 0.08;
/// Glissement ou roulement sous lequel il n'y a pas de frottement (m/s).
const MIN_SLIDE: f32 = 0.03;
/// Chocs gardés au plus tant que personne ne les lit.
const MAX_KNOCKS: usize = 512;

/// Un choc entre deux objets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Knock {
    /// Les deux objets.
    #[serde(skip)]
    pub between: [Entity; 2],
    /// Endroit du contact (m).
    pub position: Vec3,
    /// Vitesse perdue dans le choc (m/s).
    pub speed: f32,
    /// Élan échangé (N·s).
    pub impulse: f32,
    /// Masse en jeu (kg).
    pub mass: f32,
}

/// Deux objets qui frottent ou roulent l'un sur l'autre.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rub {
    /// Les deux objets.
    #[serde(skip)]
    pub between: [Entity; 2],
    /// Endroit du contact (m).
    pub position: Vec3,
    /// Vitesse de glissement au contact (m/s).
    pub slip: f32,
    /// Vitesse à laquelle le contact se déplace en roulant (m/s).
    pub roll: f32,
    /// Force d'appui (N).
    pub force: f32,
}

/// Chocs depuis la dernière lecture, et frottements en cours au dernier tick.
#[derive(Resource, Debug, Clone, Default)]
pub struct ContactKnocks {
    knocks: Vec<Knock>,
    rubs: Vec<Rub>,
}

impl ContactKnocks {
    /// Retire et renvoie les chocs, dans l'ordre où ils ont eu lieu.
    pub fn take(&mut self) -> Vec<Knock> {
        std::mem::take(&mut self.knocks)
    }

    /// Chocs pas encore lus.
    #[must_use]
    pub fn knocks(&self) -> &[Knock] {
        &self.knocks
    }

    /// Frottements du dernier tick.
    #[must_use]
    pub fn rubs(&self) -> &[Rub] {
        &self.rubs
    }

    pub(crate) fn push(&mut self, knocks: Vec<Knock>, rubs: Vec<Rub>) {
        self.knocks.extend(knocks);
        let extra = self.knocks.len().saturating_sub(MAX_KNOCKS);
        self.knocks.drain(..extra);
        self.rubs = rubs;
    }
}

/// Relevé d'un tick.
#[derive(Default)]
pub(crate) struct KnockRecorder {
    /// Élan d'appui de chaque paire au sous-pas d'avant : un poids posé n'est pas un choc.
    rest: HashMap<(rp::ColliderHandle, rp::ColliderHandle), (f32, u32)>,
    stamp: u32,
    /// Vitesses (déplacement, rotation) des corps avant le sous-pas.
    before: HashMap<rp::RigidBodyHandle, (Vec3, Vec3)>,
    knocks: BTreeMap<[Entity; 2], Knock>,
    rubs: BTreeMap<[Entity; 2], Rub>,
}

impl KnockRecorder {
    pub(crate) fn begin(&mut self) {
        self.knocks.clear();
    }

    pub(crate) fn end(&mut self) -> (Vec<Knock>, Vec<Rub>) {
        let knocks = std::mem::take(&mut self.knocks);
        let rubs = std::mem::take(&mut self.rubs);
        (knocks.into_values().collect(), rubs.into_values().collect())
    }

    /// Retient les vitesses avant un sous-pas : un choc est ce qu'il en reste en moins.
    pub(crate) fn watch(&mut self, world: &rp::PhysicsWorld) {
        self.before.clear();
        for handle in world.islands.active_bodies() {
            if let Some(b) = world.bodies.get(handle)
                && !b.is_fixed()
            {
                let speeds = (from_v(b.linvel()), from_v(b.angvel()));
                self.before.insert(handle, speeds);
            }
        }
    }

    /// Relève les contacts du sous-pas de `h` secondes qui vient de finir.
    pub(crate) fn record(&mut self, world: &rp::PhysicsWorld, h: f32) {
        self.stamp = self.stamp.wrapping_add(1);
        self.rubs.clear();
        let gravity = world.gravity.length();
        for pair in world.contact_pairs() {
            let impulse = pair.total_impulse_magnitude();
            if impulse <= 0.0 {
                continue;
            }
            let (Some(one), Some(two)) = (
                world.colliders.get(pair.collider1),
                world.colliders.get(pair.collider2),
            ) else {
                continue;
            };
            let body = |c: &rp::Collider| c.parent().and_then(|p| world.bodies.get(p));
            let bodies = [body(one), body(two)];
            let awake =
                |b: &Option<&rp::RigidBody>| b.is_some_and(|b| !b.is_sleeping() && !b.is_fixed());
            if !bodies.iter().any(awake) {
                continue;
            }
            let key = (pair.collider1, pair.collider2);
            let before = self
                .rest
                .insert(key, (impulse, self.stamp))
                .map_or(0.0, |(j, _)| j);
            let Some((position, normal)) = contact_point(pair, one) else {
                continue;
            };
            let inverse: f32 = bodies
                .iter()
                .flatten()
                .filter(|b| b.is_dynamic())
                .map(|b| inverse_mass_at(b, position, normal))
                .sum();
            if inverse <= 0.0 {
                continue;
            }
            let mut between = [one, two].map(|c| Entity::from_bits(c.user_data as u64));
            // Vitesse d'approche perdue au point de contact, et jamais plus que n'en explique
            // l'élan reçu ici : le reste vient d'un autre contact du même objet.
            let approach = |c: &rp::Collider| {
                let handle = c.parent()?;
                let body = world.bodies.get(handle)?;
                let (linear, angular) = *self.before.get(&handle)?;
                let arm = position - from_v(body.mass_properties().world_com);
                let now = from_v(body.velocity_at_point(crate::physics3d::v(position)));
                Some((linear + angular.cross(arm) - now).dot(normal))
            };
            let lost = (approach(one).unwrap_or(0.0) - approach(two).unwrap_or(0.0)).abs();
            let push = (impulse - before * 1.2) * inverse;
            let speed = lost.min(push) - 1.5 * gravity * h;
            let velocity = |b: Option<&rp::RigidBody>| {
                b.map_or(Vec3::ZERO, |b| {
                    from_v(b.velocity_at_point(crate::physics3d::v(position)))
                })
            };
            let along = |v: Vec3| (v - normal * v.dot(normal)).length();
            let slip = along(velocity(bodies[0]) - velocity(bodies[1]));
            let centre = |b: Option<&rp::RigidBody>| b.map_or(Vec3::ZERO, |b| from_v(b.linvel()));
            let roll = along(centre(bodies[0]) - centre(bodies[1])) - slip;
            between.sort_unstable();
            if speed > MIN_KNOCK {
                let knock = Knock {
                    between,
                    position,
                    speed,
                    impulse: speed / inverse,
                    mass: 1.0 / inverse,
                };
                let kept = self.knocks.entry(between).or_insert(knock);
                if kept.speed < speed {
                    *kept = knock;
                }
            } else if slip > MIN_SLIDE || roll > MIN_SLIDE {
                let force = impulse / h;
                let rub = Rub {
                    between,
                    position,
                    slip,
                    roll: roll.max(0.0),
                    force,
                };
                let kept = self.rubs.entry(between).or_insert(rub);
                if kept.force < force {
                    *kept = rub;
                }
            }
        }
        let stamp = self.stamp;
        self.rest.retain(|_, (_, seen)| *seen == stamp);
    }
}

/// Inverse de la masse que sent un choc au point `at` : un coin qui touche fait tourner
/// l'objet et l'arrête moins qu'une face.
fn inverse_mass_at(body: &rp::RigidBody, at: Vec3, normal: Vec3) -> f32 {
    let props = &body.mass_properties();
    let arm = at - from_v(props.world_com);
    let turn = from_v(props.effective_world_inv_inertia * crate::physics3d::v(arm.cross(normal)));
    1.0 / body.mass().max(1e-6) + normal.dot(turn.cross(arm)).max(0.0)
}

/// Centre du contact, pondéré par l'appui de chaque point, et sa normale.
fn contact_point(pair: &rp::ContactPair, one: &rp::Collider) -> Option<(Vec3, Vec3)> {
    let (mut sum, mut normal, mut weight) = (Vec3::ZERO, Vec3::ZERO, 0.0_f32);
    for manifold in pair.manifolds() {
        let frame = match manifold.subshape_pos1() {
            Some(inner) => *one.position() * *inner,
            None => *one.position(),
        };
        for point in &manifold.points {
            let w = point.data.impulse.max(0.0) + 1e-9;
            sum += from_v(frame * point.local_p1) * w;
            normal += from_v(manifold.data.normal) * w;
            weight += w;
        }
    }
    (weight > 0.0).then(|| (sum / weight, normal.normalize_or(Vec3::Y)))
}
