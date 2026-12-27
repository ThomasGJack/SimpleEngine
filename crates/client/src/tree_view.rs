//! Branches des arbres au vent (phase 178).
//!
//! Chaque grosse branche est une poutre encastrée : le vent la charge, le bois la ramène, l'air et
//! les feuilles l'amortissent. Sa masse, sa surface et sa raideur viennent de l'arbre
//! ([`se_tree::Sway`]) : une brindille frémit, une charpentière ondule, le tronc bouge à peine.
//! Le mouvement n'est qu'un dessin : il ne change rien à la partie.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use glam::{Mat4, Quat, Vec3};
use se_ecs::entity::Entity;
use se_render::{ModelId, ModelInstance};
use se_tree::Sway;
use se_wind::WindField;

use crate::model_cache::ModelCache;
use crate::view3d::Scene3d;

/// Au-delà, le mouvement d'une branche ne se voit plus (en hauteurs d'arbre).
const REACH: f32 = 9.0;
/// Arbres animés à la fois : les plus proches de l'œil.
const MOST: usize = 96;
/// Masse volumique de l'air (kg/m³).
const AIR: f32 = 1.2;
/// Part de la surface de feuilles qui prend le vent, traînée comprise.
const DRAG: f32 = 0.25;
/// Vitesse (m/s) à partir de laquelle le feuillage se couche et offre moins de prise.
const STREAMLINED: f32 = 10.0;
/// Amortissement d'une branche feuillue, en part de l'amortissement critique.
const DAMPING: f32 = 0.13;
/// Angle le plus grand (rad) : avant, la branche casserait.
const WIDEST: f32 = 0.45;

/// Mouvement d'un arbre.
#[derive(Debug, Clone)]
struct Motion {
    /// Angle de chaque branche autour de son pied (rad) et sa vitesse (rad/s).
    bends: Vec<(Vec3, Vec3)>,
    /// Instant de ces angles (s).
    at: f64,
}

/// Arbres de la scène qui bougent au vent.
#[derive(Debug, Default)]
pub(crate) struct TreeView {
    /// Branches de chaque modèle d'arbre.
    kinds: HashMap<ModelId, Arc<[Sway]>>,
    /// Places des arbres dans la liste gardée des modèles.
    places: Vec<u32>,
    /// La liste des places est à refaire.
    stale: bool,
    motions: HashMap<Entity, Motion>,
    /// Dernier modèle dessiné de chaque arbre, montré pendant que le suivant pousse.
    shown: HashMap<Entity, ModelId>,
}

/// Morceaux qui suivront un arbre entaillé : sa souche et ce qui en tombera.
pub(crate) fn next_pieces(name: &str) -> Vec<String> {
    let Some(Ok(shape)) = se_tree::Shape::from_model(name) else {
        return Vec::new();
    };
    let se_tree::Piece::Notched { at, .. } = shape.piece else {
        return Vec::new();
    };
    [se_tree::Piece::Stump { at }, se_tree::Piece::Top { at }]
        .into_iter()
        .map(|piece| {
            let recipe = shape.recipe.clone();
            se_tree::Shape { recipe, piece }.model()
        })
        .collect()
}

/// Couple du vent (N·m) sur une branche, dans le repère de l'arbre.
fn push(joint: &Sway, wind: Vec3) -> Vec3 {
    let speed = wind.length();
    // Les feuilles se cachent l'une l'autre : pas plus de prise que la silhouette.
    let seen = joint.area / (1.0 + joint.area / (0.6 * joint.length * joint.length));
    let hold = DRAG * seen / (speed / STREAMLINED).max(1.0);
    let force = wind * (0.5 * AIR * hold * speed);
    (joint.axis * (joint.length * 0.6)).cross(force)
}

/// Angle de repos sous un couple, plafonné sans à-coup.
fn rest(joint: &Sway, torque: Vec3) -> Vec3 {
    let bend = torque / joint.stiffness.max(1e-3);
    bend / (1.0 + bend.length() / WIDEST)
}

/// Avance un ressort amorti de `dt` secondes vers `goal`, sans jamais diverger : solution exacte.
fn swing((bend, speed): (Vec3, Vec3), goal: Vec3, pulse: f32, dt: f32) -> (Vec3, Vec3) {
    let pulse = pulse.clamp(0.2, 60.0);
    let decay = DAMPING * pulse;
    let turn = pulse * (1.0 - DAMPING * DAMPING).sqrt();
    let (sin, cos) = (turn * dt).sin_cos();
    let fade = (-decay * dt).exp();
    let gap = bend - goal;
    let lead = (speed + gap * decay) / turn;
    let next = (gap * cos + lead * sin) * fade;
    let rate = (lead * turn * cos - gap * turn * sin) * fade - next * decay;
    (goal + next, rate)
}

/// Matrices des branches pour les angles donnés, du repère de repos au repère fléchi.
fn palette(joints: &[Sway], bends: &[(Vec3, Vec3)], out: &mut Vec<Mat4>) {
    let mut frames: Vec<(Vec3, Quat)> = Vec::with_capacity(joints.len());
    for (joint, (bend, _)) in joints.iter().zip(bends) {
        let own = Quat::from_scaled_axis(*bend);
        let (at, turn) = match joint.parent.and_then(|p| {
            let p = p as usize;
            Some((joints.get(p)?, frames.get(p)?))
        }) {
            Some((parent, (at, turn))) => (*at + *turn * (joint.pivot - parent.pivot), *turn * own),
            None => (joint.pivot, own),
        };
        frames.push((at, turn));
        out.push(Mat4::from_rotation_translation(turn, at) * Mat4::from_translation(-joint.pivot));
    }
}

impl TreeView {
    /// Le modèle `name` vient d'être chargé.
    pub(crate) fn loaded(&mut self, name: &str, full: &Path, id: ModelId) {
        if se_look::is_tree(name)
            && let Some(joints) = se_look::tree_sway(&full.to_string_lossy())
        {
            self.kinds.insert(id, joints);
            self.stale = true;
        }
    }

    /// La liste des modèles vient d'être refaite.
    pub(crate) fn refresh(&mut self) {
        self.stale = true;
    }

    /// Arbre à dessiner en attendant que son nouveau modèle soit prêt.
    pub(crate) fn meanwhile(&self, entity: Entity) -> Option<ModelId> {
        self.shown.get(&entity).copied()
    }

    /// Fléchit les arbres proches de l'œil au vent de la scène.
    pub(crate) fn animate(&mut self, scene: &mut Scene3d, kept: &mut ModelCache, eye: Vec3) {
        if self.kinds.is_empty() {
            return;
        }
        if std::mem::take(&mut self.stale) {
            let trees = (0u32..)
                .zip(&scene.instances)
                .take(kept.len())
                .filter(|(_, i)| self.kinds.contains_key(&i.model));
            self.places = trees.map(|(place, _)| place).collect();
            self.shown = (self.places.iter())
                .filter_map(|p| {
                    let place = *p as usize;
                    Some((
                        *scene.entities.get(place)?,
                        scene.instances.get(place)?.model,
                    ))
                })
                .collect();
        }
        let Some(wind) = scene.wind.clone().filter(|w| !w.is_calm()) else {
            self.motions.clear();
            return;
        };
        let mut near: Vec<(f32, u32)> = (self.places.iter())
            .filter_map(|&place| {
                let instance = scene.instances.get(place as usize)?;
                let height = self.kinds.get(&instance.model)?.first()?.length;
                let height = height * instance.transform.y_axis.truncate().length();
                let away = instance.transform.w_axis.truncate().distance(eye);
                (away < height * REACH).then_some((away, place))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        near.truncate(MOST);
        let mut motions = HashMap::with_capacity(near.len());
        for (_, place) in near {
            let index = place as usize;
            let (Some(entity), Some(instance)) = (
                scene.entities.get(index).copied(),
                scene.instances.get(index).copied(),
            ) else {
                continue;
            };
            let Some(joints) = self.kinds.get(&instance.model) else {
                continue;
            };
            let known = (self.motions.remove(&entity)).filter(|m| m.bends.len() == joints.len());
            let motion = step(joints, known, &instance, &wind, scene);
            let start = scene.joint_palette.len();
            palette(joints, &motion.bends, &mut scene.joint_palette);
            if let (Ok(start), Ok(count)) = (u32::try_from(start), u32::try_from(joints.len())) {
                kept.will_change(index, instance);
                scene.instances[index].joints = Some([start, count]);
                scene.moving.insert(entity);
            }
            motions.insert(entity, motion);
        }
        self.motions = motions;
    }
}

/// Avance les branches d'un arbre jusqu'à l'instant affiché.
fn step(
    joints: &[Sway],
    known: Option<Motion>,
    instance: &ModelInstance,
    wind: &WindField,
    scene: &Scene3d,
) -> Motion {
    let (_, turn, _) = instance.transform.to_scale_rotation_translation();
    let back = turn.inverse();
    let origin = scene.origin.as_vec3();
    let goals = joints.iter().map(|joint| {
        let middle = joint.pivot + joint.axis * (joint.length * 0.6);
        let place = instance.transform.transform_point3(middle) + origin;
        rest(joint, push(joint, back * wind.at(place)))
    });
    let bends = match known {
        Some(motion) => {
            // Une longue pause ne se rattrape pas : l'arbre reprend à son repos.
            let dt = (scene.instant - motion.at).clamp(0.0, 0.25) as f32;
            (goals.zip(joints).zip(motion.bends))
                .map(|((goal, joint), bend)| swing(bend, goal, joint.pulse, dt))
                .collect()
        }
        None => goals.map(|goal| (goal, Vec3::ZERO)).collect(),
    };
    Motion {
        bends,
        at: scene.instant,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn oak() -> Vec<Sway> {
        let recipe = se_tree::Recipe::from_phrase("un chêne de 80 ans en été", None).unwrap();
        let growth = se_tree::Shape::from(recipe).grow().unwrap();
        growth.mesh(se_tree::Detail::Near).sway
    }

    /// Le tronc bouge à peine, les branches fines bien plus, et rien ne dépasse la limite.
    #[test]
    fn thin_branches_bend_more_than_the_trunk() {
        let joints = oak();
        let bend = |joint: &Sway, wind: f32| rest(joint, push(joint, Vec3::X * wind)).length();
        let trunk = bend(&joints[0], 8.0);
        let mut branches: Vec<_> = joints[1..]
            .iter()
            .filter(|j| j.axis.x.abs() < 0.7)
            .collect();
        branches.sort_by(|a, b| a.radius.total_cmp(&b.radius));
        let thin = bend(branches[0], 8.0);
        let thick = bend(branches[branches.len() - 1], 8.0);
        assert!(trunk < 0.02, "tronc : {trunk}");
        assert!(thin > thick, "fine : {thin}, grosse : {thick}");
        assert!(joints.iter().all(|j| bend(j, 60.0) < WIDEST));
    }

    /// La balance d'une branche s'éteint vers son repos, quel que soit le pas de temps.
    #[test]
    fn a_branch_settles_whatever_the_frame_rate() {
        let goal = Vec3::new(0.1, 0.0, 0.0);
        for (dt, frames) in [(0.25, 40), (1.0 / 60.0, 600)] {
            let mut state = (Vec3::ZERO, Vec3::ZERO);
            for _ in 0..frames {
                state = swing(state, goal, 6.0, dt);
                assert!(state.0.length() < 0.2);
            }
            assert!(state.0.distance(goal) < 1e-3, "pas de {dt} s : {state:?}");
        }
    }

    /// Au repos, les matrices ne changent rien ; une branche emporte celles qu'elle porte.
    #[test]
    fn a_branch_carries_what_it_holds() {
        let joints = oak();
        let mut bends = vec![(Vec3::ZERO, Vec3::ZERO); joints.len()];
        let mut still = Vec::new();
        palette(&joints, &bends, &mut still);
        assert!((still.iter()).all(|m| m.abs_diff_eq(Mat4::IDENTITY, 1e-5)));
        bends[0].0 = Vec3::Z * 0.1;
        let mut leaning = Vec::new();
        palette(&joints, &bends, &mut leaning);
        assert!((leaning.iter()).all(|m| m.abs_diff_eq(leaning[0], 1e-4)));
    }
}
