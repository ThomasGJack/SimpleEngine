//! Chocs et frottements relevés pendant la simulation (phase 130), pour en faire des sons.
//!
//! Rien n'est relevé tant que la ressource [`ContactKnocks`] n'existe pas : un serveur sans
//! son n'en paie pas le prix.

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

use glam::Vec3;
use rapier3d::prelude as rp;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use serde::Serialize;

use crate::physics3d::{from_v, single};

/// Vitesse d'approche sous laquelle un choc ne s'entend pas (m/s).
const MIN_KNOCK: f32 = 0.08;
/// Glissement ou roulement sous lequel il n'y a pas de frottement (m/s).
const MIN_SLIDE: f32 = 0.03;
/// Vitesse sous laquelle un objet est immobile avant le choc (m/s).
const STILL: f32 = 0.05;
/// Chocs gardés au plus tant que personne ne les lit.
const MAX_KNOCKS: usize = 512;

/// Ce que faisait un objet juste avant un choc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Stance {
    /// Il bougeait sans rien toucher.
    #[default]
    Flying,
    /// Immobile sans rien toucher : suspendu.
    Hanging,
    /// Il touchait déjà autre chose.
    Touching,
}

/// Un choc entre deux objets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Knock {
    /// Les deux objets.
    #[serde(skip)]
    pub between: [Entity; 2],
    /// Morceau touché de chacun, pour un objet en plusieurs morceaux (débris) ; 0 sinon.
    #[serde(skip)]
    pub parts: [u64; 2],
    /// Endroit du contact (m).
    pub position: Vec3,
    /// Vitesse à laquelle les deux points de contact se rapprochaient (m/s).
    pub speed: f32,
    /// Élan échangé (N·s).
    pub impulse: f32,
    /// Masse en jeu (kg).
    pub mass: f32,
    /// Ce que faisait chacun juste avant.
    pub before: [Stance; 2],
}

/// Deux objets qui frottent ou roulent l'un sur l'autre.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rub {
    /// Les deux objets.
    #[serde(skip)]
    pub between: [Entity; 2],
    /// Morceau touché de chacun, comme pour [`Knock::parts`].
    #[serde(skip)]
    pub parts: [u64; 2],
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

/// Hachage court pour des numéros de colliders : des milliers de contacts à chaque sous-pas,
/// et rien qui vienne d'un joueur.
#[derive(Default)]
pub(crate) struct HandleHasher(u64);

impl Hasher for HandleHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u32(u32::from(*b));
        }
    }

    fn write_u32(&mut self, x: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(x)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type Pair = (rp::ColliderHandle, rp::ColliderHandle);

/// Contacts lus d'affilée par un même fil.
const TOUCH_CHUNK: usize = 512;

/// Ce qu'on entend d'un contact.
#[derive(Clone, Copy)]
enum Heard {
    Knock(Knock),
    Rub(Rub),
}

/// Un contact qui appuie, à un sous-pas.
struct Touch {
    key: Pair,
    impulse: f32,
    heard: Option<Heard>,
}

/// Relevé d'un tick.
#[derive(Default)]
pub(crate) struct KnockRecorder {
    /// Élan d'appui de chaque paire au sous-pas d'avant : un poids posé n'est pas un choc.
    rest: HashMap<Pair, (f32, u32), BuildHasherDefault<HandleHasher>>,
    stamp: u32,
    /// Vitesses (déplacement, rotation) des corps avant le sous-pas, rangées par numéro de
    /// corps ; la marque dit de quel sous-pas elles datent.
    before: Vec<(u32, Vec3, Vec3)>,
    knocks: BTreeMap<[(Entity, u64); 2], Knock>,
    rubs: Vec<Rub>,
    /// Tampon gardé d'un sous-pas à l'autre : un contact de la physique par case.
    touches: Vec<Option<Touch>>,
}

impl KnockRecorder {
    pub(crate) fn begin(&mut self) {
        self.knocks.clear();
    }

    pub(crate) fn end(&mut self) -> (Vec<Knock>, Vec<Rub>) {
        let knocks = std::mem::take(&mut self.knocks);
        // Un frottement par couple d'objets : celui qui appuie le plus.
        let mut rubs = std::mem::take(&mut self.rubs);
        rubs.sort_by(|a, b| a.between.cmp(&b.between).then(b.force.total_cmp(&a.force)));
        rubs.dedup_by_key(|r| r.between);
        (knocks.into_values().collect(), rubs)
    }

    /// Tick où rien ne pousse rien : aucun appui à comparer au prochain choc.
    pub(crate) fn quiet(&mut self) {
        self.knocks.clear();
        self.rubs.clear();
        self.rest.clear();
    }

    /// Retient les vitesses avant un sous-pas : un choc est ce qu'il en reste en moins.
    pub(crate) fn watch(&mut self, world: &rp::PhysicsWorld) {
        self.stamp = self.stamp.wrapping_add(1);
        for handle in world.islands.active_bodies() {
            if let Some(b) = world.bodies.get(handle)
                && !b.is_fixed()
            {
                let place = handle.into_raw_parts().0 as usize;
                if self.before.len() <= place {
                    self.before.resize(place + 1, (0, Vec3::ZERO, Vec3::ZERO));
                }
                self.before[place] = (self.stamp, from_v(b.linvel()), from_v(b.angvel()));
            }
        }
    }

    /// Relève les contacts du sous-pas de `h` secondes qui vient de finir. Les frottements ne
    /// sont lus qu'au `last` sous-pas du tick. Chaque fil lit une partie des contacts ; ce
    /// qu'ils ont trouvé est rangé ensuite dans l'ordre des contacts.
    pub(crate) fn record(&mut self, world: &rp::PhysicsWorld, h: f32, last: bool) {
        self.rubs.clear();
        let edges = world.narrow_phase.contact_graph().raw_graph().raw_edges();
        let mut touches = std::mem::take(&mut self.touches);
        touches.clear();
        touches.resize_with(edges.len(), || None);
        se_core::par_fill(edges, &mut touches, TOUCH_CHUNK, |_, edge| {
            self.read(world, &edge.weight, h, last)
        });
        for touch in touches.iter().flatten() {
            self.rest.insert(touch.key, (touch.impulse, self.stamp));
            match touch.heard {
                Some(Heard::Knock(knock)) => {
                    let ([a, b], [i, j]) = (knock.between, knock.parts);
                    let kept = self.knocks.entry([(a, i), (b, j)]).or_insert(knock);
                    if kept.speed < knock.speed {
                        *kept = knock;
                    }
                }
                Some(Heard::Rub(rub)) => self.rubs.push(rub),
                None => {}
            }
        }
        self.touches = touches;
        let stamp = self.stamp;
        self.rest.retain(|_, (_, seen)| *seen == stamp);
    }

    /// Un contact qui appuie entre deux objets dont l'un au moins est éveillé, et le bruit
    /// qu'il fait.
    fn read(
        &self,
        world: &rp::PhysicsWorld,
        pair: &rp::ContactPair,
        h: f32,
        last: bool,
    ) -> Option<Touch> {
        let impulse = single(pair.total_impulse_magnitude());
        if impulse <= 0.0 {
            return None;
        }
        let one = world.colliders.get(pair.collider1)?;
        let two = world.colliders.get(pair.collider2)?;
        let body = |c: &rp::Collider| c.parent().and_then(|p| world.bodies.get(p));
        let bodies = [body(one), body(two)];
        let awake =
            |b: &Option<&rp::RigidBody>| b.is_some_and(|b| !b.is_sleeping() && !b.is_fixed());
        if !bodies.iter().any(awake) {
            return None;
        }
        let key = (pair.collider1, pair.collider2);
        Some(Touch {
            key,
            impulse,
            heard: self.hear(world, pair, ([one, two], bodies), (impulse, h, last)),
        })
    }

    /// Bruit d'un contact d'élan `impulse` : un choc, ou un frottement au `last` sous-pas.
    fn hear(
        &self,
        world: &rp::PhysicsWorld,
        pair: &rp::ContactPair,
        ([one, two], bodies): ([&rp::Collider; 2], [Option<&rp::RigidBody>; 2]),
        (impulse, h, last): (f32, f32, bool),
    ) -> Option<Heard> {
        let before = self
            .rest
            .get(&(pair.collider1, pair.collider2))
            .map_or(0.0, |(j, _)| *j);
        let (place, normal) = contact_point(pair, one)?;
        let inverse: f32 = bodies
            .iter()
            .flatten()
            .filter(|b| b.is_dynamic())
            .map(|b| inverse_mass_at(b, place, normal))
            .sum();
        if inverse <= 0.0 {
            return None;
        }
        let mut touching = [one, two].map(|c| {
            let part = (c.user_data >> 64) as u64;
            (Entity::from_bits(c.user_data as u64), part)
        });
        // Vitesse d'approche au point de contact, et jamais plus que n'en explique l'élan
        // reçu ici : le reste vient d'un autre contact du même objet.
        let approach = |c: &rp::Collider| {
            let handle = c.parent()?;
            let body = world.bodies.get(handle)?;
            let slot = handle.into_raw_parts().0 as usize;
            let (_, linear, angular) = *self
                .before
                .get(slot)
                .filter(|(stamp, ..)| *stamp == self.stamp)?;
            let arm = from_v(place - body.mass_properties().world_com);
            Some((linear + angular.cross(arm)).dot(normal))
        };
        let closing = approach(one).unwrap_or(0.0) - approach(two).unwrap_or(0.0);
        let push = (impulse - before * 1.2) * inverse;
        let gravity = single(world.gravity.length());
        let speed = closing.min(push) - 1.5 * gravity * h;
        let swapped = touching[0] > touching[1];
        touching.sort_unstable();
        let between = touching.map(|(entity, _)| entity);
        let parts = touching.map(|(_, part)| part);
        let position = from_v(place);
        if speed > MIN_KNOCK {
            let mut stances = [one, two].map(|c| {
                let speed = c
                    .parent()
                    .and_then(|p| self.before.get(p.into_raw_parts().0 as usize))
                    .filter(|(stamp, ..)| *stamp == self.stamp)
                    .map_or(0.0, |(_, linear, _)| linear.length());
                let touches = || {
                    let handle = if std::ptr::eq(c, one) {
                        pair.collider1
                    } else {
                        pair.collider2
                    };
                    world.narrow_phase.contact_pairs_with(handle).any(|p| {
                        (p.collider1, p.collider2) != (pair.collider1, pair.collider2)
                            && p.has_any_active_contact()
                    })
                };
                if speed >= STILL {
                    Stance::Flying
                } else if touches() {
                    Stance::Touching
                } else {
                    Stance::Hanging
                }
            });
            if swapped {
                stances.swap(0, 1);
            }
            return Some(Heard::Knock(Knock {
                between,
                parts,
                position,
                speed,
                impulse: speed / inverse,
                mass: 1.0 / inverse,
                before: stances,
            }));
        }
        if !last {
            return None;
        }
        let velocity = |b: Option<&rp::RigidBody>| {
            b.map_or(Vec3::ZERO, |b| from_v(b.velocity_at_point(place)))
        };
        let along = |v: Vec3| (v - normal * v.dot(normal)).length();
        let slip = along(velocity(bodies[0]) - velocity(bodies[1]));
        let centre = |b: Option<&rp::RigidBody>| b.map_or(Vec3::ZERO, |b| from_v(b.linvel()));
        let roll = along(centre(bodies[0]) - centre(bodies[1])) - slip;
        (slip > MIN_SLIDE || roll > MIN_SLIDE).then(|| {
            Heard::Rub(Rub {
                between,
                parts,
                position,
                slip,
                roll: roll.max(0.0),
                force: impulse / h,
            })
        })
    }
}

/// Inverse de la masse que sent un choc au point `at` : un coin qui touche fait tourner
/// l'objet et l'arrête moins qu'une face.
fn inverse_mass_at(body: &rp::RigidBody, at: rp::Vector, normal: Vec3) -> f32 {
    let props = &body.mass_properties();
    let arm = from_v(at - props.world_com);
    let turn = from_v(props.effective_world_inv_inertia * crate::physics3d::v(arm.cross(normal)));
    1.0 / single(body.mass()).max(1e-6) + normal.dot(turn.cross(arm)).max(0.0)
}

/// Centre du contact, pondéré par l'appui de chaque point, et sa normale.
fn contact_point(pair: &rp::ContactPair, one: &rp::Collider) -> Option<(rp::Vector, Vec3)> {
    let (mut sum, mut normal, mut weight) = (rp::Vector::ZERO, rp::Vector::ZERO, 0.0);
    for manifold in pair.manifolds() {
        let frame = match manifold.subshape_pos1() {
            Some(inner) => *one.position() * *inner,
            None => *one.position(),
        };
        for point in &manifold.points {
            let w = point.data.impulse.max(0.0) + 1e-9;
            sum += frame * point.local_p1 * w;
            normal += manifold.data.normal * w;
            weight += w;
        }
    }
    (weight > 0.0).then(|| (sum / weight, from_v(normal).normalize_or(Vec3::Y)))
}
