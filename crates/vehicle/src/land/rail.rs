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
    /// Aiguillages posés vers cette voie, à son début et à sa fin, là où elle se détache
    /// d'une autre. Sans effet ailleurs.
    #[serde(skip_serializing_if = "closed_points")]
    pub switched: [bool; 2],
}

fn closed_points(switched: &[bool; 2]) -> bool {
    *switched == [false; 2]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTrack {
    points: Vec<Vec3>,
    #[serde(default)]
    closed: bool,
    #[serde(default = "standard")]
    gauge: f32,
    #[serde(default)]
    switched: [bool; 2],
}

fn standard() -> f32 {
    1.435
}

impl TryFrom<RawTrack> for RailTrack {
    type Error = String;

    fn try_from(raw: RawTrack) -> Result<Self, String> {
        let mut track = Self::new(raw.points, raw.closed, raw.gauge)?;
        track.switched = raw.switched;
        Ok(track)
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
            switched: [false; 2],
        })
    }
}

/// Passage d'une voie à une autre, vu depuis la première.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Join {
    /// Abscisse sur cette voie (m).
    pub at: f32,
    /// Sens de marche qui peut le prendre (1 ou −1, abscisses croissantes ou non).
    pub way: f32,
    /// Voie atteinte ([`Rail::id`]).
    pub to: u32,
    /// Abscisse où l'on y arrive (m).
    pub to_at: f32,
    /// Sens de marche sur la voie atteinte.
    pub to_way: f32,
    /// Écart de la voie atteinte (m), positif à gauche dans le sens de la marche.
    pub side: f32,
    /// L'aiguillage est posé vers elle.
    pub switched: bool,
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
    /// Voies qui s'en détachent ou qu'elle rejoint.
    pub joins: Vec<Join>,
    /// Points et abscisses.
    samples: Arc<[(Vec3, f32)]>,
}

/// Écart entre un bout de voie et la voie voisine sous lequel les deux se rejoignent (m).
const TOUCH: f32 = 0.6;
/// Cosinus du plus grand angle d'un aiguillage : au-delà, les voies se croisent.
const ALIGNED: f32 = 0.93;
/// Deux aiguilles plus proches que cela se choisissent ensemble (m).
const SAME_PLACE: f32 = 0.5;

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
            joins: Vec::new(),
            samples: samples.into(),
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
        self.closest(p, Vec3::ONE)
    }

    /// Comme [`Self::nearest`], vu de dessus.
    #[must_use]
    pub fn nearest_flat(&self, p: Vec3) -> (f32, f32) {
        self.closest(p, Vec3::new(1.0, 0.0, 1.0))
    }

    fn closest(&self, p: Vec3, axes: Vec3) -> (f32, f32) {
        let mut best = (0.0, f32::MAX);
        for pair in self.samples.windows(2) {
            let ((a, sa), (b, sb)) = (pair[0], pair[1]);
            let (a, b, p) = (a * axes, b * axes, p * axes);
            let d = b - a;
            let u = ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
            let gap = p.distance_squared(a + d * u);
            if gap < best.1 {
                best = (sa + (sb - sa) * u, gap);
            }
        }
        (best.0, best.1.sqrt())
    }

    /// Joint d'about : la voie s'arrête en `s` dans le sens `way`.
    fn ends_at(&self, s: f32, way: f32) -> bool {
        !self.closed
            && if way > 0.0 {
                s >= self.length - SAME_PLACE
            } else {
                s <= SAME_PLACE
            }
    }

    /// Un train peut continuer au-delà du bout `way` (−1 début, 1 fin).
    #[must_use]
    pub fn goes_on(&self, way: f32) -> bool {
        self.closed
            || self
                .joins
                .iter()
                .any(|j| j.way == way && self.ends_at(j.at, way))
    }

    /// Voie prise en avançant de `run` mètres depuis `from` dans le sens `way` : distance
    /// jusqu'à l'aiguille et passage choisi. `hand` : 1 à gauche, −1 à droite, 0 comme
    /// l'aiguillage est posé. `None` : la voie continue.
    #[must_use]
    pub fn turnout(&self, from: f32, way: f32, run: f32, hand: i8) -> Option<(f32, Join)> {
        let far = |at: f32| {
            let d = (at - from) * way;
            if self.closed {
                d.rem_euclid(self.length)
            } else {
                d
            }
        };
        let near = |limit: f32, after: f32| {
            self.joins
                .iter()
                .filter(move |j| j.way == way)
                .map(move |j| (far(j.at), *j))
                .filter(move |(d, _)| *d >= after && *d < limit)
        };
        let mut after = 0.0;
        loop {
            let first = near(run, after).map(|(d, _)| d).min_by(f32::total_cmp)?;
            let here: Vec<(f32, Join)> = near(first + SAME_PLACE, first).collect();
            let stay = !here.iter().any(|(_, j)| self.ends_at(j.at, way));
            let side = |c: &Option<(f32, Join)>| c.map_or(0.0, |(_, j)| j.side);
            let mut choices: Vec<Option<(f32, Join)>> = here.into_iter().map(Some).collect();
            if stay {
                choices.push(None);
            }
            let chosen = match hand {
                0 => choices
                    .iter()
                    .find(|c| c.is_some_and(|(_, j)| j.switched))
                    .or_else(|| {
                        choices
                            .iter()
                            .min_by(|a, b| side(a).abs().total_cmp(&side(b).abs()))
                    }),
                h => choices
                    .iter()
                    .max_by(|a, b| (side(a) * f32::from(h)).total_cmp(&(side(b) * f32::from(h)))),
            };
            if let Some(Some(join)) = chosen {
                return Some(*join);
            }
            after = first + SAME_PLACE;
        }
    }

    /// Points réguliers de la voie, pour la dessiner.
    #[must_use]
    pub fn samples(&self) -> &[(Vec3, f32)] {
        &self.samples
    }
}

/// Trouve les aiguillages : un bout de voie posé sur une autre voie, dans son alignement.
/// `switched` : aiguilles posées de chaque voie.
pub fn connect(rails: &mut [Rail], switched: &[[bool; 2]]) {
    let mut found: Vec<Vec<Join>> = vec![Vec::new(); rails.len()];
    let add = |list: &mut Vec<Join>, join: Join| {
        let same = |j: &Join| {
            j.to == join.to
                && j.way == join.way
                && (j.at - join.at).abs() < TOUCH
                && (j.to_at - join.to_at).abs() < TOUCH
        };
        match list.iter_mut().find(|j| same(j)) {
            Some(old) => old.switched |= join.switched,
            None => list.push(join),
        }
    };
    for (b, branch) in rails.iter().enumerate().filter(|(_, r)| !r.closed) {
        for end in 0..2 {
            let (at, inward) = if end == 0 {
                (0.0, 1.0)
            } else {
                (branch.length, -1.0)
            };
            let foot = branch.at(at);
            let ahead = (branch.at(at + inward) - foot).normalize_or_zero();
            for (m, main) in rails.iter().enumerate() {
                if m == b || (main.gauge - branch.gauge).abs() > 0.01 {
                    continue;
                }
                let (mut on, gap) = main.nearest(foot);
                let along = main.tangent(on).dot(ahead);
                if gap > TOUCH || along.abs() < ALIGNED {
                    continue;
                }
                if !main.closed {
                    if on < SAME_PLACE {
                        on = 0.0;
                    } else if on > main.length - SAME_PLACE {
                        on = main.length;
                    }
                }
                let way = along.signum();
                let side = (1..=12)
                    .map(|k| {
                        let d = 5.0 * k as f32;
                        let gap = branch.at(at + inward * d) - main.at(on + way * d);
                        (main.tangent(on + way * d) * way).cross(gap).y
                    })
                    .find(|side| side.abs() > 0.3)
                    .unwrap_or(0.0);
                let switched = switched.get(b).is_some_and(|s| s[end]);
                add(
                    &mut found[m],
                    Join {
                        at: on,
                        way,
                        to: branch.id,
                        to_at: at,
                        to_way: inward,
                        side,
                        switched,
                    },
                );
                add(
                    &mut found[b],
                    Join {
                        at,
                        way: -inward,
                        to: main.id,
                        to_at: on,
                        to_way: -way,
                        side: 0.0,
                        switched: false,
                    },
                );
            }
        }
    }
    for (rail, joins) in rails.iter_mut().zip(found) {
        rail.joins = joins;
    }
}

/// Voies de la scène, calculées une fois.
#[derive(Resource, Debug, Clone, Default)]
pub struct Rails(pub Vec<Arc<Rail>>);
