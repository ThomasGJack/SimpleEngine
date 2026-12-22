//! Pose finale d'une entité, dans cet ordre : animation de base (interaction, Allure, graphe
//! ou `Animator`) → couche d'émote → IK des mains (interaction) → IK des pieds → ragdoll
//! (remplace tout). Même calcul pour le pas fixe, le rendu, les tests et les outils MCP.

use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::{EntityRef, World};
use glam::{Mat4, Vec3};
use se_ecs::{Animator, Model3d, Transform3d};

use crate::active_ragdoll::{self, ActiveRagdoll};
use crate::allure::Allure;
use crate::assets::AnimAssets;
use crate::body::{BodyState, apply_body};
use crate::emote::Emote;
use crate::foot_ik::{self, FootIk};
use crate::graph::AnimGraph;
use crate::interaction::{self, Interaction};
use crate::pose::{BoneMask, LocalPose, palette};
use crate::ragdoll::{self, Ragdoll};
use crate::skeleton::Skeleton;

/// Résultat de l'évaluation.
pub struct PoseResult {
    /// Squelette du modèle.
    pub skeleton: Arc<Skeleton>,
    /// Matrice monde du modèle.
    pub root: Mat4,
    /// Matrices monde de tous les nœuds.
    pub globals: Vec<Mat4>,
}

impl PoseResult {
    /// Palette d'os dans le repère du modèle (pour `Frame3d::joint_palette`).
    #[must_use]
    pub fn palette(&self) -> Vec<Mat4> {
        let inv = self.root.inverse();
        let model: Vec<Mat4> = self.globals.iter().map(|g| inv * *g).collect();
        let mut out = Vec::with_capacity(self.skeleton.joint_count());
        palette(&self.skeleton, &model, &mut out);
        out
    }

    /// Position monde du nœud `name`.
    #[must_use]
    pub fn position(&self, name: &str) -> Option<Vec3> {
        let i = self.skeleton.node_index(name)?;
        self.globals.get(i).map(|m| m.w_axis.truncate())
    }
}

/// `true` si l'entité a besoin du calcul CPU (graphe, émote, IK, ragdoll, interaction) ;
/// sinon le GPU échantillonne l'`Animator` tout seul.
#[must_use]
pub fn has_advanced_anim(entity: &EntityRef<'_>) -> bool {
    entity.contains::<AnimGraph>()
        || entity.contains::<Allure>()
        || entity.contains::<Emote>()
        || entity.contains::<FootIk>()
        || entity.contains::<Ragdoll>()
        || entity.contains::<Interaction>()
        || entity.contains::<ActiveRagdoll>()
        || entity.contains::<BodyState>()
        || entity
            .get::<Animator>()
            .is_some_and(|a| is_authored_clip(&a.clip))
}

/// `true` si `clip` désigne un clip créé dans l'éditeur (`.seclip`, phase 80) : il est
/// évalué sur le CPU, le GPU ne connaît que les clips du `.glb`.
#[must_use]
pub fn is_authored_clip(clip: &str) -> bool {
    std::path::Path::new(clip)
        .extension()
        .is_some_and(|e| e == crate::pantin::CLIP_EXTENSION)
}

/// Entités qui ont une animation avancée (voir [`has_advanced_anim`]), en une requête :
/// bien plus rapide que de tester chaque entité d'une grande scène.
pub fn advanced_anim_entities(
    world: &mut bevy_ecs::world::World,
) -> std::collections::HashSet<bevy_ecs::entity::Entity> {
    use bevy_ecs::query::{Or, With};
    let mut set: std::collections::HashSet<_> = world
        .query_filtered::<bevy_ecs::entity::Entity, Or<(
            With<AnimGraph>,
            With<Allure>,
            With<Emote>,
            With<FootIk>,
            With<Ragdoll>,
            With<Interaction>,
            With<ActiveRagdoll>,
            With<BodyState>,
        )>>()
        .iter(world)
        .collect();
    let mut authored = world.query::<(bevy_ecs::entity::Entity, &Animator)>();
    set.extend(
        authored
            .iter(world)
            .filter(|(_, a)| is_authored_clip(&a.clip))
            .map(|(e, _)| e),
    );
    set
}

/// Animation de base + émote, sans IK. `extra` : secondes d'avance (interpolation).
pub(crate) fn base_pose(
    assets: &AnimAssets,
    model: &str,
    skeleton: &Skeleton,
    entity: &EntityRef<'_>,
    extra: f32,
) -> LocalPose {
    let clips = |name: &str| assets.clip(model, name).ok();
    let mut pose = if let Some(i) = entity.get::<Interaction>().filter(|i| i.started()) {
        clips(&i.clip).map_or_else(
            || LocalPose::rest(skeleton),
            |c| LocalPose::sample(skeleton, &c, i.time + extra, false),
        )
    } else if let Some(allure) = entity.get::<Allure>() {
        allure.pose(skeleton, &clips, extra)
    } else if let Some(graph) = entity.get::<AnimGraph>() {
        match assets.graph(&graph.graph) {
            Ok(asset) => graph.pose(&asset, skeleton, &clips, extra),
            Err(_) => LocalPose::rest(skeleton),
        }
    } else if let Some(animator) = entity.get::<Animator>() {
        clips(&animator.clip).map_or_else(
            || LocalPose::rest(skeleton),
            |c| {
                LocalPose::sample(
                    skeleton,
                    &c,
                    animator.time + extra * animator.speed,
                    animator.looping,
                )
            },
        )
    } else {
        LocalPose::rest(skeleton)
    };
    if let Some(emote) = entity.get::<Emote>()
        && let Some(clip) = clips(&emote.clip)
        && let Ok(mask) = BoneMask::from_roots(skeleton, &emote.mask, model)
    {
        let t = emote.time + extra * emote.speed;
        let layer = LocalPose::sample(skeleton, &clip, t, false);
        pose.blend_masked(&layer, emote.weight_at(t, clip.duration), &mask);
    }
    pose
}

/// Pose finale de `entity`. `extra` : avance en secondes depuis le dernier tick ; `root` :
/// matrice monde du modèle (défaut : son `Transform3d`).
#[must_use]
pub fn evaluate_entity(
    world: &World,
    entity: Entity,
    extra: f32,
    root: Option<Mat4>,
) -> Option<PoseResult> {
    let assets = world.get_resource::<AnimAssets>()?;
    let entity = world.get_entity(entity).ok()?;
    let model = entity.get::<Model3d>()?;
    let skeleton = assets.skeleton(&model.model).ok()?;
    if skeleton.nodes.is_empty() {
        return None;
    }
    // Appelé par le rendu (`root` interpolé) : place entre les deux derniers ticks.
    let alpha = root.map(|_| {
        let step = world
            .get_resource::<se_core::FixedStep>()
            .map_or(0.05, |s| s.0);
        (extra / step.max(1e-6)).clamp(0.0, 1.0)
    });
    let root = root.unwrap_or_else(|| {
        entity
            .get::<Transform3d>()
            .map_or(Mat4::IDENTITY, Transform3d::matrix)
    });
    if let Some(rag) = entity.get::<Ragdoll>().filter(|r| r.active)
        && let Some(globals) = ragdoll::globals(rag, &skeleton, root)
    {
        return Some(PoseResult {
            skeleton,
            root,
            globals,
        });
    }
    let mut pose = base_pose(assets, &model.model, &skeleton, &entity, extra);
    if let Some(i) = entity.get::<Interaction>().filter(|i| i.started()) {
        let mut i = i.clone();
        i.time += extra;
        interaction::apply_hand_ik(&i, &skeleton, &mut pose, root);
    }
    if let Some(body) = entity.get::<BodyState>() {
        apply_body(world, body, &skeleton, &mut pose, root, extra, alpha);
    }
    if let Some(allure) = entity.get::<Allure>() {
        let clips = |name: &str| assets.clip(&model.model, name).ok();
        crate::allure::apply_feet(allure, &skeleton, &clips, &mut pose, root, extra);
    }
    if let Some(fik) = entity.get::<FootIk>() {
        foot_ik::apply(fik, &skeleton, &mut pose, root);
    }
    let mut globals = pose.globals(&skeleton, root);
    crate::gale::lean_pose(world, entity.id(), &root, &mut globals);
    // Ragdoll actif (phase 33 bis) : pose physique mélangée à l'animation.
    if let Some(rag) = entity.get::<ActiveRagdoll>().filter(|r| r.drives_pose())
        && let Some(mixed) = active_ragdoll::globals(rag, &skeleton, root, &globals)
    {
        globals = mixed;
    }
    Some(PoseResult {
        skeleton,
        root,
        globals,
    })
}

/// Palette d'os (repère du modèle) de `entity`, `None` si pas de squelette.
#[must_use]
pub fn entity_palette(
    world: &World,
    entity: Entity,
    extra: f32,
    root: Option<Mat4>,
) -> Option<Vec<Mat4>> {
    evaluate_entity(world, entity, extra, root).map(|r| r.palette())
}

/// Comme [`entity_palette`] pour plusieurs entités (avec leur matrice monde), sur tous les
/// cœurs (phase 126). Résultats dans l'ordre de `entities`.
#[must_use]
pub fn entity_palettes(
    world: &World,
    entities: &[(Entity, Mat4)],
    extra: f32,
) -> Vec<Option<Vec<Mat4>>> {
    se_core::par_map(entities, 4, |_, &(entity, root)| {
        entity_palette(world, entity, extra, Some(root))
    })
}

/// Position monde de chaque nœud nommé (outils MCP, tests).
#[must_use]
pub fn entity_joint_positions(world: &World, entity: Entity) -> Option<Vec<(String, Vec3)>> {
    let r = evaluate_entity(world, entity, 0.0, None)?;
    Some(
        r.skeleton
            .nodes
            .iter()
            .zip(&r.globals)
            .map(|(n, m)| (n.name.clone(), m.w_axis.truncate()))
            .collect(),
    )
}
