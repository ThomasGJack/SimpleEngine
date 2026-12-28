//! Vraie peau d'une main, déformée par ses os : ce que le joueur voit. Elle sert à vérifier une
//! prise, jamais à la calculer.

use std::path::Path;

use glam::{Mat4, Vec3};
use se_anim::fingers::{Posture, posed};
use se_anim::skeleton::{Skeleton, load_skeleton_glb};

use crate::mesh::Mesh;

/// Sommet de peau : place au repos, os, poids.
type Corner = (Vec3, [usize; 4], [f32; 4]);

/// Peau d'une main.
#[derive(Debug, Clone)]
pub struct HandSkin {
    skeleton: Skeleton,
    right: bool,
    corners: Vec<Corner>,
    triangles: Vec<[u32; 3]>,
}

/// Ce que donne la vraie peau d'une prise.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SkinCheck {
    /// Plus grande profondeur d'un point de peau dans l'objet (m).
    pub depth: f32,
    /// Ce point, dans le repère de la main.
    pub deepest: Vec3,
    /// Distance entre la peau de chaque doigt et l'objet (m).
    pub gaps: [f32; 5],
}

impl HandSkin {
    /// Lit la main droite ou gauche d'un modèle à squelette.
    ///
    /// # Errors
    /// Modèle illisible, ou sans main articulée.
    pub fn load(path: &Path, right: bool) -> Result<Self, String> {
        let skeleton = load_skeleton_glb(path).map_err(|e| e.to_string())?;
        let hand = skeleton.hands[usize::from(!right)]
            .clone()
            .ok_or_else(|| format!("{} : pas de doigts articulés", path.display()))?;
        let bytes = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
        let gltf = gltf::Gltf::from_slice(&bytes).map_err(|e| e.to_string())?;
        let blob = gltf.blob.as_deref().unwrap_or_default();
        let mine =
            |bone: usize| bone == hand.bone || hand.fingers.iter().flatten().any(|b| *b == bone);
        let mut corners: Vec<Corner> = Vec::new();
        let mut triangles = Vec::new();
        for node in gltf.nodes() {
            let (Some(mesh), Some(skin)) = (node.mesh(), node.skin()) else {
                continue;
            };
            let Some(joints) = skeleton.skins.get(skin.index()).map(|s| &s.joints) else {
                continue;
            };
            for primitive in mesh.primitives() {
                let reader = primitive.reader(|b| (b.index() == 0).then_some(blob));
                let (Some(points), Some(bones), Some(weights), Some(order)) = (
                    reader.read_positions(),
                    reader.read_joints(0),
                    reader.read_weights(0),
                    reader.read_indices(),
                ) else {
                    continue;
                };
                let base = corners.len() as u32;
                corners.extend(points.zip(bones.into_u16()).zip(weights.into_f32()).map(
                    |((p, b), w)| {
                        let bones = b.map(|j| joints.get(usize::from(j)).copied().unwrap_or(0));
                        (Vec3::from(p), bones, w)
                    },
                ));
                let order: Vec<u32> = order.into_u32().collect();
                triangles.extend(order.as_chunks::<3>().0.iter().map(|t| t.map(|i| i + base)));
            }
        }
        let heavy = |i: u32| {
            let (_, bones, weights) = &corners[i as usize];
            bones
                .iter()
                .zip(weights)
                .filter(|(b, _)| mine(**b))
                .map(|(_, w)| w)
                .sum::<f32>()
                > 0.5
        };
        triangles.retain(|t| t.iter().all(|i| heavy(*i)));
        Ok(Self {
            skeleton,
            right,
            corners,
            triangles,
        })
    }

    /// Triangles de la peau dans le repère de la main, pour une posture.
    #[must_use]
    pub fn posed(&self, posture: &Posture) -> Vec<[Vec3; 3]> {
        self.points(posture)
            .map(|points| {
                self.triangles
                    .iter()
                    .map(|t| t.map(|i| points[i as usize]))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn points(&self, posture: &Posture) -> Option<Vec<Vec3>> {
        let (globals, hand) = posed(&self.skeleton, self.right, posture)?;
        let skin = self.skeleton.skins.first()?;
        let back = hand.inverse();
        let mut bones = vec![Mat4::IDENTITY; globals.len()];
        for (joint, inverse) in skin.joints.iter().zip(&skin.inverse_bind) {
            bones[*joint] = Mat4::from(back) * globals[*joint] * *inverse;
        }
        Some(
            self.corners
                .iter()
                .map(|(p, b, w)| {
                    b.iter()
                        .zip(w)
                        .map(|(b, w)| bones[*b].transform_point3(*p) * *w)
                        .sum()
                })
                .collect(),
        )
    }

    /// Mesure une prise sur la vraie peau : `object` est la surface dans le repère de l'objet,
    /// `place` la main dans ce repère.
    #[must_use]
    pub fn check(&self, posture: &Posture, object: &Mesh, place: glam::Affine3A) -> SkinCheck {
        let mut out = SkinCheck {
            depth: 0.0,
            deepest: Vec3::ZERO,
            gaps: [f32::INFINITY; 5],
        };
        let Some(points) = self.points(posture) else {
            return out;
        };
        let Some(hand) = &self.skeleton.hands[usize::from(!self.right)] else {
            return out;
        };
        // Les sommets et le milieu de chaque facette.
        let spots = self.triangles.iter().flat_map(|t| {
            let [a, b, c] = t.map(|i| points[i as usize]);
            let corner = t.map(|i| i as usize);
            [
                (a, corner[0]),
                (b, corner[1]),
                (c, corner[2]),
                ((a + b + c) / 3.0, corner[0]),
            ]
        });
        for (own, i) in spots {
            let p = place.transform_point3(own);
            let (_, bones, weights) = &self.corners[i];
            let near = object.distance(p, 0.05);
            let inside = near < 0.02 && object.inside(p);
            if inside && near > out.depth {
                (out.depth, out.deepest) = (near, own);
            }
            for (f, finger) in hand.fingers.iter().enumerate() {
                let part: f32 = bones
                    .iter()
                    .zip(weights)
                    .filter(|(b, _)| finger.contains(b))
                    .map(|(_, w)| w)
                    .sum();
                if part > 0.5 {
                    out.gaps[f] = out.gaps[f].min(if inside { 0.0 } else { near });
                }
            }
        }
        out
    }
}
