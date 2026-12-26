//! Articulations : résolues ensemble, exactement, quel que soit le rapport des masses.
//!
//! Les corps articulés d'un groupe forment un seul système linéaire creux, factorisé à chaque
//! sous-pas. Les efforts d'un sous-pas gardent la direction qu'ils ont au départ et amènent les
//! corps là où les articulations sont fermées à l'arrivée (méthode RATTLE, Andersen 1983) : une
//! chaîne ne perd ni énergie ni moment cinétique avec le temps, sans itérations de plus.

use crate::body::{Ballast, BodyInput, Motion, drift, inertia, row, vec};
use crate::sparse::{Sparse, Vec6, add_outer, dot};
use glam::{DMat3, DQuat, DVec3};

/// Moteur d'un axe : ressort amorti vers une position ou une vitesse, d'effort borné.
#[derive(Debug, Clone, Copy, Default)]
pub struct Motor {
    /// Part de l'écart de position rendue par seconde.
    pub push: f64,
    /// Souplesse, en part de la masse déplacée.
    pub give: f64,
    /// Souplesse, en vitesse par unité d'impulsion.
    pub compliance: f64,
    /// Position visée (m ou rad).
    pub target: f64,
    /// Vitesse visée (m/s ou rad/s).
    pub speed: f64,
    /// Plus grande impulsion d'un sous-pas.
    pub max_impulse: f64,
}

/// Ce qu'une articulation fait d'un axe.
#[derive(Debug, Clone, Copy, Default)]
pub struct Axis {
    /// Aucun mouvement.
    pub locked: bool,
    /// Butées.
    pub limits: Option<[f64; 2]>,
    /// Moteur.
    pub motor: Option<Motor>,
}

/// Une articulation entre deux corps.
#[derive(Debug, Clone, Copy, Default)]
pub struct JointInput {
    /// Les deux corps ; 0 : le monde.
    pub bodies: [u32; 2],
    /// Point d'attache, depuis le centre de masse, dans le repère de chaque corps.
    pub anchors: [DVec3; 2],
    /// Axes de l'articulation dans le repère de chaque corps.
    pub frames: [DQuat; 2],
    /// Les axes : trois glissements, trois rotations.
    pub axes: [Axis; 6],
    /// Le premier axe est la distance entre les deux points (corde, ressort).
    pub distance: bool,
    /// Part de l'écart rendue par seconde, pour les axes bloqués et les butées.
    pub push: f64,
    /// Souplesse des axes bloqués et des butées, en part de la masse déplacée.
    pub give: f64,
}

/// Impulsions du dernier sous-pas d'une articulation, par axe.
#[derive(Debug, Clone, Copy, Default)]
pub struct JointOutput {
    /// Axes bloqués.
    pub locks: [f64; 6],
    /// Butées.
    pub limits: [f64; 6],
    /// Moteurs.
    pub motors: [f64; 6],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Lock,
    Limit,
    Motor,
}

/// Une équation : la vitesse relative le long d'un axe, et l'impulsion qui la tient.
#[derive(Debug, Clone, Copy)]
struct Row {
    joint: u32,
    axis: u8,
    kind: Kind,
    /// Effort de l'axe sur chaque corps : force puis couple.
    push: [Vec6; 2],
    /// Suit la position jusqu'au bout du sous-pas ; sinon, vitesse visée et souplesse.
    exact: bool,
    /// Valeur de l'axe où l'articulation se ferme.
    goal: f64,
    bias: f64,
    /// Vitesse laissée par unité d'impulsion.
    slack: f64,
    impulse: f64,
    bounds: [f64; 2],
    active: bool,
}

/// Un corps dans le système.
#[derive(Debug, Clone, Copy)]
struct Part {
    body: u32,
    inv_mass: DVec3,
    inv_inertia: DMat3,
}

/// Étape d'un sous-pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Avant le déplacement : les articulations doivent être fermées à l'arrivée.
    Move,
    /// Après : aucune vitesse ne doit les ouvrir.
    Rest,
}

/// Les articulations d'un groupe.
#[derive(Debug, Default)]
pub(crate) struct Articulation {
    parts: Vec<Part>,
    /// Place de chaque corps du groupe dans le système.
    slots: Vec<u32>,
    rows: Vec<Row>,
    system: Sparse,
    factored: bool,
    right: Vec<Vec6>,
}

const NONE: u32 = u32::MAX;

/// Part de la masse déplacée laissée souple dans un axe rigide : assez pour que le système
/// reste bien posé en double précision, trop peu pour se mesurer.
const RIGID: f64 = 1e-9;

/// Corrections d'une étape : deux suffisent presque toujours, les butées qui s'ouvrent et les
/// moteurs à bout de force en demandent plus.
const ROUNDS: usize = 8;

/// Écart de vitesse (m/s) sous lequel une articulation est tenue pour résolue.
const CLOSED: f64 = 1e-6;

/// Durée et limites d'une étape.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Beat {
    pub h: f64,
    pub max_push: f64,
}

/// Position et rotation d'un corps.
#[derive(Debug, Clone, Copy)]
struct Place {
    center: DVec3,
    rotation: DQuat,
}

/// Les grandeurs d'une articulation pour une pose de ses deux corps.
struct Reading {
    /// Axes du premier corps dans le monde.
    basis: DMat3,
    /// Du premier point d'attache au second.
    between: DVec3,
    /// Rotation du second repère dans le premier, du côté court.
    turn: DQuat,
    /// Centre de masse de chaque corps vers le second point d'attache.
    arms: [DVec3; 2],
}

impl Reading {
    fn new(joint: &JointInput, places: [Place; 2]) -> Self {
        let [a, b] = places;
        let p1 = a.center + a.rotation * joint.anchors[0];
        let p2 = b.center + b.rotation * joint.anchors[1];
        let (q1, q2) = (a.rotation * joint.frames[0], b.rotation * joint.frames[1]);
        let turn = q1.inverse() * q2;
        Self {
            basis: DMat3::from_quat(q1),
            between: p2 - p1,
            turn: if turn.w < 0.0 { -turn } else { turn },
            // Le même point pour les deux corps : les couples se compensent exactement.
            arms: [p2 - a.center, p2 - b.center],
        }
    }

    /// Valeur d'un axe : mètres ou radians.
    fn value(&self, joint: &JointInput, axis: usize, kind: Kind) -> f64 {
        if axis < 3 {
            if joint.distance {
                return self.between.length();
            }
            return self.basis.col(axis).dot(self.between);
        }
        let x = [self.turn.x, self.turn.y, self.turn.z][axis - 3];
        match kind {
            Kind::Lock => 2.0 * x,
            Kind::Limit => 2.0 * x.atan2(self.turn.w),
            Kind::Motor => 2.0 * x.clamp(-1.0, 1.0).asin(),
        }
    }

    /// Effort d'un axe sur les deux corps.
    fn push(&self, joint: &JointInput, axis: usize, kind: Kind) -> [Vec6; 2] {
        if axis < 3 {
            let dir = if joint.distance {
                self.between.try_normalize().unwrap_or(DVec3::Y)
            } else {
                self.basis.col(axis)
            };
            let on = |arm: DVec3, sign: f64| {
                let t = arm.cross(dir);
                [dir.x, dir.y, dir.z, t.x, t.y, t.z].map(|v| v * sign)
            };
            return [on(self.arms[0], -1.0), on(self.arms[1], 1.0)];
        }
        let dir = if kind == Kind::Lock {
            // Dérivée exacte de l'écart, même quand l'axe libre a beaucoup tourné.
            let e = DVec3::AXES[axis - 3];
            let v = DVec3::new(self.turn.x, self.turn.y, self.turn.z);
            self.basis * (e * self.turn.w + v.cross(e))
        } else {
            self.basis.col(axis - 3)
        };
        let on = |s: f64| [0.0, 0.0, 0.0, dir.x * s, dir.y * s, dir.z * s];
        [on(-1.0), on(1.0)]
    }
}

/// Écart entre deux angles, du côté court.
fn angle_between(a: f64, b: f64) -> f64 {
    let turn = std::f64::consts::TAU;
    let d = (a - b) % turn;
    if d > std::f64::consts::PI {
        d - turn
    } else if d < -std::f64::consts::PI {
        d + turn
    } else {
        d
    }
}

impl Part {
    fn mobility(&self, j: &Vec6) -> Vec6 {
        let l = self.inv_mass * DVec3::new(j[0], j[1], j[2]);
        let a = self.inv_inertia * DVec3::new(j[3], j[4], j[5]);
        [l.x, l.y, l.z, a.x, a.y, a.z]
    }
}

fn place(bodies: &[BodyInput], id: u32, shift: DVec3, turn: DQuat) -> Place {
    let b = &bodies[id as usize];
    Place {
        center: b.center + shift,
        rotation: (turn * b.rotation).normalize(),
    }
}

fn double(m: &Motion) -> (DVec3, DQuat) {
    let q = m.turn.to_array().map(f64::from);
    (vec(m.shift).as_dvec3(), DQuat::from_array(q))
}

impl Articulation {
    /// Prépare le système d'un tick.
    pub fn prepare(&mut self, bodies: &[BodyInput], joints: &[JointInput]) {
        self.slots.clear();
        self.slots.resize(bodies.len(), NONE);
        self.parts.clear();
        for id in joints.iter().flat_map(|j| j.bodies) {
            let b = &bodies[id as usize];
            let slot = &mut self.slots[id as usize];
            if *slot == NONE && (b.inv_mass != glam::Vec3::ZERO || b.inv_inertia != [0.0; 6]) {
                *slot = self.parts.len() as u32;
                self.parts.push(Part {
                    body: id,
                    inv_mass: b.inv_mass.as_dvec3(),
                    inv_inertia: DMat3::ZERO,
                });
            }
        }
        let links: Vec<[u32; 2]> = joints
            .iter()
            .map(|j| j.bodies.map(|b| self.slots[b as usize]))
            .filter(|l| !l.contains(&NONE))
            .collect();
        self.system.shape(self.parts.len(), &links);
    }

    /// Pose les équations là où sont les corps.
    pub fn measure(
        &mut self,
        bodies: &[BodyInput],
        joints: &[JointInput],
        motions: &[Motion],
        beat: Beat,
        phase: Phase,
    ) {
        self.factored = false;
        for part in &mut self.parts {
            let id = part.body as usize;
            part.inv_inertia = inertia(&bodies[id], &motions[id]);
        }
        let fresh = phase == Phase::Move;
        if fresh {
            self.rows.clear();
        }
        let mut n = 0;
        for (index, joint) in joints.iter().enumerate() {
            let places = joint.bodies.map(|id| {
                let (shift, turn) = double(&motions[id as usize]);
                place(bodies, id, shift, turn)
            });
            let reading = Reading::new(joint, places);
            let slots = joint.bodies.map(|id| self.slots[id as usize]);
            for (axis, rule) in joint.axes.iter().enumerate() {
                let kinds = [
                    rule.locked.then_some(Kind::Lock),
                    rule.limits.map(|_| Kind::Limit),
                    rule.motor.map(|_| Kind::Motor),
                ];
                for kind in kinds.into_iter().flatten() {
                    let push = reading.push(joint, axis, kind);
                    let value = reading.value(joint, axis, kind);
                    let stiff: f64 = (0..2)
                        .filter(|s| slots[*s] != NONE)
                        .map(|s| {
                            let part = &self.parts[slots[s] as usize];
                            dot(&part.mobility(&push[s]), &push[s])
                        })
                        .sum();
                    let row = Row::new(joint, index, axis, kind, push, value, stiff, beat);
                    if fresh {
                        self.rows.push(row);
                    } else {
                        // Après le déplacement : mêmes efforts, nouvelles directions.
                        let old = &mut self.rows[n];
                        let (impulse, side) = (old.impulse, old.bounds);
                        *old = Row {
                            impulse,
                            active: old.active,
                            ..row
                        };
                        if kind == Kind::Limit {
                            // Une butée atteinte tient encore, l'autre côté reste ouvert.
                            old.bounds = side;
                            let past = (value - row.goal) * if side[0] < 0.0 { 1.0 } else { -1.0 };
                            old.active = impulse != 0.0 || past > -1e-9;
                            if !old.active {
                                old.bounds = [0.0; 2];
                            }
                        }
                    }
                    n += 1;
                }
            }
        }
    }

    /// Trouve les impulsions qui ferment toutes les équations à la fois.
    pub fn solve(
        &mut self,
        bodies: &[BodyInput],
        joints: &[JointInput],
        motions: &mut [Motion],
        ballast: &[Ballast],
        beat: Beat,
        phase: Phase,
    ) {
        for _ in 0..ROUNDS {
            let (mut worst, mut changed) = (0.0f64, false);
            let mut readings: Option<(u32, Reading)> = None;
            let mut gaps = Vec::with_capacity(self.rows.len());
            for r in &mut self.rows {
                let joint = &joints[r.joint as usize];
                let gap = if r.exact && phase == Phase::Move {
                    if readings.as_ref().is_none_or(|(j, _)| *j != r.joint) {
                        let places = joint.bodies.map(|id| {
                            let i = id as usize;
                            let after = drift(&motions[i], &ballast[i], beat.h as f32);
                            let q = after.turn.to_array().map(f64::from);
                            place(
                                bodies,
                                id,
                                vec(after.shift).as_dvec3(),
                                DQuat::from_array(q),
                            )
                        });
                        readings = Some((r.joint, Reading::new(joint, places)));
                    }
                    let value = readings
                        .as_ref()
                        .map_or(0.0, |(_, m)| m.value(joint, usize::from(r.axis), r.kind));
                    let off = if r.axis >= 3 {
                        angle_between(value, r.goal)
                    } else {
                        value - r.goal
                    };
                    off / beat.h
                } else {
                    let speed: f64 = (0..2)
                        .map(|s| dot(&r.push[s], &speed(motions, joint.bodies[s])))
                        .sum();
                    speed
                        + if r.exact {
                            0.0
                        } else {
                            r.bias + r.slack * r.impulse
                        }
                };
                // Une équation à bout de force, ou une butée libre, ne revient que si elle
                // tire dans le bon sens.
                let stuck = (r.impulse >= r.bounds[1] && gap <= 0.0)
                    || (r.impulse <= r.bounds[0] && gap >= 0.0);
                if r.active == stuck {
                    r.active = !stuck;
                    changed = true;
                }
                if r.active {
                    worst = worst.max(gap.abs());
                }
                gaps.push(gap);
            }
            if worst < CLOSED {
                break;
            }
            if changed || !self.factored {
                self.assemble(joints);
            }
            self.right.clear();
            self.right.resize(self.parts.len(), [0.0; 6]);
            for (r, gap) in self.rows.iter().zip(&gaps).filter(|(r, _)| r.active) {
                for (s, id) in joints[r.joint as usize].bodies.into_iter().enumerate() {
                    if let Some(x) = self.right.get_mut(self.slots[id as usize] as usize) {
                        for (x, p) in x.iter_mut().zip(&r.push[s]) {
                            *x -= p * gap / r.slack;
                        }
                    }
                }
            }
            self.system.solve(&mut self.right);
            for (r, gap) in self.rows.iter_mut().zip(&gaps) {
                if !r.active {
                    continue;
                }
                let ids = joints[r.joint as usize].bodies;
                let slots = ids.map(|id| self.slots[id as usize]);
                let moved: f64 = (0..2)
                    .filter_map(|s| Some(dot(&r.push[s], self.right.get(slots[s] as usize)?)))
                    .sum();
                let wanted = r.impulse - (gap + moved) / r.slack;
                let impulse = wanted.clamp(r.bounds[0], r.bounds[1]);
                let d = impulse - r.impulse;
                r.impulse = impulse;
                for s in 0..2 {
                    if let Some(part) = self.parts.get(slots[s] as usize) {
                        let [x, y, z, a, b, c] = part.mobility(&r.push[s]).map(|v| (v * d) as f32);
                        let m = &mut motions[ids[s] as usize];
                        m.linear += row(glam::Vec3::new(x, y, z));
                        m.angular += row(glam::Vec3::new(a, b, c));
                    }
                }
            }
        }
    }

    fn assemble(&mut self, joints: &[JointInput]) {
        self.system.clear();
        for (i, part) in self.parts.iter().enumerate() {
            let m = self.system.diagonal(i as u32);
            for k in 0..3 {
                m[k][k] = heavy(part.inv_mass[k]);
            }
            let ii = part.inv_inertia;
            let size = ii.x_axis.x + ii.y_axis.y + ii.z_axis.z;
            let turn = if size > 0.0 {
                // Un axe de rotation bloqué laisse la matrice sans inverse.
                (ii + DMat3::from_diagonal(DVec3::splat(size * 1e-12))).inverse()
            } else {
                DMat3::from_diagonal(DVec3::splat(heavy(0.0)))
            };
            for r in 0..3 {
                for c in 0..3 {
                    m[r + 3][c + 3] = turn.col(c)[r];
                }
            }
        }
        for r in self.rows.iter().filter(|r| r.active) {
            let slots = joints[r.joint as usize]
                .bodies
                .map(|id| self.slots[id as usize]);
            let weight = 1.0 / r.slack;
            for s in 0..2 {
                if slots[s] != NONE {
                    add_outer(
                        self.system.diagonal(slots[s]),
                        &r.push[s],
                        &r.push[s],
                        weight,
                    );
                }
            }
            if !slots.contains(&NONE) {
                self.system
                    .add_pair((slots[0], &r.push[0]), (slots[1], &r.push[1]), weight);
            }
        }
        self.system.factor();
        self.factored = true;
    }

    /// Impulsions du dernier sous-pas, une articulation à la fois.
    pub fn outputs(&self, count: usize) -> Vec<JointOutput> {
        let mut out = vec![JointOutput::default(); count];
        for r in &self.rows {
            let o = &mut out[r.joint as usize];
            let list = match r.kind {
                Kind::Lock => &mut o.locks,
                Kind::Limit => &mut o.limits,
                Kind::Motor => &mut o.motors,
            };
            list[usize::from(r.axis)] = r.impulse;
        }
        out
    }
}

/// Masse d'un axe ; un axe bloqué est hors d'atteinte.
fn heavy(inverse: f64) -> f64 {
    if inverse > 0.0 { 1.0 / inverse } else { 1e18 }
}

fn speed(motions: &[Motion], id: u32) -> Vec6 {
    let m = &motions[id as usize];
    let (l, a) = (vec(m.linear), vec(m.angular));
    [l.x, l.y, l.z, a.x, a.y, a.z].map(f64::from)
}

impl Row {
    #[allow(clippy::too_many_arguments)]
    fn new(
        joint: &JointInput,
        index: usize,
        axis: usize,
        kind: Kind,
        push: [Vec6; 2],
        value: f64,
        stiff: f64,
        beat: Beat,
    ) -> Self {
        let stiff = stiff.max(1e-12);
        let rigid = joint.push * beat.h > 0.99;
        let mut row = Self {
            joint: index as u32,
            axis: axis as u8,
            kind,
            push,
            exact: rigid,
            goal: 0.0,
            bias: 0.0,
            slack: stiff * if rigid { RIGID } else { joint.give.max(RIGID) },
            impulse: 0.0,
            bounds: [f64::NEG_INFINITY, f64::INFINITY],
            active: true,
        };
        let rule = &joint.axes[axis];
        match (kind, rule.limits, rule.motor) {
            (Kind::Limit, Some([min, max]), _) => {
                // La butée la plus proche ; un écart profond se rend sans projeter les corps.
                let (goal, high) = if axis >= 3 {
                    let middle = 0.5 * (min + max);
                    let high = angle_between(value, middle) >= 0.0;
                    (if high { max } else { min }, high)
                } else {
                    let high = value >= 0.5 * (min + max);
                    (if high { max } else { min }, high)
                };
                let past = if axis >= 3 {
                    angle_between(value, goal)
                } else {
                    value - goal
                };
                let most = beat.max_push * beat.h;
                let (bounds, kept) = if high {
                    ([f64::NEG_INFINITY, 0.0], (past - most).max(0.0))
                } else {
                    ([0.0, f64::INFINITY], (past + most).min(0.0))
                };
                row.bounds = bounds;
                row.goal = goal + kept;
                row.active = false;
                if !rigid {
                    row.bias = past
                        * if past * bounds[0] > 0.0 || past * bounds[1] < 0.0 {
                            joint.push
                        } else {
                            1.0 / beat.h
                        };
                }
            }
            (Kind::Motor, limits, Some(motor)) => {
                let off = if axis >= 3 {
                    angle_between(value, motor.target)
                } else {
                    value - motor.target
                };
                let mut speed = motor.speed;
                if let (Some([min, max]), true) = (limits, axis < 3) {
                    speed = speed
                        .min((max - value) / beat.h)
                        .max((min - value) / beat.h);
                }
                row.exact = false;
                row.bias = off * motor.push - speed;
                row.slack = (stiff * motor.give + motor.compliance).max(stiff * RIGID);
                row.bounds = [-motor.max_impulse, motor.max_impulse];
            }
            _ => {
                if !rigid {
                    row.bias = value * joint.push;
                }
            }
        }
        row
    }
}
