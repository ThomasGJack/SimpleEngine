//! Appuis : quatre à la fois, jusqu'à quatre points chacun.

use crate::body::{BodyInput, Motion, moves, store, velocities};
use crate::lanes::{Lane, Lane3, Sym3, inverse};
use glam::Vec3;

/// Points d'un appui.
pub const POINTS: usize = 4;

/// Un appui entre deux corps, au début du tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct ContactInput {
    /// Les deux corps ; 0 : le monde, immobile.
    pub bodies: [u32; 2],
    /// Direction qui écarte le premier corps du second.
    pub normal: Vec3,
    /// Corps ronds : axe autour duquel ils roulent sans que leur surface bouge (nul : une balle).
    pub round: [Option<Vec3>; 2],
    /// Frottement.
    pub friction: f32,
    /// Rebond.
    pub restitution: f32,
    /// Nombre de points.
    pub count: u8,
    /// Le second corps ne cède jamais (décor), ou le premier : contact plus ferme.
    pub anchored: bool,
    /// Les points.
    pub points: [PointInput; POINTS],
    /// Glissement imposé de la surface (tapis roulant).
    pub slide: Vec3,
    /// Frottement déjà porté au tick précédent.
    pub drag: Vec3,
    /// Couple de frottement déjà porté autour de la normale.
    pub twist: f32,
}

/// Un point d'appui.
#[derive(Debug, Clone, Copy, Default)]
pub struct PointInput {
    /// Du centre de masse de chaque corps au point, dans le monde.
    pub arms: [Vec3; 2],
    /// Distance entre les deux surfaces ; négative : elles se traversent.
    pub gap: f32,
    /// Poussée déjà portée au tick précédent.
    pub load: f32,
    /// Le point vient d'apparaître : il peut rebondir.
    pub fresh: bool,
}

/// Ce que le solveur rend d'un appui.
#[derive(Debug, Clone, Copy, Default)]
pub struct ContactOutput {
    /// Poussée du dernier sous-pas, par point.
    pub load: [f32; POINTS],
    /// Poussée de tout le tick, par point.
    pub total: [f32; POINTS],
    /// Frottement du dernier sous-pas, le long des deux tangentes.
    pub tangent: [f32; 2],
    /// Frottement de tout le tick, le long des deux tangentes.
    pub tangent_total: [f32; 2],
    /// Frottement du dernier sous-pas, dans le monde.
    pub drag: Vec3,
    /// Couple de frottement du dernier sous-pas.
    pub twist: f32,
}

/// Fermeté d'un contact à la cadence des sous-pas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Softness {
    /// Part de l'enfoncement rendue par seconde.
    pub push: f32,
    /// Part de la poussée gardée (1 : rigide).
    pub kept: f32,
}

/// Un point de quatre appuis.
#[derive(Debug, Clone, Copy, Default)]
struct PointRow {
    /// Bras de levier de la normale, puis les mêmes après l'inertie.
    turn: [Lane3; 2],
    give: [Lane3; 2],
    /// Hauteur du point sur la normale, vue de chaque corps.
    height: [Lane; 2],
    mass: Lane,
    gap: Lane,
    load: Lane,
    total: Lane,
    /// Vitesse d'approche à rendre par le rebond (négative), ou zéro.
    bounce: Lane,
    /// Distance au centre du frottement.
    reach: Lane,
}

/// Quatre appuis qui ne partagent aucun corps mobile.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Chunk {
    bodies: [[u32; 4]; 2],
    count: u8,
    lanes: u8,
    bouncy: bool,
    /// Un corps au moins est rond de ce côté.
    rolls: [bool; 2],
    normal: Lane3,
    /// Déplacement donné par une poussée, par corps, et leur somme le long de la normale.
    yields: [Lane3; 2],
    yield_sum: Lane,
    push: Lane,
    kept: Lane,
    friction: Lane,
    points: [PointRow; POINTS],
    tangents: [Lane3; 2],
    tangent_yields: [[Lane3; 2]; 2],
    tangent_turn: [[Lane3; 2]; 2],
    tangent_give: [[Lane3; 2]; 2],
    /// Inverse de la matrice des deux tangentes.
    grip: [Lane; 3],
    slide: [Lane; 2],
    drag: [Lane; 2],
    drag_total: [Lane; 2],
    twist_give: [Lane3; 2],
    twist_mass: Lane,
    twist: Lane,
    /// Axe des corps ronds, et 1 pour ceux qui ne le sont pas.
    axles: [Lane3; 2],
    solid: [Lane; 2],
}

/// Réglages d'une passe.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pass {
    pub inv_h: Lane,
    /// Vitesse la plus haute à laquelle un enfoncement se rend.
    pub max_push: Lane,
}

/// Une base stable autour d'une direction, qui ne dépend que d'elle.
fn tangent(n: Vec3) -> Vec3 {
    n.any_orthonormal_vector()
}

impl Chunk {
    /// Prépare jusqu'à quatre appuis.
    pub fn new(
        inputs: &[&ContactInput],
        bodies: &[BodyInput],
        motions: &[Motion],
        soft: [Softness; 2],
    ) -> Self {
        let empty = ContactInput::default();
        let c: [&ContactInput; 4] =
            std::array::from_fn(|i| inputs.get(i).copied().unwrap_or(&empty));
        let lane = |f: &dyn Fn(&ContactInput) -> f32| Lane::from_array(c.map(f));
        let ids = [c.map(|c| c.bodies[0]), c.map(|c| c.bodies[1])];
        let of = |s: usize| ids[s].map(|i| &bodies[i as usize]);
        let sides = [of(0), of(1)];
        let normal = Lane3::gather(|i| c[i].normal);
        let first = Lane3::gather(|i| tangent(c[i].normal));
        let tangents = [first, normal.cross(first)];
        let inv_mass = sides.map(|s| Lane3::gather(|i| s[i].inv_mass));
        let inertia = sides.map(|s| {
            Sym3(std::array::from_fn(|k| {
                Lane::from_array(s.map(|b| b.inv_inertia[k]))
            }))
        });
        let yields = inv_mass.map(|m| m.mul(normal));
        let yield_sum = yields[0].add(yields[1]).dot(normal);
        let anchored = lane(&|c| f32::from(u8::from(c.anchored)));
        let mix = |a: f32, b: f32| Lane::splat(a) + anchored * Lane::splat(b - a);
        let speeds = [velocities(motions, ids[0]), velocities(motions, ids[1])];
        let approach = speeds[0][0].sub(speeds[1][0]);
        let count = c.iter().map(|c| c.count).max().unwrap_or(0);

        let mut chunk = Self {
            bodies: ids,
            count,
            lanes: inputs.len() as u8,
            normal,
            yields,
            yield_sum,
            push: mix(soft[0].push, soft[1].push),
            kept: mix(soft[0].kept, soft[1].kept),
            friction: lane(&|c| c.friction),
            rolls: [0, 1].map(|s| c.iter().any(|c| c.round[s].is_some())),
            axles: [0, 1].map(|s| Lane3::gather(|i| c[i].round[s].unwrap_or(Vec3::ZERO))),
            solid: [0, 1].map(|s| lane(&|c| f32::from(u8::from(c.round[s].is_none())))),
            tangents,
            tangent_yields: tangents.map(|t| inv_mass.map(|m| m.mul(t))),
            ..Default::default()
        };

        let share = lane(&|c| 1.0 / f32::from(c.count.max(1)));
        let mut center = [Lane3::default(); 2];
        let mut arms = [[Lane3::default(); 2]; POINTS];
        for k in 0..usize::from(count) {
            let on = c.map(|c| k < usize::from(c.count));
            let active = Lane::from_array(on.map(|on| f32::from(u8::from(on))));
            let point = |i: usize| &c[i].points[if on[i] { k } else { 0 }];
            let arm = [0, 1].map(|s| Lane3::gather(|i| point(i).arms[s]));
            arms[k] = arm;
            for s in 0..2 {
                center[s] = center[s].push(arm[s], share * active);
            }
            let turn = arm.map(|a| a.cross(normal));
            let give = [0, 1].map(|s| inertia[s].mul(turn[s]));
            let stiff = yield_sum + give[0].dot(turn[0]) + give[1].dot(turn[1]);
            let speed =
                approach.dot(normal) + turn[0].dot(speeds[0][1]) - turn[1].dot(speeds[1][1]);
            let bounce = Lane::from_array(std::array::from_fn(|i| {
                let e = c[i].restitution;
                let bounces = on[i] && if point(i).fresh { e > 0.0 } else { e >= 1.0 };
                if bounces { e } else { 0.0 }
            })) * speed;
            let bounce = bounce.min(Lane::ZERO);
            chunk.bouncy |= bounce.simd_lt(Lane::ZERO).any();
            chunk.points[k] = PointRow {
                turn,
                give,
                height: arm.map(|a| a.dot(normal)),
                mass: inverse(stiff) * active,
                gap: Lane::from_array(std::array::from_fn(|i| point(i).gap)),
                load: Lane::from_array(std::array::from_fn(|i| point(i).load)) * active,
                total: Lane::ZERO,
                bounce,
                reach: Lane::ZERO,
            };
        }
        for k in 0..usize::from(count) {
            let active = Lane::from_array(c.map(|c| f32::from(u8::from(k < usize::from(c.count)))));
            // Le bras du corps immobile est nul : l'autre suffit à mesurer la distance.
            let d = arms[k][0].sub(center[0]);
            chunk.points[k].reach = d.dot(d).sqrt() * active;
        }

        let drag = Lane3::gather(|i| c[i].drag);
        let slide = Lane3::gather(|i| c[i].slide);
        for (t, dir) in tangents.into_iter().enumerate() {
            chunk.tangent_turn[t] = center.map(|a| a.cross(dir));
            chunk.tangent_give[t] = [0, 1].map(|s| inertia[s].mul(chunk.tangent_turn[t][s]));
            chunk.drag[t] = drag.dot(dir);
            chunk.slide[t] = slide.dot(dir);
        }
        let coupling = |a: usize, b: usize| {
            let y = chunk.tangent_yields[a];
            y[0].add(y[1]).dot(tangents[b])
                + chunk.tangent_give[a][0].dot(chunk.tangent_turn[b][0])
                + chunk.tangent_give[a][1].dot(chunk.tangent_turn[b][1])
        };
        let (k11, k22, k12) = (coupling(0, 0), coupling(1, 1), coupling(0, 1));
        let det = inverse(k11 * k22 - k12 * k12);
        chunk.grip = [k22 * det, k12 * det, k11 * det];

        chunk.twist_give = [0, 1].map(|s| inertia[s].mul(normal));
        let several = lane(&|c| f32::from(u8::from(c.count > 1)));
        chunk.twist_mass =
            inverse(chunk.twist_give[0].add(chunk.twist_give[1]).dot(normal)) * several;
        chunk.twist = lane(&|c| c.twist) * several;
        chunk
    }

    /// Nombre d'appuis tenus.
    pub fn lanes(&self) -> u8 {
        self.lanes
    }

    /// Poussée d'un point.
    pub fn load(&self, point: u8, lane: u8) -> f32 {
        self.points[usize::from(point)].load.to_array()[usize::from(lane)]
    }

    /// Impose la poussée d'un point, déjà rendue aux corps.
    pub fn set_load(&mut self, point: u8, lane: u8, value: f32) {
        let p = &mut self.points[usize::from(point)];
        let mut loads = p.load.to_array();
        loads[usize::from(lane)] = value;
        p.load = Lane::from_array(loads);
    }

    /// Ajoute aux corps ce que l'appui portait déjà.
    pub fn warm(&self, motions: &mut [Motion]) {
        let [mut v1, mut w1] = velocities(motions, self.bodies[0]);
        let [mut v2, mut w2] = velocities(motions, self.bodies[1]);
        let mut sum = Lane::ZERO;
        for p in &self.points[..usize::from(self.count)] {
            sum += p.load;
            w1 = w1.push(p.give[0], p.load);
            w2 = w2.push(p.give[1], -p.load);
        }
        v1 = v1.push(self.yields[0], sum);
        v2 = v2.push(self.yields[1], -sum);
        for t in 0..2 {
            let d = self.drag[t];
            v1 = v1.push(self.tangent_yields[t][0], d);
            v2 = v2.push(self.tangent_yields[t][1], -d);
            w1 = w1.push(self.tangent_give[t][0], d);
            w2 = w2.push(self.tangent_give[t][1], -d);
        }
        w1 = w1.push(self.twist_give[0], self.twist);
        w2 = w2.push(self.twist_give[1], -self.twist);
        store(motions, self.bodies[0], v1, w1);
        store(motions, self.bodies[1], v2, w2);
    }

    /// Ouvre ou referme les appuis. `PUSH` : rend l'enfoncement ; sinon, frotte d'abord.
    #[inline]
    pub fn solve<const PUSH: bool>(&mut self, motions: &mut [Motion], pass: &Pass) {
        let [mut v1, mut w1] = velocities(motions, self.bodies[0]);
        let [mut v2, mut w2] = velocities(motions, self.bodies[1]);
        // Le frottement d'abord : la dernière équation résolue est la mieux tenue, et deux corps ne
        // doivent pas s'enfoncer. Dans l'autre ordre, un éclat pincé dans un tas sautille sans fin.
        if !PUSH {
            self.rub(&mut v1, &mut w1, &mut v2, &mut w2);
        }
        let n = self.normal;
        // Où en sont les surfaces : chaque point suit exactement la rotation de son corps.
        let (x1, a1, e1) = self.swing(motions, 0);
        let (x2, a2, e2) = self.swing(motions, 1);
        let base = x1.sub(x2).dot(n);
        let mut speed = v1.sub(v2).dot(n);
        let mut sum = Lane::ZERO;
        for p in &mut self.points[..usize::from(self.count)] {
            let gap = p.gap + base + (p.height[0] * e1 + p.turn[0].dot(a1))
                - (p.height[1] * e2 + p.turn[1].dot(a2));
            let ahead = gap.max(Lane::ZERO) * pass.inv_h;
            let relative = speed + p.turn[0].dot(w1) - p.turn[1].dot(w2);
            let load = if PUSH {
                let back = (gap * self.push).min(Lane::ZERO).max(-pass.max_push);
                let kept = gap.simd_le(Lane::ZERO).select(self.kept, Lane::ONE);
                kept * (p.load - p.mass * (relative + ahead + back)).max(Lane::ZERO)
            } else {
                (p.load - p.mass * (relative + ahead)).max(Lane::ZERO)
            };
            let d = load - p.load;
            p.load = load;
            speed += self.yield_sum * d;
            sum += d;
            w1 = w1.push(p.give[0], d);
            w2 = w2.push(p.give[1], -d);
        }
        v1 = v1.push(self.yields[0], sum);
        v2 = v2.push(self.yields[1], -sum);
        store(motions, self.bodies[0], v1, w1);
        store(motions, self.bodies[1], v2, w2);
    }

    /// Déplacement d'un corps, et les deux grandeurs `g`, `e` telles qu'un point de bras `r` a
    /// avancé de `(r·n) e + (r × n)·g` le long de la normale du seul fait de la rotation.
    #[inline(always)]
    fn swing(&self, motions: &[Motion], side: usize) -> (Lane3, Lane3, Lane) {
        let (shift, q, w) = moves(motions, self.bodies[side]);
        let n = self.normal;
        // Normale ramenée dans le repère de départ du corps, moins la normale.
        let two = Lane::splat(2.0);
        let t = n.cross(q).scale(two);
        let mut m = t.scale(w).add(t.cross(q));
        if self.rolls[side] {
            // Seul compte ce qui est sur l'axe : le reste de la surface se remplace en roulant.
            let axle = self.axles[side];
            m = m.scale(self.solid[side]).push(axle, axle.dot(m));
        }
        (shift, m.cross(n), m.dot(n))
    }

    /// Frottement : pivotement autour de la normale, puis glissement.
    #[inline(always)]
    fn rub(&mut self, v1: &mut Lane3, w1: &mut Lane3, v2: &mut Lane3, w2: &mut Lane3) {
        let mut limit = Lane::ZERO;
        let mut twist_limit = Lane::ZERO;
        for p in &self.points[..usize::from(self.count)] {
            limit += p.load;
            twist_limit += p.load * p.reach;
        }
        limit *= self.friction;
        twist_limit *= self.friction;

        let speed = self.normal.dot(w1.sub(*w2));
        let twist = (self.twist - self.twist_mass * speed)
            .max(-twist_limit)
            .min(twist_limit);
        let d = twist - self.twist;
        self.twist = twist;
        *w1 = w1.push(self.twist_give[0], d);
        *w2 = w2.push(self.twist_give[1], -d);

        let relative = v1.sub(*v2);
        let slip = [0, 1].map(|t| {
            relative.dot(self.tangents[t]) + self.tangent_turn[t][0].dot(*w1)
                - self.tangent_turn[t][1].dot(*w2)
                + self.slide[t]
        });
        let a = self.drag[0] - (self.grip[0] * slip[0] - self.grip[1] * slip[1]);
        let b = self.drag[1] - (self.grip[2] * slip[1] - self.grip[1] * slip[0]);
        let size = (a * a + b * b).sqrt();
        let scale = size.simd_gt(limit).select(limit / size, Lane::ONE);
        let drag = [a * scale, b * scale];
        for t in 0..2 {
            let d = drag[t] - self.drag[t];
            self.drag[t] = drag[t];
            *v1 = v1.push(self.tangent_yields[t][0], d);
            *v2 = v2.push(self.tangent_yields[t][1], -d);
            *w1 = w1.push(self.tangent_give[t][0], d);
            *w2 = w2.push(self.tangent_give[t][1], -d);
        }
    }

    /// Fin d'un sous-pas : ajoute les efforts au total du tick.
    #[inline(always)]
    pub fn tally(&mut self) {
        for p in &mut self.points[..usize::from(self.count)] {
            p.total += p.load;
        }
        for t in 0..2 {
            self.drag_total[t] += self.drag[t];
        }
    }

    /// Rend aux points qui viennent de cogner leur vitesse de rebond.
    pub fn bounce(&mut self, motions: &mut [Motion]) {
        if !self.bouncy {
            return;
        }
        let [mut v1, mut w1] = velocities(motions, self.bodies[0]);
        let [mut v2, mut w2] = velocities(motions, self.bodies[1]);
        for p in &mut self.points[..usize::from(self.count)] {
            let relative =
                v1.sub(v2).dot(self.normal) + p.turn[0].dot(w1) - p.turn[1].dot(w2) + p.bounce;
            let hit = p.bounce.simd_lt(Lane::ZERO) & p.total.simd_gt(Lane::ZERO);
            let load = (p.load - p.mass * relative).max(Lane::ZERO);
            let d = hit.select(load - p.load, Lane::ZERO);
            p.load += d;
            p.total += d;
            v1 = v1.push(self.yields[0], d);
            v2 = v2.push(self.yields[1], -d);
            w1 = w1.push(p.give[0], d);
            w2 = w2.push(p.give[1], -d);
        }
        store(motions, self.bodies[0], v1, w1);
        store(motions, self.bodies[1], v2, w2);
    }

    /// Les efforts, un appui à la fois, dans l'ordre reçu.
    pub fn outputs(&self) -> impl Iterator<Item = ContactOutput> + '_ {
        let loads = self.points.map(|p| p.load.to_array());
        let totals = self.points.map(|p| p.total.to_array());
        let tangent = self.drag.map(|d| d.to_array());
        let tangent_total = self.drag_total.map(|d| d.to_array());
        let twist = self.twist.to_array();
        (0..usize::from(self.lanes)).map(move |i| {
            let t = tangent.map(|t| t[i]);
            ContactOutput {
                load: loads.map(|l| l[i]),
                total: totals.map(|l| l[i]),
                tangent: t,
                tangent_total: tangent_total.map(|t| t[i]),
                drag: self.tangents[0].lane(i) * t[0] + self.tangents[1].lane(i) * t[1],
                twist: twist[i],
            }
        })
    }
}
