//! Animations squelettiques (phase 18) : hiérarchie des nœuds, peaux (skins), clips glTF,
//! et calcul des matrices d'os pour un instant donné.
//!
//! Phase 31 : déplacé de `se_render` (ré-exporté là-bas) pour être utilisable sans GPU
//! (serveur, outils MCP) ; lecture directe d'un `.glb` avec [`load_skeleton_glb`].

use glam::{Mat4, Quat, Vec3, Vec4};

/// Nœud de la hiérarchie du modèle (os ou objet), avec sa pose de repos.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeData {
    /// Nom dans le fichier (ex. « cuisse.G »).
    pub name: String,
    /// Parent ; toujours d'indice inférieur (les nœuds sont rangés parents d'abord).
    pub parent: Option<usize>,
    /// Translation de repos (relative au parent).
    pub translation: Vec3,
    /// Rotation de repos.
    pub rotation: Quat,
    /// Échelle de repos.
    pub scale: Vec3,
}

/// Peau : les os qui déforment un maillage et leurs matrices de liaison inverses.
#[derive(Debug, Clone, PartialEq)]
pub struct SkinData {
    /// Indices dans [`Skeleton::nodes`] des os, dans l'ordre des indices `JOINTS_0`.
    pub joints: Vec<usize>,
    /// Matrices de liaison inverses (une par os).
    pub inverse_bind: Vec<Mat4>,
}

/// Propriété animée d'un nœud.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimProperty {
    /// Position.
    Translation,
    /// Rotation (quaternion).
    Rotation,
    /// Échelle.
    Scale,
}

/// Interpolation entre deux clés.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    /// Valeur constante jusqu'à la clé suivante.
    Step,
    /// Linéaire (slerp pour les rotations). Les courbes cubiques sont lues comme linéaires.
    Linear,
}

/// Une courbe : une propriété d'un nœud au cours du temps.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimChannel {
    /// Nœud animé (indice dans [`Skeleton::nodes`]).
    pub node: usize,
    /// Propriété animée.
    pub property: AnimProperty,
    /// Interpolation.
    pub interpolation: Interpolation,
    /// Instants des clés, en secondes, croissants.
    pub times: Vec<f32>,
    /// Valeurs (xyz pour translation et échelle, xyzw pour une rotation).
    pub values: Vec<Vec4>,
}

/// Clip d'animation (ex. « marche »).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AnimationClip {
    /// Nom (celui de l'action / piste NLA dans Blender).
    pub name: String,
    /// Durée en secondes.
    pub duration: f32,
    /// Courbes.
    pub channels: Vec<AnimChannel>,
    /// Événements de la timeline, triés par instant (phase 125).
    pub events: Vec<crate::action::ClipEvent>,
    /// Déplacement porté par le clip (phase 125).
    pub root: Option<crate::action::RootMotion>,
}

/// Squelette complet d'un modèle : nœuds, peaux, clips.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Skeleton {
    /// Nœuds, parents avant enfants.
    pub nodes: Vec<NodeData>,
    /// Peaux.
    pub skins: Vec<SkinData>,
    /// Clips d'animation.
    pub clips: Vec<AnimationClip>,
}

thread_local! {
    /// Poses calculées sur le CPU par ce fil (phase 33 : prouve que la foule n'en calcule pas).
    static POSE_SAMPLES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl Skeleton {
    /// Nombre de poses calculées sur le CPU ([`Self::sample_pose`]) par le fil courant depuis
    /// son démarrage.
    #[must_use]
    pub fn cpu_pose_samples() -> u64 {
        POSE_SAMPLES.with(std::cell::Cell::get)
    }

    /// Nombre total d'os (toutes peaux confondues) : taille de la pose.
    #[must_use]
    pub fn joint_count(&self) -> usize {
        self.skins.iter().map(|s| s.joints.len()).sum()
    }

    /// Indice du clip `name`.
    #[must_use]
    pub fn clip_index(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| c.name == name)
    }

    /// Indice du nœud `name`.
    #[must_use]
    pub fn node_index(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }

    /// Noms des nœuds (messages d'erreur, outils MCP).
    #[must_use]
    pub fn node_names(&self) -> Vec<&str> {
        self.nodes.iter().map(|n| n.name.as_str()).collect()
    }

    /// Noms des clips (pour les messages d'erreur et les outils MCP).
    #[must_use]
    pub fn clip_names(&self) -> Vec<&str> {
        self.clips.iter().map(|c| c.name.as_str()).collect()
    }

    /// Ajoute à `out` les matrices d'os (modèle → modèle déformé) du clip `clip` à `time`
    /// secondes, toutes peaux à la suite. Sans clip : pose de repos.
    /// `time` est ramené dans la durée du clip (en boucle si `looping`, sinon bloqué à la fin).
    pub fn sample_pose(&self, clip: Option<usize>, time: f32, looping: bool, out: &mut Vec<Mat4>) {
        POSE_SAMPLES.with(|c| c.set(c.get() + 1));
        let mut local: Vec<(Vec3, Quat, Vec3)> = self
            .nodes
            .iter()
            .map(|n| (n.translation, n.rotation, n.scale))
            .collect();
        if let Some(clip) = clip.and_then(|i| self.clips.get(i)) {
            let t = clip_time(time, clip.duration, looping);
            for channel in &clip.channels {
                let Some(node) = local.get_mut(channel.node) else {
                    continue;
                };
                let Some(value) = channel.sample(t) else {
                    continue;
                };
                match channel.property {
                    AnimProperty::Translation => node.0 = value.truncate(),
                    AnimProperty::Rotation => node.1 = Quat::from_vec4(value).normalize(),
                    AnimProperty::Scale => node.2 = value.truncate(),
                }
            }
        }
        let mut world: Vec<Mat4> = Vec::with_capacity(self.nodes.len());
        for (node, (t, r, s)) in self.nodes.iter().zip(local) {
            let m = Mat4::from_scale_rotation_translation(s, r, t);
            let parent = node.parent.and_then(|p| world.get(p)).copied();
            world.push(parent.map_or(m, |p| p * m));
        }
        for skin in &self.skins {
            for (joint, inverse_bind) in skin.joints.iter().zip(&skin.inverse_bind) {
                let w = world.get(*joint).copied().unwrap_or(Mat4::IDENTITY);
                out.push(w * *inverse_bind);
            }
        }
    }
}

/// Instant dans le clip : ramené dans `[0, duration]` (en boucle si `looping`, sinon bloqué
/// à la fin).
#[must_use]
pub fn clip_time(time: f32, duration: f32, looping: bool) -> f32 {
    if duration <= 0.0 || !time.is_finite() {
        return 0.0;
    }
    if looping {
        time.rem_euclid(duration)
    } else {
        time.clamp(0.0, duration)
    }
}

/// Lit le squelette (nœuds, peaux, clips) d'un fichier `.glb`, sans GPU.
///
/// # Errors
/// [`crate::AnimError::Model`] : fichier absent ou glTF invalide.
pub fn load_skeleton_glb(path: &std::path::Path) -> Result<Skeleton, crate::AnimError> {
    let fail = |reason: String| crate::AnimError::Model {
        path: path.display().to_string(),
        reason,
    };
    let bytes = std::fs::read(path).map_err(|e| fail(e.to_string()))?;
    skeleton_from_glb_bytes(&bytes).map_err(fail)
}

/// Comme [`load_skeleton_glb`], depuis le contenu du fichier.
///
/// # Errors
/// Texte lisible si le contenu n'est pas un glTF binaire valide.
pub fn skeleton_from_glb_bytes(bytes: &[u8]) -> Result<Skeleton, String> {
    let gltf = gltf::Gltf::from_slice(bytes)
        .map_err(|e| format!("{e} ; seul le glTF binaire (.glb) est accepté"))?;
    let blob = gltf.blob.as_deref().unwrap_or(&[]);
    let buffers: Vec<&[u8]> = gltf
        .buffers()
        .map(|b| match b.source() {
            gltf::buffer::Source::Bin => blob,
            gltf::buffer::Source::Uri(_) => &[][..],
        })
        .collect();
    let scene = gltf
        .default_scene()
        .or_else(|| gltf.scenes().next())
        .ok_or_else(|| "le fichier ne contient aucune scène".to_owned())?;
    Ok(read_skeleton(&gltf, &scene, &buffers).0)
}

impl AnimChannel {
    /// Valeur de la courbe à `t` secondes.
    #[must_use]
    pub fn sample(&self, t: f32) -> Option<Vec4> {
        let first = *self.values.first()?;
        let last_time = *self.times.last()?;
        if t <= self.times[0] {
            return Some(first);
        }
        if t >= last_time {
            return self.values.get(self.times.len() - 1).copied();
        }
        // Première clé strictement après t.
        let next = self.times.partition_point(|&k| k <= t);
        let prev = next.checked_sub(1)?;
        let (a, b) = (*self.values.get(prev)?, *self.values.get(next)?);
        if self.interpolation == Interpolation::Step {
            return Some(a);
        }
        let span = self.times[next] - self.times[prev];
        let f = if span > 0.0 {
            (t - self.times[prev]) / span
        } else {
            0.0
        };
        Some(match self.property {
            AnimProperty::Rotation => Vec4::from(Quat::from_vec4(a).slerp(Quat::from_vec4(b), f)),
            _ => a.lerp(b, f),
        })
    }
}

/// Lit nœuds, peaux et clips d'un document glTF. Renvoie aussi, pour chaque nœud du fichier,
/// son indice dans [`Skeleton::nodes`].
pub fn read_skeleton(
    gltf: &gltf::Gltf,
    scene: &gltf::Scene<'_>,
    buffers: &[&[u8]],
) -> (Skeleton, Vec<Option<usize>>) {
    let mut skeleton = Skeleton::default();
    let mut remap: Vec<Option<usize>> = vec![None; gltf.nodes().len()];
    // Parcours en profondeur : les parents sont rangés avant leurs enfants.
    let mut stack: Vec<(gltf::Node<'_>, Option<usize>)> =
        scene.nodes().map(|n| (n, None)).collect();
    stack.reverse();
    while let Some((node, parent)) = stack.pop() {
        let (t, r, s) = node.transform().decomposed();
        let index = skeleton.nodes.len();
        skeleton.nodes.push(NodeData {
            name: node
                .name()
                .map_or_else(|| format!("nœud {}", node.index()), str::to_owned),
            parent,
            translation: Vec3::from(t),
            rotation: Quat::from_array(r),
            scale: Vec3::from(s),
        });
        if let Some(slot) = remap.get_mut(node.index()) {
            *slot = Some(index);
        }
        let mut children: Vec<_> = node.children().map(|c| (c, Some(index))).collect();
        children.reverse();
        stack.extend(children);
    }
    for skin in gltf.skins() {
        let joints: Vec<usize> = skin
            .joints()
            .map(|j| remap.get(j.index()).copied().flatten().unwrap_or(0))
            .collect();
        let reader = skin.reader(|b| buffers.get(b.index()).copied());
        let mut inverse_bind: Vec<Mat4> = reader
            .read_inverse_bind_matrices()
            .map(|m| m.map(|c| Mat4::from_cols_array_2d(&c)).collect())
            .unwrap_or_default();
        inverse_bind.resize(joints.len(), Mat4::IDENTITY);
        skeleton.skins.push(SkinData {
            joints,
            inverse_bind,
        });
    }
    for (index, animation) in gltf.animations().enumerate() {
        let mut channels = Vec::new();
        for channel in animation.channels() {
            let Some(node) = remap
                .get(channel.target().node().index())
                .copied()
                .flatten()
            else {
                continue;
            };
            let reader = channel.reader(|b| buffers.get(b.index()).copied());
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let times: Vec<f32> = inputs.collect();
            use gltf::animation::util::ReadOutputs;
            let (property, mut values): (AnimProperty, Vec<Vec4>) = match reader.read_outputs() {
                Some(ReadOutputs::Translations(it)) => (
                    AnimProperty::Translation,
                    it.map(|v| Vec3::from(v).extend(0.0)).collect(),
                ),
                Some(ReadOutputs::Scales(it)) => (
                    AnimProperty::Scale,
                    it.map(|v| Vec3::from(v).extend(0.0)).collect(),
                ),
                Some(ReadOutputs::Rotations(it)) => (
                    AnimProperty::Rotation,
                    it.into_f32().map(Vec4::from).collect(),
                ),
                _ => continue,
            };
            let interpolation = match channel.sampler().interpolation() {
                gltf::animation::Interpolation::Step => Interpolation::Step,
                gltf::animation::Interpolation::Linear => Interpolation::Linear,
                gltf::animation::Interpolation::CubicSpline => {
                    // Triplets (tangente entrante, valeur, tangente sortante) : on garde la valeur.
                    values = values.as_chunks::<3>().0.iter().map(|c| c[1]).collect();
                    Interpolation::Linear
                }
            };
            if times.is_empty() || values.len() < times.len() {
                continue;
            }
            channels.push(AnimChannel {
                node,
                property,
                interpolation,
                times,
                values,
            });
        }
        let duration = channels
            .iter()
            .filter_map(|c| c.times.last().copied())
            .fold(0.0, f32::max);
        skeleton.clips.push(AnimationClip {
            name: animation
                .name()
                .map_or_else(|| format!("animation {index}"), str::to_owned),
            duration,
            channels,
            ..AnimationClip::default()
        });
    }
    (skeleton, remap)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm() -> Skeleton {
        // Épaule à l'origine, coude à 1 m sur X ; clip : l'épaule tourne de 90° autour de Z en 1 s.
        Skeleton {
            nodes: vec![
                NodeData {
                    name: "epaule".into(),
                    parent: None,
                    translation: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
                NodeData {
                    name: "coude".into(),
                    parent: Some(0),
                    translation: Vec3::X,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
            ],
            skins: vec![SkinData {
                joints: vec![0, 1],
                inverse_bind: vec![Mat4::IDENTITY, Mat4::from_translation(-Vec3::X)],
            }],
            clips: vec![AnimationClip {
                name: "lever".into(),
                duration: 1.0,
                channels: vec![AnimChannel {
                    node: 0,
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
    fn rest_pose_is_identity_skinning() {
        let mut pose = Vec::new();
        arm().sample_pose(None, 0.0, true, &mut pose);
        assert_eq!(pose.len(), 2);
        for m in pose {
            assert!(m.abs_diff_eq(Mat4::IDENTITY, 1e-5), "{m}");
        }
    }

    #[test]
    fn child_follows_parent_rotation() {
        let skeleton = arm();
        let mut pose = Vec::new();
        skeleton.sample_pose(Some(0), 1.0, false, &mut pose);
        // Un sommet au coude (1, 0, 0), lié à l'os du coude, monte en (0, 1, 0).
        let p = pose[1].transform_point3(Vec3::X);
        assert!((p - Vec3::Y).length() < 1e-5, "{p}");
        // À mi-chemin : 45°.
        pose.clear();
        skeleton.sample_pose(Some(0), 0.5, false, &mut pose);
        let p = pose[1].transform_point3(Vec3::X);
        let expected = Vec3::new(1.0, 1.0, 0.0).normalize();
        assert!((p - expected).length() < 1e-5, "{p}");
    }

    #[test]
    fn looping_wraps_and_clamped_stops() {
        assert!((clip_time(2.25, 1.0, true) - 0.25).abs() < 1e-6);
        assert_eq!(clip_time(2.25, 1.0, false), 1.0);
        assert_eq!(clip_time(-1.0, 0.0, true), 0.0);
    }

    #[test]
    fn step_interpolation_holds_value() {
        let channel = AnimChannel {
            node: 0,
            property: AnimProperty::Translation,
            interpolation: Interpolation::Step,
            times: vec![0.0, 1.0],
            values: vec![Vec4::ZERO, Vec4::ONE],
        };
        assert_eq!(channel.sample(0.9), Some(Vec4::ZERO));
        assert_eq!(channel.sample(1.5), Some(Vec4::ONE));
    }
}
