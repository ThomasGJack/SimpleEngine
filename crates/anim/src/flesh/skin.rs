//! Relevé de la peau d'un modèle : autour de chaque os, la distance entre l'axe du membre et la
//! peau, sur une grille « angle × longueur ».
//!
//! Ce relevé sert deux fois : il donne au corps physique la taille du personnage (un costaud
//! tombe comme un costaud), et il dit où se trouve la chair à écraser.

use std::f32::consts::TAU;

use glam::{Affine3A, Mat3, Mat4, Vec2, Vec3, Vec3A, Vec4};

use crate::anatomy::BodyPart;
use crate::joints::{part_of, segment_axis};
use crate::pose::LocalPose;
use crate::skeleton::Skeleton;

/// Mesures autour d'un membre.
pub const COLUMNS: usize = 24;
/// Mesures le long d'un membre.
pub const ROWS: usize = 16;

/// Peau d'un personnage, membre par membre.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BodySkin {
    /// Un relevé par os reconnu, dans l'ordre des nœuds du squelette.
    pub bones: Vec<BoneSkin>,
}

/// Peau autour d'un os.
#[derive(Debug, Clone, PartialEq)]
pub struct BoneSkin {
    /// Nœud du squelette.
    pub node: usize,
    /// Membre.
    pub part: BodyPart,
    /// Repère de l'os → repère du relevé : Z le long du membre depuis son premier bout, X vers
    /// le côté du corps, Y complète.
    pub to_chart: Affine3A,
    /// Longueur couverte par le relevé (m).
    pub length: f32,
    /// Direction du bas, vue du relevé, dans la pose de repos.
    pub down: Vec3A,
    /// Distance de l'axe à la peau (m), rangée par rangée ([`ROWS`] × [`COLUMNS`]).
    pub radius: Vec<f32>,
}

/// Demi-largeurs et centre d'un membre, dans le repère de son relevé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Girth {
    /// Centre de la section (m).
    pub center: Vec2,
    /// Demi-largeurs (m).
    pub half: Vec2,
}

impl BoneSkin {
    /// Rayon à l'angle `turn` (tours, 0 à 1) et à la part `along` de la longueur.
    #[must_use]
    pub fn radius_at(&self, turn: f32, along: f32) -> f32 {
        let c = turn.rem_euclid(1.0) * COLUMNS as f32;
        let r = (along * ROWS as f32 - 0.5).clamp(0.0, (ROWS - 1) as f32);
        let (c0, r0) = (c as usize % COLUMNS, r as usize);
        let (c1, r1) = ((c0 + 1) % COLUMNS, (r0 + 1).min(ROWS - 1));
        let (fc, fr) = (c.fract(), r.fract());
        let at = |r: usize, c: usize| self.radius[r * COLUMNS + c];
        let low = at(r0, c0) + (at(r0, c1) - at(r0, c0)) * fc;
        let high = at(r1, c0) + (at(r1, c1) - at(r1, c0)) * fc;
        low + (high - low) * fr
    }

    /// Encombrement moyen des sections entre les parts `from` et `to` de la longueur.
    #[must_use]
    pub fn girth(&self, from: f32, to: f32) -> Girth {
        let mut sum = Vec4::ZERO;
        let mut count = 0.0;
        for row in 0..ROWS {
            let along = (row as f32 + 0.5) / ROWS as f32;
            if along < from || along > to {
                continue;
            }
            let (mut low, mut high) = (Vec2::MAX, Vec2::MIN);
            for col in 0..COLUMNS {
                let p = direction(col) * self.radius[row * COLUMNS + col];
                low = low.min(p);
                high = high.max(p);
            }
            sum += Vec4::new(low.x, low.y, high.x, high.y);
            count += 1.0;
        }
        let mean = sum / f32::max(count, 1.0);
        let (low, high) = (Vec2::new(mean.x, mean.y), Vec2::new(mean.z, mean.w));
        Girth {
            center: (low + high) * 0.5,
            half: ((high - low) * 0.5).max(Vec2::splat(0.01)),
        }
    }

    /// Volume enfermé par le relevé (m³).
    #[must_use]
    pub fn volume(&self) -> f32 {
        let wedge = 0.5 * (TAU / COLUMNS as f32).sin();
        let slice = self.length / ROWS as f32;
        let areas = (0..self.radius.len()).map(|i| {
            let (row, col) = (i / COLUMNS, i % COLUMNS);
            self.radius[i] * self.radius[row * COLUMNS + (col + 1) % COLUMNS]
        });
        areas.sum::<f32>() * wedge * slice
    }
}

/// Direction de la colonne `col` dans le plan de la section.
fn direction(col: usize) -> Vec2 {
    Vec2::from_angle(col as f32 / COLUMNS as f32 * TAU)
}

/// Sommet de la peau dans la pose de repos, avec l'os qui le porte le plus.
#[derive(Debug, Clone, Copy)]
struct Point {
    at: Vec3,
    bone: usize,
}

impl BodySkin {
    /// Relève la peau des maillages de `gltf`. `None` si aucun os n'est reconnu.
    pub(crate) fn measure(
        gltf: &gltf::Gltf,
        buffers: &[&[u8]],
        skeleton: &Skeleton,
    ) -> Option<Self> {
        let parts: Vec<Option<BodyPart>> =
            skeleton.nodes.iter().map(|n| part_of(&n.name)).collect();
        if !parts.contains(&Some(BodyPart::Pelvis)) {
            return None;
        }
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let triangles = triangles(gltf, buffers, skeleton, &rest);
        // Un os inconnu (vertèbre, doigt) compte avec le membre qui le porte.
        let owner: Vec<usize> = (0..parts.len())
            .map(|node| {
                let mut at = node;
                while parts[at].is_none() {
                    match skeleton.nodes[at].parent {
                        Some(up) => at = up,
                        None => break,
                    }
                }
                at
            })
            .collect();
        let bones = parts.iter().enumerate().filter_map(|(node, part)| {
            let own: Vec<[Vec3; 3]> = (triangles.iter())
                .filter(|t| t.iter().filter(|p| owner[p.bone] == node).count() > 1)
                .map(|t| t.map(|p| p.at))
                .collect();
            measure_bone(skeleton, &rest, node, (*part)?, &own)
        });
        let bones: Vec<BoneSkin> = bones.collect();
        (!bones.is_empty()).then_some(Self { bones })
    }

    /// Relevé de l'os `node`.
    #[must_use]
    pub fn of_node(&self, node: usize) -> Option<&BoneSkin> {
        self.bones.iter().find(|b| b.node == node)
    }
}

/// Points de la peau dans la pose de repos (sommets et centres des triangles), avec l'os qui les
/// porte le plus.
pub(crate) fn rest_points(
    gltf: &gltf::Gltf,
    buffers: &[&[u8]],
    skeleton: &Skeleton,
) -> Vec<(Vec3, usize)> {
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    triangles(gltf, buffers, skeleton, &rest)
        .into_iter()
        .flat_map(|t| {
            let middle = (t[0].at + t[1].at + t[2].at) / 3.0;
            let [a, b, c] = t.map(|p| (p.at, p.bone));
            [a, b, c, (middle, a.1)]
        })
        .collect()
}

/// Triangles des maillages à peau, dans la pose de repos du modèle.
fn triangles(
    gltf: &gltf::Gltf,
    buffers: &[&[u8]],
    skeleton: &Skeleton,
    rest: &[Mat4],
) -> Vec<[Point; 3]> {
    let mut out = Vec::new();
    for node in gltf.nodes() {
        let (Some(mesh), Some(skin)) = (node.mesh(), node.skin()) else {
            continue;
        };
        let Some(skin) = skeleton.skins.get(skin.index()) else {
            continue;
        };
        let palette: Vec<Mat4> = (skin.joints.iter().zip(&skin.inverse_bind))
            .map(|(&j, bind)| rest.get(j).copied().unwrap_or(Mat4::IDENTITY) * *bind)
            .collect();
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|b| buffers.get(b.index()).copied());
            let (Some(places), Some(joints), Some(weights)) = (
                reader.read_positions(),
                reader.read_joints(0),
                reader.read_weights(0),
            ) else {
                continue;
            };
            let points: Vec<Point> = places
                .zip(joints.into_u16())
                .zip(weights.into_f32())
                .map(|((p, j), w)| {
                    let mut at = Vec3::ZERO;
                    let mut heaviest = (0.0, 0);
                    for (&j, &w) in j.iter().zip(&w) {
                        let joint = usize::from(j);
                        if let Some(m) = palette.get(joint)
                            && w > 0.0
                        {
                            at += m.transform_point3(Vec3::from(p)) * w;
                            if w > heaviest.0 {
                                heaviest = (w, skin.joints[joint]);
                            }
                        }
                    }
                    Point {
                        at,
                        bone: heaviest.1,
                    }
                })
                .collect();
            let indices: Vec<usize> = match reader.read_indices() {
                Some(read) => read.into_u32().map(|i| i as usize).collect(),
                None => (0..points.len()).collect(),
            };
            for t in indices.as_chunks::<3>().0 {
                if let (Some(a), Some(b), Some(c)) =
                    (points.get(t[0]), points.get(t[1]), points.get(t[2]))
                {
                    out.push([*a, *b, *c]);
                }
            }
        }
    }
    out
}

fn measure_bone(
    skeleton: &Skeleton,
    rest: &[Mat4],
    node: usize,
    part: BodyPart,
    triangles: &[[Vec3; 3]],
) -> Option<BoneSkin> {
    if triangles.is_empty() {
        return None;
    }
    let [a, b] = segment_axis(skeleton, rest, node, part);
    let w = (b - a).try_normalize()?;
    // Le côté du corps, ou l'avant pour un membre couché sur le côté (bras en croix).
    let side = if w.x.abs() > 0.8 { Vec3::Z } else { Vec3::X };
    let u = (side - w * side.dot(w)).normalize();
    let axes = Mat3::from_cols(u, w.cross(u), w);
    let mut low = Vec3::MAX;
    let mut high = Vec3::MIN;
    for p in triangles.iter().flatten() {
        let q = axes.transpose() * (*p - a);
        low = low.min(q);
        high = high.max(q);
    }
    let length = high.z - low.z;
    if length < 0.01 {
        return None;
    }
    // L'axe passe au milieu du membre, pas forcément par l'articulation (un mollet est derrière
    // le tibia, des fesses derrière le bassin).
    let middle = (low + high) * 0.5;
    let start = a + axes * Vec3::new(middle.x, middle.y, low.z);
    let frame = Affine3A::from_mat3_translation(axes, start);
    let to_chart = frame.inverse() * Affine3A::from_mat4(rest[node]);
    let into = frame.inverse();
    let local: Vec<[Vec3; 3]> = triangles
        .iter()
        .map(|t| t.map(|p| into.transform_point3(p)))
        .collect();
    let mut radius = vec![0.0; ROWS * COLUMNS];
    for t in &local {
        trace(t, length, &mut radius);
    }
    // Un pli d'aisselle qui frôle l'axe n'est pas la surface du membre.
    let mut sorted: Vec<f32> = radius.iter().copied().filter(|r| *r > 0.0).collect();
    sorted.sort_by(f32::total_cmp);
    let typical = sorted.get(sorted.len() / 2).copied()?;
    for r in &mut radius {
        if *r < typical * 0.3 {
            *r = 0.0;
        }
    }
    fill_holes(&mut radius);
    Some(BoneSkin {
        node,
        part,
        to_chart,
        length,
        down: Vec3A::from(axes.transpose() * Vec3::NEG_Y),
        radius,
    })
}

/// Garde, pour chaque mesure, le point le plus loin de l'axe où son rayon traverse `t`.
fn trace(t: &[Vec3; 3], length: f32, radius: &mut [f32]) {
    let step = length / ROWS as f32;
    let (low, high) = t
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.z), h.max(p.z)));
    let first = (low / step - 0.5).ceil().max(0.0) as usize;
    for row in first..ROWS {
        let z = (row as f32 + 0.5) * step;
        if z > high {
            break;
        }
        // Coupe du triangle par le plan de la rangée : un segment.
        let mut cut = [Vec2::ZERO; 2];
        let mut found = 0;
        for i in 0..3 {
            let (p, q) = (t[i], t[(i + 1) % 3]);
            if (p.z <= z) != (q.z <= z) && found < 2 {
                cut[found] = p.lerp(q, (z - p.z) / (q.z - p.z)).truncate();
                found += 1;
            }
        }
        if found < 2 {
            continue;
        }
        let edge = cut[1] - cut[0];
        for col in 0..COLUMNS {
            let d = direction(col);
            let across = d.perp_dot(edge);
            if across.abs() < 1e-9 {
                continue;
            }
            let along = d.perp_dot(-cut[0]) / across;
            if (-1e-4..=1.0001).contains(&along) {
                let r = (cut[0] + edge * along).dot(d);
                let slot = &mut radius[row * COLUMNS + col];
                *slot = slot.max(r);
            }
        }
    }
}

/// Les bouts ouverts d'un membre (aisselle, aine) n'ont pas de peau : ils reprennent les mesures
/// voisines.
fn fill_holes(radius: &mut [f32]) {
    for _ in 0..ROWS + COLUMNS {
        let before = radius.to_vec();
        let mut open = false;
        for row in 0..ROWS {
            for col in 0..COLUMNS {
                if before[row * COLUMNS + col] > 0.0 {
                    continue;
                }
                let around = [
                    (row, (col + 1) % COLUMNS),
                    (row, (col + COLUMNS - 1) % COLUMNS),
                    (row.saturating_sub(1), col),
                    ((row + 1).min(ROWS - 1), col),
                ];
                let known = around.map(|(r, c)| before[r * COLUMNS + c]);
                let count = known.iter().filter(|r| **r > 0.0).count();
                if count > 0 {
                    radius[row * COLUMNS + col] = known.iter().sum::<f32>() / count as f32;
                } else {
                    open = true;
                }
            }
        }
        if !open {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn body(model: &str) -> (Skeleton, BodySkin) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let skeleton = crate::load_skeleton_glb(&path.join(model)).unwrap();
        let skin = skeleton.body.as_deref().unwrap().clone();
        (skeleton, skin)
    }

    #[test]
    fn reference_body_is_measured_all_around() {
        let (skeleton, skin) = body("models/corps_reference.glb");
        assert_eq!(skin.bones.len(), 15);
        let volume: f32 = skin.bones.iter().map(BoneSkin::volume).sum();
        // 72 litres de peau fermée ; les membres se recouvrent un peu aux articulations.
        assert!((0.068..0.090).contains(&volume), "{volume}");
        for bone in &skin.bones {
            let name = &skeleton.nodes[bone.node].name;
            let g = bone.girth(0.2, 0.8);
            println!("{name} {:.3} {:.3} {:.3}", g.half, g.center, bone.length);
            assert!(bone.radius.iter().all(|r| *r > 0.004), "{name}");
        }
        let half = |name: &str| {
            let node = skeleton.node_index(name).unwrap();
            skin.of_node(node).unwrap().girth(0.2, 0.8).half
        };
        assert!((0.06..0.11).contains(&half("cuisse.G").x));
        assert!((half("cuisse.G") - half("cuisse.D")).length() < 0.01);
    }

    #[test]
    fn simple_models_are_measured_too() {
        for model in ["models/personnage.glb", "models/personnage_lod2.glb"] {
            let (_, skin) = body(model);
            assert!(skin.bones.len() >= 9, "{model} : {}", skin.bones.len());
        }
    }
}
