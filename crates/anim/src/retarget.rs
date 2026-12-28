//! Retargeting : rejouer le clip d'un squelette (ex. Mixamo) sur un autre (celui du moteur).
//!
//! 1. Correspondance des os par nom : identique, ou table Mixamo (`mixamorig:LeftUpLeg` →
//!    `cuisse.G`…), préfixes `mixamorig*:` / `mixamorig*_` retirés.
//! 2. Orientation : Mixamo regarde +Z, le moteur −Z (demi-tour autour de Y). Les côtés
//!    gauche / droite sont vérifiés par la géométrie (inversés si besoin).
//! 3. Os qui ont un enfant relié : leur **direction** (os → enfant) est copiée de la source,
//!    indépendamment des poses de repos (T-pose Mixamo, bras le long du corps du moteur) et
//!    des axes locaux de chaque logiciel (la torsion autour de l'os n'est pas transférée).
//!    Racine et extrémités : rotation en repère modèle relative au repos (`Δ = R(t) · R₀⁻¹`).
//!    Translation du bassin mise à l'échelle par le
//!    rapport des hauteurs de bassin (correction des proportions). Les longueurs d'os
//!    restent celles de la cible.

use glam::{Mat3, Mat4, Quat, Vec3, Vec4};
use serde::Serialize;

use crate::pose::LocalPose;
use crate::skeleton::{AnimChannel, AnimProperty, AnimationClip, Interpolation, Skeleton};

/// Os Mixamo → noms standard du moteur (personnage de `tools/blender/personnage.py`).
pub const MIXAMO_BONES: &[(&str, &str)] = &[
    ("Hips", "bassin"),
    ("Spine2", "torse"),
    ("Head", "tete"),
    ("LeftArm", "bras.G"),
    ("LeftForeArm", "avant-bras.G"),
    ("LeftHand", "main.G"),
    ("RightArm", "bras.D"),
    ("RightForeArm", "avant-bras.D"),
    ("RightHand", "main.D"),
    ("LeftUpLeg", "cuisse.G"),
    ("LeftLeg", "tibia.G"),
    ("LeftFoot", "pied.G"),
    ("RightUpLeg", "cuisse.D"),
    ("RightLeg", "tibia.D"),
    ("RightFoot", "pied.D"),
];

/// Nom d'os sans préfixe d'export : `mixamorig:LeftArm`, `mixamorig1_LeftArm` → `LeftArm`.
#[must_use]
pub fn normalize_bone_name(name: &str) -> &str {
    if let Some(rest) = name.strip_prefix("mixamorig") {
        let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        return rest
            .strip_prefix(':')
            .or_else(|| rest.strip_prefix('_'))
            .unwrap_or(rest);
    }
    name.rsplit_once(':').map_or(name, |(_, n)| n)
}

/// Nom standard du moteur pour un os source (table Mixamo), s'il existe.
#[must_use]
pub fn standard_name(source: &str) -> Option<&'static str> {
    let n = normalize_bone_name(source);
    MIXAMO_BONES
        .iter()
        .find(|(m, _)| *m == n)
        .map(|(_, standard)| *standard)
}

/// Correspondance d'os entre deux squelettes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoneMap {
    /// Paires (os source, os cible), indices dans `nodes`.
    pub pairs: Vec<(usize, usize)>,
    /// Paires lisibles (source → cible).
    pub names: Vec<(String, String)>,
    /// Rotation repère source → repère cible (demi-tour pour Mixamo).
    #[serde(skip)]
    pub facing: Quat,
    /// `true` si les côtés gauche / droite de la table ont été inversés (géométrie).
    pub mirrored: bool,
    /// Os de la cible sans correspondance (gardent leur pose de repos).
    pub unmapped_target: Vec<String>,
    /// Rapport des hauteurs de bassin cible / source.
    pub scale: f32,
}

fn swap_side(name: &str) -> String {
    crate::pantin::mirror_name(name)
}

fn rest_globals(s: &Skeleton) -> Vec<Mat4> {
    LocalPose::rest(s).globals(s, Mat4::IDENTITY)
}

fn depth(s: &Skeleton, mut i: usize) -> usize {
    let mut d = 0;
    while let Some(p) = s.nodes.get(i).and_then(|n| n.parent) {
        d += 1;
        i = p;
    }
    d
}

impl BoneMap {
    /// Correspondance automatique : noms identiques, puis table Mixamo (dans les deux sens :
    /// Mixamo → moteur et moteur → Mixamo) ; orientation et côtés déduits.
    #[must_use]
    pub fn auto(source: &Skeleton, target: &Skeleton) -> Self {
        let mut via_table = false;
        let mut candidates: Vec<(usize, String, bool)> = Vec::new();
        for (si, node) in source.nodes.iter().enumerate() {
            if target.node_index(&node.name).is_some() {
                candidates.push((si, node.name.clone(), false));
            } else if let Some(standard) = standard_name(&node.name) {
                via_table = true;
                candidates.push((si, standard.to_owned(), true));
            } else if let Some(mixamo) = target
                .nodes
                .iter()
                .find(|t| standard_name(&t.name) == Some(node.name.as_str()))
            {
                // Sens inverse (phase 80) : moteur → Mixamo.
                via_table = true;
                candidates.push((si, mixamo.name.clone(), true));
            }
        }
        let facing = if via_table {
            Quat::from_rotation_y(std::f32::consts::PI)
        } else {
            Quat::IDENTITY
        };
        let (gs, gt) = (rest_globals(source), rest_globals(target));
        // Côtés : le « gauche » source tombe-t-il du côté des os « .G » de la cible ?
        let mut agree = 0.0_f32;
        for (si, name, table) in &candidates {
            let side = standard_name(name).unwrap_or(name);
            if !table || !(side.ends_with(".G") || side.ends_with(".D")) {
                continue;
            }
            if let (Some(ti), Some(a)) = (target.node_index(name), gs.get(*si)) {
                let sx = (facing * a.w_axis.truncate()).x;
                let tx = gt.get(ti).map_or(0.0, |m| m.w_axis.x);
                agree += (sx * tx).signum();
            }
        }
        let mirrored = agree < 0.0;
        let mut pairs = Vec::new();
        let mut names = Vec::new();
        for (si, name, table) in candidates {
            let name = if table && mirrored {
                swap_side(&name)
            } else {
                name
            };
            if let Some(ti) = target.node_index(&name)
                && !pairs.iter().any(|(_, t)| *t == ti)
            {
                pairs.push((si, ti));
                names.push((source.nodes[si].name.clone(), name));
            }
        }
        let unmapped_target = target
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| !pairs.iter().any(|(_, t)| t == i))
            .map(|(_, n)| n.name.clone())
            .collect();
        let mut map = Self {
            pairs,
            names,
            facing,
            mirrored,
            unmapped_target,
            scale: 1.0,
        };
        if let Some((s, t)) = map.root_pair(target) {
            let hs = gs.get(s).map_or(0.0, |m| m.w_axis.y);
            let ht = gt.get(t).map_or(0.0, |m| m.w_axis.y);
            if hs.abs() > 1e-6 && ht.abs() > 1e-6 {
                map.scale = ht / hs;
            }
        }
        map
    }

    /// Paire du bassin ; sans bassin reconnu, celle dont l'os cible est le plus proche de la
    /// racine. Un nœud d'armature relié au-dessus du bassin ne porte aucun mouvement.
    #[must_use]
    pub fn root_pair(&self, target: &Skeleton) -> Option<(usize, usize)> {
        let hips = |t: usize| {
            target
                .nodes
                .get(t)
                .is_some_and(|n| standard_name(&n.name).unwrap_or(&n.name) == "bassin")
        };
        self.pairs
            .iter()
            .copied()
            .min_by_key(|(_, t)| (!hips(*t), depth(target, *t)))
    }
}

/// Repère d'un buste : `up` vers la tête, `right` d'une épaule à l'autre.
fn basis(up: Vec3, right: Vec3) -> Option<Quat> {
    let y = up.try_normalize()?;
    let x = right.reject_from_normalized(y).try_normalize()?;
    Some(Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))))
}

fn rot(m: &Mat4) -> Quat {
    m.to_scale_rotation_translation().1.normalize()
}

/// Clip `clip` de `source` rejoué sur `target`, échantillonné à `fps` images par seconde.
#[must_use]
pub fn retarget_clip(
    source: &Skeleton,
    clip: &AnimationClip,
    target: &Skeleton,
    map: &BoneMap,
    fps: f32,
) -> AnimationClip {
    let fps = if fps > 0.0 { fps } else { 30.0 };
    let gs0 = rest_globals(source);
    let gt0 = rest_globals(target);
    let rest_t = LocalPose::rest(target);
    let root = map.root_pair(target);
    let frames = ((clip.duration * fps).ceil() as usize).max(1) + 1;
    let mut times = Vec::with_capacity(frames);
    let mut rotations: Vec<Vec<Vec4>> = vec![Vec::with_capacity(frames); map.pairs.len()];
    let mut root_translation = Vec::with_capacity(frames);
    let mut src_of: Vec<Option<usize>> = vec![None; target.nodes.len()];
    for (s, t) in &map.pairs {
        if let Some(slot) = src_of.get_mut(*t) {
            *slot = Some(*s);
        }
    }
    // Os « directionnels » : un enfant direct de la cible relié à un descendant de la source.
    // Leur direction (os → enfant) est copiée de la source, ce qui rend le transfert
    // indépendant de la pose de repos (T-pose Mixamo → bras le long du corps du moteur).
    let is_descendant = |s: &Skeleton, mut node: usize, ancestor: usize| {
        while let Some(p) = s.nodes.get(node).and_then(|n| n.parent) {
            if p == ancestor {
                return true;
            }
            node = p;
        }
        false
    };
    // Un buste porte une tête et deux bras : sa direction est celle de la tête, et la ligne des
    // épaules dit comment il tourne. Prendre un bras le coucherait sur le côté.
    let sided = |t: usize, side: &str| {
        let name = target.nodes[t].name.as_str();
        standard_name(name).unwrap_or(name).ends_with(side)
    };
    let mut child_pair: Vec<Option<(usize, usize)>> = vec![None; target.nodes.len()];
    let mut flanks: Vec<Option<[(usize, usize); 2]>> = vec![None; target.nodes.len()];
    for (si, ti) in &map.pairs {
        let children: Vec<(usize, usize)> = map
            .pairs
            .iter()
            .filter(|(sc, tc)| {
                target.nodes.get(*tc).and_then(|n| n.parent) == Some(*ti)
                    && is_descendant(source, *sc, *si)
            })
            .copied()
            .collect();
        let left = children.iter().find(|(_, t)| sided(*t, ".G"));
        let right = children.iter().find(|(_, t)| sided(*t, ".D"));
        let middle = (children.iter()).find(|(_, t)| !sided(*t, ".G") && !sided(*t, ".D"));
        child_pair[*ti] = middle.or(children.first()).copied();
        if let (Some(_), Some(l), Some(r)) = (middle, left, right) {
            flanks[*ti] = Some([*l, *r]);
        }
    }
    // Au-dessus du bassin, rien ne bouge : son mouvement dans le modèle contient déjà tout.
    if let Some((_, r)) = root {
        for (t, slot) in src_of.iter_mut().enumerate() {
            if is_descendant(target, r, t) {
                *slot = None;
            }
        }
    }
    for f in 0..frames {
        let time = (f as f32 / fps).min(clip.duration);
        times.push(time);
        let gs = LocalPose::sample(source, clip, time, false).globals(source, Mat4::IDENTITY);
        let mut gt: Vec<Mat4> = Vec::with_capacity(target.nodes.len());
        let mut local = rest_t.clone();
        for (ti, node) in target.nodes.iter().enumerate() {
            let parent = node
                .parent
                .and_then(|p| gt.get(p))
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            if let (Some(si), Some(rest_global)) = (src_of[ti], gt0.get(ti)) {
                let is_root = root.is_some_and(|(_, r)| r == ti);
                let world = match child_pair[ti].filter(|_| !is_root) {
                    Some((sc, tc)) => {
                        // Direction de l'os : celle de la source (repère moteur).
                        let current = rot(&parent) * rest_t.nodes[ti].rotation;
                        let child = rest_t.nodes[tc].translation * rest_t.nodes[ti].scale;
                        let now = current * child;
                        let wanted = map.facing * (gs[sc].w_axis - gs[si].w_axis).truncate();
                        let across = flanks[ti].map(|[(sl, tl), (sr, tr)]| {
                            let flat = rest_t.nodes[tr].translation - rest_t.nodes[tl].translation;
                            (
                                current * (flat * rest_t.nodes[ti].scale),
                                map.facing * (gs[sr].w_axis - gs[sl].w_axis).truncate(),
                            )
                        });
                        let framed = across.and_then(|(from, to)| {
                            Some(basis(wanted, to)? * basis(now, from)?.inverse() * current)
                        });
                        match (now.try_normalize(), wanted.try_normalize()) {
                            (Some(a), Some(b)) => {
                                framed.unwrap_or_else(|| Quat::from_rotation_arc(a, b) * current)
                            }
                            _ => current,
                        }
                    }
                    None => {
                        // Racine et extrémités : rotation relative au repos.
                        let delta = rot(&gs[si]) * rot(&gs0[si]).inverse();
                        map.facing * delta * map.facing.inverse() * rot(rest_global)
                    }
                }
                .normalize();
                local.nodes[ti].rotation = (rot(&parent).inverse() * world).normalize();
                if root.is_some_and(|(_, r)| r == ti) {
                    let moved = (gs[si].w_axis - gs0[si].w_axis).truncate();
                    let pos = rest_global.w_axis.truncate() + map.facing * moved * map.scale;
                    local.nodes[ti].translation = parent.inverse().transform_point3(pos);
                    root_translation.push(local.nodes[ti].translation.extend(0.0));
                }
            }
            gt.push(parent * local.nodes[ti].matrix());
        }
        for (k, (_, t)) in map.pairs.iter().enumerate() {
            rotations[k].push(Vec4::from(local.nodes[*t].rotation));
        }
    }
    let mut channels: Vec<AnimChannel> = map
        .pairs
        .iter()
        .zip(rotations)
        .map(|((_, t), values)| AnimChannel {
            node: *t,
            property: AnimProperty::Rotation,
            interpolation: Interpolation::Linear,
            times: times.clone(),
            values,
        })
        .collect();
    if let Some((_, t)) = root
        && root_translation.len() == times.len()
    {
        channels.push(AnimChannel {
            node: t,
            property: AnimProperty::Translation,
            interpolation: Interpolation::Linear,
            times,
            values: root_translation,
        });
    }
    AnimationClip {
        name: clip.name.clone(),
        duration: clip.duration,
        keys: channels.into(),
        events: clip.events.clone(),
        // Un personnage plus grand avance d'autant plus.
        root: clip.root.as_ref().map(|r| crate::action::RootMotion {
            from_bone: None,
            keys: r
                .keys
                .iter()
                .map(|k| crate::action::RootKey {
                    forward: k.forward * map.scale,
                    right: k.right * map.scale,
                    up: k.up * map.scale,
                    ..*k
                })
                .collect(),
        }),
    }
}

/// Position monde d'un os (aide pour les tests et les outils).
#[must_use]
pub fn node_position(skeleton: &Skeleton, pose: &LocalPose, node: usize) -> Vec3 {
    pose.globals(skeleton, Mat4::IDENTITY)
        .get(node)
        .map_or(Vec3::ZERO, |m| m.w_axis.truncate())
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use crate::skeleton::NodeData;

    fn node(name: &str, parent: Option<usize>, t: Vec3, r: Quat, s: f32) -> NodeData {
        NodeData {
            name: name.into(),
            parent,
            translation: t,
            rotation: r,
            scale: Vec3::splat(s),
        }
    }

    /// Mini squelette « Mixamo » : armature à l'échelle 0,01 (centimètres), regarde +Z,
    /// axes locaux tournés différemment de la cible.
    fn mixamo() -> Skeleton {
        let twist = Quat::from_rotation_x(0.4);
        let mut s = Skeleton::default();
        s.nodes = vec![
            node("Armature", None, Vec3::ZERO, Quat::IDENTITY, 0.01),
            node(
                "mixamorig:Hips",
                Some(0),
                Vec3::new(0.0, 100.0, 0.0),
                twist,
                1.0,
            ),
            node(
                "mixamorig:LeftUpLeg",
                Some(1),
                twist.inverse() * Vec3::new(10.0, -5.0, 0.0),
                Quat::IDENTITY,
                1.0,
            ),
            node(
                "mixamorig:LeftLeg",
                Some(2),
                twist.inverse() * Vec3::new(0.0, -45.0, 0.0),
                Quat::IDENTITY,
                1.0,
            ),
            node(
                "mixamorig:RightUpLeg",
                Some(1),
                twist.inverse() * Vec3::new(-10.0, -5.0, 0.0),
                Quat::IDENTITY,
                1.0,
            ),
        ];
        // Clip : la cuisse gauche part vers l'avant (+Z source) de 60° ; le bassin monte de 10 cm.
        let lift = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_3);
        s.clips.push(AnimationClip {
            name: "kick".into(),
            duration: 1.0,
            keys: vec![
                AnimChannel {
                    node: 2,
                    property: AnimProperty::Rotation,
                    interpolation: Interpolation::Linear,
                    times: vec![0.0, 1.0],
                    values: vec![
                        Vec4::from(Quat::IDENTITY),
                        Vec4::from(twist.inverse() * lift * twist),
                    ],
                },
                AnimChannel {
                    node: 1,
                    property: AnimProperty::Translation,
                    interpolation: Interpolation::Linear,
                    times: vec![0.0, 1.0],
                    values: vec![
                        Vec3::new(0.0, 100.0, 0.0).extend(0.0),
                        Vec3::new(0.0, 110.0, 0.0).extend(0.0),
                    ],
                },
            ]
            .into(),
            ..AnimationClip::default()
        });
        s
    }

    /// Cible façon moteur : regarde −Z, « .G » côté +X (convention du personnage de test).
    fn engine() -> Skeleton {
        let mut s = Skeleton::default();
        s.nodes = vec![
            node("personnage", None, Vec3::ZERO, Quat::IDENTITY, 1.0),
            node(
                "bassin",
                Some(0),
                Vec3::new(0.0, 0.95, 0.0),
                Quat::IDENTITY,
                1.0,
            ),
            node(
                "cuisse.G",
                Some(1),
                Vec3::new(0.1, 0.0, 0.0),
                Quat::IDENTITY,
                1.0,
            ),
            node(
                "tibia.G",
                Some(2),
                Vec3::new(0.0, -0.45, 0.0),
                Quat::IDENTITY,
                1.0,
            ),
            node(
                "cuisse.D",
                Some(1),
                Vec3::new(-0.1, 0.0, 0.0),
                Quat::IDENTITY,
                1.0,
            ),
            node(
                "tibia.D",
                Some(4),
                Vec3::new(0.0, -0.45, 0.0),
                Quat::IDENTITY,
                1.0,
            ),
        ];
        s
    }

    #[test]
    fn names_are_normalized() {
        assert_eq!(normalize_bone_name("mixamorig:LeftUpLeg"), "LeftUpLeg");
        assert_eq!(normalize_bone_name("mixamorig1_Hips"), "Hips");
        assert_eq!(normalize_bone_name("bras.G"), "bras.G");
        assert_eq!(standard_name("mixamorig:LeftFoot"), Some("pied.G"));
    }

    #[test]
    fn mixamo_clip_plays_on_engine_skeleton() {
        let (src, dst) = (mixamo(), engine());
        let map = BoneMap::auto(&src, &dst);
        // Gauche Mixamo (+X, regarde +Z) = −X une fois tourné vers −Z : côté « .D » ici.
        assert!(map.mirrored);
        assert!(
            map.names
                .contains(&("mixamorig:LeftUpLeg".into(), "cuisse.D".into())),
            "{:?}",
            map.names
        );
        assert!(map.unmapped_target.contains(&"personnage".to_owned()));
        assert!((map.scale - 0.95).abs() < 1e-3, "{}", map.scale);
        let clip = retarget_clip(&src, &src.clips[0], &dst, &map, 30.0);
        let end = LocalPose::sample(&dst, &clip, 1.0, false);
        let g = end.globals(&dst, Mat4::IDENTITY);
        // Le genou de la jambe gauche anatomique (cuisse.D) part vers l'avant du moteur (−Z).
        let knee = g[5].w_axis.truncate() - g[4].w_axis.truncate();
        let expected = Vec3::new(0.0, -0.5, -(3f32.sqrt() / 2.0)) * 0.45;
        assert!((knee - expected).length() < 1e-3, "{knee} {expected}");
        // Bassin : +10 cm source → +9,5 cm cible (proportions).
        let hips = g[1].w_axis.y;
        assert!((hips - (0.95 + 0.095)).abs() < 1e-3, "{hips}");
        // L'autre jambe n'a pas bougé (longueurs de la cible gardées).
        assert!((g[3].w_axis.truncate() - Vec3::new(0.1, 0.5 + 0.095, 0.0)).length() < 1e-3);
    }
}
