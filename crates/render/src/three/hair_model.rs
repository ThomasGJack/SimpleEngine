//! Phase 193 : mèches de `se_living::strands` changées en rubans, avec leurs niveaux de détail.
//!
//! Un ruban porte sur sa largeur la place sur le cheveu (−1 à 1), sur sa longueur la place entre
//! la racine et la pointe, et sa tangente est la fibre. Les niveaux gardent les premières mèches,
//! qui couvrent tout le crâne, et les élargissent d'autant : la chevelure garde son volume et sa
//! couleur quand on s'éloigne.

use glam::{Mat4, Quat, Vec3};
use se_living::strands::{STRAND_WIDTH, Skull, Strand, Style, grow, spread};

use super::animation::{NodeData, Skeleton, SkinData};
use super::living::Nature;
use super::maps::{DetailVertex, MaterialMaps};
use super::model::{MaterialData, MeshData, ModelData, SkinVertex, Vertex3d};
use super::simplify::LodLevel;

/// Niveaux suivants : une mèche gardée sur tant, largeur multipliée.
const LEVELS: [(usize, f32); 4] = [(3, 2.6), (10, 6.4), (36, 17.0), (110, 40.0)];
/// Écart entre un ruban et sa courbe, en largeur de ruban : invisible à la distance où il sert.
const BEND: f32 = 1.3;
/// Morceaux de courbe entre deux points d'une mèche.
const SMOOTH: usize = 4;
/// Un niveau sert dès que ses rubans font moins de tant de pixels, au seuil ordinaire : plus
/// fins qu'un pixel, ils scintilleraient.
const THIN: f32 = 2.8;
/// Os d'une chevelure souple : la tête, puis les pointes.
pub const HAIR_BONES: [&str; 2] = ["tete", "pointes"];

/// Chevelure ou barbe prête à charger.
#[derive(Debug, Clone)]
pub struct HairModel {
    /// Mèches du niveau le plus fin demandé.
    pub model: ModelData,
    /// Niveaux plus simples, voir [`crate::Renderer3d::load_hair`].
    pub levels: Vec<LodLevel>,
}

impl HairModel {
    /// Fait pousser `style` sur la tête `head` (figée par [`ModelData::frozen`]). `tier` : 0
    /// avec les mèches fines du gros plan, 1 à partir du premier niveau simplifié, 2 du second. `soft` : les
    /// longueurs suivent l'os « pointes » ([`HAIR_BONES`]). `None` : la tête n'a pas de racines
    /// à cet endroit.
    #[must_use]
    pub fn new(head: &ModelData, style: &Style, tier: u8, soft: bool) -> Option<Self> {
        let strands = grow(&skull(head)?, style);
        Self::of(&strands, tier, soft)
    }

    /// Rubans de mèches déjà tracées.
    #[must_use]
    pub fn of(strands: &[Strand], tier: u8, soft: bool) -> Option<Self> {
        if strands.is_empty() {
            return None;
        }
        let mut levels: Vec<LodLevel> = LEVELS[usize::from(tier.clamp(1, 2)) - 1..]
            .iter()
            .map(|(every, wide)| LodLevel {
                meshes: vec![ribbons(
                    &strands[..strands.len().div_ceil(*every)],
                    STRAND_WIDTH * wide,
                    soft,
                    false,
                )],
                error: STRAND_WIDTH * wide / THIN,
            })
            .collect();
        let first = if tier == 0 {
            ribbons(strands, STRAND_WIDTH, soft, true)
        } else {
            levels.remove(0).meshes.pop()?
        };
        let skeleton = if soft { bones() } else { Skeleton::default() };
        Some(Self {
            model: ModelData {
                origin: "chevelure".to_owned(),
                meshes: vec![first],
                materials: vec![MaterialData {
                    name: "cheveux".to_owned(),
                    base_color: [1.0; 4],
                    roughness: 0.45,
                    maps: MaterialMaps {
                        nature: Nature::Hair,
                        ..MaterialMaps::default()
                    },
                    ..MaterialData::default()
                }],
                images: Vec::new(),
                skeleton,
                notes: Vec::new(),
                lods: Vec::new(),
            },
            levels,
        })
    }

    /// Octets des sommets et des indices, tous niveaux compris.
    #[must_use]
    pub fn bytes(&self) -> usize {
        let size = |m: &MeshData| {
            size_of_val(m.vertices.as_slice())
                + size_of_val(m.detail.as_slice())
                + size_of_val(m.skin.as_slice())
                + size_of_val(m.indices.as_slice())
        };
        let levels = self.levels.iter().flat_map(|l| &l.meshes);
        self.model.meshes.iter().chain(levels).map(size).sum()
    }
}

/// Peau de la tête `head`, avec les racines que sa matière de peau porte (second jeu de
/// coordonnées : cheveux positifs, barbe négative).
#[must_use]
pub fn skull(head: &ModelData) -> Option<Skull> {
    let skin = head.meshes.iter().find(|m| {
        let nature = head.materials.get(m.material).map(|m| m.maps.nature);
        nature == Some(Nature::Skin) && m.detail.iter().any(|d| d.uv[1].abs() > 0.5)
    })?;
    Some(Skull::new(
        skin.vertices.iter().map(|v| v.position.into()).collect(),
        skin.vertices.iter().map(|v| v.normal.into()).collect(),
        skin.detail.iter().map(|d| d.uv[1]).collect(),
        &skin.indices,
    ))
}

fn bones() -> Skeleton {
    Skeleton {
        nodes: HAIR_BONES
            .iter()
            .map(|name| NodeData {
                name: (*name).to_owned(),
                parent: None,
                translation: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            })
            .collect(),
        skins: vec![SkinData {
            joints: vec![0, 1],
            inverse_bind: vec![Mat4::IDENTITY; 2],
        }],
        ..Skeleton::default()
    }
}

/// Part du mouvement des pointes que prend un point de la chevelure : rien sur le crâne, tout
/// au bout des longueurs.
fn loose(root: Vec3, p: Vec3) -> f32 {
    let free = ((root.distance(p) - 0.05) / 0.22).clamp(0.0, 1.0);
    let low = ((1.70 - p.y) / 0.14).clamp(0.0, 1.0);
    free * low
}

/// Courbe lisse qui passe par les points d'une mèche, réduite aux points où elle tourne : `out`
/// reçoit chaque point gardé et son rang (0 à 1).
fn curve(points: &[Vec3], tolerance: f32, fine: &mut Vec<Vec3>, out: &mut Vec<(Vec3, f32)>) {
    fine.clear();
    out.clear();
    let last = points.len() - 1;
    for k in 0..last {
        let (a, b) = (points[k], points[k + 1]);
        let before = if k > 0 { points[k - 1] } else { a * 2.0 - b };
        let after = points.get(k + 2).copied().unwrap_or(b * 2.0 - a);
        // Catmull-Rom centripète : pas de boucle quand les points sont inégalement serrés.
        let gap = |p: Vec3, q: Vec3| p.distance(q).sqrt().max(1e-4);
        let (d0, d1, d2) = (gap(before, a), gap(a, b), gap(b, after));
        let m1 = b - a + ((a - before) / d0 - (b - before) / (d0 + d1)) * d1;
        let m2 = b - a + ((after - b) / d2 - (after - a) / (d1 + d2)) * d1;
        for i in 0..SMOOTH {
            let t = i as f32 / SMOOTH as f32;
            let (t2, t3) = (t * t, t * t * t);
            fine.push(
                a * (2.0 * t3 - 3.0 * t2 + 1.0)
                    + m1 * (t3 - 2.0 * t2 + t)
                    + b * (3.0 * t2 - 2.0 * t3)
                    + m2 * (t3 - t2),
            );
        }
    }
    fine.push(points[last]);
    let count = fine.len() - 1;
    let rank = |i: usize| i as f32 / count as f32;
    out.push((fine[0], 0.0));
    let mut from = 0;
    while from < count {
        // Le segment le plus long dont tous les points sautés restent à moins de `tolerance`.
        let mut to = from + 1;
        while to < count {
            let (a, b) = (fine[from], fine[to + 1]);
            let along = (b - a).normalize_or_zero();
            let far = fine[from + 1..=to].iter().any(|p| {
                let d = *p - a;
                (d - along * d.dot(along)).length_squared() > tolerance * tolerance
            });
            if far {
                break;
            }
            to += 1;
        }
        out.push((fine[to], rank(to)));
        from = to;
    }
}

/// Marge (m) sous la surface de la chevelure où un morceau de mèche compte encore comme visible.
const UNDER: f32 = 0.003;
/// Part d'un morceau à voir pour le garder : une mèche à peine aperçue entre deux autres ne manque pas.
const SHOWN: f32 = 0.3;
/// Fond de la chevelure : des morceaux cachés, une mèche gardée sur tant, élargie de tant. Il se
/// voit entre deux mèches du dessus, là où l'on verrait sinon le jour au travers.
const FILL: (usize, f32) = (3, 3.6);
/// Côté des cases (m) où se juge ce qu'une mèche cache.
const CELL: f32 = 0.001;

/// Morceaux de mèches qu'on voit d'au moins un côté, chevelure vue de 26 directions. Sous une
/// chevelure longue, la plupart sont cachés par d'autres : les dessiner ne changerait rien.
/// `paths` : points de chaque mèche ; un résultat par morceau, à la suite.
fn visible(paths: &[Vec<(Vec3, f32)>], width: f32) -> Vec<bool> {
    let pieces: Vec<(Vec3, Vec3)> = paths
        .iter()
        .flat_map(|p| p.windows(2).map(|w| (w[0].0, w[1].0)))
        .collect();
    let (lo, hi) = pieces.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(lo, hi), (a, b)| (lo.min(*a).min(*b), hi.max(*a).max(*b)),
    );
    let mut seen = vec![false; pieces.len()];
    if pieces.is_empty() {
        return seen;
    }
    let cell = CELL.max(width * 0.8);
    let (middle, reach) = ((lo + hi) * 0.5, (hi - lo).length() * 0.5 + cell);
    let side = (2.0 * reach / cell).ceil() as usize + 1;
    let mut front = vec![f32::MIN; side * side];
    for k in 0..27 {
        let way = Vec3::new(
            (k % 3) as f32 - 1.0,
            (k / 3 % 3) as f32 - 1.0,
            (k / 9) as f32 - 1.0,
        );
        if way == Vec3::ZERO {
            continue;
        }
        let way = way.normalize();
        let right = way.any_orthonormal_vector();
        let up = way.cross(right);
        let place = |p: Vec3| {
            let d = p - middle;
            let at = |v: f32| ((v + reach) / cell) as usize;
            (at(d.dot(up)) * side + at(d.dot(right)), d.dot(way))
        };
        let steps = |a: Vec3, b: Vec3| {
            let n = (a.distance(b) / cell).ceil().max(1.0);
            (0..=n as usize).map(move |i| a.lerp(b, i as f32 / n))
        };
        front.fill(f32::MIN);
        for (a, b) in &pieces {
            for p in steps(*a, *b) {
                let (at, near) = place(p);
                front[at] = front[at].max(near);
            }
        }
        for ((a, b), seen) in pieces.iter().zip(&mut seen) {
            if !*seen {
                let (mut shown, mut all) = (0.0f32, 0.0f32);
                for p in steps(*a, *b) {
                    let (at, near) = place(p);
                    shown += f32::from(u8::from(near > front[at] - UNDER));
                    all += 1.0;
                }
                *seen = shown > all * SHOWN;
            }
        }
    }
    seen
}

fn ribbons(strands: &[Strand], width: f32, soft: bool, all: bool) -> MeshData {
    let mut mesh = MeshData {
        name: "mèches".to_owned(),
        vertices: Vec::new(),
        indices: Vec::new(),
        material: 0,
        skin: Vec::new(),
        morph_targets: Vec::new(),
        detail: Vec::new(),
    };
    let strands: Vec<&Strand> = strands.iter().filter(|s| s.points.len() > 1).collect();
    let mut fine = Vec::new();
    let paths: Vec<Vec<(Vec3, f32)>> = strands
        .iter()
        .map(|s| {
            let mut path = Vec::new();
            curve(&s.points, width * BEND, &mut fine, &mut path);
            path
        })
        .collect();
    let mut seen = if all {
        Vec::new()
    } else {
        visible(&paths, width)
    }
    .into_iter();
    for (index, (strand, path)) in strands.iter().zip(&paths).enumerate() {
        // Morceaux du dessus : le `k`-ième va du point `k` au suivant.
        let above: Vec<bool> = (1..path.len())
            .map(|_| seen.next().unwrap_or(true))
            .collect();
        let shown = |k: usize| above.get(k).copied().unwrap_or(false);
        let drawn = |k: usize| k < above.len() && (shown(k) || index % FILL.0 == 0);
        // Chaque mèche tourne un peu sur elle-même : vue de côté, elle garde une largeur.
        let twist = (strand.random - 0.5) * 1.6;
        for (k, (p, rank)) in path.iter().copied().enumerate() {
            let before = k > 0 && drawn(k - 1);
            if !before && !drawn(k) {
                continue;
            }
            let next = path.get(k + 1).map_or(p, |n| n.0);
            let along = (next - path[k.saturating_sub(1)].0).normalize_or(Vec3::Y);
            let away = (p - se_living::strands::CENTER).normalize_or(strand.outward);
            let side = along
                .cross(away)
                .normalize_or(along.any_orthonormal_vector());
            let up = side.cross(along);
            let side = side * twist.cos() + up * twist.sin();
            let normal = side.cross(along).normalize_or(away);
            let t = spread(rank);
            let deep = !shown(k) && !(k > 0 && shown(k - 1));
            let wide = if deep { width * FILL.1 } else { width };
            let half = 0.5 * wide * (1.0 - 0.7 * t * t);
            let b = mesh.vertices.len() as u32;
            for across in [-1.0f32, 1.0] {
                mesh.vertices.push(Vertex3d {
                    position: (p + side * half * across).into(),
                    normal: normal.into(),
                    uv: [across, t],
                });
                mesh.detail.push(DetailVertex::new(
                    along,
                    1.0,
                    [1.0; 4],
                    [strand.random, 0.0],
                ));
                if soft {
                    let w = loose(strand.points[0], p);
                    mesh.skin.push(SkinVertex {
                        joints: [0, 1, 0, 0],
                        weights: [1.0 - w, w, 0.0, 0.0],
                    });
                }
            }
            if before {
                mesh.indices.extend([b - 2, b - 1, b, b, b - 1, b + 1]);
            }
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_living::strands::Cut;

    #[test]
    fn les_niveaux_gardent_la_surface_de_la_chevelure() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/characters/tete/tete_ovale.glb"
        );
        let head = ModelData::from_glb_file(path).unwrap().frozen(&[], &[]);
        let style = Style {
            cut: Cut::Long,
            length: 0.3,
            curl: 0.0,
            density: 0.6,
            hat: false,
            seed: 3,
        };
        let hair = HairModel::new(&head, &style, 0, true).unwrap();
        let area = |m: &MeshData| -> f32 {
            let p = |i: u32| Vec3::from(m.vertices[i as usize].position);
            (m.indices.as_chunks::<3>().0.iter())
                .map(|[a, b, c]| (p(*b) - p(*a)).cross(p(*c) - p(*a)).length() * 0.5)
                .sum()
        };
        let full = area(&hair.model.meshes[0]);
        assert_eq!(hair.levels.len(), LEVELS.len());
        // Des rubans plus rares se cachent moins entre eux : il en faut moins pour couvrir autant.
        for level in &hair.levels {
            let ratio = area(&level.meshes[0]) / full;
            assert!((0.3..0.95).contains(&ratio), "surface × {ratio}");
        }
        let triangles = |m: &MeshData| m.indices.len() / 3;
        assert!(triangles(&hair.levels[3].meshes[0]) < 1_500);
        let far = HairModel::new(&head, &style, 1, true).unwrap();
        assert!(far.bytes() * 3 < hair.bytes());
        assert_eq!(far.model.skeleton.joint_count(), 2);
    }
}
