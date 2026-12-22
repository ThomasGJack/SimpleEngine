//! Voies ferrées : une courbe lisse par des points, parcourue à l'abscisse (m).

use std::sync::Arc;

use bevy_ecs::component::Component;
use bevy_ecs::resource::Resource;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Écart entre deux points de la courbe calculée (m).
const STEP: f32 = 0.5;
/// Points d'une voie, au plus.
pub const MAX_RAIL_POINTS: usize = 4096;
/// Longueur d'une voie, au plus (m).
const MAX_LENGTH: f32 = 50_000.0;

/// Voie ferrée posée dans la scène : les trains y roulent.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawTrack")]
pub struct RailTrack {
    /// Points de passage, dessus du rail (m, repère du monde).
    pub points: Vec<Vec3>,
    /// La voie boucle sur elle-même.
    pub closed: bool,
    /// Écartement des rails (m) ; 1,435 pour la voie normale.
    pub gauge: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTrack {
    points: Vec<Vec3>,
    #[serde(default)]
    closed: bool,
    #[serde(default = "standard")]
    gauge: f32,
}

fn standard() -> f32 {
    1.435
}

impl TryFrom<RawTrack> for RailTrack {
    type Error = String;

    fn try_from(raw: RawTrack) -> Result<Self, String> {
        Self::new(raw.points, raw.closed, raw.gauge)
    }
}

impl RailTrack {
    /// Voie vérifiée.
    ///
    /// # Errors
    /// Trop peu ou trop de points, points confondus, écartement hors bornes.
    pub fn new(points: Vec<Vec3>, closed: bool, gauge: f32) -> Result<Self, String> {
        let least = if closed { 3 } else { 2 };
        if points.len() < least || points.len() > MAX_RAIL_POINTS {
            return Err(format!(
                "une voie {} a {least} à {MAX_RAIL_POINTS} points, {} reçus",
                if closed { "en boucle" } else { "ouverte" },
                points.len()
            ));
        }
        if !(0.3..=3.0).contains(&gauge) {
            return Err(format!("`gauge` vaut {gauge}, 0,3 à 3 m attendu"));
        }
        let mut length = 0.0;
        for (i, pair) in points.windows(2).enumerate() {
            let d = pair[0].distance(pair[1]);
            if !d.is_finite() || d < 0.1 {
                return Err(format!(
                    "les points {i} et {} de la voie sont confondus ou invalides, 0,1 m d'écart au moins",
                    i + 1
                ));
            }
            length += d;
        }
        if length > MAX_LENGTH {
            return Err(format!(
                "voie de {length:.0} m, {MAX_LENGTH:.0} m au plus : la couper en plusieurs voies"
            ));
        }
        Ok(Self {
            points,
            closed,
            gauge,
        })
    }
}

/// Voie calculée : points réguliers et abscisses.
#[derive(Debug, Clone, PartialEq)]
pub struct Rail {
    /// Empreinte de la voie : la même sur le serveur et chez le client.
    pub id: u32,
    /// Longueur (m).
    pub length: f32,
    /// Elle boucle.
    pub closed: bool,
    /// Écartement (m).
    pub gauge: f32,
    /// Points et abscisses.
    samples: Vec<(Vec3, f32)>,
}

/// Point d'une spline de Catmull-Rom centripète (aucune boucle parasite).
fn spline(p: [Vec3; 4], u: f32) -> Vec3 {
    let knot = |a: Vec3, b: Vec3| a.distance(b).sqrt().max(1e-3);
    let t1 = knot(p[0], p[1]);
    let t2 = t1 + knot(p[1], p[2]);
    let t3 = t2 + knot(p[2], p[3]);
    let t = t1 + (t2 - t1) * u;
    let mix = |a: Vec3, b: Vec3, ta: f32, tb: f32| a + (b - a) * ((t - ta) / (tb - ta));
    let (a1, a2, a3) = (
        mix(p[0], p[1], 0.0, t1),
        mix(p[1], p[2], t1, t2),
        mix(p[2], p[3], t2, t3),
    );
    let (b1, b2) = (mix(a1, a2, 0.0, t2), mix(a2, a3, t1, t3));
    mix(b1, b2, t1, t2)
}

impl Rail {
    /// Calcule la courbe d'une voie.
    #[must_use]
    pub fn new(track: &RailTrack) -> Self {
        let p = &track.points;
        let n = p.len();
        let get = |i: isize| -> Vec3 {
            if track.closed {
                p[i.rem_euclid(n as isize) as usize]
            } else if i < 0 {
                p[0] * 2.0 - p[1]
            } else if i as usize >= n {
                p[n - 1] * 2.0 - p[n - 2]
            } else {
                p[i as usize]
            }
        };
        let spans = if track.closed { n } else { n - 1 };
        let mut samples = vec![(p[0], 0.0f32)];
        let mut length = 0.0;
        for i in 0..spans as isize {
            let around = [get(i - 1), get(i), get(i + 1), get(i + 2)];
            let count = (around[1].distance(around[2]) / STEP).ceil().max(1.0) as u32;
            for k in 1..=count {
                let next = spline(around, k as f32 / count as f32);
                let last = samples.last().map_or(next, |s| s.0);
                length += last.distance(next);
                samples.push((next, length));
            }
        }
        // FNV-1a sur les bits des points.
        let mut id = 0x811c_9dc5u32;
        let bits = p
            .iter()
            .flat_map(|v| [v.x, v.y, v.z])
            .chain([track.gauge, f32::from(u8::from(track.closed))]);
        for b in bits {
            for byte in b.to_bits().to_le_bytes() {
                id = (id ^ u32::from(byte)).wrapping_mul(0x0100_0193);
            }
        }
        Self {
            id: id.max(1),
            length,
            closed: track.closed,
            gauge: track.gauge,
            samples,
        }
    }

    /// Abscisse ramenée sur la voie.
    #[must_use]
    pub fn wrap(&self, s: f32) -> f32 {
        if self.closed {
            s.rem_euclid(self.length)
        } else {
            s.clamp(0.0, self.length)
        }
    }

    /// Point de la voie. Au-delà d'un bout, la voie se prolonge tout droit.
    #[must_use]
    pub fn at(&self, s: f32) -> Vec3 {
        let inside = self.wrap(s);
        let i = self
            .samples
            .partition_point(|(_, at)| *at <= inside)
            .clamp(1, self.samples.len() - 1);
        let ((a, sa), (b, sb)) = (self.samples[i - 1], self.samples[i]);
        let point = a + (b - a) * ((inside - sa) / (sb - sa).max(1e-6));
        if self.closed {
            point
        } else {
            point + (b - a).normalize_or_zero() * (s - inside)
        }
    }

    /// Direction de la voie vers les abscisses croissantes.
    #[must_use]
    pub fn tangent(&self, s: f32) -> Vec3 {
        (self.at(s + 0.5) - self.at(s - 0.5)).normalize_or(Vec3::NEG_Z)
    }

    /// Courbure (1/m), positive quand la voie tourne à gauche vers les abscisses croissantes.
    #[must_use]
    pub fn curvature(&self, s: f32) -> f32 {
        const REACH: f32 = 6.0;
        let (a, b) = (self.tangent(s - REACH), self.tangent(s + REACH));
        let (a, b) = (Vec3::new(a.x, 0.0, a.z), Vec3::new(b.x, 0.0, b.z));
        a.cross(b).y.atan2(a.dot(b)) / (2.0 * REACH)
    }

    /// Abscisse du point de la voie le plus proche de `p`, et sa distance.
    #[must_use]
    pub fn nearest(&self, p: Vec3) -> (f32, f32) {
        let mut best = (0.0, f32::MAX);
        for pair in self.samples.windows(2) {
            let ((a, sa), (b, sb)) = (pair[0], pair[1]);
            let d = b - a;
            let u = ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
            let gap = p.distance_squared(a + d * u);
            if gap < best.1 {
                best = (sa + (sb - sa) * u, gap);
            }
        }
        (best.0, best.1.sqrt())
    }

    /// Points réguliers de la voie, pour la dessiner.
    #[must_use]
    pub fn samples(&self) -> &[(Vec3, f32)] {
        &self.samples
    }
}

/// Voies de la scène, calculées une fois.
#[derive(Resource, Debug, Clone, Default)]
pub struct Rails(pub Vec<Arc<Rail>>);
