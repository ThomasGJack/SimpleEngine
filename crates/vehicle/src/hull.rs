//! Enveloppe d'un véhicule : sa forme de collision, tirée de son modèle 3D.
//!
//! La caisse est coupée à quelques hauteurs ; chaque coupe donne un contour convexe vu de
//! dessus, et le volume entre deux contours relie leurs sommets un à un. Les roues (sauf d'une
//! moto) et les rétroviseurs ne comptent pas. Le serveur calcule l'enveloppe, le conducteur la
//! reçoit avec le véhicule : tous deux se heurtent à la même forme.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use bevy_ecs::component::Component;
use glam::{Quat, Vec2, Vec3};
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer, ShapePart3d, Shared, SolidShape};
use serde::{Deserialize, Serialize};

use crate::damage::parts::{Layout, Named, Role, named};
use crate::error::VehicleError;
use crate::flat;
use crate::params::{VehicleKind, VehicleParams};
use crate::solid::default_collider;

/// Sommets d'un contour, un par direction.
pub const SIDES: usize = 28;
/// Contours d'une enveloppe au plus : un camion a des marches qu'une voiture n'a pas.
pub const MAX_RINGS: usize = 12;
/// Contours au-delà desquels un écart de moins de [`TOO_FAR`] est accepté.
const USUAL_RINGS: usize = 8;
/// Écart (m) qui se voit.
const TOO_FAR: f32 = 0.04;
/// Coupes essayées avant de garder les plus utiles.
const SLICES: usize = 40;
/// Écart (m) entre l'enveloppe et les coupes sous lequel un contour de plus ne sert à rien.
const CLOSE_ENOUGH: f32 = 0.012;
/// Relief (m) en dessous duquel une face est droite.
const SAME_FACE: f32 = 0.003;
/// Taille d'une enveloppe au plus (m).
const LARGEST: f32 = 400.0;

/// Directions (x, z) des sommets : serrées autour des flancs et des bouts, presque droits et
/// longs, où un sommet de moins couperait le galbe.
fn ways() -> &'static [Vec2; SIDES] {
    /// Degrés depuis le flanc, dans un quart de tour ; les mêmes depuis le bout.
    const QUARTER: [f32; SIDES / 4] = [0.0, 6.0, 16.0, 32.0, 58.0, 74.0, 84.0];
    static WAYS: std::sync::OnceLock<[Vec2; SIDES]> = std::sync::OnceLock::new();
    WAYS.get_or_init(|| {
        std::array::from_fn(|i| {
            let way = Vec2::from_angle(QUARTER[i % QUARTER.len()].to_radians());
            // Quarts de tour exacts : les côtés d'une boîte le sont aussi.
            match i / QUARTER.len() {
                0 => way,
                1 => way.perp(),
                2 => -way,
                _ => -way.perp(),
            }
        })
    })
}

/// Contour convexe à une hauteur donnée.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Ring {
    /// Hauteur, dans le repère du véhicule (m).
    pub y: f32,
    /// Sommets (x, z), le plus loin dans chacune des directions.
    pub points: [Vec2; SIDES],
}

impl Ring {
    /// Contour de `points`. `None` s'il n'y en a pas.
    #[must_use]
    pub fn around(y: f32, points: &[Vec2]) -> Option<Self> {
        points.first()?;
        let corner = |d: Vec2| {
            let far = points.iter().map(|p| p.dot(d)).fold(f32::MIN, f32::max);
            // Une face droite est tenue en son milieu : ses deux bouts se valent, et deux
            // coupes voisines se correspondent sommet par sommet.
            let side = d.perp();
            let (mut left, mut right) = ((f32::MAX, Vec2::ZERO), (f32::MIN, Vec2::ZERO));
            for p in points.iter().filter(|p| p.dot(d) >= far - SAME_FACE) {
                let along = p.dot(side);
                if along < left.0 {
                    left = (along, *p);
                }
                if along > right.0 {
                    right = (along, *p);
                }
            }
            (left.1 + right.1) * 0.5
        };
        Some(Self {
            y,
            points: ways().map(corner),
        })
    }

    /// Contour déjà mis en forme : un sommet par direction, dans l'ordre.
    fn ready(y: f32, points: &[Vec2]) -> Option<Self> {
        let points: [Vec2; SIDES] = points.try_into().ok()?;
        let kept = points.iter().zip(ways()).all(|(p, d)| {
            let d = *d;
            let far = points.iter().map(|p| p.dot(d)).fold(f32::MIN, f32::max);
            p.dot(d) >= far - 2.0 * SAME_FACE
        });
        kept.then_some(Self { y, points })
    }

    fn between(&self, other: &Self, y: f32) -> Self {
        let t = ((y - self.y) / (other.y - self.y).max(1e-6)).clamp(0.0, 1.0);
        Self {
            y,
            points: std::array::from_fn(|i| self.points[i].lerp(other.points[i], t)),
        }
    }

    fn reach(&self) -> [f32; SIDES] {
        std::array::from_fn(|i| self.points[i].dot(ways()[i]))
    }
}

/// Enveloppe de collision d'un véhicule. Calculée d'après son modèle ; celle qu'un auteur
/// écrit lui-même, sans `model`, est gardée telle quelle.
#[derive(Component, Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "RawHull")]
pub struct VehicleHull {
    /// Modèle d'où elle vient, vide si elle est écrite à la main.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// Contours, de bas en haut.
    rings: Shared<Ring>,
    #[serde(skip)]
    ready: Ready,
}

/// [`VehicleHull`] telle qu'elle est écrite.
#[derive(Deserialize)]
struct RawHull {
    #[serde(default)]
    model: String,
    rings: Vec<RawRing>,
}

#[derive(Deserialize)]
struct RawRing {
    y: f32,
    points: Vec<Vec2>,
}

impl TryFrom<RawHull> for VehicleHull {
    type Error = VehicleError;

    fn try_from(raw: RawHull) -> Result<Self, VehicleError> {
        let mut rings = Vec::with_capacity(raw.rings.len());
        for r in &raw.rings {
            let small = |v: f32| v.abs() <= LARGEST;
            let fine = small(r.y) && r.points.iter().all(|p| small(p.x) && small(p.y));
            if !fine || r.points.len() < 3 || r.points.len() > 256 {
                return Err(VehicleError::Invalid(format!(
                    "VehicleHull : chaque contour demande 3 à 256 points [x, z] à moins de \
                     {LARGEST} m, reçu {} point(s) à la hauteur {}",
                    r.points.len(),
                    r.y
                )));
            }
            rings.extend(Ring::ready(r.y, &r.points).or_else(|| Ring::around(r.y, &r.points)));
        }
        Self::of_rings(raw.model, rings)
    }
}

impl PartialEq for VehicleHull {
    fn eq(&self, other: &Self) -> bool {
        self.model == other.model && self.rings == other.rings
    }
}

/// Mètres perdus à l'avant et à l'arrière, au bit près.
type Lost = (u32, u32);

/// Ce qui est gardé : pour quel écrasement, et les formes.
type Kept = BTreeMap<Lost, Arc<Vec<SolidShape>>>;

/// Formes déjà construites pour le monde physique, avec la carrosserie écrasée d'autant.
#[derive(Clone, Default)]
struct Ready(Arc<Mutex<Kept>>, Arc<OnceLock<Whole>>);

/// Ce que l'on demande sans cesse à une forme, calculé une fois.
struct Whole {
    outline: [Vec2; SIDES],
    bounds: (Vec3, Vec3),
    reach: f32,
    around: Option<SolidShape>,
}

impl std::fmt::Debug for Ready {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ready")
    }
}

impl VehicleHull {
    fn of_rings(model: String, rings: Vec<Ring>) -> Result<Self, VehicleError> {
        let rising = rings.windows(2).all(|w| w[1].y - w[0].y > 1e-3);
        if !(2..=2 * MAX_RINGS).contains(&rings.len()) || !rising {
            return Err(VehicleError::Invalid(format!(
                "VehicleHull : il faut 2 à {} contours, du plus bas au plus haut, reçu les \
                 hauteurs {:?}",
                2 * MAX_RINGS,
                rings.iter().map(|r| r.y).collect::<Vec<_>>()
            )));
        }
        Ok(Self {
            model,
            rings: rings.into(),
            ready: Ready::default(),
        })
    }

    /// Boîte des dimensions déclarées, pour un véhicule sans modèle. Gardée en mémoire : deux
    /// véhicules de mêmes dimensions partagent la même, et ses formes déjà construites.
    #[must_use]
    pub fn of_params(params: &VehicleParams) -> Self {
        static KNOWN: Mutex<BTreeMap<[u32; 6], VehicleHull>> = Mutex::new(BTreeMap::new());
        /// Boîtes gardées au plus.
        const MOST: usize = 256;
        let shape = default_collider(params);
        let half = match shape.shape {
            ColliderShape3d::Box { half_extents } => half_extents,
            _ => Vec3::new(params.width(), 1.0, params.length()) * 0.5,
        };
        let [x, y, z] = half.to_array().map(f32::to_bits);
        let [a, b, c] = shape.offset.to_array().map(f32::to_bits);
        let key = [x, y, z, a, b, c];
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(hull) = known.get(&key) {
            return hull.clone();
        }
        let (low, high) = (shape.offset - half, shape.offset + half);
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(x, z)| Vec2::new(half.x * x, half.z * z));
        let ring = |y| Ring::around(y, &corners);
        let hull = Self {
            model: String::new(),
            rings: [ring(low.y), ring(high.y)].into_iter().flatten().collect(),
            ready: Ready::default(),
        };
        if known.len() >= MOST {
            known.pop_first();
        }
        known.insert(key, hull.clone());
        hull
    }

    /// Enveloppe d'une caisse dont les triangles sont `body`, au-dessus de la hauteur
    /// `lowest`. `None` si elle n'a pas de volume.
    #[must_use]
    pub fn of_triangles(model: &str, body: &[[Vec3; 3]], lowest: f32) -> Option<Self> {
        let body: Vec<&[Vec3; 3]> = body
            .iter()
            .filter(|t| {
                t.iter()
                    .all(|p| p.is_finite() && p.abs().max_element() < LARGEST)
            })
            .collect();
        let (low, high) = body
            .iter()
            .flat_map(|t| t.iter())
            .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.y), h.max(p.y)));
        let low = low.max(lowest);
        if high - low < 0.05 {
            return None;
        }
        let thick = (high - low) / SLICES as f32;
        let height = |k: usize| low + (k as f32 + 0.5) * thick;
        // Chaque tranche garde tout ce qu'elle contient : une lame de pare-chocs plus mince
        // qu'elle dépasse encore.
        let mut cuts: Vec<Vec<Vec2>> = vec![Vec::new(); SLICES];
        for t in &body {
            for p in t.iter().filter(|p| p.y >= low) {
                let k = ((p.y - low) / thick) as usize;
                cuts[k.min(SLICES - 1)].push(Vec2::new(p.x, p.z));
            }
            let (bottom, top) = t
                .iter()
                .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.y), h.max(p.y)));
            // Les bords des tranches : ce qui la traverse sans y avoir de sommet.
            let first = ((bottom - low) / thick).ceil().max(0.0) as usize;
            for k in first..=SLICES {
                let y = low + k as f32 * thick;
                if y > top {
                    break;
                }
                let before = k.checked_sub(1);
                for k in before.into_iter().chain((k < SLICES).then_some(k)) {
                    slice(t, y, &mut cuts[k]);
                }
            }
        }
        // Une hauteur sans rien (entre deux pièces) prend le contour de celle d'en dessous.
        let mut slices: Vec<Ring> = Vec::with_capacity(SLICES);
        for (k, cut) in cuts.iter().enumerate() {
            let y = height(k);
            let ring = Ring::around(y, cut).or_else(|| slices.last().map(|r| Ring { y, ..*r }));
            slices.extend(ring);
        }
        let mut rings = keep_useful(&slices);
        sharpen(&mut rings, thick, |y| {
            let mut cut = Vec::new();
            for t in &body {
                slice(t, y, &mut cut);
            }
            Ring::around(y, &cut)
        });
        if let [first, .., last] = rings.as_mut_slice() {
            (first.y, last.y) = (low, high);
        }
        for ring in &mut rings {
            // Au dixième de millimètre : un texte court, le même pour tous.
            let short = |v: f32| (v * 1e4).round() / 1e4;
            ring.y = short(ring.y);
            ring.points = ring.points.map(|p| Vec2::new(short(p.x), short(p.y)));
        }
        let hull = Self::of_rings(model.to_owned(), rings).ok()?;
        let widest = hull.outline((0.0, 0.0));
        (flat::area(&flat::convex(&widest)) > 0.01).then_some(hull)
    }

    /// Enveloppe du modèle `path` d'un véhicule, à l'échelle `scale`. Gardée en mémoire.
    /// `None` si le modèle est introuvable, ou si sa forme n'est pas celle du véhicule (ailes
    /// d'un avion, pattes d'un cheval, rotor).
    #[must_use]
    pub fn of_model(path: &str, params: &VehicleParams, scale: Vec3) -> Option<Self> {
        if !follows_model(params) || path.is_empty() {
            return None;
        }
        type Key = (String, [u32; 3], u32, bool, u32);
        type Seen = (Option<SystemTime>, Option<VehicleHull>);
        static KNOWN: Mutex<BTreeMap<Key, Seen>> = Mutex::new(BTreeMap::new());
        /// Enveloppes gardées au plus.
        const MOST: usize = 256;
        let box_ = default_collider(params);
        let lowest = box_.shape.bounds().0.y + box_.offset.y;
        let wheels = params.kind() == VehicleKind::Moto;
        let key = (
            path.to_owned(),
            scale.to_array().map(f32::to_bits),
            lowest.to_bits(),
            wheels,
            ride_height(params).map_or(0, f32::to_bits),
        );
        let date = model_date(path);
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((seen, hull)) = known.get(&key)
            && *seen == date
        {
            return hull.clone();
        }
        let hull = model_bytes(path)
            .and_then(|bytes| {
                let lift = settle_glb(params, &bytes);
                Some((body_triangles(&bytes, wheels).ok()?, lift))
            })
            .and_then(|(mut body, lift)| {
                for p in body.iter_mut().flatten() {
                    *p = (*p + Vec3::Y * lift) * scale;
                }
                Self::of_triangles(path, &body, lowest)
            });
        if known.len() >= MOST {
            known.pop_first();
        }
        known.insert(key, (date, hull.clone()));
        hull
    }

    /// Contours, de bas en haut.
    #[must_use]
    pub fn rings(&self) -> &[Ring] {
        &self.rings
    }

    /// Coins de la boîte qui l'entoure.
    #[must_use]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.whole().bounds
    }

    fn whole(&self) -> &Whole {
        self.ready.1.get_or_init(|| {
            let all: Vec<Vec2> = self.rings.iter().flat_map(|r| r.points).collect();
            let far = all.iter().map(|p| p.length_squared());
            Whole {
                outline: Ring::around(0.0, &all).map_or([Vec2::ZERO; SIDES], |r| r.points),
                bounds: self
                    .rings
                    .iter()
                    .flat_map(|r| r.points.iter().map(|p| Vec3::new(p.x, r.y, p.y)))
                    .fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p))),
                reach: far.fold(0.0, f32::max).sqrt(),
                around: SolidShape::new(&ColliderShape3d::Convex {
                    points: self
                        .rings
                        .iter()
                        .flat_map(|r| r.points.iter().map(|p| Vec3::new(p.x, r.y, p.y)))
                        .collect(),
                })
                .ok(),
            }
        })
    }

    /// Bas et haut (m).
    #[must_use]
    pub fn span(&self) -> (f32, f32) {
        let y = |r: Option<&Ring>| r.map_or(0.0, |r| r.y);
        (y(self.rings.first()), y(self.rings.last()))
    }

    /// Hauteurs de ses contours entre `low` et `high`.
    pub fn heights(&self, low: f32, high: f32) -> impl Iterator<Item = f32> + '_ {
        let all = self.rings.iter().map(|r| r.y);
        all.filter(move |y| *y > low && *y < high)
    }

    /// Coupe à la hauteur `y`.
    #[must_use]
    pub fn section(&self, y: f32, lost: (f32, f32)) -> [Vec2; SIDES] {
        let above = self.rings.iter().position(|r| r.y >= y);
        let ring = match above {
            Some(0) => self.rings[0],
            Some(i) => self.rings[i - 1].between(&self.rings[i], y),
            None => self.rings[self.rings.len() - 1],
        };
        self.shortened(ring.points, lost)
    }

    /// Contour de toute la caisse vue de dessus.
    #[must_use]
    pub fn outline(&self, lost: (f32, f32)) -> [Vec2; SIDES] {
        self.shortened(self.whole().outline, lost)
    }

    /// Ce qui dépasse des tôles écrasées revient à leur niveau.
    fn shortened(&self, mut points: [Vec2; SIDES], (front, rear): (f32, f32)) -> [Vec2; SIDES] {
        if front > 0.0 || rear > 0.0 {
            let (low, high) = self.bounds();
            let (nose, tail) = (low.z + front, high.z - rear);
            for p in &mut points {
                p.y = p.y.clamp(nose, tail.max(nose));
            }
        }
        points
    }

    /// Rayon du disque centré sur le véhicule qui le contient.
    #[must_use]
    pub fn reach(&self) -> f32 {
        self.whole().reach
    }

    /// Contours réunis tant que la caisse reste bombée entre eux : le moins de morceaux possible.
    /// Un petit objet pris dans la face avant serait pincé entre deux tranches minces, qui le
    /// repoussent vers le haut et vers le bas au lieu de l'avant.
    fn lumps(&self) -> Vec<&[Ring]> {
        /// Creux (m) que l'on peut remplir.
        const HOLLOW: f32 = 0.015;
        let reach: Vec<[f32; SIDES]> = self.rings.iter().map(Ring::reach).collect();
        // Le contour `k` touche-t-il l'enveloppe des contours `i` et `j` ?
        let bulges = |i: usize, k: usize, j: usize| {
            let t =
                (self.rings[k].y - self.rings[i].y) / (self.rings[j].y - self.rings[i].y).max(1e-6);
            (0..SIDES)
                .all(|s| reach[i][s] + (reach[j][s] - reach[i][s]) * t <= reach[k][s] + HOLLOW)
        };
        let mut out = Vec::new();
        let mut from = 0;
        while from + 1 < self.rings.len() {
            let mut to = from + 1;
            while to + 1 < self.rings.len()
                && (from..to).all(|i| (i + 1..=to).all(|k| bulges(i, k, to + 1)))
            {
                to += 1;
            }
            out.push(&self.rings[from..=to]);
            from = to;
        }
        out
    }

    /// Morceaux convexes, du bas vers le haut.
    fn parts(&self, lost: (f32, f32)) -> Vec<ColliderShape3d> {
        let corners = |r: &Ring| {
            let mut points = flat::convex(&self.shortened(r.points, lost));
            points.dedup_by(|a, b| a.distance_squared(*b) < 1e-6);
            let y = r.y;
            points.into_iter().map(move |p| Vec3::new(p.x, y, p.y))
        };
        self.lumps()
            .into_iter()
            .map(|lump| ColliderShape3d::Convex {
                points: lump.iter().flat_map(corners).collect(),
            })
            // Une tranche sans épaisseur ne vaut rien, et ferait refuser toutes les autres.
            .filter(|part| SolidShape::new(part).is_ok())
            .collect()
    }

    /// Forme de collision du véhicule dans le monde physique, `lost` mètres d'avant et d'arrière
    /// écrasés.
    #[must_use]
    pub fn collider(&self, lost: (f32, f32)) -> Collider3d {
        let parts: Shared<ShapePart3d> = self
            .parts(lost)
            .into_iter()
            .map(|shape| ShapePart3d {
                shape,
                offset: Vec3::ZERO,
                rotation: Vec3::ZERO,
            })
            .collect();
        Collider3d::new(ColliderShape3d::Compound { parts }).in_layer(CollisionLayer::Vehicle)
    }

    /// Enveloppe de toute la caisse, creux remplis et tôle intacte : si elle ne touche rien, la
    /// caisse non plus. `None` sans volume.
    #[must_use]
    pub fn around(&self) -> Option<&SolidShape> {
        self.whole().around.as_ref()
    }

    /// Morceaux de [`Self::collider`], prêts pour les requêtes.
    #[must_use]
    pub fn solids(&self, lost: (f32, f32)) -> Arc<Vec<SolidShape>> {
        /// Voitures froissées d'un même modèle dont on garde la forme.
        const KEPT: usize = 256;
        let key = (lost.0.to_bits(), lost.1.to_bits());
        let kept = || self.ready.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(parts) = kept().get(&key) {
            return parts.clone();
        }
        // Hors du verrou : les autres voitures du même modèle n'attendent pas.
        let parts = self.parts(lost);
        let parts: Arc<Vec<SolidShape>> = Arc::new(
            parts
                .iter()
                .filter_map(|s| SolidShape::new(s).ok())
                .collect(),
        );
        let mut ready = kept();
        if ready.len() >= KEPT {
            ready.clear();
        }
        ready.insert(key, parts.clone());
        parts
    }
}

/// Garde au sol simulée d'une voiture.
fn ride_height(params: &VehicleParams) -> Option<f32> {
    match params {
        VehicleParams::Car(p) => Some(p.ride_height),
        VehicleParams::RealCar(p) => Some(p.ride_height),
        _ => None,
    }
}

/// Hauteur (m) à ajouter à la caisse pour qu'à l'arrêt ses roues, telles que le modèle les
/// place, touchent le sol : l'origine d'un modèle de Blender n'est pas toujours à la garde au
/// sol simulée.
///
/// `wheels` : hauteur du centre et rayon de chaque roue du modèle. L'image et la forme des
/// chocs partagent ce calcul.
pub fn settle(params: &VehicleParams, wheels: impl Iterator<Item = (f32, f32)>) -> f32 {
    let Some(height) = ride_height(params) else {
        return 0.0;
    };
    let (sum, count) = wheels.fold((0.0, 0.0f32), |(sum, count), (center, radius)| {
        (sum + radius - center - height, count + 1.0)
    });
    (sum / count.max(1.0)).clamp(-0.15, 0.15)
}

/// [`settle`] pour le contenu d'un `.glb`.
#[must_use]
pub fn settle_glb(params: &VehicleParams, glb: &[u8]) -> f32 {
    let layout = Layout::of_glb(glb);
    let wheels = Role::WHEELS
        .iter()
        .filter_map(|role| layout.as_ref()?.places.get(role))
        .map(|p| (p.center().y, ((p.high.y - p.low.y) * 0.5).max(0.05)));
    settle(params, wheels)
}

/// L'enveloppe suit le modèle : tout ce qui a une caisse. Les ailes d'un avion passent
/// au-dessus des petits objets, un rotor tourne et une monture bouge les pattes.
fn follows_model(params: &VehicleParams) -> bool {
    matches!(
        params.kind(),
        VehicleKind::Car | VehicleKind::Moto | VehicleKind::Boat
    )
}

/// Place d'un modèle dans les assets, et date de son fichier.
fn model_file(path: &str) -> Option<std::path::PathBuf> {
    (!path.starts_with('@'))
        .then(|| se_core::declared_asset(path))
        .flatten()
}

/// Date du fichier d'un modèle : un modèle réexporté de Blender pendant la partie est relu.
pub(crate) fn model_date(path: &str) -> Option<SystemTime> {
    model_file(path)?.metadata().ok()?.modified().ok()
}

fn model_bytes(path: &str) -> Option<Vec<u8>> {
    if path.starts_with('@') {
        crate::workshop::model_glb(path)
    } else {
        std::fs::read(model_file(path)?).ok()
    }
}

/// Triangles de la caisse d'un `.glb`, sans ses roues (sauf `wheels`) ni ses rétroviseurs.
///
/// # Errors
/// Fichier illisible.
pub fn body_triangles(bytes: &[u8], wheels: bool) -> Result<Vec<[Vec3; 3]>, String> {
    let gltf = se_anim::glb::open_glb(bytes)?;
    let blob = gltf.blob.as_deref();
    let document = &gltf.document;
    let mut stack: Vec<(gltf::Node<'_>, glam::Mat4)> = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .map(|s| s.nodes().map(|n| (n, glam::Mat4::IDENTITY)).collect())
        .unwrap_or_default();
    let mut out = Vec::new();
    while let Some((node, parent)) = stack.pop() {
        let world = parent * glam::Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|c| (c, world)));
        let Some(mesh) = node.mesh() else { continue };
        let name = node.name().or_else(|| mesh.name()).and_then(named);
        if name.is_some_and(|n| aside(n, wheels)) {
            continue;
        }
        for primitive in mesh.primitives() {
            if primitive.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = primitive.reader(|b| match b.source() {
                gltf::buffer::Source::Bin => blob,
                gltf::buffer::Source::Uri(_) => None,
            });
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let points: Vec<Vec3> = positions
                .map(|p| world.transform_point3(Vec3::from(p)))
                .collect();
            let order: Vec<u32> = reader.read_indices().map_or_else(
                || (0..points.len() as u32).collect(),
                |i| i.into_u32().collect(),
            );
            let at = |i: u32| points.get(i as usize).copied();
            out.extend(
                order
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter_map(|[a, b, c]| Some([at(*a)?, at(*b)?, at(*c)?])),
            );
        }
    }
    Ok(out)
}

/// Pièce qui ne fait pas partie de la caisse.
fn aside(name: Named, wheels: bool) -> bool {
    use crate::damage::parts::Group;
    match name {
        Named::Hub(_) => !wheels,
        Named::One(role) => {
            matches!(role, Role::MirrorL | Role::MirrorR) || role.wheel().is_some() && !wheels
        }
        Named::Several(group) => group == Group::Mirrors || group == Group::Wheels && !wheels,
    }
}

/// Ajoute à `cut` la coupe du triangle `t` à la hauteur `y`.
fn slice(t: &[Vec3; 3], y: f32, cut: &mut Vec<Vec2>) {
    for (p, q) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
        if (p.y <= y) != (q.y <= y) {
            let at = p.lerp(q, (y - p.y) / (q.y - p.y));
            cut.push(Vec2::new(at.x, at.z));
        }
    }
}

/// Une marche (bas de caisse, plateau d'un camion) tombe entre deux coupes voisines : sa
/// hauteur exacte est cherchée, pour ne pas en faire une pente.
fn sharpen(rings: &mut [Ring], thick: f32, cut: impl Fn(f32) -> Option<Ring>) {
    let far = |a: &Ring, b: &Ring| {
        let pairs = a.reach().into_iter().zip(b.reach());
        pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    };
    for i in 1..rings.len() {
        let (mut below, mut above) = (rings[i - 1], rings[i]);
        if above.y - below.y > 1.5 * thick || far(&below, &above) < CLOSE_ENOUGH {
            continue;
        }
        while above.y - below.y > 0.012 {
            let Some(middle) = cut((below.y + above.y) * 0.5) else {
                break;
            };
            // Seule la hauteur est cherchée : les contours gardent tout ce que leur tranche a vu.
            if far(&middle, &below) < far(&middle, &above) {
                below.y = middle.y;
            } else {
                above.y = middle.y;
            }
        }
        // La première coupe et la dernière tiennent les bouts : leur place est fixée ensuite.
        (rings[i - 1], rings[i]) = (below, above);
    }
}

/// Garde les coupes dont l'enveloppe suit le mieux toutes les autres : le moins possible, à
/// moins de [`CLOSE_ENOUGH`], [`MAX_RINGS`] au plus.
fn keep_useful(slices: &[Ring]) -> Vec<Ring> {
    let n = slices.len();
    if n < 3 {
        return slices.to_vec();
    }
    let reach: Vec<[f32; SIDES]> = slices.iter().map(Ring::reach).collect();
    // Pire écart entre les coupes `i` et `j` si rien n'est gardé au milieu.
    let gap = |i: usize, j: usize| {
        let mut worst = 0.0f32;
        for k in i + 1..j {
            let t = (k - i) as f32 / (j - i) as f32;
            for ((a, b), c) in reach[i].iter().zip(&reach[j]).zip(&reach[k]) {
                worst = worst.max((a + (b - a) * t - c).abs());
            }
        }
        worst
    };
    let mut gaps = vec![0.0f32; n * n];
    for i in 0..n {
        for j in i + 1..n {
            gaps[i * n + j] = gap(i, j);
        }
    }
    // Plus petit pire écart pour aller de la première coupe à la coupe `j` en `count` pas.
    let mut best = gaps[..n].to_vec();
    let mut from: Vec<Vec<usize>> = vec![vec![0; n]];
    let needed = |worst: f32, rings: usize| {
        worst > CLOSE_ENOUGH && rings < USUAL_RINGS || worst > TOO_FAR && rings < MAX_RINGS
    };
    while needed(best[n - 1], from.len() + 1) {
        let mut next = vec![f32::MAX; n];
        let mut via = vec![0; n];
        for j in 1..n {
            for i in 0..j {
                let worst = best[i].max(gaps[i * n + j]);
                if worst < next[j] {
                    (next[j], via[j]) = (worst, i);
                }
            }
        }
        best = next;
        from.push(via);
    }
    let mut kept = vec![n - 1];
    let mut at = n - 1;
    for via in from.iter().rev() {
        at = via[at];
        kept.push(at);
    }
    kept.sort_unstable();
    kept.dedup();
    kept.into_iter().map(|k| slices[k]).collect()
}

/// Enveloppe posée dans le repère d'un sol.
#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    /// Forme.
    pub hull: &'a VehicleHull,
    /// Mètres d'avant et d'arrière écrasés.
    pub lost: (f32, f32),
    /// Position du véhicule.
    pub position: Vec3,
    /// Assiette complète.
    pub rotation: Quat,
    /// Lacet seul (radians).
    pub yaw: f32,
}

impl Placed<'_> {
    /// Contour vu de dessus.
    #[must_use]
    pub fn outline(&self) -> [Vec2; SIDES] {
        turned(self.hull.outline(self.lost), self.yaw, self.flat())
    }

    /// Position à plat (x, z).
    #[must_use]
    pub fn flat(&self) -> Vec2 {
        Vec2::new(self.position.x, self.position.z)
    }

    /// La même, déplacée.
    #[must_use]
    pub fn moved(self, by: Vec3) -> Self {
        Self {
            position: self.position + by,
            ..self
        }
    }
}

/// Contour tourné de `yaw` et posé en `at`.
#[must_use]
pub fn turned(points: [Vec2; SIDES], yaw: f32, at: Vec2) -> [Vec2; SIDES] {
    let (sin, cos) = yaw.sin_cos();
    let (right, back) = (Vec2::new(cos, -sin), Vec2::new(sin, cos));
    points.map(|p| at + right * p.x + back * p.y)
}
