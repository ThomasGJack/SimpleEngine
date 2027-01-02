//! Les cordes d'une partie, avancées avec le monde physique à chaque sous-pas.
//!
//! Une corde et les objets libres qu'elle tire ou touche forment un îlot, résolu d'un bloc. Le
//! moteur physique reçoit ensuite, pour chaque objet, la vitesse qui l'amène là où l'îlot l'a mené ;
//! ce que ses propres contacts y changent est mesuré au sous-pas suivant et rendu à la corde.

use std::collections::BTreeMap;

use glam::{DMat3, DQuat, DVec3};
use se_core::par_map;
use se_ecs::entity::Entity;
use se_physics::PhysicsDriver;
use se_physics::rapier3d::prelude as rp;

use crate::knot::{Knot, near, rush};
use crate::mesh::Grain;
use crate::reeve::Reeve;
use crate::solid::{Solid, d, r, turn};
use crate::web::{BUDGET, Body, Chain, Hold, Law, Pin, SWIFTEST, Web};

/// Vitesse (m/s) en dessous de laquelle une corde est immobile.
const STILL: f64 = 0.015;
/// Durée (s) d'immobilité avant qu'elle s'endorme.
const DOZE: f64 = 0.6;
/// Une corde en tas dont le milieu reste à moins de cela (m) pendant cette durée (s) est posée.
const HEAPED: f64 = 0.05;
const SETTLING: f64 = 1.5;
/// Nombre de contacts entre cordes à partir duquel c'est un tas.
const TANGLED: usize = 60;
/// Une corde incassable étirée à l'excès tire au plus autant de fois le poids de son objet.
const HAULED: f64 = 3.0;
/// Durée (s) pendant laquelle un palan tendu bien au-delà de sa rupture résiste encore, quand le
/// calcul ne trouve pas son équilibre et ne dit donc pas sa vraie tension.
const TEARING: f64 = 0.01;
/// Part de sa force que garde une corde molle, étirée par endroits par un calcul qui s'égare.
const LIMP: f64 = 0.02;
/// Fermeté d'une attache (N/m).
const PINNED: f64 = 1e9;
/// Le sous-pas est coupé pour que la plus lente vibration tourne de moins que cela (rad).
const SWING: f64 = 0.2;
/// Coupures au plus : pour la vibration, puis pour un contact rapide.
const FINE: f64 = 4.0;
const QUICK: f64 = 16.0;
/// Chemin (m) par pas d'un point qui arrive sur un solide.
const CLOSE: f64 = 16.0;
const STRIDE: f64 = 0.03;
/// Masse volumique de l'air (kg/m³) et traînée d'un cylindre.
const AIR: f64 = 1.204_58;
const DRAG: f64 = 1.1;
/// Frottement sec des fils entre eux (m/s²) : il éteint les tout petits balancements.
const DRY: f64 = 0.02;
/// Changement de vitesse (m/s) qui vaut un choc.
const SHOCK: f64 = 0.05;

/// Cordes éveillées qui occupent bien un fil.
const PER_THREAD: usize = 8;

/// Rang d'un corps, pour un ordre fixe.
pub(crate) type Rank = (u32, u32);

pub(crate) fn rank(handle: rp::RigidBodyHandle) -> Rank {
    handle.into_raw_parts()
}

/// Où tient un bout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Anchor {
    /// Libre.
    Free,
    /// Point du monde, et sa vitesse.
    World(DVec3, DVec3),
    /// Point d'un corps, dans son repère.
    Body(rp::RigidBodyHandle, DVec3),
}

/// Poulie sur le chemin, avec son attache.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sheave {
    pub anchor: Anchor,
}

/// Forme calculée d'une corde.
#[derive(Debug, Clone)]
#[expect(
    clippy::large_enum_variant,
    reason = "les deux formes sont rangées en liste, et déplacées à chaque sous-pas"
)]
pub(crate) enum Form {
    /// Points et brins.
    Chain(Chain),
    /// Brins tendus de poulie en poulie.
    Reeve(Reeve, Vec<Sheave>),
}

impl Default for Form {
    fn default() -> Self {
        Self::Chain(Chain::default())
    }
}

/// Corde en jeu.
#[derive(Debug, Clone)]
pub(crate) struct Strand {
    pub entity: Entity,
    pub form: Form,
    pub law: Law,
    pub ends: [Anchor; 2],
    /// Objets tenus aux deux bouts : la corde ne les touche pas près de son attache.
    pub owners: [Option<u64>; 2],
    /// Prise par l'autre bout (palan).
    pub turned: bool,
    pub grain: Grain,
    /// Pas de calcul par sous-pas au moins, choisis par le détail variable.
    pub finest: f64,
    pub winch: f64,
    pub winch_limits: [f64; 2],
    pub unbreakable: bool,
    pub asleep: bool,
    pub still: f64,
    /// Corde en tas : son milieu, durée (s) depuis laquelle il n'a pas bougé, et durée des pas
    /// restés pendant ce temps loin de l'équilibre.
    pub heap: (DVec3, f64, f64),
    /// Part de sa force qu'elle met pendant ce pas.
    pub soft: f64,
    /// Durée (s) depuis laquelle elle tire bien au-delà de sa rupture.
    pub torn: f64,
    /// Vent (m/s) relevé le long de la corde.
    pub wind: [DVec3; 5],
    pub calm: bool,
    /// Boîte englobante.
    pub low: DVec3,
    pub high: DVec3,
    /// Force aux deux bouts (N), et tension la plus forte depuis le dernier tick.
    pub pulls: [f64; 2],
    pub peak: f64,
    /// Rompue pendant ce tick.
    pub broke: bool,
    /// Solides proches, relevés au début du tick.
    pub near: Vec<rp::ColliderHandle>,
    /// Contacts entre cordes : l'autre corde, et le contact.
    pub knots: Vec<(Entity, Knot)>,
    pub last_h: f64,
}

/// Ce qu'un corps attaché garde d'un sous-pas à l'autre.
#[derive(Debug, Clone, Copy)]
struct Memory {
    body: Body,
    /// Vitesses qu'aurait le corps sans aucun contact, et celles que l'îlot lui donne.
    expected: [DVec3; 2],
    goal: [DVec3; 2],
    /// Un véhicule est mené par son propre calcul : écart avec lui pendant le tick.
    offset: Option<[DVec3; 2]>,
    /// Impulsion à lui rendre, et point où elle s'applique.
    owed: (DVec3, DVec3),
    used: u32,
}

/// Îlot d'un sous-pas. Se réemploie d'un sous-pas à l'autre.
#[derive(Default)]
struct Isle {
    strands: Vec<(usize, Box<Strand>)>,
    /// Corps libres, puis ce qu'ils valent au début du sous-pas.
    handles: Vec<rp::RigidBodyHandle>,
    bodies: Vec<Carried>,
    solids: Vec<Solid>,
    web: Web,
    steps: u32,
    work: u64,
    /// Un tas de cordes n'a pas trouvé son équilibre pendant ce sous-pas.
    rough: bool,
}

/// Corps d'un îlot.
struct Carried {
    handle: rp::RigidBodyHandle,
    body: Body,
    /// Centre de masse dans le repère du corps.
    center: DVec3,
    /// Accélérations prises pour ses autres contacts.
    touched: [DVec3; 2],
    /// Impulsion et moment donnés par les cordes.
    given: [DVec3; 2],
    /// Un véhicule qui roule ne laisse pas dormir sa corde.
    gentle: bool,
    /// Accélération angulaire due au frottement des attaches.
    rubbed: DVec3,
}

/// Corde endormie : sa boîte, son rang, et si un corps ou un treuil peut la réveiller.
#[derive(Debug, Clone, Copy)]
struct Rest {
    low: DVec3,
    high: DVec3,
    strand: usize,
    tied: bool,
}

/// Toutes les cordes d'une partie.
#[derive(Default)]
#[expect(
    clippy::vec_box,
    reason = "un îlot emprunte ses cordes à chaque sous-pas : déplacer une adresse coûte moins"
)]
pub(crate) struct Live {
    pub strands: Vec<Box<Strand>>,
    /// Masse (kg) et demi-taille (m) des véhicules, qui se laissent tirer.
    pub carts: BTreeMap<Rank, (f64, f64, Entity)>,
    memory: BTreeMap<Rank, Memory>,
    round: u32,
    fresh_tick: bool,
    tick: f64,
    isles: Vec<Isle>,
    /// Cordes vides, à la place de celles qu'un îlot emprunte.
    blanks: Vec<Box<Strand>>,
    /// Cordes endormies, en petit : la seule chose lue quand tout dort.
    resting: Vec<Rest>,
    /// La liste des endormies est à refaire.
    pub stale: bool,
    /// Cordes qui se touchent ou vont se toucher pendant ce tick.
    pairs: Vec<(usize, usize)>,
    /// Points × passages du dernier tick.
    pub work: u64,
    pub steps: u32,
    /// Durée du calcul pendant le dernier tick : préparation, îlots, retour (ms).
    pub spent: [f32; 3],
}

impl Strand {
    pub fn new(entity: Entity, form: Form, law: Law, ends: [Anchor; 2]) -> Self {
        Self {
            entity,
            form,
            law,
            ends,
            owners: [None; 2],
            turned: false,
            grain: Grain {
                longest: 1.0,
                shortest: 1.0,
            },
            finest: 1.0,
            winch: 0.0,
            winch_limits: [0.0, f64::MAX],
            unbreakable: false,
            asleep: false,
            still: 0.0,
            heap: (DVec3::ZERO, 0.0, 0.0),
            soft: 1.0,
            torn: 0.0,
            wind: [DVec3::ZERO; 5],
            calm: true,
            low: DVec3::ZERO,
            high: DVec3::ZERO,
            pulls: [0.0; 2],
            peak: 0.0,
            broke: false,
            near: Vec::new(),
            knots: Vec::new(),
            last_h: 0.0,
        }
    }

    /// Longueur sans effort (m).
    pub fn rest(&self) -> f64 {
        match &self.form {
            Form::Chain(c) => c.rest(),
            Form::Reeve(r, _) => r.rest,
        }
    }

    pub fn tension(&self) -> f64 {
        match &self.form {
            Form::Chain(c) => c.tension(),
            Form::Reeve(r, _) => r.most(),
        }
    }

    /// Change la longueur sans effort d'un coup (réglage à la main).
    pub fn stretch_to(&mut self, length: f64) {
        let ratio = length.max(0.02) / self.rest().max(1e-6);
        match &mut self.form {
            Form::Chain(c) => {
                c.segments.iter_mut().for_each(|s| s.rest *= ratio);
                c.renew();
            }
            Form::Reeve(r, _) => r.rest *= ratio,
        }
    }

    pub fn wake(&mut self) {
        self.asleep = false;
        self.still = 0.0;
        (self.heap.1, self.heap.2) = (0.0, 0.0);
    }

    /// Une corde en tas dont le milieu ne bouge plus est posée, même si le calcul agite encore ses
    /// brins : trop de contacts pour qu'il leur trouve une place à tous. Rend `true` si c'est fait.
    fn heaps_up(&mut self, h: f64, rough: bool) -> bool {
        let Form::Chain(chain) = &self.form else {
            return false;
        };
        let middle = chain.nodes.iter().map(|n| n.at).sum::<DVec3>() / chain.nodes.len() as f64;
        let (spot, rested, strained) = &mut self.heap;
        if middle.distance(*spot) > HEAPED || self.winch != 0.0 {
            self.heap = (middle, 0.0, 0.0);
            return false;
        }
        *rested += h;
        *strained += if rough { h } else { 0.0 };
        *rested > SETTLING && *strained > 0.2 * *rested
    }

    /// Arrête tous ses points.
    fn halt(&mut self) {
        if let Form::Chain(chain) = &mut self.form {
            for node in &mut chain.nodes {
                (node.velocity, node.fresh) = (DVec3::ZERO, true);
            }
        }
    }

    pub fn bounds(&mut self) {
        let mut low = DVec3::splat(f64::MAX);
        let mut high = DVec3::splat(f64::MIN);
        let mut add = |p: DVec3| (low, high) = (low.min(p), high.max(p));
        match &self.form {
            Form::Chain(c) => c.nodes.iter().for_each(|n| add(n.at)),
            Form::Reeve(r, _) => r.points.iter().for_each(|p| add(*p)),
        }
        let radius = self.law.radius;
        (self.low, self.high) = (low - radius, high + radius);
    }

    /// Longueur déroulée par le treuil en `h` secondes, dans ses limites (m).
    fn feed(&self, h: f64) -> f64 {
        if self.winch == 0.0 {
            return 0.0;
        }
        let rest = self.rest();
        let goal = rest + self.winch * h;
        let [low, high] = self.winch_limits;
        let goal = if self.winch < 0.0 {
            goal.max(low.min(rest))
        } else {
            goal.min(high.max(rest))
        };
        goal - rest
    }

    fn quickest(&self) -> f64 {
        match &self.form {
            Form::Chain(c) => c
                .nodes
                .iter()
                .fold(0.0, |m: f64, n| m.max(n.velocity.length())),
            Form::Reeve(..) => 0.0,
        }
    }

    /// Vitesse moyenne (quadratique) de ses points.
    fn stir(&self) -> f64 {
        match &self.form {
            Form::Chain(c) => {
                let sum: f64 = c.nodes.iter().map(|n| n.velocity.length_squared()).sum();
                (sum / c.nodes.len() as f64).sqrt()
            }
            Form::Reeve(..) => 0.0,
        }
    }

    /// Coupures du sous-pas de `h` secondes pour garder la fréquence de la corde.
    fn cuts(&self, h: f64) -> f64 {
        let (rest, tension) = (self.rest().max(0.01), self.tension());
        let swing = std::f64::consts::PI / rest * (tension / self.law.mass.max(1e-6)).sqrt();
        (swing * h / SWING)
            .ceil()
            .clamp(1.0, FINE)
            .min(self.finest.max(1.0))
    }

    fn blow(&mut self) {
        let Form::Chain(chain) = &mut self.form else {
            return;
        };
        let last = (chain.nodes.len() - 1).max(1) as f64;
        let width = 2.0 * self.law.radius;
        // Ce que ses fils perdent en pliant : part de l'écart au mouvement de ses deux bouts.
        let sway = (9.81 / chain.rest().max(0.1)).sqrt();
        let fade = self.law.loss.max(0.1) * sway;
        let ends = [0, chain.nodes.len() - 1].map(|i| chain.nodes[i].velocity);
        let ends = match self.ends {
            // Rien ne la tient : son mouvement d'ensemble ne la fait pas plier.
            [Anchor::Free, Anchor::Free] => [chain.drift(); 2],
            [Anchor::Free, _] => [ends[1]; 2],
            [_, Anchor::Free] => [ends[0]; 2],
            _ => ends,
        };
        for i in 0..chain.nodes.len() {
            let before = i.checked_sub(1).unwrap_or(i);
            let after = (i + 1).min(chain.nodes.len() - 1);
            let along = chain.nodes[after].at - chain.nodes[before].at;
            let length = 0.5 * along.length();
            let along = along.normalize_or_zero();
            let t = 4.0 * i as f64 / last;
            let k = (t as usize).min(3);
            let wind = self.wind[k].lerp(self.wind[k + 1], t - k as f64);
            let node = &mut chain.nodes[i];
            let gust = wind - node.velocity;
            let gust = gust - along * along.dot(gust);
            // Traînée linéarisée, bornée par ce qui arrêterait le point.
            let load = gust * (0.5 * AIR * DRAG * width * length * gust.length());
            node.load = load.clamp_length_max(node.mass * gust.length() * 120.0);
            let gap = ends[0].lerp(ends[1], i as f64 / last) - node.velocity;
            let fade = fade + DRY / (gap.length() + DRY);
            node.load += gap * (node.mass * fade);
        }
    }
}

fn handle_key(handle: rp::ColliderHandle, part: usize) -> u64 {
    let (index, generation) = handle.into_raw_parts();
    (u64::from(index) << 32) ^ (u64::from(generation) << 12) ^ part as u64
}

/// Vitesse d'un corps que le moteur physique déplace lui-même.
fn driven(body: &rp::RigidBody, h: f64) -> [DVec3; 2] {
    if !body.is_kinematic() {
        return [DVec3::ZERO; 2];
    }
    let (now, next) = (body.position(), body.next_position());
    let moved = turn(next.rotation) * turn(now.rotation).inverse();
    let moved = if moved.w < 0.0 { -moved } else { moved };
    let spin = moved.to_scaled_axis() / h;
    // Vitesse du centre de masse, autour duquel tourne le reste.
    let arm = d(body.center_of_mass()) - d(now.translation);
    let go = (d(next.translation) - d(now.translation)) / h;
    [go + spin.cross(arm), spin]
}

pub(crate) fn solids_of(
    world: &rp::PhysicsWorld,
    handle: rp::ColliderHandle,
    h: f64,
    out: &mut Vec<Solid>,
) {
    let Some(collider) = world.colliders.get(handle).filter(|c| !c.is_sensor()) else {
        return;
    };
    let body = collider.parent().and_then(|b| world.bodies.get(b));
    let [velocity, spin] = body.map_or([DVec3::ZERO; 2], |b| driven(b, h));
    let pivot = body.map_or(DVec3::ZERO, |b| d(b.center_of_mass()));
    let mut add = |part: usize, at: rp::Pose, shape: rp::SharedShape| {
        let bounds = shape.compute_aabb(&at);
        out.push(Solid {
            key: handle_key(handle, part),
            owner: collider.user_data as u64,
            shape,
            at,
            pivot,
            velocity,
            spin,
            body: None,
            local: (DVec3::ZERO, DQuat::IDENTITY),
            friction: collider.friction(),
            low: d(bounds.mins),
            high: d(bounds.maxs),
        });
    };
    match collider.shape().as_compound() {
        Some(compound) => {
            for (i, (local, shape)) in compound.shapes().iter().enumerate() {
                add(i, *collider.position() * *local, shape.clone());
            }
        }
        None => add(0, *collider.position(), collider.shared_shape().clone()),
    }
}

fn inertia_of(body: &rp::RigidBody) -> DMat3 {
    let local = &body.mass_properties().local_mprops;
    let frame = DMat3::from_quat(turn(local.principal_inertia_local_frame));
    let i = d(local.principal_inertia());
    frame * DMat3::from_diagonal(i) * frame.transpose()
}

impl Live {
    /// Le tick commence : relève les solides proches et réveille ce qui doit l'être.
    pub fn begin_tick(&mut self, dt: f64) {
        self.fresh_tick = true;
        self.tick = dt;
        self.work = 0;
        self.steps = 0;
        self.spent = [0.0; 3];
    }

    pub fn is_busy(&self) -> bool {
        self.stale || self.resting.len() < self.strands.len() || !self.memory.is_empty()
    }

    /// Refait la liste des endormies si une corde s'est endormie, réveillée ou a changé.
    fn list_resting(&mut self) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        self.resting.clear();
        for (strand, s) in self.strands.iter().enumerate().filter(|(_, s)| s.asleep) {
            let tied = |a: &Anchor| match a {
                Anchor::Body(..) => true,
                Anchor::World(_, v) => *v != DVec3::ZERO,
                Anchor::Free => false,
            };
            let wheels = match &s.form {
                Form::Reeve(_, w) => w.iter().any(|w| tied(&w.anchor)),
                Form::Chain(_) => false,
            };
            self.resting.push(Rest {
                low: s.low,
                high: s.high,
                strand,
                tied: wheels || s.winch != 0.0 || s.ends.iter().any(tied),
            });
        }
    }

    /// Impulsions à rendre aux véhicules à la fin du tick.
    pub fn take_owed(&mut self) -> Vec<(Entity, DVec3, DVec3)> {
        let mut out = Vec::new();
        for (handle, m) in &mut self.memory {
            if let Some(offset) = &mut m.offset {
                *offset = [DVec3::ZERO; 2];
                if m.owed.0 != DVec3::ZERO
                    && let Some((_, _, entity)) = self.carts.get(handle)
                {
                    out.push((*entity, m.owed.0, m.owed.1));
                }
                m.owed = (DVec3::ZERO, DVec3::ZERO);
            }
        }
        out
    }

    /// Fin du tick : les corps portent leur vraie vitesse, contacts compris.
    pub fn settle(&mut self, world: &mut rp::PhysicsWorld) -> Vec<(Entity, DVec3, DVec3)> {
        let mut out = Vec::new();
        for (key, m) in &mut self.memory {
            let handle = rp::RigidBodyHandle::from_raw_parts(key.0, key.1);
            if m.offset.is_none()
                && let Some(rb) = world.bodies.get_mut(handle).filter(|b| !b.is_sleeping())
            {
                let v = m.goal[0] + d(rb.linvel()) - m.expected[0];
                let w = m.goal[1] + d(rb.angvel()) - m.expected[1];
                rb.set_linvel(r(v), false);
                rb.set_angvel(r(w), false);
                m.expected = m.goal;
                out.push((Entity::from_bits(rb.user_data as u64), v, w));
            }
        }
        out
    }

    fn rouse(&mut self, world: &rp::PhysicsWorld) {
        let awake = |a: &Anchor| match a {
            Anchor::Body(b, _) => world.bodies.get(*b).is_none_or(|b| {
                !b.is_sleeping() && (b.is_dynamic() || (b.is_kinematic() && b.is_moving()))
            }),
            Anchor::World(_, v) => *v != DVec3::ZERO,
            Anchor::Free => false,
        };
        self.list_resting();
        let strands = &mut self.strands;
        let mut woken = false;
        for rest in self.resting.iter().filter(|r| r.tied) {
            let s = &mut strands[rest.strand];
            let wheels = match &s.form {
                Form::Reeve(_, w) => w.iter().any(|w| awake(&w.anchor)),
                Form::Chain(_) => false,
            };
            if s.winch != 0.0 || wheels || s.ends.iter().any(&awake) {
                s.wake();
                woken = true;
            }
        }
        if !self.resting.is_empty() {
            for handle in world.islands.active_bodies() {
                let Some(body) = world.bodies.get(handle).filter(|b| b.is_moving()) else {
                    continue;
                };
                for c in body.colliders() {
                    let Some(collider) = world.colliders.get(*c).filter(|c| !c.is_sensor()) else {
                        continue;
                    };
                    let reach = d(body.linvel()).length() * self.tick + 0.02;
                    let bounds = collider.compute_aabb();
                    let (low, high) = (d(bounds.mins) - reach, d(bounds.maxs) + reach);
                    for r in &self.resting {
                        if r.low.cmple(high).all() && r.high.cmpge(low).all() {
                            strands[r.strand].wake();
                            woken = true;
                        }
                    }
                }
            }
        }
        self.stale |= woken;
        self.list_resting();
    }

    fn look_around(&mut self, world: &rp::PhysicsWorld) {
        if self.resting.len() == self.strands.len() {
            return;
        }
        let dt = self.tick;
        for s in self.strands.iter_mut().filter(|s| !s.asleep) {
            s.near.clear();
            s.bounds();
            if matches!(s.form, Form::Reeve(..)) || !s.low.is_finite() {
                continue;
            }
            let reach = s.quickest() * dt * 1.5 + 0.1;
            let region = rp::Aabb::new(r(s.low - reach), r(s.high + reach));
            let filter = rp::QueryFilter::default().exclude_sensors();
            s.near.extend(
                world
                    .query_pipeline_with_filter(filter)
                    .intersect_aabb_conservative(region)
                    .map(|(handle, _)| handle),
            );
            s.near.sort_by_key(|h| h.into_raw_parts());
        }
        self.meet();
    }

    /// Cordes assez proches pour se toucher pendant le tick. Une corde endormie qu'une autre
    /// approche se réveille.
    fn meet(&mut self) {
        self.pairs.clear();
        if self.resting.len() == self.strands.len() {
            return;
        }
        let mut order: Vec<usize> = (0..self.strands.len())
            .filter(|i| matches!(self.strands[*i].form, Form::Chain(_)))
            .filter(|i| self.strands[*i].low.is_finite())
            .collect();
        if order.len() < 2 {
            return;
        }
        order.sort_by(|a, b| self.strands[*a].low.x.total_cmp(&self.strands[*b].low.x));
        for (k, i) in order.iter().enumerate() {
            for j in &order[k + 1..] {
                let (a, b) = (&self.strands[*i], &self.strands[*j]);
                let stride = |s: &Strand| {
                    if s.asleep {
                        0.0
                    } else {
                        s.quickest() * self.tick * 1.5
                    }
                };
                let gap = stride(a) + stride(b) + 0.01;
                if b.low.x > a.high.x + 1.0 {
                    break;
                }
                if (a.asleep && b.asleep)
                    || a.low.cmpgt(b.high + gap).any()
                    || b.low.cmpgt(a.high + gap).any()
                {
                    continue;
                }
                if let (Form::Chain(p), Form::Chain(q)) = (&a.form, &b.form)
                    && near(p, q, gap + a.law.radius + b.law.radius)
                {
                    self.pairs.push((*i.min(j), *i.max(j)));
                }
            }
        }
        for (i, j) in &self.pairs {
            for k in [*i, *j] {
                if self.strands[k].asleep {
                    self.stale = true;
                    self.strands[k].wake();
                }
            }
        }
        self.pairs.sort_unstable();
    }

    /// Regroupe les cordes éveillées et leurs corps en îlots.
    fn gather(&mut self, world: &rp::PhysicsWorld, h: f64) -> (Vec<Isle>, usize) {
        let active: Vec<usize> = (0..self.strands.len())
            .filter(|i| !self.strands[*i].asleep)
            .collect();
        let strands = &self.strands;
        let carts = &self.carts;
        let free = |b: rp::RigidBodyHandle| {
            carts.contains_key(&rank(b))
                || world
                    .bodies
                    .get(b)
                    .is_some_and(|b| b.is_dynamic() && b.is_enabled() && b.mass() > 0.0)
        };
        // Solides et corps libres de chaque corde.
        type Seen = (Vec<Solid>, Vec<rp::RigidBodyHandle>);
        let seen: Vec<Seen> = par_map(&active, 8, |_, i| {
            let s = &strands[*i];
            let (mut solids, mut bodies) = (Vec::new(), Vec::new());
            let mut hold = |a: &Anchor| {
                if let Anchor::Body(b, _) = a
                    && free(*b)
                {
                    bodies.push(*b);
                }
            };
            s.ends.iter().for_each(&mut hold);
            match &s.form {
                Form::Reeve(_, wheels) => wheels.iter().for_each(|w| hold(&w.anchor)),
                Form::Chain(chain) => {
                    for handle in &s.near {
                        let from = solids.len();
                        solids_of(world, *handle, h, &mut solids);
                        let parent = world.colliders.get(*handle).and_then(|c| c.parent());
                        let speed = parent
                            .and_then(|b| world.bodies.get(b))
                            .map_or(DVec3::ZERO, |b| d(b.linvel()));
                        let mut kept = from;
                        for k in from..solids.len() {
                            if chain.meets(&solids[k], speed, h) {
                                solids.swap(kept, k);
                                kept += 1;
                            }
                        }
                        solids.truncate(kept);
                        if kept > from
                            && let Some(b) = parent.filter(|b| free(*b))
                        {
                            bodies.push(b);
                        }
                    }
                }
            }
            bodies.sort_unstable_by_key(|b| rank(*b));
            bodies.dedup();
            (solids, bodies)
        });
        // Union des cordes qui partagent un corps.
        let mut root: Vec<usize> = (0..active.len()).collect();
        fn find(root: &mut [usize], mut i: usize) -> usize {
            while root[i] != i {
                root[i] = root[root[i]];
                i = root[i];
            }
            i
        }
        let mut owner: BTreeMap<Rank, usize> = BTreeMap::new();
        for (k, (_, bodies)) in seen.iter().enumerate() {
            for b in bodies {
                let first = *owner.entry(rank(*b)).or_insert(k);
                let (a, b) = (find(&mut root, first), find(&mut root, k));
                let (low, high) = (a.min(b), a.max(b));
                root[high] = low;
            }
        }
        for (i, j) in &self.pairs {
            if let (Ok(a), Ok(b)) = (active.binary_search(i), active.binary_search(j)) {
                let (a, b) = (find(&mut root, a), find(&mut root, b));
                root[a.max(b)] = a.min(b);
            }
        }
        let mut place = vec![usize::MAX; active.len()];
        let (mut isles, mut count) = (std::mem::take(&mut self.isles), 0);
        for (k, (solids, bodies)) in seen.into_iter().enumerate() {
            let first = find(&mut root, k);
            if place[first] == usize::MAX {
                place[first] = count;
                if count == isles.len() {
                    isles.push(Isle::default());
                }
                isles[count].web.gravity = d(world.gravity);
                count += 1;
            }
            let isle = &mut isles[place[first]];
            let i = active[k];
            let mut strand = self.blanks.pop().unwrap_or_else(|| {
                let (entity, law) = (self.strands[i].entity, self.strands[i].law);
                Box::new(Strand::new(entity, Form::default(), law, [Anchor::Free; 2]))
            });
            std::mem::swap(&mut self.strands[i], &mut strand);
            isle.strands.push((i, strand));
            for b in bodies {
                if !isle.handles.contains(&b) {
                    isle.handles.push(b);
                }
            }
            for s in solids {
                if !isle.solids.iter().any(|x| x.key == s.key) {
                    isle.solids.push(s);
                }
            }
        }
        (isles, count)
    }

    /// Relève les corps d'un îlot, et les solides qu'ils portent.
    fn board(&self, world: &rp::PhysicsWorld, isle: &mut Isle, h: f64) {
        let bodies = isle.handles.iter();
        isle.bodies
            .extend(bodies.filter_map(|b| self.enter(world, *b, h)));
        isle.solids.sort_by_key(|s| s.key);
        for solid in &mut isle.solids {
            if let Some(b) = isle.bodies.iter().position(|x| {
                world
                    .bodies
                    .get(x.handle)
                    .is_some_and(|b| b.user_data as u64 == solid.owner)
            }) {
                let body = &isle.bodies[b].body;
                solid.body = Some(b as u32);
                let back = body.turn.inverse();
                solid.local = (
                    back * (d(solid.at.translation) - body.at),
                    (back * turn(solid.at.rotation)).normalize(),
                );
            }
        }
    }

    /// Corps tel que l'îlot le voit au début du sous-pas, et l'accélération prise pour ses contacts.
    fn enter(
        &self,
        world: &rp::PhysicsWorld,
        handle: rp::RigidBodyHandle,
        h: f64,
    ) -> Option<Carried> {
        let rb = world.bodies.get(handle)?;
        let old = self.memory.get(&rank(handle)).copied();
        let carried = |body: Body, touched: [DVec3; 2], gentle: bool| Carried {
            handle,
            body,
            center: d(rb.local_center_of_mass()),
            touched,
            given: [DVec3::ZERO; 2],
            gentle,
            rubbed: DVec3::ZERO,
        };
        if let Some((mass, half, _)) = self.carts.get(&rank(handle)) {
            // Véhicule : il suit son trajet, et la corde l'en écarte.
            let [go, spin] = driven(rb, h);
            let [moved, gained] = old.and_then(|m| m.offset).unwrap_or_default();
            let mut body = Body::new(
                d(rb.center_of_mass()) + moved,
                turn(rb.position().rotation),
                *mass,
                DMat3::from_diagonal(DVec3::splat(0.4 * mass * half * half)),
            );
            (body.velocity, body.spin) = (go + gained, spin);
            return Some(carried(body, [DVec3::ZERO; 2], go.length() < STILL));
        }
        let inverse = d(rb.mass_properties().local_mprops.inv_principal_inertia);
        let mass = rb.mass();
        let mut body = Body::new(
            d(rb.center_of_mass()),
            turn(rb.position().rotation),
            mass,
            inertia_of(rb),
        );
        let push = d(rb.user_force()) / mass + d(world.gravity) * rb.gravity_scale();
        let twist = if inverse.min_element() > 0.0 {
            let axes = DMat3::from_quat(body.turn);
            (axes * body.inertia * axes.transpose()).inverse() * d(rb.user_torque())
        } else {
            DVec3::ZERO
        };
        let now = [d(rb.linvel()), d(rb.angvel())];
        let mut touched = [DVec3::ZERO; 2];
        let mut speeds = now;
        if let Some(m) = &old {
            body.recall(&m.body);
            for k in 0..2 {
                // Un choc ne change pas davantage la vitesse d'un corps en un sous-pas.
                let felt = (now[k] - m.expected[k]).clamp_length_max(SWIFTEST);
                speeds[k] = m.goal[k] + felt;
                touched[k] = felt / h;
            }
            if touched[0].length() * h > SHOCK {
                body.shaken();
            }
        }
        (body.velocity, body.spin) = (speeds[0], speeds[1]);
        body.pull = [push + touched[0], twist + touched[1]];
        Some(carried(body, touched, true))
    }

    /// Avance toutes les cordes éveillées d'un sous-pas.
    fn advance(&mut self, world: &mut rp::PhysicsWorld, h: f64) {
        let mut clock = web_time::Instant::now();
        let mut lap = || std::mem::replace(&mut clock, web_time::Instant::now()).elapsed();
        if std::mem::take(&mut self.fresh_tick) {
            self.rouse(world);
            self.look_around(world);
        }
        self.list_resting();
        if !self.is_busy() {
            return;
        }
        self.round += 1;
        let view = &*world;
        let place = |a: &Anchor| hold_place(view, a, h);
        let awake = self.strands.len() - self.resting.len();
        let threads = (awake / PER_THREAD).next_power_of_two();
        let threads = threads.min(se_core::worker_threads());
        // Trop court pour réveiller d'autres fils.
        let (mut isles, count) = self.gather(view, h);
        let ready = lap();
        let live = &*self;
        se_physics::share(threads, &mut isles[..count], 2, |isle| {
            live.board(view, isle, h);
            isle.advance(h, &place);
        });
        let solved = lap();
        for isle in &mut isles[..count] {
            self.steps += isle.steps;
            self.work += isle.work;
            let quiet = isle.is_quiet();
            let held = isle.bodies.iter().all(|b| b.body.velocity.length() < 0.1);
            let rough = isle.rough;
            let heaps = isle.strands.iter_mut().map(|(_, s)| s.heaps_up(h, rough));
            // Toutes les cordes de l'îlot, sans s'arrêter à la première qui bouge.
            let heap = heaps.fold(held, |all, one| all & one);
            for (_, strand) in &mut isle.strands {
                strand.still = match (quiet, heap) {
                    (_, true) => 2.0 * DOZE,
                    (true, _) => strand.still + h,
                    _ => 0.0,
                };
                if heap {
                    strand.halt();
                }
            }
            let doze = isle.strands.iter().all(|(_, s)| s.still > DOZE);
            for carried in &isle.bodies {
                self.leave(world, carried, h, doze);
            }
            for (i, mut strand) in isle.strands.drain(..) {
                strand.asleep = doze;
                self.stale |= doze;
                for end in &mut strand.ends {
                    if let Anchor::World(p, v) = end {
                        *p += *v * h;
                    }
                }
                std::mem::swap(&mut self.strands[i], &mut strand);
                self.blanks.push(strand);
            }
            isle.clear();
        }
        self.isles = isles;
        // Un corps qu'aucune corde ne tient plus garde l'élan qu'elle lui a donné.
        let round = self.round;
        let gone: Vec<_> = self
            .memory
            .iter()
            .filter(|(_, m)| m.used != round)
            .map(|(b, _)| *b)
            .collect();
        for key in gone {
            let handle = rp::RigidBodyHandle::from_raw_parts(key.0, key.1);
            if let Some(m) = self.memory.remove(&key)
                && m.offset.is_none()
                && let Some(rb) = world
                    .bodies
                    .get_mut(handle)
                    .filter(|b| b.is_dynamic() && !b.is_sleeping())
            {
                let v = m.goal[0] + d(rb.linvel()) - m.expected[0];
                let w = m.goal[1] + d(rb.angvel()) - m.expected[1];
                rb.set_linvel(r(v), true);
                rb.set_angvel(r(w), true);
            }
        }
        for (total, part) in self.spent.iter_mut().zip([ready, solved, lap()]) {
            *total += part.as_secs_f32() * 1000.0;
        }
    }

    /// Rend un corps au moteur physique.
    fn leave(&mut self, world: &mut rp::PhysicsWorld, carried: &Carried, h: f64, doze: bool) {
        let (handle, body, touched) = (carried.handle, &carried.body, carried.touched);
        let Some(rb) = world.bodies.get_mut(handle) else {
            return;
        };
        let mut memory = Memory {
            body: *body,
            expected: [DVec3::ZERO; 2],
            goal: [body.velocity, body.spin],
            offset: None,
            owed: (DVec3::ZERO, DVec3::ZERO),
            used: self.round,
        };
        if self.carts.contains_key(&rank(handle)) {
            let old = self.memory.get(&rank(handle));
            let [moved, gained] = old.and_then(|m| m.offset).unwrap_or_default();
            let owed = old.map_or((DVec3::ZERO, DVec3::ZERO), |m| m.owed);
            let impulse = carried.given[0];
            memory.offset = Some([
                moved + gained * h + impulse * (0.5 * h / body.mass),
                gained + impulse / body.mass,
            ]);
            // Point d'application : celui qui donne le même moment.
            let arm = impulse.cross(carried.given[1]) / impulse.length_squared().max(1e-9);
            // Le moment reçu est r × J ; J × (r × J) / J² est la part de r en travers de J.
            memory.owed = (owed.0 + impulse, body.at + arm);
            self.memory.insert(rank(handle), memory);
            return;
        }
        if doze {
            rb.set_linvel(rp::Vector::ZERO, false);
            rb.set_angvel(rp::Vector::ZERO, false);
            rb.sleep();
            self.memory.remove(&rank(handle));
            return;
        }
        let com = d(rb.center_of_mass());
        let now = turn(rb.position().rotation);
        let fall = [
            body.pull[0] - touched[0],
            body.pull[1] - touched[1] - carried.rubbed,
        ];
        let turned = body.turn * now.inverse();
        let turned = if turned.w < 0.0 { -turned } else { turned };
        let went = [body.at - com, turned.to_scaled_axis()];
        let mut start = [DVec3::ZERO; 2];
        for k in 0..2 {
            // Sans l'effet des contacts, que le moteur physique calcule lui-même.
            let own = went[k] - touched[k] * (0.5 * h * h);
            start[k] = own / h - fall[k] * (0.5 * h);
            memory.expected[k] = start[k] + fall[k] * h;
            memory.goal[k] -= touched[k] * h;
        }
        if start[0].is_finite() && start[1].is_finite() {
            rb.set_linvel(r(start[0]), true);
            rb.set_angvel(r(start[1]), true);
        }
        self.memory.insert(rank(handle), memory);
    }
}

/// Place et vitesse d'une attache qui n'est pas portée par un corps libre.
fn hold_place(world: &rp::PhysicsWorld, a: &Anchor, h: f64) -> Hold {
    match a {
        Anchor::Free => Hold::World(DVec3::ZERO, DVec3::ZERO),
        Anchor::World(p, v) => Hold::World(*p, *v),
        Anchor::Body(b, local) => {
            let Some(body) = world.bodies.get(*b) else {
                return Hold::World(DVec3::ZERO, DVec3::ZERO);
            };
            let pose = body.position();
            let p = d(pose.translation) + turn(pose.rotation) * *local;
            let [go, spin] = driven(body, h);
            Hold::World(p, go + spin.cross(p - d(body.center_of_mass())))
        }
    }
}

impl Isle {
    /// Vide l'îlot en gardant sa mémoire.
    fn clear(&mut self) {
        self.strands.clear();
        self.handles.clear();
        self.bodies.clear();
        self.solids.clear();
        self.web.clear();
        (self.steps, self.work, self.rough) = (0, 0, false);
    }

    /// Attache telle que l'îlot la calcule.
    fn hold(&self, a: &Anchor, place: &impl Fn(&Anchor) -> Hold) -> Hold {
        if let Anchor::Body(b, local) = a
            && let Some(i) = self.bodies.iter().position(|x| x.handle == *b)
        {
            return Hold::Body(i as u32, *local - self.bodies[i].center);
        }
        place(a)
    }

    /// Une attache serrée par la tension frotte : un objet pendu cesse de se balancer sur elle.
    fn rub(&mut self, h: f64) {
        for (_, s) in &self.strands {
            let Form::Chain(chain) = &s.form else {
                continue;
            };
            let last = chain.segments.len() - 1;
            for (end, seg) in [(0, 0), (1, last)] {
                let Anchor::Body(b, _) = s.ends[end] else {
                    continue;
                };
                let Some(x) = self.bodies.iter_mut().find(|x| x.handle == b) else {
                    continue;
                };
                let [a, b] = chain.segments[seg].ends.map(|i| &chain.nodes[i as usize]);
                let (way, flow) = (b.at - a.at, b.velocity - a.velocity);
                let turning = way.cross(flow) / way.length_squared().max(1e-9);
                let along = way.normalize_or_zero();
                let slip = x.body.spin - turning;
                let twist = s.law.friction * s.law.radius * s.pulls[end];
                let still = slip - along * (0.5 * along.dot(slip));
                let inertia = x.body.inertia.x_axis.x.max(x.body.inertia.y_axis.y);
                let inertia = inertia.max(x.body.inertia.z_axis.z).max(1e-9);
                let push = (twist / inertia).min(0.5 * still.length() / h);
                x.rubbed -= still.normalize_or_zero() * push;
            }
        }
        for x in &mut self.bodies {
            x.body.pull[1] += x.rubbed;
        }
    }

    fn advance(&mut self, h: f64, place: &impl Fn(&Anchor) -> Hold) {
        let mut web = std::mem::take(&mut self.web);
        web.spare = Some(BUDGET);
        self.rub(h);
        web.bodies.extend(self.bodies.iter().map(|b| b.body));
        let holds: Vec<[Option<Hold>; 2]> = self
            .strands
            .iter()
            .map(|(_, s)| {
                s.ends
                    .map(|e| (e != Anchor::Free).then(|| self.hold(&e, place)))
            })
            .collect();
        let sheaves: Vec<Vec<Hold>> = self
            .strands
            .iter()
            .map(|(_, s)| match &s.form {
                Form::Reeve(_, w) => w.iter().map(|w| self.hold(&w.anchor, place)).collect(),
                Form::Chain(_) => Vec::new(),
            })
            .collect();
        let mut cuts = 1.0_f64;
        for (_, s) in &mut self.strands {
            s.blow();
            cuts = cuts.max(s.cuts(h));
            if let Form::Chain(c) = &s.form
                && !self.solids.is_empty()
            {
                let haste = c.haste(&self.solids, &web.bodies, (h, 0.0));
                cuts = cuts.max((haste / STRIDE).ceil().min(QUICK));
            }
        }
        let lines = self.strands.iter().filter_map(|(_, s)| match &s.form {
            Form::Chain(c) => Some(c),
            Form::Reeve(..) => None,
        });
        cuts = cuts.max((4.0 * rush(lines, h)).ceil().min(CLOSE));
        let step = h / cuts;
        // Un pas d'une autre durée que le précédent ne peut pas s'appuyer sur lui.
        let changed = self
            .strands
            .iter()
            .any(|(_, s)| (s.last_h - step).abs() > 1e-9);
        if changed {
            web.bodies.iter_mut().for_each(Body::shaken);
        }
        let later = |hold: Hold, t: f64| match hold {
            Hold::World(p, v) => Hold::World(p + v * t, v),
            other => other,
        };
        // Chaînes et cordes vont dans le même ordre, sans les palans.
        let named: Vec<usize> = (0..self.strands.len())
            .filter(|i| matches!(self.strands[*i].1.form, Form::Chain(_)))
            .collect();
        for k in 0..cuts as usize {
            let passed = step * k as f64;
            web.chains.clear();
            web.reeves.clear();
            web.pins.clear();
            for (i, (_, s)) in self.strands.iter_mut().enumerate() {
                let feed = s.feed(step);
                let ends = holds[i].map(|e| e.map(|e| later(e, passed)));
                match &mut s.form {
                    Form::Chain(kept) => {
                        let mut chain = std::mem::take(kept);
                        if changed && k == 0 {
                            chain.nodes.iter_mut().for_each(|n| n.fresh = true);
                        }
                        if feed != 0.0 {
                            chain.feed(feed, s.grain);
                        }
                        if let [Some(a), Some(b)] = ends
                            && let places = [a, b].map(|e| web.place(e))
                            && chain.is_torn(places)
                        {
                            if s.unbreakable {
                                // Elle ramène son objet sans le lancer comme une fronde.
                                let held = [a, b].map(|e| match e {
                                    Hold::Body(b, _) => web.bodies[b as usize].mass,
                                    _ => 0.0,
                                });
                                let pull = HAULED * 9.81 * held[0].max(held[1]);
                                s.soft = (pull / s.law.most).clamp(1e-6, 1.0);
                            } else {
                                chain.tear(places);
                                s.broke = true;
                            }
                        }
                        // Molle d'un bout à l'autre, une corde étirée par endroits ne l'est que par le
                        // calcul, en boule sous un objet : elle se détend au lieu de casser.
                        let loose = match ends {
                            [Some(a), Some(b)] => {
                                web.place(a).distance(web.place(b)) < 0.9 * chain.rest()
                            }
                            _ => true,
                        };
                        if loose && chain.is_stretched() {
                            s.soft = s.soft.min(LIMP);
                        } else if !s.unbreakable && chain.tear_stretched() {
                            s.broke = true;
                        }
                        chain.soften(s.soft);
                        for (end, hold) in ends.iter().enumerate() {
                            if let Some(hold) = hold {
                                chain.follow_jump(end, web.place(*hold));
                            }
                        }
                        chain.refine(s.grain);
                        chain.watch(&self.solids, &web.bodies, (step, passed), s.owners);
                        let (c, last) = (web.chains.len() as u32, chain.nodes.len() as u32 - 1);
                        for (n, hold) in [0, last].into_iter().zip(ends) {
                            if let Some(hold) = hold {
                                web.pins.push(Pin {
                                    ends: [Hold::Node(c, n), hold],
                                    firmness: PINNED,
                                    force: DVec3::ZERO,
                                });
                            }
                        }
                        web.chains.push(chain);
                    }
                    Form::Reeve(kept, _) => {
                        let blank = Reeve::new(kept.ends, Vec::new(), kept.law, 1.0);
                        let mut reeve = std::mem::replace(kept, blank);
                        if feed != 0.0 {
                            reeve.feed(feed);
                        }
                        for (end, hold) in reeve.ends.iter_mut().zip(ends) {
                            *end = hold.unwrap_or(*end);
                        }
                        for (wheel, hold) in reeve.wheels.iter_mut().zip(&sheaves[i]) {
                            wheel.hold = later(*hold, passed);
                        }
                        web.reeves.push(reeve);
                    }
                }
            }
            web.bodies
                .iter_mut()
                .for_each(|b| b.felt = [DVec3::ZERO; 2]);
            let mut old = Vec::new();
            for (c, i) in named.iter().enumerate() {
                for (other, knot) in std::mem::take(&mut self.strands[*i].1.knots) {
                    let found = named
                        .iter()
                        .position(|j| self.strands[*j].1.entity == other);
                    if let Some(o) = found {
                        old.push(Knot {
                            chains: [c as u32, o as u32],
                            ..knot
                        });
                    }
                }
            }
            web.find_crossings(step, &old);
            // Des points ont pu s'ajouter : le second bout a changé de rang.
            for pin in &mut web.pins {
                if let Hold::Node(c, n) = &mut pin.ends[0]
                    && *n > 0
                {
                    *n = web.chains[*c as usize].nodes.len() as u32 - 1;
                }
            }
            let effort = web.step(step, &self.solids, passed);
            self.work += u64::from(effort.work);
            self.rough |= effort.rough > 0 && web.crossings.len() > TANGLED;
            // Un pas resté loin de l'équilibre ne dit pas la vraie tension : il ne casse rien.
            let sure = effort.rough == 0;
            for (b, body) in self.bodies.iter_mut().zip(&web.bodies) {
                b.given[0] += body.felt[0] * step;
                b.given[1] += body.felt[1] * step;
            }
            for knot in web.knots() {
                let [a, b] = knot.chains.map(|c| named[c as usize]);
                let other = self.strands[b].1.entity;
                self.strands[a].1.knots.push((other, knot));
            }
            web.crossings.clear();
            let mut pins = web.pins.iter();
            let (mut chains, mut reeves) = (web.chains.drain(..), web.reeves.drain(..));
            for (i, (_, s)) in self.strands.iter_mut().enumerate() {
                let mut broke = false;
                match &mut s.form {
                    Form::Chain(kept) => {
                        if let Some(chain) = chains.next() {
                            *kept = chain;
                        }
                        kept.soften(1.0 / std::mem::replace(&mut s.soft, 1.0));
                        for (pull, hold) in s.pulls.iter_mut().zip(&holds[i]) {
                            *pull = match hold {
                                Some(_) => pins.next().map_or(0.0, |p| p.force.length()),
                                None => 0.0,
                            };
                        }
                        if sure && !s.unbreakable {
                            s.peak = s.peak.max(kept.tension());
                            broke = kept.wear().is_some();
                        }
                    }
                    Form::Reeve(kept, _) => {
                        if let Some(reeve) = reeves.next() {
                            *kept = reeve;
                        }
                        s.pulls = [
                            kept.tension.first().copied().unwrap_or(0.0),
                            kept.tension.last().copied().unwrap_or(0.0),
                        ];
                        if sure && !s.unbreakable {
                            broke = kept.wear();
                        }
                        let over = kept.is_overstretched() && !s.unbreakable;
                        s.torn = if over { s.torn + step } else { 0.0 };
                        if s.torn > TEARING {
                            kept.snap();
                            broke = true;
                        }
                        if broke {
                            // Cassée, elle retombe comme une corde ordinaire.
                            s.form = Form::Chain(kept.fall());
                        }
                    }
                }
                s.peak = s.peak.max(s.tension());
                s.broke |= broke;
            }
            drop((chains, reeves));
            self.steps += 1;
            if self
                .strands
                .iter()
                .any(|(_, s)| s.broke && matches!(s.form, Form::Chain(_)))
                && sheaves.iter().any(|s| !s.is_empty())
            {
                // La forme a changé : la suite attend le prochain sous-pas.
                if k + 1 < cuts as usize {
                    break;
                }
            }
        }
        for (_, s) in &mut self.strands {
            s.last_h = step;
        }
        for (b, body) in self.bodies.iter_mut().zip(&web.bodies) {
            b.body = *body;
        }
        self.web = web;
    }

    fn is_quiet(&self) -> bool {
        self.bodies.iter().all(|b| {
            b.body.velocity.length() < STILL && b.body.spin.length() < 2.0 * STILL && b.gentle
        }) && self
            .strands
            .iter()
            .all(|(_, s)| s.winch == 0.0 && s.calm && s.stir() < STILL)
    }
}

/// Conduit les cordes à chaque sous-pas du monde physique commun.
pub(crate) struct Tug(pub std::sync::Arc<std::sync::Mutex<Live>>);

impl PhysicsDriver for Tug {
    fn rate(&self) -> f32 {
        let busy = self.0.lock().is_ok_and(|live| live.is_busy());
        if busy { 60.0 } else { 0.0 }
    }

    fn before_substep(&mut self, world: &mut rp::PhysicsWorld, h: f32) {
        if let Ok(mut live) = self.0.lock() {
            live.advance(world, f64::from(h));
        }
    }
}
