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

/// Niveaux suivants : une mèche gardée sur tant, largeur multipliée, points gardés.
const LEVELS: [(usize, f32, f32); 4] = [
    (3, 2.3, 0.7),
    (10, 6.0, 0.5),
    (36, 17.0, 0.35),
    (110, 40.0, 0.25),
];
/// Un niveau sert dès que ses rubans font moins de tant de pixels, au seuil ordinaire : plus
/// fins qu'un pixel, ils scintilleraient.
const THIN: f32 = 1.7;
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
            .map(|(every, wide, points)| LodLevel {
                meshes: vec![ribbons(
                    &strands[..strands.len().div_ceil(*every)],
                    STRAND_WIDTH * wide,
                    *points,
                    soft,
                )],
                error: STRAND_WIDTH * wide / THIN,
            })
            .collect();
        let first = if tier == 0 {
            ribbons(strands, STRAND_WIDTH, 1.0, soft)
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

fn ribbons(strands: &[Strand], width: f32, part: f32, soft: bool) -> MeshData {
    let full = strands.first().map_or(2, |s| s.points.len());
    let count = ((full as f32 * part).round() as usize).clamp(3.min(full), full);
    let mut mesh = MeshData {
        name: "mèches".to_owned(),
        vertices: Vec::with_capacity(strands.len() * count * 2),
        indices: Vec::with_capacity(strands.len() * (count - 1) * 6),
        material: 0,
        skin: Vec::new(),
        morph_targets: Vec::new(),
        detail: Vec::with_capacity(strands.len() * count * 2),
    };
    for strand in strands {
        let last = strand.points.len() - 1;
        let at = |k: usize| strand.points[k * last / (count - 1)];
        // Chaque mèche tourne un peu sur elle-même : vue de côté, elle garde une largeur.
        let twist = (strand.random - 0.5) * 1.6;
        let first = mesh.vertices.len() as u32;
        for k in 0..count {
            let p = at(k);
            let along =
                (at((k + 1).min(count - 1)) - at(k.saturating_sub(1))).normalize_or(Vec3::Y);
            let away = (p - se_living::strands::CENTER).normalize_or(strand.outward);
            let side = along
                .cross(away)
                .normalize_or(along.any_orthonormal_vector());
            let up = side.cross(along);
            let side = side * twist.cos() + up * twist.sin();
            let normal = side.cross(along).normalize_or(away);
            let t = spread((k * last / (count - 1)) as f32 / last as f32);
            let half = 0.5 * width * (1.0 - 0.7 * t * t);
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
            if k > 0 {
                let b = first + 2 * k as u32;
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
