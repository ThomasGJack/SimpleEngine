//! Une corde qui passe par des poulies : un seul élément, quel que soit le nombre de brins.
//!
//! Les brins sont tendus d'un point de tangence à l'autre, l'arc posé sur chaque réa compte dans la
//! longueur, et la tension passe d'un brin au suivant aux pertes des roulements près. Un palan à
//! quatre brins tire donc exactement le quart de la charge, sans point qui défile sur les réas.

use glam::{DMat3, DVec3};

use crate::skyline::Skyline;
use crate::web::{Chain, Hold, Law, Site, Web, couple, outer};

/// Vitesse de défilement (m/s) où le frottement d'une poulie est établi.
const ROLLING: f64 = 0.02;

/// Poulie sur le chemin d'une corde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    /// Centre.
    pub hold: Hold,
    /// Axe, dans le repère du corps qui la porte (ou du monde).
    pub axis: DVec3,
    /// Rayon où passe l'axe de la corde (m).
    pub radius: f64,
    /// Sens de rotation autour de l'axe quand la corde avance.
    pub side: f64,
    /// Frottement équivalent des roulements : la tension est multipliée par `exp(µ·angle)`.
    pub friction: f64,
    /// Points de tangence, entrée puis sortie, à la fin du dernier pas.
    pub tangents: [DVec3; 2],
    /// Centre et axe dans le monde à la fin du dernier pas.
    pub center: DVec3,
    /// Axe dans le monde.
    pub turned: DVec3,
}

/// Corde passée dans des poulies (ou tendue droit, sans poulie).
#[derive(Debug, Clone, PartialEq)]
pub struct Reeve {
    /// Les deux bouts.
    pub ends: [Hold; 2],
    /// Poulies, dans l'ordre.
    pub wheels: Vec<Wheel>,
    /// Loi de la corde.
    pub law: Law,
    /// Longueur sans effort (m).
    pub rest: f64,
    /// Part de la section encore entière ; zéro : coupée.
    pub whole: f64,
    /// Tension de chaque brin (N).
    pub tension: Vec<f64>,
    /// Longueur géométrique au dernier pas (m) ; zéro : inconnue.
    pub length: f64,
    /// Bouts et points de tangence, dans l'ordre, à la fin du dernier pas.
    pub points: Vec<DVec3>,
    /// Longueur déroulée au second bout, là où est le treuil, pendant le pas (m).
    fed: f64,
    /// Plus forte tension au dernier pas (N).
    held: f64,
    /// Part de la tension du premier brin gardée par chacun.
    share: Vec<f64>,
    spans: Vec<f64>,
}

/// Géométrie d'un passage : pour chaque brin, départ, direction, longueur ; et longueur totale.
struct Path {
    spans: Vec<(DVec3, DVec3, f64)>,
    length: f64,
    angles: Vec<f64>,
}

/// Point du cercle où arrive (`sign` = sens) ou d'où part (`sign` = −sens) un brin venu de `from`.
fn tangent(from: DVec3, center: DVec3, axis: DVec3, radius: f64, sign: f64) -> DVec3 {
    let away = from - center;
    let flat = away - axis * axis.dot(away);
    let far = flat.length();
    if far <= radius {
        return center + flat.normalize_or(axis.any_orthonormal_vector()) * radius;
    }
    let e = flat / far;
    let cos = radius / far;
    let sin = (1.0 - cos * cos).sqrt();
    center + (e * cos + axis.cross(e) * (sign * sin)) * radius
}

impl Wheel {
    /// Sens dans lequel la corde tourne autour d'une poulie en `center`, d'axe `axis`, quand elle
    /// vient de `before` et repart vers `after`.
    #[must_use]
    pub fn side(before: DVec3, center: DVec3, after: DVec3, axis: DVec3) -> f64 {
        let turn = (center - before).cross(after - center).dot(axis);
        if turn < 0.0 { -1.0 } else { 1.0 }
    }
}

impl Reeve {
    /// Corde de longueur `rest` entre `ends`, par `wheels`.
    #[must_use]
    pub fn new(ends: [Hold; 2], wheels: Vec<Wheel>, law: Law, rest: f64) -> Self {
        let strands = wheels.len() + 1;
        Self {
            ends,
            wheels,
            law,
            rest,
            whole: 1.0,
            tension: vec![0.0; strands],
            length: 0.0,
            points: Vec::new(),
            fed: 0.0,
            held: 0.0,
            share: vec![1.0; strands],
            spans: vec![0.0; strands],
        }
    }

    /// Corde ordinaire à la même place, coupée là où elle tirait le plus.
    #[must_use]
    pub fn fall(&self) -> Chain {
        let mut chain = Chain::line(&self.points, self.law, Some(self.rest));
        let worst = (0..self.tension.len())
            .max_by(|a, b| self.tension[*a].total_cmp(&self.tension[*b]))
            .unwrap_or(0);
        if self.cut()
            && let Some(s) = chain.segments.get_mut(2 * worst)
        {
            s.whole = 0.0;
        }
        chain.renew();
        chain
    }

    /// Déroule (`metres` > 0) ou enroule la corde au second bout, avant un pas.
    pub fn feed(&mut self, metres: f64) {
        let rest = (self.rest + metres).max(1e-3);
        self.fed = rest - self.rest;
        self.rest = rest;
    }

    /// Prend la corde par l'autre bout.
    pub fn turn_round(&mut self) {
        self.ends.reverse();
        self.wheels.reverse();
        for w in &mut self.wheels {
            w.side = -w.side;
            w.tangents.reverse();
        }
        self.points.reverse();
        self.tension.reverse();
    }

    /// Points à dessiner : brins droits (ou qui pendent, corde molle) et arcs sur les poulies.
    #[must_use]
    pub fn outline(&self) -> Vec<DVec3> {
        let mut out = Vec::new();
        let slack = (self.rest - self.length).max(0.0) / self.tension.len() as f64;
        let spans = self.points.as_chunks::<2>().0;
        for (i, [a, b]) in spans.iter().enumerate() {
            if i > 0
                && let Some(w) = self.wheels.get(i - 1)
            {
                // Arc de la sortie du brin précédent à l'entrée de celui-ci.
                let from = spans[i - 1][1];
                let (r, center) = (w.radius, w.center);
                let (p, q) = (from - center, *a - center);
                let axis = p.cross(q).normalize_or(w.turned);
                let axis = if axis.dot(w.turned) * w.side < 0.0 {
                    -axis
                } else {
                    axis
                };
                let turn = axis.dot(p.cross(q)).atan2(p.dot(q));
                let turn = if turn < -0.5 {
                    turn + std::f64::consts::TAU
                } else {
                    turn.max(0.0)
                };
                let n = (turn / 0.35).ceil() as usize;
                for k in 1..n {
                    let q = glam::DQuat::from_axis_angle(axis, turn * k as f64 / n as f64);
                    out.push(center + (q * p).normalize_or_zero() * r);
                }
            }
            let span = a.distance(*b);
            let depth = (0.375 * span * slack.min(span)).sqrt();
            let n = if depth > 0.01 { 12 } else { 1 };
            for k in 0..=n {
                let t = f64::from(k) / f64::from(n);
                out.push(a.lerp(*b, t) - DVec3::Y * (4.0 * depth * t * (1.0 - t)));
            }
        }
        out
    }

    /// Coupée ?
    #[must_use]
    pub fn cut(&self) -> bool {
        self.whole <= 0.0
    }

    /// Plus forte tension (N).
    #[must_use]
    pub fn most(&self) -> f64 {
        self.tension.iter().fold(0.0, |m, t| m.max(*t))
    }

    /// Fait lâcher les brins trop tendus. Rend `true` quand la corde casse.
    pub fn wear(&mut self) -> bool {
        if self.cut() || self.most() <= self.law.strength * self.whole * 0.99 {
            return false;
        }
        self.whole -= 1.0 / self.law.strands;
        if self.whole < 0.5 / self.law.strands {
            self.whole = 0.0;
        }
        self.cut()
    }

    /// Tire-t-elle autant qu'elle peut, bien au-delà de sa rupture ?
    pub(crate) fn is_overstretched(&self) -> bool {
        !self.cut() && self.most() >= self.law.most * self.whole * 0.99
    }

    /// Casse d'un coup.
    pub(crate) fn snap(&mut self) {
        self.whole = 0.0;
    }

    fn path(&self, ends: [DVec3; 2], wheels: &[(DVec3, DVec3)]) -> Path {
        let n = wheels.len();
        // Entrée et sortie de chaque poulie, affinées en alternance.
        let mut points = Vec::with_capacity(2 * n + 2);
        points.push(ends[0]);
        points.extend(wheels.iter().flat_map(|w| [w.0, w.0]));
        points.push(ends[1]);
        for _ in 0..if n > 1 { 5 } else { 1 } {
            for (i, ((center, axis), w)) in wheels.iter().zip(&self.wheels).enumerate() {
                points[2 * i + 1] = tangent(points[2 * i], *center, *axis, w.radius, w.side);
                points[2 * i + 2] = tangent(points[2 * i + 3], *center, *axis, w.radius, -w.side);
            }
        }
        let mut length = 0.0;
        let spans = points
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| {
                let away = p[1] - p[0];
                let far = away.length();
                length += far;
                (p[0], away / far.max(1e-9), far)
            })
            .collect();
        let angles = wheels
            .iter()
            .zip(&self.wheels)
            .enumerate()
            .map(|(i, ((center, axis), w))| {
                let (a, b) = (points[2 * i + 1] - center, points[2 * i + 2] - center);
                let turn = (w.side * axis.dot(a.cross(b))).atan2(a.dot(b));
                // La corde qui quitte la poulie ne fait pas un tour de plus.
                let turn = if turn < -0.5 {
                    turn + std::f64::consts::TAU
                } else {
                    turn.max(0.0)
                };
                length += turn * w.radius;
                turn
            })
            .collect();
        Path {
            spans,
            length,
            angles,
        }
    }
}

impl Web {
    fn wheels(&self, reeve: &Reeve, h: f64) -> Vec<(DVec3, DVec3)> {
        let axis = |w: &Wheel| match w.hold {
            Hold::Body(b, _) => self.turn_of(b as usize) * w.axis,
            _ => w.axis,
        };
        reeve
            .wheels
            .iter()
            .map(|w| (self.reached(w.hold, h), axis(w)))
            .collect()
    }

    /// Longueur que prend maintenant une corde passée dans ses poulies (m).
    #[must_use]
    pub fn reeved_length(&mut self, reeve: &Reeve) -> f64 {
        let axis = |w: &Wheel| match w.hold {
            Hold::Body(b, _) => self.bodies[b as usize].turn * w.axis,
            _ => w.axis,
        };
        let wheels: Vec<_> = reeve
            .wheels
            .iter()
            .map(|w| (self.place(w.hold), axis(w)))
            .collect();
        reeve
            .path(reeve.ends.map(|e| self.place(e)), &wheels)
            .length
    }

    pub(crate) fn pull_reeves(&mut self, m: &mut Skyline, h: f64, last: bool) {
        let mut reeves = std::mem::take(&mut self.reeves);
        for reeve in reeves.iter_mut().filter(|r| !r.cut()) {
            let wheels = self.wheels(reeve, h);
            let path = reeve.path(reeve.ends.map(|e| self.reached(e, h)), &wheels);
            let law = &reeve.law;
            let strain = path.length / reeve.rest - 1.0;
            let rate = if reeve.length > 0.0 {
                (strain - (reeve.length / (reeve.rest - reeve.fed) - 1.0)) / h
            } else {
                0.0
            };
            let mean = path
                .spans
                .iter()
                .zip(&reeve.share)
                .fold(1e-9, |sum, (s, share)| sum + s.2 * share)
                / path.spans.iter().fold(1e-9, |sum, s| sum + s.2);
            let delay = law.delay(reeve.held, reeve.rest);
            let (pull, slope) = law.pull(strain, rate, delay, h);
            let part = reeve.whole / mean;
            let (pull, slope) = (pull * part, slope * part / reeve.rest);
            let pull = if strain > 0.0 { pull } else { 0.0 };
            let pull = pull.max(0.0);
            // Endroits où tirent les brins : les bouts et le centre de chaque poulie.
            let mut holds = Vec::with_capacity(reeve.wheels.len() + 2);
            holds.push(reeve.ends[0]);
            holds.extend(reeve.wheels.iter().map(|w| w.hold));
            holds.push(reeve.ends[1]);
            let sites: Vec<Site> = holds.iter().map(|e| self.site(*e)).collect();
            let mut along = vec![DVec3::ZERO; sites.len()];
            for (i, ((_, unit, far), share)) in path.spans.iter().zip(&reeve.share).enumerate() {
                let tension = pull * share;
                reeve.tension[i] = tension;
                along[i] += *unit * *share;
                along[i + 1] -= *unit * *share;
                // Poids du brin, porté par ses deux bouts.
                let weight = self.gravity * (0.5 * law.mass * far);
                for s in [i, i + 1] {
                    couple(m, sites[s], Site::Fixed, &DMat3::ZERO, weight);
                }
                let across = (DMat3::IDENTITY - outer(*unit, *unit)) * (tension / far.max(1e-3));
                couple(m, sites[i], sites[i + 1], &across, *unit * tension);
            }
            if pull > 0.0 {
                m.tie(&sites, &along, slope);
            }
            if last {
                reeve.points.clear();
                for (from, unit, far) in &path.spans {
                    reeve.points.extend([*from, *from + *unit * *far]);
                }
                for (hold, along) in holds.iter().zip(&along) {
                    if let Hold::Body(b, local) = hold {
                        let arm = self.turn_of(*b as usize) * *local;
                        let force = *along * pull * self.part();
                        let felt = &mut self.bodies[*b as usize].felt;
                        felt[0] += force;
                        felt[1] += arm.cross(force);
                    }
                }
                for (i, w) in reeve.wheels.iter_mut().enumerate() {
                    let (from, unit, far) = path.spans[i];
                    (w.center, w.turned) = wheels[i];
                    w.tangents = [from + unit * far, path.spans[i + 1].0];
                }
                // La corde qui défile vers un brin y est retenue par la poulie qu'elle passe.
                if reeve.length > 0.0 {
                    let mut flow = -reeve.fed / h;
                    for (i, span) in path.spans.iter().enumerate().skip(1).rev() {
                        // Longueur sans effort qui s'ajoute à ce brin.
                        flow += (span.2 - reeve.spans[i]) / h - span.2 * rate;
                        let drag = reeve.wheels[i - 1].friction * path.angles[i - 1];
                        reeve.share[i] = drag * (flow / ROLLING).tanh();
                    }
                    let mut sum = 0.0;
                    for share in reeve.share.iter_mut().skip(1) {
                        sum += *share;
                        *share = sum.exp();
                    }
                }
                for (old, span) in reeve.spans.iter_mut().zip(&path.spans) {
                    *old = span.2;
                }
                reeve.length = path.length;
                reeve.fed = 0.0;
                reeve.held = reeve.most();
            }
        }
        self.reeves = reeves;
    }

    /// Endroits reliés par une corde à poulies, pour la forme de la matrice.
    pub(crate) fn reeved_sites(&self) -> Vec<Vec<Site>> {
        let line = |r: &Reeve| {
            let wheels = r.wheels.iter().map(|w| w.hold);
            let holds = std::iter::once(r.ends[0]).chain(wheels).chain([r.ends[1]]);
            holds.map(|e| self.site(e)).collect()
        };
        self.reeves.iter().map(line).collect()
    }
}
