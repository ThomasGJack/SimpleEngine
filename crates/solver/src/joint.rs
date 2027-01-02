//! Articulations : résolues ensemble, exactement, quel que soit le rapport des masses.
//!
//! Les corps articulés d'un groupe forment un seul système linéaire creux, factorisé à chaque
//! sous-pas. Les efforts d'un sous-pas gardent la direction qu'ils ont au départ et amènent les
//! corps là où les articulations sont fermées à l'arrivée (méthode RATTLE, Andersen 1983) : une
//! chaîne ne perd ni énergie ni moment cinétique avec le temps, sans itérations de plus.

use crate::body::{Ballast, BodyInput, Motion, drift, inertia, row, vec};
use crate::contact::{Chunk, ContactInput, Softness};
use crate::load::Loads;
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
    /// Point d'un appui chargé : l'axe est son numéro.
    Contact,
}

/// Une équation : la vitesse relative le long d'un axe, et l'impulsion qui la tient.
#[derive(Debug, Clone, Copy)]
struct Row {
    /// Articulation, ou charge pour un appui.
    joint: u32,
    bodies: [u32; 2],
    /// Leur place dans le système.
    slots: [u32; 2],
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
    /// Vitesse qui reste à rendre, corps pris tels quels.
    gap: f64,
    /// L'effort suit la vitesse, ou il est à une de ses bornes.
    side: Side,
    /// Ressort calculé en début de sous-pas.
    held: bool,
}

/// Où est un effort entre ses bornes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Low,
    Free,
    High,
}

/// Un corps dans le système.
#[derive(Debug, Clone, Copy)]
struct Part {
    body: u32,
    inv_mass: DVec3,
    inv_inertia: DMat3,
    inertia: DMat3,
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
    /// Équations des articulations ; celles des appuis chargés suivent.
    held: usize,
    system: Sparse,
    factored: bool,
    right: Vec<Vec6>,
    /// Changement de vitesse cherché, par corps.
    moved: Vec<Vec6>,
    /// Quantité de mouvement de ce changement, par corps.
    carried: Vec<Vec6>,
    /// Vitesse qui reste à rendre, par équation.
    gaps: Vec<f64>,
    /// Le pas en cours : vitesse donnée à chaque équation, quantité de mouvement à chaque corps.
    way: Vec<f64>,
    lift: Vec<Vec6>,
    /// Camp de chaque équation à la fin de chaque étape du sous-pas précédent.
    camps: [Vec<Side>; 2],
    /// Impulsions au début de la recherche.
    start: Vec<f64>,
}

const NONE: u32 = u32::MAX;

/// Part de la masse déplacée laissée souple dans un axe rigide : assez pour que le système
/// reste bien posé en double précision, trop peu pour se mesurer.
const RIGID: f64 = 1e-9;

/// Même chose pour un appui chargé : une pile d'une tonne s'enfonce de quelques microns.
const PRESSED: f64 = 1e-6;

/// Pas de la recherche des appuis qui portent ; quelques-uns suffisent.
const STEPS: usize = 60;

/// Corrections d'une étape : deux suffisent presque toujours, les butées qui s'ouvrent et les
/// moteurs à bout de force en demandent plus.
const ROUNDS: usize = 8;

/// Écart de vitesse (m/s) sous lequel une articulation est tenue pour résolue.
const CLOSED: f64 = 1e-6;

/// Écart de vitesse (m/s ou rad/s) au-delà duquel la recherche à l'arrivée a échoué.
const LOST: f64 = 0.05;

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
            Kind::Motor | Kind::Contact => 2.0 * x.clamp(-1.0, 1.0).asin(),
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
    fn momentum(&self, v: &Vec6) -> Vec6 {
        let t = self.inertia * DVec3::new(v[3], v[4], v[5]);
        let l = [0, 1, 2].map(|k| heavy(self.inv_mass[k]) * v[k]);
        [l[0], l[1], l[2], t.x, t.y, t.z]
    }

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
    pub fn prepare(
        &mut self,
        bodies: &[BodyInput],
        joints: &[JointInput],
        contacts: &[ContactInput],
        loads: &Loads,
    ) {
        self.camps.iter_mut().for_each(Vec::clear);
        self.slots.clear();
        self.slots.resize(bodies.len(), NONE);
        self.parts.clear();
        let pairs = || {
            let loads = loads
                .list
                .iter()
                .map(|l| contacts[l.contact as usize].bodies);
            joints.iter().map(|j| j.bodies).chain(loads)
        };
        for id in pairs().flatten() {
            let b = &bodies[id as usize];
            let slot = &mut self.slots[id as usize];
            if *slot == NONE && (b.inv_mass != glam::Vec3::ZERO || b.inv_inertia != [0.0; 6]) {
                *slot = self.parts.len() as u32;
                self.parts.push(Part {
                    body: id,
                    inv_mass: b.inv_mass.as_dvec3(),
                    inv_inertia: DMat3::ZERO,
                    inertia: DMat3::ZERO,
                });
            }
        }
        let links: Vec<[u32; 2]> = pairs()
            .map(|p| p.map(|b| self.slots[b as usize]))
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
            part.inertia = resistance(part.inv_inertia);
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
                    let row = Row::new(joint, index, axis, kind, slots, push, value, stiff, beat);
                    if fresh {
                        self.rows.push(row);
                    } else {
                        // Après le déplacement : mêmes efforts, nouvelles directions.
                        let old = &mut self.rows[n];
                        let (impulse, side) = (old.impulse, old.bounds);
                        *old = Row {
                            impulse,
                            side: old.side,
                            // La force d'un ressort vaut pour tout le sous-pas.
                            bias: if row.held { old.bias } else { row.bias },
                            slack: if row.held { old.slack } else { row.slack },
                            ..row
                        };
                        if kind == Kind::Limit {
                            // Une butée atteinte tient encore, l'autre côté reste ouvert.
                            old.bounds = side;
                            let past = (value - row.goal) * if side[0] < 0.0 { 1.0 } else { -1.0 };
                            let holds = impulse != 0.0 || past > -1e-9;
                            old.side = if holds { Side::Free } else { Side::Low };
                            if !holds {
                                old.bounds = [0.0; 2];
                            }
                        }
                    }
                    n += 1;
                }
            }
        }
        self.held = n;
    }

    /// Ajoute les points des appuis chargés, là où sont les corps.
    pub fn press(
        &mut self,
        contacts: &[ContactInput],
        loads: &Loads,
        motions: &[Motion],
        softness: [Softness; 2],
        beat: Beat,
        phase: Phase,
    ) {
        self.rows.truncate(self.held);
        for (index, load) in loads.list.iter().enumerate() {
            let c = &contacts[load.contact as usize];
            let n = c.normal.as_dvec3();
            let rate = f64::from(softness[usize::from(c.anchored)].push);
            let places = c.bodies.map(|id| double(&motions[id as usize]));
            for (k, p) in c.points.iter().enumerate().take(usize::from(c.count)) {
                let arms = p.arms.map(|a| a.as_dvec3());
                let moved = [0, 1].map(|s| {
                    let (shift, turn) = places[s];
                    // Un corps rond roule sans que sa surface bouge.
                    let arm = c.round[s].map_or(arms[s], |axis| {
                        let axis = axis.as_dvec3();
                        axis * axis.dot(arms[s])
                    });
                    (shift + turn * arm - arm).dot(n)
                });
                let gap = f64::from(p.gap) + moved[0] - moved[1];
                let on = |s: usize, sign: f64| {
                    let t = arms[s].cross(n);
                    [n.x, n.y, n.z, t.x, t.y, t.z].map(|v| v * sign)
                };
                let push = [on(0, 1.0), on(1, -1.0)];
                let stiff: f64 = (0..2)
                    .filter_map(|s| {
                        let slot = self.slots[c.bodies[s] as usize];
                        let part = self.parts.get(slot as usize)?;
                        Some(dot(&part.mobility(&push[s]), &push[s]))
                    })
                    .sum();
                let back = if phase == Phase::Move {
                    (gap * rate).min(0.0).max(-beat.max_push)
                } else {
                    0.0
                };
                self.rows.push(Row {
                    joint: index as u32,
                    bodies: c.bodies,
                    slots: c.bodies.map(|id| self.slots[id as usize]),
                    gap: 0.0,
                    axis: k as u8,
                    kind: Kind::Contact,
                    push,
                    exact: false,
                    goal: 0.0,
                    bias: gap.max(0.0) / beat.h + back,
                    slack: stiff.max(1e-12) * PRESSED,
                    impulse: 0.0,
                    bounds: [0.0, f64::INFINITY],
                    side: Side::Low,
                    held: false,
                });
            }
        }
    }

    /// Trouve les impulsions qui ferment toutes les équations à la fois.
    #[allow(clippy::too_many_arguments)]
    pub fn solve(
        &mut self,
        bodies: &[BodyInput],
        joints: &[JointInput],
        motions: &mut [Motion],
        ballast: &[Ballast],
        beat: Beat,
        phase: Phase,
        chunks: &mut [Chunk],
        loads: &Loads,
    ) {
        for r in &mut self.rows[self.held..] {
            let at = loads.list[r.joint as usize];
            r.impulse = f64::from(chunks[at.chunk as usize].load(r.axis, at.lane));
            // Un tour précédent a pu le figer, à une poussée qui n'est plus la sienne.
            r.bounds = [0.0, f64::INFINITY];
        }
        self.start.clear();
        self.start.extend(self.rows.iter().map(|r| r.impulse));
        let start: Vec<Motion> = (self.parts.iter())
            .map(|p| motions[p.body as usize])
            .collect();
        let (mut first, mut straight) = (0.0, phase == Phase::Rest);
        let (mut round, mut frozen) = (0, false);
        while round < ROUNDS {
            round += 1;
            let mut worst = 0.0f64;
            let mut readings: Option<(u32, Reading)> = None;
            for r in &mut self.rows {
                let gap = if r.exact && !straight {
                    let joint = &joints[r.joint as usize];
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
                        .map(|s| dot(&r.push[s], &speed(motions, r.bodies[s])))
                        .sum();
                    speed
                        + if r.exact && phase == Phase::Rest {
                            0.0
                        } else if r.exact {
                            r.bias
                        } else {
                            r.bias + r.slack * r.impulse
                        }
                };
                worst = worst.max((r.answer(gap) - r.impulse).abs() * r.slack);
                r.gap = gap;
            }
            if worst < CLOSED {
                break;
            }
            if round == 1 {
                first = worst;
            }
            // Un membre léger qui tourne d'un grand angle en un sous-pas : viser l'arrivée ne mène
            // nulle part. On repart du début avec les vitesses seules, une recherche toujours
            // stable ; le sous-pas suivant rend le petit écart qui reste.
            let lost = worst > 2.0 * first || (round == ROUNDS && worst > LOST);
            if !straight && lost {
                straight = true;
                round = 0;
                for (part, was) in self.parts.iter().zip(&start) {
                    motions[part.body as usize] = *was;
                }
                for (r, was) in self.rows.iter_mut().zip(&self.start) {
                    r.impulse = *was;
                }
                self.factored = false;
                continue;
            }
            let settled = self.settle(phase);
            if settled && !frozen {
                (self.camps[phase as usize]).extend(self.rows.iter().map(|r| r.side));
            } else if !settled {
                frozen = true;
                // Trop d'appuis hésitent : ils gardent la poussée trouvée quatre par quatre, et
                // les articulations se ferment sans eux. Le camp d'un appui figé ne dit rien de
                // celui qu'il prendra une fois rendu à lui-même : il n'est pas retenu.
                self.freeze();
                self.settle(phase);
            }
            for r in &mut self.rows {
                let gap = r.gap + along(r, &self.moved);
                let impulse = r.answer(gap);
                let d = impulse - r.impulse;
                r.impulse = impulse;
                for s in 0..2 {
                    if let Some(part) = self.parts.get(r.slots[s] as usize) {
                        let [x, y, z, a, b, c] = part.mobility(&r.push[s]).map(|v| (v * d) as f32);
                        let m = &mut motions[r.bodies[s] as usize];
                        m.linear += row(glam::Vec3::new(x, y, z));
                        m.angular += row(glam::Vec3::new(a, b, c));
                    }
                }
            }
        }
        self.hand_back(chunks, loads);
    }

    /// Trouve le changement de vitesse des corps où chaque effort répond à la vitesse qu'il
    /// laisse, dans ses bornes. C'est le minimum d'une énergie convexe : chaque pas la fait
    /// baisser, quels que soient les appuis qui s'ouvrent ou se ferment en route.
    ///
    /// Le premier pas suppose que portent encore les appuis qui portaient : c'est presque toujours
    /// vrai, et la recherche finit alors aussitôt.
    ///
    /// Faux s'il n'est pas trouvé : les efforts lus sur une vitesse à peu près juste seraient
    /// sans commune mesure avec les bons, tant les appuis sont fermes.
    fn settle(&mut self, phase: Phase) -> bool {
        let camps = std::mem::take(&mut self.camps[phase as usize]);
        let known = camps.len() == self.rows.len();
        self.moved.clear();
        self.moved.resize(self.parts.len(), [0.0; 6]);
        self.carried.clear();
        self.carried.resize(self.parts.len(), [0.0; 6]);
        self.gaps.clear();
        self.gaps.extend(self.rows.iter().map(|r| r.gap));
        for turn in 0..STEPS {
            let guess = turn == 0;
            // La pente : ce qui manque pour que la quantité de mouvement soit juste.
            self.right.clear();
            (self.right).extend(self.carried.iter().map(|p| p.map(|x| -x)));
            let mut same = self.factored;
            for (i, (r, gap)) in self.rows.iter_mut().zip(&self.gaps).enumerate() {
                let side = if guess {
                    if known { camps[i] } else { r.held_side() }
                } else {
                    r.side(*gap)
                };
                same &= side == r.side;
                r.side = side;
                let answer = match side {
                    Side::Low => r.bounds[0],
                    Side::Free => r.impulse - gap / r.slack,
                    Side::High => r.bounds[1],
                };
                let missing = answer - r.impulse;
                if missing != 0.0 {
                    for (slot, push) in r.slots.iter().zip(&r.push) {
                        if let Some(x) = self.right.get_mut(*slot as usize) {
                            for (x, p) in x.iter_mut().zip(push) {
                                *x += p * missing;
                            }
                        }
                    }
                }
            }
            if !same {
                self.assemble();
            }
            self.system.solve(&mut self.right);
            self.way.clear();
            self.way
                .extend(self.rows.iter().map(|r| along(r, &self.right)));
            self.lift.clear();
            (self.lift).extend((self.parts.iter().zip(&self.right)).map(|(p, d)| p.momentum(d)));
            // Un camp supposé n'a pas de pente à suivre : le pas entier, et les suivants corrigent.
            let step = if guess { 1.0 } else { self.stride() };
            let mut size = 0.0f64;
            for (v, d) in self.moved.iter_mut().zip(&self.right) {
                for (v, d) in v.iter_mut().zip(d) {
                    *v += d * step;
                    size = size.max(d.abs());
                }
            }
            for (p, d) in self.carried.iter_mut().zip(&self.lift) {
                for (p, d) in p.iter_mut().zip(d) {
                    *p += d * step;
                }
            }
            for (gap, speed) in self.gaps.iter_mut().zip(&self.way) {
                *gap += speed * step;
            }
            // Aucune équation n'a changé de camp : le système linéaire disait vrai.
            let settled = (self.rows.iter().zip(&self.gaps)).all(|(r, gap)| r.side(*gap) == r.side);
            if (settled && step == 1.0) || (size < 1e-12 && !guess) {
                return true;
            }
        }
        false
    }

    /// Fige la poussée des appuis chargés.
    fn freeze(&mut self) {
        for r in &mut self.rows[self.held..] {
            r.bounds = [r.impulse; 2];
        }
        self.factored = false;
    }

    /// Longueur du pas : là où l'énergie est au plus bas le long de `right`.
    fn stride(&self) -> f64 {
        let (mut start, mut rise) = (0.0, 0.0);
        for ((carried, lift), d) in self.carried.iter().zip(&self.lift).zip(&self.right) {
            start += dot(carried, d);
            rise += dot(lift, d);
        }
        // La pente à la longueur `t`, et sa propre pente.
        let slope = |t: f64| {
            let (mut pushed, mut firm) = (0.0, 0.0);
            for ((r, gap), speed) in self.rows.iter().zip(&self.gaps).zip(&self.way) {
                let wanted = r.impulse - (gap + speed * t) / r.slack;
                let answer = wanted.clamp(r.bounds[0], r.bounds[1]);
                pushed += (answer - r.impulse) * speed;
                if answer == wanted {
                    firm += speed * speed / r.slack;
                }
            }
            (start + rise * t - pushed, rise + firm)
        };
        // La pente monte toujours le long du pas, par segments de droite : suivre chacun jusqu'à
        // zéro tombe juste en quelques essais.
        let scale = slope(0.0).0.abs();
        let (mut value, mut climb) = slope(1.0);
        if value <= 1e-6 * scale {
            return 1.0;
        }
        let (mut low, mut high, mut at) = (0.0, 1.0, 1.0);
        for _ in 0..40 {
            let next = at - value / climb;
            at = if next > low && next < high {
                next
            } else {
                0.5 * (low + high)
            };
            (value, climb) = slope(at);
            if value > 0.0 {
                high = at;
            } else {
                low = at;
            }
            if value.abs() <= 1e-9 * scale || high - low < 1e-12 {
                break;
            }
        }
        at
    }

    /// Rend aux appuis la poussée trouvée ici : leur frottement en dépend.
    fn hand_back(&self, chunks: &mut [Chunk], loads: &Loads) {
        for r in &self.rows[self.held..] {
            let at = loads.list[r.joint as usize];
            chunks[at.chunk as usize].set_load(r.axis, at.lane, r.impulse as f32);
        }
    }

    fn assemble(&mut self) {
        self.system.clear();
        for (i, part) in self.parts.iter().enumerate() {
            let mut m = [[0.0; 6]; 6];
            for k in 0..3 {
                m[k][k] = heavy(part.inv_mass[k]);
            }
            let turn = part.inertia;
            for r in 0..3 {
                for c in 0..3 {
                    m[r + 3][c + 3] = turn.col(c)[r];
                }
            }
            self.system.weigh(i as u32, m);
        }
        for r in self.rows.iter().filter(|r| r.side == Side::Free) {
            let slots = r.slots;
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
        // Les appuis chargés numérotent leur rang autrement.
        for r in self.rows.iter().filter(|r| r.kind != Kind::Contact) {
            let o = &mut out[r.joint as usize];
            let list = match r.kind {
                Kind::Lock => &mut o.locks,
                Kind::Limit => &mut o.limits,
                Kind::Motor => &mut o.motors,
                Kind::Contact => continue,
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

/// Vitesse le long d'une équation.
fn along(r: &Row, motion: &[Vec6]) -> f64 {
    let mut speed = 0.0;
    for (slot, push) in r.slots.iter().zip(&r.push) {
        if let Some(v) = motion.get(*slot as usize) {
            speed += dot(push, v);
        }
    }
    speed
}

/// Inertie d'un corps ; un axe bloqué est hors d'atteinte.
fn resistance(inverse: DMat3) -> DMat3 {
    let size = inverse.x_axis.x + inverse.y_axis.y + inverse.z_axis.z;
    if size > 0.0 {
        (inverse + DMat3::from_diagonal(DVec3::splat(size * 1e-12))).inverse()
    } else {
        DMat3::from_diagonal(DVec3::splat(heavy(0.0)))
    }
}

fn speed(motions: &[Motion], id: u32) -> Vec6 {
    let m = &motions[id as usize];
    let (l, a) = (vec(m.linear), vec(m.angular));
    [l.x, l.y, l.z, a.x, a.y, a.z].map(f64::from)
}

impl Row {
    /// Impulsion que l'équation oppose à l'écart de vitesse `gap`.
    fn answer(&self, gap: f64) -> f64 {
        (self.impulse - gap / self.slack).clamp(self.bounds[0], self.bounds[1])
    }

    /// Où est l'impulsion déjà portée.
    fn held_side(&self) -> Side {
        if self.impulse <= self.bounds[0] {
            Side::Low
        } else if self.impulse >= self.bounds[1] {
            Side::High
        } else {
            Side::Free
        }
    }

    /// Où tombe cette impulsion entre les bornes.
    fn side(&self, gap: f64) -> Side {
        let wanted = self.impulse - gap / self.slack;
        if wanted <= self.bounds[0] {
            Side::Low
        } else if wanted >= self.bounds[1] {
            Side::High
        } else {
            Side::Free
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        joint: &JointInput,
        index: usize,
        axis: usize,
        kind: Kind,
        slots: [u32; 2],
        push: [Vec6; 2],
        value: f64,
        stiff: f64,
        beat: Beat,
    ) -> Self {
        let stiff = stiff.max(1e-12);
        let rigid = joint.push * beat.h > 0.99;
        let mut row = Self {
            joint: index as u32,
            bodies: joint.bodies,
            slots,
            axis: axis as u8,
            kind,
            push,
            exact: rigid,
            goal: 0.0,
            // Pour un axe exact, sert quand la recherche à l'arrivée échoue.
            bias: if rigid {
                (value / beat.h).clamp(-beat.max_push, beat.max_push)
            } else {
                0.0
            },
            slack: stiff * if rigid { RIGID } else { joint.give.max(RIGID) },
            impulse: 0.0,
            bounds: [f64::NEG_INFINITY, f64::INFINITY],
            gap: 0.0,
            side: Side::Free,
            held: false,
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
                row.side = Side::Low;
                if rigid {
                    let off = if axis >= 3 {
                        angle_between(value, row.goal)
                    } else {
                        value - row.goal
                    };
                    row.bias = off / beat.h;
                } else {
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
                let slack = (stiff * motor.give + motor.compliance).max(stiff * RIGID);
                // Le ressort que décrivent ces deux nombres : raideur, puis amortissement.
                let firm = 1.0 / (beat.h * slack);
                let spring = motor.push * firm;
                let damper = (firm - beat.h * spring).max(0.0);
                // Un ressort lent se calcule là où il est : il rend tout ce qu'il reçoit. Un
                // ressort trop vif pour les sous-pas se calcule là où il va, et s'amortit.
                let ahead = ((spring * stiff).sqrt() * beat.h * 2.0 - 1.0).clamp(0.0, 1.0);
                let drag = (damper + ahead * beat.h * spring).max(firm * 1e-6);
                row.held = ahead < 1.0;
                row.bias = (off * spring - speed * firm) / drag;
                row.slack = 1.0 / (beat.h * drag);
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
