//! Poses locales : une transformation (translation, rotation, échelle) par nœud, relative à
//! son parent. On mélange des poses locales (lerp / slerp), puis on calcule les matrices
//! globales et la palette d'os envoyée au GPU.

use glam::{Mat4, Quat, Vec3};

use crate::AnimError;
use crate::skeleton::{AnimProperty, AnimationClip, Skeleton, clip_time};

/// Transformation locale d'un nœud.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trs {
    /// Position relative au parent.
    pub translation: Vec3,
    /// Rotation relative au parent.
    pub rotation: Quat,
    /// Échelle.
    pub scale: Vec3,
}

impl Trs {
    /// Transformation neutre.
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    /// Matrice équivalente.
    #[must_use]
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    /// Mélange : `w = 0` → `self`, `w = 1` → `other` (slerp par le plus court chemin).
    #[must_use]
    pub fn lerp(&self, other: &Self, w: f32) -> Self {
        Self {
            translation: self.translation.lerp(other.translation, w),
            rotation: self.rotation.slerp(other.rotation, w).normalize(),
            scale: self.scale.lerp(other.scale, w),
        }
    }
}

/// Pose locale d'un squelette : un [`Trs`] par nœud (même ordre que [`Skeleton::nodes`]).
#[derive(Debug, Clone, PartialEq)]
pub struct LocalPose {
    /// Transformations locales.
    pub nodes: Vec<Trs>,
}

impl LocalPose {
    /// Pose de repos.
    #[must_use]
    pub fn rest(skeleton: &Skeleton) -> Self {
        Self {
            nodes: skeleton
                .nodes
                .iter()
                .map(|n| Trs {
                    translation: n.translation,
                    rotation: n.rotation,
                    scale: n.scale,
                })
                .collect(),
        }
    }

    /// Pose du clip à `time` secondes (pose de repos pour les nœuds non animés).
    #[must_use]
    pub fn sample(skeleton: &Skeleton, clip: &AnimationClip, time: f32, looping: bool) -> Self {
        let mut pose = Self::rest(skeleton);
        pose.apply_clip(clip, time, looping);
        pose
    }

    /// Écrase les nœuds animés par `clip` avec leur valeur à `time`.
    pub fn apply_clip(&mut self, clip: &AnimationClip, time: f32, looping: bool) {
        let t = clip_time(time, clip.duration, looping);
        for channel in &clip.channels {
            let Some(node) = self.nodes.get_mut(channel.node) else {
                continue;
            };
            let Some(value) = channel.sample(t) else {
                continue;
            };
            match channel.property {
                AnimProperty::Translation => node.translation = value.truncate(),
                AnimProperty::Rotation => node.rotation = Quat::from_vec4(value).normalize(),
                AnimProperty::Scale => node.scale = value.truncate(),
            }
        }
    }

    /// `self ← mélange(self, other, w)` sur tous les nœuds.
    pub fn blend(&mut self, other: &Self, w: f32) {
        let w = w.clamp(0.0, 1.0);
        if w <= 0.0 {
            return;
        }
        for (a, b) in self.nodes.iter_mut().zip(&other.nodes) {
            *a = a.lerp(b, w);
        }
    }

    /// Comme [`LocalPose::blend`], pondéré par os (couche : ex. haut du corps seulement).
    pub fn blend_masked(&mut self, other: &Self, w: f32, mask: &BoneMask) {
        let w = w.clamp(0.0, 1.0);
        if w <= 0.0 {
            return;
        }
        for (i, (a, b)) in self.nodes.iter_mut().zip(&other.nodes).enumerate() {
            let wi = w * mask.weights.get(i).copied().unwrap_or(0.0);
            if wi > 0.0 {
                *a = a.lerp(b, wi);
            }
        }
    }

    /// Matrices globales (repère du modèle, multipliées par `root`) de tous les nœuds.
    #[must_use]
    pub fn globals(&self, skeleton: &Skeleton, root: Mat4) -> Vec<Mat4> {
        let mut out: Vec<Mat4> = Vec::with_capacity(self.nodes.len());
        for (node, trs) in skeleton.nodes.iter().zip(&self.nodes) {
            let parent = node
                .parent
                .and_then(|p| out.get(p))
                .copied()
                .unwrap_or(root);
            out.push(parent * trs.matrix());
        }
        out
    }
}

/// Matrices d'os (palette) à partir des matrices globales **dans le repère du modèle** :
/// `global × liaison inverse`, toutes peaux à la suite (ordre du GPU).
pub fn palette(skeleton: &Skeleton, globals: &[Mat4], out: &mut Vec<Mat4>) {
    for skin in &skeleton.skins {
        for (joint, inverse_bind) in skin.joints.iter().zip(&skin.inverse_bind) {
            let g = globals.get(*joint).copied().unwrap_or(Mat4::IDENTITY);
            out.push(g * *inverse_bind);
        }
    }
}

/// Masque par os : poids 0..1 par nœud (couches d'animation).
#[derive(Debug, Clone, PartialEq)]
pub struct BoneMask {
    /// Poids par nœud.
    pub weights: Vec<f32>,
}

impl BoneMask {
    /// Tous les os à 1.
    #[must_use]
    pub fn all(skeleton: &Skeleton) -> Self {
        Self {
            weights: vec![1.0; skeleton.nodes.len()],
        }
    }

    /// Les os `roots` et tous leurs descendants à 1, le reste à 0 (ex. `["torse"]` = haut du
    /// corps). Liste vide = tout le corps.
    ///
    /// # Errors
    /// [`AnimError::UnknownBone`] avec la liste des os existants.
    pub fn from_roots(
        skeleton: &Skeleton,
        roots: &[String],
        model: &str,
    ) -> Result<Self, AnimError> {
        if roots.is_empty() {
            return Ok(Self::all(skeleton));
        }
        let mut weights = vec![0.0; skeleton.nodes.len()];
        for root in roots {
            let index = skeleton
                .node_index(root)
                .ok_or_else(|| AnimError::UnknownBone {
                    bone: root.clone(),
                    model: model.to_owned(),
                    known: skeleton.node_names().join(", "),
                })?;
            if let Some(w) = weights.get_mut(index) {
                *w = 1.0;
            }
        }
        // Parents rangés avant les enfants : une passe suffit.
        for (i, node) in skeleton.nodes.iter().enumerate() {
            if let Some(p) = node.parent
                && weights.get(p).copied().unwrap_or(0.0) > 0.0
                && let Some(w) = weights.get_mut(i)
            {
                *w = 1.0;
            }
        }
        Ok(Self { weights })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::skeleton::{AnimChannel, Interpolation, NodeData, SkinData};
    use glam::Vec4;

    /// Chaîne verticale : racine → a (0,1,0) → b (0,1,0) → c (0,1,0), plus d enfant de racine.
    pub(crate) fn chain() -> Skeleton {
        let node = |name: &str, parent: Option<usize>, t: Vec3| NodeData {
            name: name.into(),
            parent,
            translation: t,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        Skeleton {
            nodes: vec![
                node("racine", None, Vec3::ZERO),
                node("a", Some(0), Vec3::Y),
                node("b", Some(1), Vec3::Y),
                node("c", Some(2), Vec3::Y),
                node("d", Some(0), Vec3::X),
            ],
            skins: vec![SkinData {
                joints: vec![0, 1, 2, 3, 4],
                inverse_bind: vec![
                    Mat4::IDENTITY,
                    Mat4::from_translation(-Vec3::Y),
                    Mat4::from_translation(-2.0 * Vec3::Y),
                    Mat4::from_translation(-3.0 * Vec3::Y),
                    Mat4::from_translation(-Vec3::X),
                ],
            }],
            clips: vec![AnimationClip {
                name: "plier".into(),
                duration: 1.0,
                channels: vec![AnimChannel {
                    node: 1,
                    property: AnimProperty::Rotation,
                    interpolation: Interpolation::Linear,
                    times: vec![0.0, 1.0],
                    values: vec![
                        Vec4::from(Quat::IDENTITY),
                        Vec4::from(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)),
                    ],
                }],
                ..AnimationClip::default()
            }],
        }
    }

    #[test]
    fn sample_matches_gpu_path() {
        let s = chain();
        let pose = LocalPose::sample(&s, &s.clips[0], 0.5, false);
        let mut cpu = Vec::new();
        palette(&s, &pose.globals(&s, Mat4::IDENTITY), &mut cpu);
        let mut gpu = Vec::new();
        s.sample_pose(Some(0), 0.5, false, &mut gpu);
        for (a, b) in cpu.iter().zip(&gpu) {
            assert!(a.abs_diff_eq(*b, 1e-5));
        }
    }

    #[test]
    fn blend_and_mask() {
        let s = chain();
        let rest = LocalPose::rest(&s);
        let bent = LocalPose::sample(&s, &s.clips[0], 1.0, false);
        let mut half = rest.clone();
        half.blend(&bent, 0.5);
        let angle = half.nodes[1].rotation.angle_between(Quat::IDENTITY);
        assert!(
            (angle - std::f32::consts::FRAC_PI_4).abs() < 1e-4,
            "{angle}"
        );
        // Masque « b » : a (le seul os animé) n'est pas touché.
        let mask = BoneMask::from_roots(&s, &["b".to_owned()], "test").unwrap();
        assert_eq!(mask.weights, vec![0.0, 0.0, 1.0, 1.0, 0.0]);
        let mut masked = rest.clone();
        masked.blend_masked(&bent, 1.0, &mask);
        assert_eq!(masked, rest);
        let mask = BoneMask::from_roots(&s, &["a".to_owned()], "test").unwrap();
        masked.blend_masked(&bent, 1.0, &mask);
        assert_eq!(masked, bent);
        let err = BoneMask::from_roots(&s, &["bras".to_owned()], "m.glb")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("bras") && err.contains("racine, a, b, c, d"),
            "{err}"
        );
    }
}
