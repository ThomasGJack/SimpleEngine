//! Ce qu'une voiture heurte dans le décor : contours tirés des modèles, à la hauteur d'une
//! caisse. Un arbre n'arrête que par son tronc, une arche que par ses pieds.
//!
//! Le serveur et chaque joueur les calculent d'après le même modèle produit par le moteur : ils
//! se heurtent aux mêmes formes.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use glam::{Vec2, Vec3};
use se_ecs::Transform3d;
use se_gen::Model;
use se_vehicle::flat;

use crate::ground::Obstacle;
use crate::props::{PROP_NAMES, prop_model};
use crate::scene::MODEL_DIR;

/// Hauteurs (m) entre lesquelles une carrosserie touche : au-dessus d'un trottoir, sous un toit.
pub const BAND: (f32, f32) = (0.15, 1.35);
/// Coupes dans cette bande.
const CUTS: usize = 7;
/// Matières que l'on traverse.
const LEAVES: [&str; 6] = [
    "feuillage",
    "feuillage_clair",
    "aiguilles",
    "aiguilles_claires",
    "palme",
    "palme_seche",
];

/// Objet du décor, tel que la scène le pose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolidProp {
    /// Modèle du moteur ; `None` : un disque de rayon `radius`.
    model: Option<&'static str>,
    center: Vec2,
    yaw: f32,
    scale: Vec3,
    radius: f32,
}

impl SolidProp {
    /// Objet de modèle `model`, posé en `place` (mesurée depuis l'origine de la route), de rayon
    /// solide déclaré `radius`. `None` si rien n'y arrête une voiture.
    #[must_use]
    pub fn of(model: Option<&str>, place: &Transform3d, radius: f32) -> Option<Self> {
        let name = model.and_then(|path| {
            let name = path.strip_prefix(MODEL_DIR)?.strip_prefix('/')?;
            let name = name.strip_suffix(".glb")?;
            PROP_NAMES.into_iter().find(|n| *n == name)
        });
        (name.is_some() || radius > 0.0).then_some(Self {
            model: name,
            center: Vec2::new(place.translation.x, place.translation.z),
            yaw: place.rotation.y.to_radians(),
            scale: place.scale,
            radius,
        })
    }

    /// Nombres qui la décrivent, au bit près.
    #[must_use]
    pub fn bits(&self) -> [u32; 7] {
        let s = self.scale;
        [
            self.center.x,
            self.center.y,
            self.yaw,
            s.x,
            s.y,
            s.z,
            self.radius,
        ]
        .map(f32::to_bits)
    }

    /// Obstacles que forme cet objet.
    #[must_use]
    pub fn obstacles(&self) -> Vec<Obstacle> {
        let Some(name) = self.model else {
            return vec![Obstacle::round(self.center, self.radius)];
        };
        let (sin, cos) = self.yaw.sin_cos();
        let (right, back) = (Vec2::new(cos, -sin), Vec2::new(sin, cos));
        outlines(name, self.scale.y)
            .iter()
            .filter_map(|outline| {
                let placed: Vec<Vec2> = outline
                    .iter()
                    .map(|p| {
                        self.center + right * (p.x * self.scale.x) + back * (p.y * self.scale.z)
                    })
                    .collect();
                Obstacle::of_outline(&placed)
            })
            .collect()
    }
}

/// Contours au sol du modèle `name` étiré de `tall` en hauteur, avant échelle à plat. Gardés en
/// mémoire.
fn outlines(name: &'static str, tall: f32) -> Arc<Vec<Vec<Vec2>>> {
    type Known = BTreeMap<(&'static str, i32), Arc<Vec<Vec<Vec2>>>>;
    static KNOWN: Mutex<Known> = Mutex::new(BTreeMap::new());
    let step = (tall.clamp(0.05, 50.0) * 10.0).round().max(1.0);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    known
        .entry((name, step as i32))
        .or_insert_with(|| {
            let found = prop_model(name).map(|m| model_outlines(&m, step / 10.0));
            Arc::new(found.unwrap_or_default())
        })
        .clone()
}

/// Contours convexes des morceaux solides de `model`, à hauteur de caisse. Les morceaux qui n'en
/// font qu'un (gradins d'une tribune, fenêtres d'une façade) sont réunis.
#[must_use]
pub fn model_outlines(model: &Model, tall: f32) -> Vec<Vec<Vec2>> {
    let mut found: Vec<Vec<Vec2>> = Vec::new();
    for part in &model.parts {
        if LEAVES.contains(&part.material.name.as_str()) {
            continue;
        }
        for piece in pieces(&part.mesh.positions, &part.mesh.indices) {
            let mut cut = Vec::new();
            for t in &piece {
                let t = t.map(|p| Vec3::new(p.x, p.y * tall, p.z));
                for k in 0..CUTS {
                    let y = BAND.0 + (BAND.1 - BAND.0) * k as f32 / (CUTS - 1) as f32;
                    for (p, q) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        if (p.y <= y) != (q.y <= y) {
                            let at = p.lerp(q, (y - p.y) / (q.y - p.y));
                            cut.push(Vec2::new(at.x, at.z));
                        }
                    }
                }
            }
            let outline = flat::convex(&cut);
            if outline.len() > 2 {
                found.push(outline);
            }
        }
    }
    found.sort_by(|a, b| flat::area(b).total_cmp(&flat::area(a)));
    // Du plus grand au plus petit : chacun rejoint le premier avec lequel il fait bloc.
    let mut kept: Vec<Vec<Vec2>> = Vec::new();
    'next: for outline in found {
        for big in &mut kept {
            let both: Vec<Vec2> = big.iter().chain(&outline).copied().collect();
            let joined = flat::convex(&both);
            let apart = flat::area(big) + flat::area(&outline);
            if flat::area(&joined) <= apart * 1.03 + 0.05 {
                *big = joined;
                continue 'next;
            }
        }
        kept.push(outline);
    }
    kept
}

/// Morceaux d'un maillage qui ne se touchent pas, triangle par triangle.
fn pieces(positions: &[[f32; 3]], indices: &[u32]) -> Vec<Vec<[Vec3; 3]>> {
    let key = |p: &[f32; 3]| p.map(|v| (v * 1000.0).round() as i32);
    // Sommets confondus : le même numéro.
    let mut ids: HashMap<[i32; 3], usize> = HashMap::new();
    let same: Vec<usize> = positions
        .iter()
        .map(|p| {
            let next = ids.len();
            *ids.entry(key(p)).or_insert(next)
        })
        .collect();
    let mut root: Vec<usize> = (0..ids.len()).collect();
    fn top(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    let corners = |t: &[u32; 3]| {
        let at = |i: u32| same.get(i as usize).copied();
        Some([at(t[0])?, at(t[1])?, at(t[2])?])
    };
    let triangles = indices.as_chunks::<3>().0;
    for [a, b, c] in triangles.iter().filter_map(corners) {
        for (x, y) in [(a, b), (b, c)] {
            let (x, y) = (top(&mut root, x), top(&mut root, y));
            root[x.max(y)] = x.min(y);
        }
    }
    let mut out: BTreeMap<usize, Vec<[Vec3; 3]>> = BTreeMap::new();
    for t in triangles {
        let Some([a, ..]) = corners(t) else { continue };
        out.entry(top(&mut root, a))
            .or_default()
            .push(t.map(|i| Vec3::from(positions[i as usize])));
    }
    out.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(outline: &[Vec2]) -> Vec2 {
        let (l, h) = outline
            .iter()
            .fold((Vec2::MAX, Vec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        h - l
    }

    #[test]
    fn only_what_stops_a_car_is_solid() {
        for (name, count, width, depth) in [
            // Le tronc, pas les branches ni les palmes.
            ("sapin", 1, 0.46, 0.46),
            ("sapin_haut", 1, 0.74, 0.74),
            ("feuillu", 1, 0.56, 0.56),
            ("palmier", 1, 0.55, 0.52),
            ("buisson", 0, 0.0, 0.0),
            ("lampadaire", 1, 0.18, 0.18),
            ("immeuble_a", 1, 16.1, 14.1),
            ("pneus", 5, 0.68, 0.68),
            ("panneau_virage", 1, 1.9, 0.145),
        ] {
            let found = outlines(name, 1.0);
            assert_eq!(found.len(), count, "{name} : {found:?}");
            if let Some(big) = found.first() {
                let s = size(big);
                assert!(
                    (s.x - width).abs() < 0.08 && (s.y - depth).abs() < 0.08,
                    "{name} : {s}"
                );
            }
        }
        // Une arche s'enjambe : deux pieds, rien entre eux.
        let arch = outlines("arche", 1.0);
        assert_eq!(arch.len(), 2);
        assert!(arch.iter().flatten().all(|p| p.x.abs() > 0.4));
        // Une tribune fait bloc, un rocher suit ses bosses.
        assert!(size(&outlines("tribune", 1.0)[0]).x > 23.9);
        let rock = outlines("rocher", 1.0);
        let whole: Vec<Vec2> = rock.iter().flatten().copied().collect();
        assert!(size(&whole).x > size(&whole).y + 0.2, "{whole:?}");
    }
}
