//! Pose finale d'une entité, dans cet ordre : animation de base (interaction, Allure, graphe
//! ou `Animator`) → couche d'émote → IK des mains (interaction) → place assise ou geste du corps → IK des pieds → ragdoll
//! (remplace tout). Même calcul pour le pas fixe, le rendu, les tests et les outils MCP.

use std::sync::Arc;

use glam::{DVec3, Mat4, Quat, Vec3};
use se_ecs::entity::Entity;
use se_ecs::world::{EntityRef, World};
use se_ecs::{
    Animator, CreatureTrail, Gesture, Model3d, SeatStyle, ShownTick, Sitting, Transform3d,
};

use crate::active_ragdoll::{self, ActiveRagdoll};
use crate::allure::Allure;
use crate::assets::AnimAssets;
use crate::beast::{BeastGait, Beasts};
use crate::body::{BodyState, apply_body};
use crate::emote::Emote;
use crate::foot_ik::{self, FootIk};
use crate::gesture::{GestureState, apply_gesture, off_its_feet};
use crate::graph::AnimGraph;
use crate::interaction::{self, Interaction};
use crate::pose::{BoneMask, LocalPose, palette};
use crate::ragdoll::{self, Ragdoll};
use crate::sitting::apply_sitting;
use crate::skeleton::Skeleton;
use crate::stride::{GaitCache, Stride, StrideState, standing_now, stride_pose};
use crate::system::AnimSettings;

/// Résultat de l'évaluation.
pub struct PoseResult {
    /// Squelette du modèle.
    pub skeleton: Arc<Skeleton>,
    /// Point du monde d'où sont mesurées les matrices.
    pub origin: DVec3,
    /// Matrice du modèle.
    pub root: Mat4,
    /// Matrices de tous les nœuds.
    pub globals: Vec<Mat4>,
}

impl PoseResult {
    /// Matrices monde de tous les nœuds, arrondies au `f32` : préférer `globals` et `origin`
    /// loin du centre.
    #[must_use]
    pub fn world_globals(&self) -> Vec<Mat4> {
        let origin = self.origin.as_vec3().extend(0.0);
        self.globals
            .iter()
            .map(|m| Mat4::from_cols(m.x_axis, m.y_axis, m.z_axis, m.w_axis + origin))
            .collect()
    }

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
        self.globals
            .get(i)
            .map(|m| (self.origin + m.w_axis.truncate().as_dvec3()).as_vec3())
    }
}

/// `true` si l'entité a besoin du calcul CPU (graphe, émote, IK, ragdoll, interaction) ;
/// sinon le GPU échantillonne l'`Animator` tout seul.
#[must_use]
pub fn has_advanced_anim(entity: &EntityRef<'_>) -> bool {
    entity.contains::<Stride>() || has_told_anim(entity)
}

/// Comme [`has_advanced_anim`], sans compter [`Stride`] : ses pas naissent du chemin vu par
/// chaque machine, un serveur et un client ne peuvent pas en tirer la même pose au millimètre.
#[must_use]
pub fn has_told_anim(entity: &EntityRef<'_>) -> bool {
    entity.contains::<AnimGraph>()
        || entity.contains::<Allure>()
        || entity.contains::<Emote>()
        || entity.contains::<FootIk>()
        || entity.contains::<Ragdoll>()
        || entity.contains::<Interaction>()
        || entity.contains::<ActiveRagdoll>()
        || entity.contains::<CreatureTrail>()
        || entity.contains::<BeastGait>()
        || entity.contains::<BodyState>()
        || entity.contains::<Sitting>()
        || entity.contains::<GestureState>()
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
    world: &mut se_ecs::world::World,
) -> std::collections::HashSet<se_ecs::entity::Entity> {
    use se_ecs::query::{Or, With};
    let mut set: std::collections::HashSet<_> = world
        .query_filtered::<se_ecs::entity::Entity, Or<(
            With<AnimGraph>,
            With<Allure>,
            With<Stride>,
            With<Emote>,
            With<FootIk>,
            With<Ragdoll>,
            With<Interaction>,
            Or<(With<ActiveRagdoll>, With<CreatureTrail>, With<BeastGait>)>,
            With<BodyState>,
            With<Sitting>,
            With<GestureState>,
        )>>()
        .iter(world)
        .collect();
    let mut authored = world.query::<(se_ecs::entity::Entity, &Animator)>();
    set.extend(
        authored
            .iter(world)
            .filter(|(_, a)| is_authored_clip(&a.clip))
            .map(|(e, _)| e),
    );
    set
}

/// La foulée tient les jambes de `entity` : aucune autre règle ne touche à ses pieds.
pub(crate) fn strides(entity: &EntityRef<'_>) -> bool {
    entity.get::<Stride>().is_some_and(|s| s.enabled)
        && !entity
            .get::<Interaction>()
            .is_some_and(Interaction::started)
}

/// Un modèle qui regarde vers +Z (Mixamo) avancerait à reculons : quand la foulée le porte, il
/// se retourne et regarde vers −Z, comme tout ce qui déplace un personnage s'y attend. Assis,
/// c'est son siège qui l'oriente.
fn turned(world: &World, assets: &AnimAssets, model: &str, entity: &EntityRef<'_>) -> bool {
    if entity.get::<Stride>().is_none_or(|s| !s.enabled) || entity.contains::<Sitting>() {
        return false;
    }
    entity.get::<StrideState>().map_or_else(
        || {
            world
                .get_resource::<GaitCache>()
                .and_then(|c| c.get(assets, model).ok())
                .is_some_and(|gait| gait.faces_back())
        },
        |state| state.gait().faces_back(),
    )
}

fn half_turn() -> Quat {
    Quat::from_rotation_y(std::f32::consts::PI)
}

/// Pose de la foulée, `None` si le modèle n'a pas de jambes reconnues.
fn striding(
    (world, assets): (&World, &AnimAssets),
    model: &str,
    skeleton: &Skeleton,
    entity: &EntityRef<'_>,
    (origin, root, alpha): (DVec3, Mat4, f32),
) -> Option<LocalPose> {
    if !strides(entity) {
        return None;
    }
    let front = if turned(world, assets, model, entity) {
        half_turn()
    } else {
        Quat::IDENTITY
    };
    let place = (origin, root * Mat4::from_quat(front));
    if let Some(state) = entity.get::<StrideState>() {
        return Some(stride_pose(state, skeleton, place, alpha));
    }
    let state = standing_now(world, assets, model, entity)?;
    Some(stride_pose(&state, skeleton, place, 1.0))
}

/// Animation de base + émote, sans IK. `extra` : secondes d'avance (interpolation). `shown` :
/// origine de la mesure, place du modèle, part écoulée du dernier pas de temps.
pub(crate) fn base_pose(
    (world, assets): (&World, &AnimAssets),
    model: &str,
    skeleton: &Skeleton,
    entity: &EntityRef<'_>,
    extra: f32,
    shown: (DVec3, Mat4, f32),
) -> LocalPose {
    let clips = |name: &str| assets.clip(model, name).ok();
    let mut pose = if let Some(i) = entity.get::<Interaction>().filter(|i| i.started()) {
        clips(&i.clip).map_or_else(
            || LocalPose::rest(skeleton),
            |c| LocalPose::sample(skeleton, &c, i.time + extra, false),
        )
    } else if let Some(pose) = striding((world, assets), model, skeleton, entity, shown) {
        pose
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
    if turned(world, assets, model, entity) {
        for (node, trs) in skeleton.nodes.iter().zip(&mut pose.nodes) {
            if node.parent.is_none() {
                trs.translation = half_turn() * trs.translation;
                trs.rotation = half_turn() * trs.rotation;
            }
        }
    }
    pose
}

/// Pose d'une créature portée par la physique (phase 177), à l'instant montré.
fn creature_pose(
    world: &World,
    trail: &CreatureTrail,
    skeleton: &Skeleton,
    alpha: Option<f32>,
) -> LocalPose {
    let tick = world.get_resource::<ShownTick>().map_or_else(
        || {
            let last = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
            last as f64 - 1.0 + f64::from(alpha.unwrap_or(1.0))
        },
        |t| t.0,
    );
    let mut pose = LocalPose::rest(skeleton);
    let bones = skeleton.skins.first().map(|s| s.joints.as_slice());
    // Le premier os est le tronc : `Transform3d` le place.
    for (bone, turn) in bones.into_iter().flatten().skip(1).zip(trail.at(tick)) {
        if let Some(node) = pose.nodes.get_mut(*bone) {
            node.rotation = turn;
        }
    }
    pose
}

/// Pose finale de `entity`. `extra` : avance en secondes depuis le dernier tick ; `root` :
/// place affichée du modèle (défaut : son `Transform3d`).
#[must_use]
pub fn evaluate_entity(
    world: &World,
    entity: Entity,
    extra: f32,
    root: Option<Transform3d>,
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
    let place = root
        .or_else(|| entity.get::<Transform3d>().copied())
        .unwrap_or_default();
    // Loin du centre du monde, tout se calcule depuis un point proche.
    let origin = se_ecs::local_origin(place.position());
    let root = place.seen_from(origin).matrix();
    // Une chute garde le repère de son départ.
    let bring = |mut globals: Vec<Mat4>, from: DVec3, to: DVec3| {
        let shift = (from - to).as_vec3().extend(0.0);
        for m in &mut globals {
            m.w_axis += shift;
        }
        globals
    };
    if let Some(rag) = entity.get::<Ragdoll>().filter(|r| r.active)
        && let Some(globals) =
            ragdoll::globals(rag, &skeleton, place.seen_from(rag.origin).matrix())
    {
        return Some(PoseResult {
            skeleton,
            origin,
            root,
            globals: bring(globals, rag.origin, origin),
        });
    }
    if let Some(trail) = entity.get::<CreatureTrail>() {
        let globals = creature_pose(world, trail, &skeleton, alpha).globals(&skeleton, root);
        return Some(PoseResult {
            skeleton,
            origin,
            root,
            globals,
        });
    }
    if entity.get::<BeastGait>().is_some_and(|g| g.enabled) {
        // Trop loin pour qu'on voie ses pattes : son modèle glisse, sans pose.
        let state = world.get_resource::<Beasts>()?.get(entity.id())?;
        return Some(PoseResult {
            skeleton,
            origin,
            root,
            globals: state.pose(origin),
        });
    }
    // Un client avance la foulée à chaque image : elle est déjà à l'instant affiché.
    let part = alpha
        .filter(|_| {
            world
                .get_resource::<AnimSettings>()
                .is_none_or(|s| s.authority)
        })
        .unwrap_or(1.0);
    let mut pose = base_pose(
        (world, assets),
        &model.model,
        &skeleton,
        &entity,
        extra,
        (origin, root, part),
    );
    if let Some(i) = entity.get::<Interaction>().filter(|i| i.started()) {
        let mut i = i.clone();
        i.time += extra;
        interaction::apply_hand_ik(&i, &skeleton, &mut pose, root, origin);
    }
    let sitting = entity.get::<Sitting>();
    if let Some(sitting) = sitting {
        apply_sitting(sitting, &skeleton, &mut pose, (origin, root), extra);
    } else if let Some(gesture) = entity.get::<GestureState>() {
        apply_gesture(gesture, &skeleton, &mut pose, (origin, root), extra);
    }
    if let Some(body) = entity.get::<BodyState>() {
        apply_body(
            world,
            body,
            &skeleton,
            &mut pose,
            (origin, root),
            extra,
            alpha,
        );
    }
    // Un corps assis a déjà ses pieds au plancher, à l'abri du vent.
    let afoot = sitting.is_none_or(|s| s.space.style == SeatStyle::Free)
        && !off_its_feet(entity.get::<Gesture>());
    let animated = afoot && !strides(&entity);
    if let Some(allure) = entity.get::<Allure>().filter(|_| animated) {
        let clips = |name: &str| assets.clip(&model.model, name).ok();
        crate::allure::apply_feet(allure, &skeleton, &clips, &mut pose, root, origin, extra);
    }
    if let Some(fik) = entity.get::<FootIk>().filter(|_| animated) {
        foot_ik::apply(fik, &skeleton, &mut pose, root, origin);
    }
    let mut globals = pose.globals(&skeleton, root);
    if afoot {
        crate::gale::lean_pose(world, entity.id(), (&root, origin), &mut globals);
    }
    // Ragdoll actif (phase 33 bis) : pose physique mélangée à l'animation.
    if let Some(rag) = entity.get::<ActiveRagdoll>().filter(|r| r.drives_pose())
        && let Some(mixed) =
            active_ragdoll::globals(rag, &skeleton, &bring(globals.clone(), origin, rag.origin))
    {
        globals = bring(mixed, rag.origin, origin);
    }
    Some(PoseResult {
        skeleton,
        origin,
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
    root: Option<Transform3d>,
) -> Option<Vec<Mat4>> {
    evaluate_entity(world, entity, extra, root).map(|r| r.palette())
}

/// Comme [`entity_palette`] pour plusieurs entités (avec leur place dans le monde), sur tous les
/// cœurs (phase 126). Résultats dans l'ordre de `entities`.
#[must_use]
pub fn entity_palettes(
    world: &World,
    entities: &[(Entity, Transform3d)],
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
            .map(|(n, m)| {
                let at = r.origin + m.w_axis.truncate().as_dvec3();
                (n.name.clone(), at.as_vec3())
            })
            .collect(),
    )
}
