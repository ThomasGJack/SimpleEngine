//! Tracé de la route : courbe lisse par les points, inclinaison des virages, projection.
//!
//! La route est échantillonnée tous les [`STEP`] mètres. Tout le reste (sol, maillage,
//! pilotes, tours) lit ces échantillons : deux machines qui ont les mêmes points ont donc
//! exactement la même route.

use std::collections::HashMap;

use glam::{DVec3, Vec2, Vec3};

use crate::RaceError;

/// Pas entre deux échantillons (m).
pub const STEP: f32 = 2.0;
/// Bord roulable de chaque côté de la chaussée (m).
pub const SHOULDER: f32 = 1.5;
/// Pente la plus raide acceptée (30 %).
const MAX_SLOPE: f32 = 0.3;
const CELL: f32 = 16.0;
/// Longueur maximale d'une route (m) : au-delà, son modèle ne tiendrait pas en mémoire.
const MAX_LENGTH: f32 = 30_000.0;
/// Éloignement maximal d'un point (m), par axe.
const MAX_COORDINATE: f64 = 1_000_000.0;
/// Largeurs acceptées à un point (m).
const NODE_WIDTH: std::ops::RangeInclusive<f32> = 4.0..=40.0;
/// Inclinaison maximale imposée à un point (radians) : 45°.
const MAX_NODE_BANK: f32 = std::f32::consts::FRAC_PI_4;

/// Point de contrôle du tracé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    /// Position du milieu de la route dans le monde (m).
    pub position: DVec3,
    /// Largeur de la chaussée (m).
    pub width: f32,
    /// Inclinaison imposée (radians), positive quand le bord droit est plus haut.
    pub bank: Option<f32>,
}

/// Le même point, mesuré depuis l'origine de la route.
struct Knot {
    position: Vec3,
    width: f32,
    bank: Option<f32>,
}

/// Points mesurés depuis `origin`.
fn knots(nodes: &[Node], origin: DVec3) -> Vec<Knot> {
    let knot = |n: &Node| Knot {
        position: (n.position - origin).as_vec3(),
        width: n.width,
        bank: n.bank,
    };
    nodes.iter().map(knot).collect()
}

/// Origine d'une route : le centre du monde s'il est proche, sinon un point rond près d'elle
/// (phase 113). Tout ce qui décrit la route se mesure de là, sur de petits nombres.
#[must_use]
pub fn origin_of(nodes: &[Node]) -> DVec3 {
    nodes
        .first()
        .map_or(DVec3::ZERO, |n| se_ecs::local_origin(n.position))
}

/// Échantillon de la route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// Milieu de la chaussée.
    pub position: Vec3,
    /// Sens de la route, unitaire (x, z).
    pub dir: Vec2,
    /// Distance depuis le départ (m).
    pub s: f32,
    /// Demi-largeur de la chaussée (m).
    pub half: f32,
    /// Courbure signée (1/m), positive dans un virage à droite.
    pub curvature: f32,
    /// Inclinaison (radians), positive quand le bord droit est plus haut.
    pub bank: f32,
}

impl Sample {
    /// Direction de la droite de la route (x, z).
    #[must_use]
    pub fn right(&self) -> Vec2 {
        right_of(self.dir)
    }

    /// Point du sol à `lateral` m du milieu (positif : à droite).
    #[must_use]
    pub fn at(&self, lateral: f32) -> Vec3 {
        let r = self.right() * lateral;
        self.position + Vec3::new(r.x, lateral * self.bank.tan(), r.y)
    }

    /// Lacet d'un véhicule qui suit la route.
    #[must_use]
    pub fn yaw(&self) -> f32 {
        yaw_of(self.dir)
    }
}

/// Droite d'une direction horizontale (x, z).
#[must_use]
pub fn right_of(dir: Vec2) -> Vec2 {
    Vec2::new(-dir.y, dir.x)
}

/// Lacet (0 : vers −Z) d'une direction horizontale (x, z).
#[must_use]
pub fn yaw_of(dir: Vec2) -> f32 {
    (-dir.x).atan2(-dir.y)
}

/// Place d'un point par rapport à la route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    /// Distance depuis le départ (m).
    pub s: f32,
    /// Écart au milieu (m), positif à droite.
    pub lateral: f32,
    /// Distance au milieu de la route (m), y compris au-delà des bouts d'une route ouverte.
    pub distance: f32,
    /// Route à cet endroit (interpolée).
    pub sample: Sample,
}

/// Route complète.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// Point du monde d'où se mesurent les échantillons ([`origin_of`]).
    pub origin: DVec3,
    /// Échantillons, dans le sens de la course.
    pub samples: Vec<Sample>,
    /// Longueur (m), retour au départ compris pour un circuit.
    pub length: f32,
    /// Circuit fermé.
    pub closed: bool,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

impl Track {
    /// Construit la route qui passe par `nodes`. `max_bank` (radians) borne l'inclinaison
    /// calculée des virages.
    ///
    /// # Errors
    /// Trop peu de points, route trop courte, virage trop serré, pente trop raide ou route
    /// qui se croise ; le message dit près de quel point.
    pub fn build(nodes: &[Node], closed: bool, max_bank: f32) -> Result<Self, RaceError> {
        let track = Self::build_unchecked(nodes, closed, max_bank)?;
        track.check(&knots(nodes, track.origin))?;
        Ok(track)
    }

    /// Comme [`Track::build`], sans refuser une route trop serrée, trop raide ou croisée :
    /// pour afficher un tracé en cours de modification.
    ///
    /// # Errors
    /// Trop peu de points, points confondus ou route trop courte.
    pub fn build_unchecked(nodes: &[Node], closed: bool, max_bank: f32) -> Result<Self, RaceError> {
        let min = if closed { 3 } else { 2 };
        if nodes.len() < min {
            return Err(RaceError::Track(format!(
                "{} point(s) de tracé, il en faut au moins {min}",
                nodes.len()
            )));
        }
        if nodes.len() > crate::MAX_POINTS {
            return Err(RaceError::Track(format!(
                "{} points de tracé, {} au plus",
                nodes.len(),
                crate::MAX_POINTS
            )));
        }
        let origin = origin_of(nodes);
        let places = nodes;
        let nodes = &knots(nodes, origin)[..];
        let mut length = 0.0;
        for (i, n) in nodes.iter().enumerate() {
            if !(NODE_WIDTH.contains(&n.width) && n.bank.unwrap_or(0.0).abs() <= MAX_NODE_BANK) {
                return Err(RaceError::Track(format!(
                    "point {i} : largeur {} m et inclinaison {:.0}° ; de {} à {} m, et {:.0}° au plus",
                    n.width,
                    n.bank.unwrap_or(0.0).to_degrees(),
                    NODE_WIDTH.start(),
                    NODE_WIDTH.end(),
                    MAX_NODE_BANK.to_degrees()
                )));
            }
            let next = (i + 1) % nodes.len();
            if !closed && next == 0 {
                break;
            }
            if !n.position.is_finite()
                || flat(n.position).distance(flat(nodes[next].position)) < 5.0
            {
                return Err(RaceError::Track(format!(
                    "les points {i} et {next} sont confondus (5 m d'écart au moins)"
                )));
            }
            length += n.position.distance(nodes[next].position);
            if places[i].position.abs().max_element() > MAX_COORDINATE || length > MAX_LENGTH {
                return Err(RaceError::Track(format!(
                    "route trop longue ou trop loin au point {i} : {:.0} km de route et {:.0} km \
                     du centre au plus",
                    MAX_LENGTH / 1000.0,
                    MAX_COORDINATE / 1000.0
                )));
            }
        }
        let fine = spline(nodes, closed);
        let mut samples = resample(&fine, closed);
        if samples.len() < 20 {
            return Err(RaceError::Track(format!(
                "route de {} m, il faut au moins 40 m",
                samples.len() as f32 * STEP
            )));
        }
        let length = shape(&mut samples, closed);
        bank(&mut samples, nodes, closed, max_bank);
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, s) in samples.iter().enumerate() {
            cells
                .entry(cell(flat(s.position)))
                .or_default()
                .push(i as u32);
        }
        Ok(Self {
            origin,
            samples,
            length,
            closed,
            cells,
        })
    }

    fn check(&self, nodes: &[Knot]) -> Result<(), RaceError> {
        let near = |p: Vec3| {
            nodes
                .iter()
                .enumerate()
                .min_by(|a, b| {
                    a.1.position
                        .distance_squared(p)
                        .total_cmp(&b.1.position.distance_squared(p))
                })
                .map_or(0, |(i, _)| i)
        };
        let count = self.samples.len();
        for (i, a) in self.samples.iter().enumerate() {
            let radius = 1.0 / a.curvature.abs().max(1e-6);
            let min = a.half + 4.0;
            if radius < min {
                return Err(RaceError::Track(format!(
                    "virage de {radius:.0} m de rayon près du point {}, il faut au moins {min:.0} m \
                     pour cette largeur : écarter les points voisins",
                    near(a.position)
                )));
            }
            let next = if i + 1 < count {
                i + 1
            } else if self.closed {
                0
            } else {
                continue;
            };
            let slope = (self.samples[next].position.y - a.position.y).abs() / STEP;
            if slope > MAX_SLOPE {
                return Err(RaceError::Track(format!(
                    "pente de {:.0} % près du point {}, {:.0} % au plus : rapprocher les hauteurs",
                    slope * 100.0,
                    near(a.position),
                    MAX_SLOPE * 100.0
                )));
            }
            // Deux morceaux éloignés le long de la route ne doivent pas se toucher.
            for j in self.around(flat(a.position), 48.0) {
                let b = &self.samples[j];
                let clear = a.half + b.half + 2.0 * SHOULDER + 5.0;
                if self.gap(a.s, b.s) > clear * 2.5
                    && flat(a.position).distance(flat(b.position)) < clear
                {
                    return Err(RaceError::Track(format!(
                        "la route se croise ou se touche entre les points {} et {} : les écarter \
                         ({clear:.0} m entre les milieux)",
                        near(a.position),
                        near(b.position)
                    )));
                }
            }
        }
        Ok(())
    }

    /// Place d'un véhicule en `position` dans le monde.
    #[must_use]
    pub fn locate(&self, position: DVec3) -> Projection {
        self.project(flat((position - self.origin).as_vec3()))
    }

    /// Distance le long de la route entre deux positions (le plus court sur un circuit).
    #[must_use]
    pub fn gap(&self, a: f32, b: f32) -> f32 {
        let d = (a - b).abs();
        if self.closed {
            d.min(self.length - d)
        } else {
            d
        }
    }

    /// Avance signée de `from` à `to` : entre −longueur/2 et +longueur/2 sur un circuit.
    #[must_use]
    pub fn advance(&self, from: f32, to: f32) -> f32 {
        let d = to - from;
        if !self.closed {
            return d;
        }
        (d + self.length * 0.5).rem_euclid(self.length) - self.length * 0.5
    }

    /// Ramène une distance dans la route.
    #[must_use]
    pub fn wrap(&self, s: f32) -> f32 {
        if self.closed {
            s.rem_euclid(self.length)
        } else {
            s.clamp(0.0, self.length)
        }
    }

    /// Route à la distance `s` du départ (interpolée).
    #[must_use]
    pub fn sample(&self, s: f32) -> Sample {
        let s = self.wrap(s);
        let step = self.step();
        let i = ((s / step) as usize).min(self.samples.len() - 1);
        let t = (s / step - i as f32).clamp(0.0, 1.0);
        let j = if i + 1 < self.samples.len() {
            i + 1
        } else if self.closed {
            0
        } else {
            i
        };
        let mut out = mix(&self.samples[i], &self.samples[j], t);
        out.s = s;
        out
    }

    /// Pas exact entre deux échantillons (m).
    #[must_use]
    pub fn step(&self) -> f32 {
        let gaps = if self.closed {
            self.samples.len()
        } else {
            self.samples.len() - 1
        };
        self.length / gaps as f32
    }

    /// Échantillons dont le milieu est à moins de `radius` (à une case près) de `p`.
    fn around(&self, p: Vec2, radius: f32) -> impl Iterator<Item = usize> + '_ {
        let (cx, cz) = cell(p);
        let r = (radius / CELL).ceil() as i32;
        (cx - r..=cx + r)
            .flat_map(move |x| (cz - r..=cz + r).map(move |z| (x, z)))
            .filter_map(|c| self.cells.get(&c))
            .flatten()
            .map(|&i| i as usize)
    }

    /// Place de `p` par rapport à la route la plus proche, si elle est à moins de `radius` m.
    #[must_use]
    pub fn project_within(&self, p: Vec2, radius: f32) -> Option<Projection> {
        let (i, d2) = self
            .around(p, radius)
            .map(|i| (i, flat(self.samples[i].position).distance_squared(p)))
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))?;
        (d2 <= (radius + STEP).powi(2)).then(|| self.refine(i, p))
    }

    /// Place de `p` par rapport à la route la plus proche.
    #[must_use]
    pub fn project(&self, p: Vec2) -> Projection {
        self.project_within(p, CELL * 2.0).unwrap_or_else(|| {
            let mut best = (0, f32::MAX);
            for (i, s) in self.samples.iter().enumerate() {
                let d = flat(s.position).distance_squared(p);
                if d < best.1 {
                    best = (i, d);
                }
            }
            self.refine(best.0, p)
        })
    }

    fn refine(&self, i: usize, p: Vec2) -> Projection {
        let count = self.samples.len();
        let before = if i > 0 {
            Some(i - 1)
        } else {
            self.closed.then(|| count - 1)
        };
        let after = if i + 1 < count {
            Some(i + 1)
        } else {
            self.closed.then_some(0)
        };
        let mut best: Option<Projection> = None;
        for (a, b) in [(before, Some(i)), (Some(i), after)] {
            let (Some(a), Some(b)) = (a, b) else { continue };
            let (from, to) = (&self.samples[a], &self.samples[b]);
            let (pa, pb) = (flat(from.position), flat(to.position));
            let along = pb - pa;
            let t = ((p - pa).dot(along) / along.length_squared().max(1e-6)).clamp(0.0, 1.0);
            let mut sample = mix(from, to, t);
            sample.s = self.wrap(from.s + t * self.step());
            let offset = p - flat(sample.position);
            let distance = offset.length();
            if best.is_none_or(|old| distance < old.distance) {
                best = Some(Projection {
                    s: sample.s,
                    lateral: offset.dot(sample.right()),
                    distance,
                    sample,
                });
            }
        }
        best.unwrap_or(Projection {
            s: self.samples[i].s,
            lateral: 0.0,
            distance: flat(self.samples[i].position).distance(p),
            sample: self.samples[i],
        })
    }

    /// Rayon du virage le plus serré (m).
    #[must_use]
    pub fn tightest_radius(&self) -> f32 {
        let k = self
            .samples
            .iter()
            .fold(0.0f32, |m, s| m.max(s.curvature.abs()));
        1.0 / k.max(1e-4)
    }

    /// Dénivelé (m) entre le point le plus bas et le plus haut.
    #[must_use]
    pub fn climb(&self) -> f32 {
        let (lo, hi) = self
            .samples
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), s| {
                (lo.min(s.position.y), hi.max(s.position.y))
            });
        hi - lo
    }

    /// Boîte (x, z) qui contient la route.
    #[must_use]
    pub fn bounds(&self) -> (Vec2, Vec2) {
        self.samples
            .iter()
            .fold((Vec2::MAX, Vec2::MIN), |(lo, hi), s| {
                (lo.min(flat(s.position)), hi.max(flat(s.position)))
            })
    }
}

fn flat(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}

fn cell(p: Vec2) -> (i32, i32) {
    ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
}

fn mix(a: &Sample, b: &Sample, t: f32) -> Sample {
    Sample {
        position: a.position.lerp(b.position, t),
        dir: a.dir.lerp(b.dir, t).normalize_or(a.dir),
        s: a.s,
        half: a.half + (b.half - a.half) * t,
        curvature: a.curvature + (b.curvature - a.curvature) * t,
        bank: a.bank + (b.bank - a.bank) * t,
    }
}

/// Courbe de Catmull-Rom centripète (sans boucle ni pointe) : positions et demi-largeurs.
fn spline(nodes: &[Knot], closed: bool) -> Vec<(Vec3, f32)> {
    let n = nodes.len() as i32;
    let get = |i: i32| -> (Vec3, f32) {
        if closed {
            let node = &nodes[i.rem_euclid(n) as usize];
            (node.position, node.width * 0.5)
        } else if i < 0 {
            // Prolonge les bouts d'une route ouverte.
            (
                nodes[0].position * 2.0 - nodes[1].position,
                nodes[0].width * 0.5,
            )
        } else if i >= n {
            let last = nodes.len() - 1;
            (
                nodes[last].position * 2.0 - nodes[last - 1].position,
                nodes[last].width * 0.5,
            )
        } else {
            (nodes[i as usize].position, nodes[i as usize].width * 0.5)
        }
    };
    let segments = if closed { n } else { n - 1 };
    let mut out = Vec::new();
    for i in 0..segments {
        let p = [get(i - 1), get(i), get(i + 1), get(i + 2)];
        let knot = |a: Vec3, b: Vec3| a.distance(b).sqrt().max(1e-3);
        let t1 = knot(p[0].0, p[1].0);
        let t2 = t1 + knot(p[1].0, p[2].0);
        let t3 = t2 + knot(p[2].0, p[3].0);
        let steps = (p[1].0.distance(p[2].0) / 0.5).ceil().max(4.0) as i32;
        for k in 0..steps {
            let f = k as f32 / steps as f32;
            let t = t1 + (t2 - t1) * f;
            let lerp = |a: Vec3, b: Vec3, ta: f32, tb: f32| {
                a * ((tb - t) / (tb - ta)) + b * ((t - ta) / (tb - ta))
            };
            let a1 = lerp(p[0].0, p[1].0, 0.0, t1);
            let a2 = lerp(p[1].0, p[2].0, t1, t2);
            let a3 = lerp(p[2].0, p[3].0, t2, t3);
            let b1 = lerp(a1, a2, 0.0, t2);
            let b2 = lerp(a2, a3, t1, t3);
            let smooth = f * f * (3.0 - 2.0 * f);
            out.push((lerp(b1, b2, t1, t2), p[1].1 + (p[2].1 - p[1].1) * smooth));
        }
    }
    if closed {
        out.push(get(0));
    } else {
        out.push(get(n - 1));
    }
    out
}

/// Échantillons à distance égale (mesurée à plat).
fn resample(fine: &[(Vec3, f32)], closed: bool) -> Vec<Sample> {
    let mut along = vec![0.0f32];
    for w in fine.windows(2) {
        let last = along[along.len() - 1];
        along.push(last + flat(w[0].0).distance(flat(w[1].0)));
    }
    let total = along[along.len() - 1];
    let gaps = (total / STEP).round().max(1.0) as usize;
    let count = if closed { gaps } else { gaps + 1 };
    let mut j = 0;
    (0..count)
        .map(|i| {
            let target = total * i as f32 / gaps as f32;
            while j + 2 < along.len() && along[j + 1] < target {
                j += 1;
            }
            let t = ((target - along[j]) / (along[j + 1] - along[j]).max(1e-6)).clamp(0.0, 1.0);
            Sample {
                position: fine[j].0.lerp(fine[j + 1].0, t),
                dir: Vec2::Y,
                s: 0.0,
                half: fine[j].1 + (fine[j + 1].1 - fine[j].1) * t,
                curvature: 0.0,
                bank: 0.0,
            }
        })
        .collect()
}

/// Remplit direction, distance et courbure ; rend la longueur.
fn shape(samples: &mut [Sample], closed: bool) -> f32 {
    let n = samples.len();
    let at = |i: isize| -> usize {
        if closed {
            i.rem_euclid(n as isize) as usize
        } else {
            i.clamp(0, n as isize - 1) as usize
        }
    };
    let points: Vec<Vec2> = samples.iter().map(|s| flat(s.position)).collect();
    let gaps = if closed { n } else { n - 1 };
    let length: f32 = (0..gaps)
        .map(|i| points[i].distance(points[at(i as isize + 1)]))
        .sum();
    let step = length / gaps as f32;
    let dirs: Vec<Vec2> = (0..n as isize)
        .map(|i| (points[at(i + 1)] - points[at(i - 1)]).normalize_or(Vec2::Y))
        .collect();
    let raw: Vec<f32> = (0..n as isize)
        .map(|i| {
            let (a, b) = (at(i - 1), at(i + 1));
            let gap = if closed { 2.0 } else { (b - a) as f32 };
            (dirs[b] - dirs[a]).dot(right_of(dirs[i as usize])) / (gap * step)
        })
        .collect();
    for (i, s) in samples.iter_mut().enumerate() {
        s.dir = dirs[i];
        s.s = i as f32 * step;
        s.curvature = (-1..=1).map(|k| raw[at(i as isize + k)]).sum::<f32>() / 3.0;
    }
    length
}

/// Inclinaison : celle du point s'il en impose une, sinon celle qui aide à tourner.
fn bank(samples: &mut [Sample], nodes: &[Knot], closed: bool, max_bank: f32) {
    let n = samples.len();
    let at = |i: isize| -> Option<usize> {
        if closed {
            Some(i.rem_euclid(n as isize) as usize)
        } else {
            usize::try_from(i).ok().filter(|&i| i < n)
        }
    };
    // Plein devers sous 60 m de rayon ; le bord droit monte dans un virage à gauche.
    let mut wanted: Vec<f32> = samples
        .iter()
        .map(|s| -max_bank * (s.curvature * 60.0).clamp(-1.0, 1.0))
        .collect();
    for node in nodes {
        let Some(imposed) = node.bank else { continue };
        for (s, w) in samples.iter().zip(&mut wanted) {
            let d = flat(s.position).distance(flat(node.position));
            let t = (1.0 - d / 50.0).clamp(0.0, 1.0);
            let t = t * t * (3.0 - 2.0 * t);
            *w += (imposed - *w) * t;
        }
    }
    // Lissé sur 32 m : la route se tord doucement.
    for (i, s) in samples.iter_mut().enumerate() {
        let (mut sum, mut weight) = (0.0, 0.0);
        for k in -8isize..=8 {
            if let Some(j) = at(i as isize + k) {
                let w = 9.0 - k.abs() as f32;
                sum += wanted[j] * w;
                weight += w;
            }
        }
        s.bank = sum / weight;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn node(x: f32, y: f32, z: f32) -> Node {
        Node {
            position: Vec3::new(x, y, z).as_dvec3(),
            width: 12.0,
            bank: None,
        }
    }

    /// Cercle de `radius` m parcouru vers la gauche.
    pub(crate) fn circle(radius: f32) -> Track {
        let nodes: Vec<Node> = (0..12)
            .map(|i| {
                let a = -(i as f32) / 12.0 * std::f32::consts::TAU;
                node(radius * a.cos(), 0.0, radius * a.sin())
            })
            .collect();
        Track::build(&nodes, true, 0.15).unwrap()
    }

    #[test]
    fn circle_has_the_right_length_curvature_and_bank() {
        let t = circle(100.0);
        assert!((t.length - 628.0).abs() < 6.0, "{}", t.length);
        for s in &t.samples {
            // Tourne à gauche : courbure négative, bord droit (extérieur) plus haut.
            assert!((s.curvature + 0.01).abs() < 0.002, "{}", s.curvature);
            assert!(s.bank > 0.05 && s.bank <= 0.15, "{}", s.bank);
            assert!(s.at(5.0).y > s.at(-5.0).y);
        }
    }

    #[test]
    fn projection_finds_distance_and_side() {
        let t = circle(100.0);
        let s = t.sample(120.0);
        let p = s.at(3.0);
        let proj = t.project(flat(p));
        assert!((proj.s - 120.0).abs() < 0.3, "{}", proj.s);
        assert!((proj.lateral - 3.0).abs() < 0.05, "{}", proj.lateral);
        assert!(t.project(Vec2::new(900.0, 0.0)).distance > 700.0);
        assert!((t.advance(t.length - 5.0, 5.0) - 10.0).abs() < 1e-3);
        assert!((t.advance(5.0, t.length - 5.0) + 10.0).abs() < 1e-3);
    }

    #[test]
    fn yaw_matches_the_vehicle_convention() {
        // Lacet 0 vers −Z, droite vers +X.
        assert!(yaw_of(Vec2::new(0.0, -1.0)).abs() < 1e-6);
        assert_eq!(right_of(Vec2::new(0.0, -1.0)), Vec2::new(1.0, 0.0));
    }

    #[test]
    fn impossible_tracks_say_where() {
        let short = Track::build(&[node(0.0, 0.0, 0.0)], true, 0.1).unwrap_err();
        assert!(short.to_string().contains("au moins 3"), "{short}");
        // Un huit se croise.
        let eight: Vec<Node> = (0..16)
            .map(|i| {
                let a = i as f32 / 16.0 * std::f32::consts::TAU;
                node(150.0 * a.sin(), 0.0, 90.0 * (2.0 * a).sin())
            })
            .collect();
        let err = Track::build(&eight, true, 0.1).unwrap_err();
        assert!(err.to_string().contains("se croise"), "{err}");
        let steep = [
            node(0.0, 0.0, 0.0),
            node(0.0, 80.0, -100.0),
            node(0.0, 80.0, -200.0),
        ];
        let err = Track::build(&steep, false, 0.1).unwrap_err();
        assert!(err.to_string().contains("pente"), "{err}");
    }

    #[test]
    fn open_road_keeps_its_ends() {
        let t = Track::build(
            &[
                node(0.0, 1.0, 0.0),
                node(0.0, 2.0, -150.0),
                node(60.0, 1.0, -300.0),
            ],
            false,
            0.1,
        )
        .unwrap();
        assert!(t.sample(0.0).position.distance(Vec3::new(0.0, 1.0, 0.0)) < 0.1);
        assert!(
            t.sample(1e6)
                .position
                .distance(Vec3::new(60.0, 1.0, -300.0))
                < 0.1
        );
        // Un point du tracé reste sur la route.
        assert!(t.project(Vec2::new(0.0, -150.0)).distance < 0.2);
    }
}
