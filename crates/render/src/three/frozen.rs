//! Phase 193 : un modèle animé, figé dans une pose. L'image de référence ne connaît que des
//! maillages immobiles ; un personnage y entre par cette copie.

use glam::{Mat3, Mat4, Vec3};

use super::animation::Skeleton;
use super::maps::DetailVertex;
use super::model::ModelData;

impl ModelData {
    /// Copie sans squelette ni blend shapes, dans la pose `palette` (une matrice par os, dans
    /// l'ordre du squelette ; vide : pose de repos) et avec les poids `weights` (dans l'ordre de
    /// [`Self::morph_names`] ; vide : aucun). Même calcul que le GPU.
    #[must_use]
    pub fn frozen(&self, palette: &[Mat4], weights: &[f32]) -> Self {
        let names = self.morph_names();
        let mut out = self.clone();
        for mesh in &mut out.meshes {
            for target in &mesh.morph_targets {
                let weight = names
                    .iter()
                    .position(|n| *n == target.name)
                    .and_then(|i| weights.get(i))
                    .copied()
                    .unwrap_or(0.0);
                if weight == 0.0 {
                    continue;
                }
                for ((v, d), n) in mesh
                    .vertices
                    .iter_mut()
                    .zip(&target.positions)
                    .zip(&target.normals)
                {
                    v.position = (Vec3::from(v.position) + Vec3::from(*d) * weight).into();
                    v.normal = (Vec3::from(v.normal) + Vec3::from(*n) * weight).into();
                }
            }
            for (i, skin) in mesh.skin.iter().enumerate() {
                let mut m = Mat4::ZERO;
                for (joint, weight) in skin.joints.iter().zip(skin.weights) {
                    let bone = palette.get(*joint as usize).copied();
                    m += bone.unwrap_or(Mat4::IDENTITY) * weight;
                }
                let turn = Mat3::from_mat4(m);
                let Some(v) = mesh.vertices.get_mut(i) else {
                    break;
                };
                v.position = m.transform_point3(v.position.into()).into();
                v.normal = (turn * Vec3::from(v.normal)).into();
                if let Some(d) = mesh.detail.get_mut(i) {
                    let (tangent, side) = d.tangent();
                    let turned = (turn * tangent).normalize_or(Vec3::X);
                    d.tangent = DetailVertex::new(turned, side, [0.0; 4], d.uv).tangent;
                }
            }
            for v in &mut mesh.vertices {
                v.normal = Vec3::from(v.normal).normalize_or(Vec3::Y).into();
            }
            mesh.skin.clear();
            mesh.morph_targets.clear();
        }
        out.skeleton = Skeleton::default();
        out
    }
}
