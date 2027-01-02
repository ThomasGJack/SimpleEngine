//! Phase 110 : objets attachés (lien parent / enfant).
//!
//! Une entité qui porte [`Parent`] suit une autre entité : une roue suit sa voiture, un
//! phare suit sa caisse, un passager suit son siège.
//!
//! - `Transform` / `Transform3d` restent **dans le repère du monde** : rendu, physique,
//!   réseau, scripts et outils lisent la vraie position d'un enfant sans rien changer.
//! - La position **locale** (dans le repère du parent) vit dans [`Parent::local`] et fait
//!   foi : monde = parent ∘ local. Écrire le transform monde d'un enfant recalcule son
//!   local ; écrire son local recalcule son transform monde.
//! - Les liens internes ([`AttachedTo`], [`Attachments`]) sont tenus à jour par
//!   [`propagate_attachments`] (à chaque tick) et [`refresh_attachments`] (après une
//!   commande). Eux seuls ne sont pas sauvegardés.
//! - Supprimer un parent supprime ses enfants, sauf ceux qui portent
//!   [`KeepWhenParentRemoved`] (avatars des joueurs) : ils sont détachés, sur place.
//!
//! Composition : translation, rotation et échelle sont combinées séparément. L'opération a
//! toujours un inverse exact et ne déforme jamais un enfant (pas de cisaillement).

use std::collections::HashMap;

use crate::change_detection::DetectChangesMut;
use crate::component::Component;
use crate::entity::Entity;
use crate::lifecycle::HookContext;
use crate::query::{QueryState, With, Without};
use crate::resource::Resource;
use crate::world::{DeferredWorld, Mut, World, WorldId};
use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    EcsError, EntityId, SerializedComponents, Transform, Transform3d, ensure_id, find_entity,
};

/// Nom de [`Parent`] dans les scènes, prefabs, scripts et outils.
pub const PARENT: &str = "Parent";

/// Placement 3D ou 2D : local (dans le repère du parent) ou monde.
///
/// Écrit comme un `Transform3d` (translation à 3 nombres) ou un `Transform` (2 nombres).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(untagged)]
pub enum LocalTransform {
    /// Placement 3D.
    D3(Transform3d),
    /// Placement 2D.
    D2(Transform),
}

impl<'de> Deserialize<'de> for LocalTransform {
    // À la main : le nombre d'éléments de `translation` choisit la dimension, et l'erreur
    // reste celle du bon type. (`untagged` seul échoue avec `arbitrary_precision`.)
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = Value::deserialize(deserializer)?;
        let dimension = value
            .get("translation")
            .and_then(Value::as_array)
            .map(Vec::len);
        match dimension {
            Some(3) => serde_json::from_value(value).map(Self::D3),
            Some(2) => serde_json::from_value(value).map(Self::D2),
            _ => {
                return Err(D::Error::custom(
                    "placement attendu : {\"translation\": [x, y, z], \"rotation\": [degrés X, Y, Z], \"scale\": [1, 1, 1]} en 3D, ou {\"translation\": [x, y], \"rotation\": radians, \"scale\": [1, 1]} en 2D",
                ));
            }
        }
        .map_err(D::Error::custom)
    }
}

/// Lien vers le parent de l'entité.
///
/// ```json
/// "Parent": { "id": 3, "local": { "translation": [0.8, 0.3, 1.2] } }
/// ```
///
/// `local` absent : l'entité est attachée là où elle se trouve, et `local` est calculé.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[component(on_remove = unlink)]
pub struct Parent {
    /// ID du parent. Dans un fichier `.sescene`, c'est le champ `id` d'une autre entité du
    /// même fichier.
    pub id: EntityId,
    /// Placement dans le repère du parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalTransform>,
}

impl Parent {
    /// Attache au parent `id`, sans bouger l'enfant.
    #[must_use]
    pub fn new(id: EntityId) -> Self {
        Self { id, local: None }
    }
}

/// Parent direct, sous forme d'entité ECS (dérivé de [`Parent`], jamais sauvegardé).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[relationship(relationship_target = Attachments)]
pub struct AttachedTo(pub Entity);

/// Enfants directs (dérivé, jamais sauvegardé), dans l'ordre où ils ont été attachés.
#[derive(Component, Debug, Default)]
#[relationship_target(relationship = AttachedTo)]
#[component(on_despawn = remove_children)]
pub struct Attachments(Vec<Entity>);

/// Marque une entité qui survit à la suppression de son parent (avatar d'un joueur assis
/// dans une voiture) : elle est détachée sur place au lieu d'être supprimée.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct KeepWhenParentRemoved;

/// Dernier état propagé d'un enfant : sert à savoir qui a bougé depuis.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct AttachState {
    parent: Entity,
    parent_world: LocalTransform,
    local: LocalTransform,
    world: LocalTransform,
}

fn unlink(mut world: DeferredWorld<'_>, ctx: HookContext) {
    world
        .commands()
        .entity(ctx.entity)
        .try_remove::<(AttachedTo, AttachState)>();
}

/// Enfants à supprimer ou à détacher, pendant que [`remove_family`] tourne.
#[derive(Resource, Default)]
struct Orphans(Vec<Entity>);

/// Suppression en file, jamais l'une dans l'autre : une chaîne de milliers d'objets ferait
/// déborder la pile.
fn remove_children(mut world: DeferredWorld<'_>, ctx: HookContext) {
    let children: Vec<Entity> = world
        .get::<Attachments>(ctx.entity)
        .map(|a| a.0.clone())
        .unwrap_or_default();
    if children.is_empty() {
        return;
    }
    if let Some(mut orphans) = world.get_resource_mut::<Orphans>() {
        orphans.0.extend(children);
    } else {
        world
            .commands()
            .queue(move |world: &mut World| remove_family(world, children));
    }
}

fn remove_family(world: &mut World, mut next: Vec<Entity>) {
    // Deux suppressions lancées dans la même commande : la première s'occupe de tout.
    if let Some(mut orphans) = world.get_resource_mut::<Orphans>() {
        orphans.0.extend(next);
        return;
    }
    world.init_resource::<Orphans>();
    while !next.is_empty() {
        for child in next.drain(..) {
            let Ok(mut entity) = world.get_entity_mut(child) else {
                continue;
            };
            if entity.contains::<KeepWhenParentRemoved>() {
                entity.remove::<Parent>();
            } else {
                entity.despawn();
            }
        }
        if let Some(mut orphans) = world.get_resource_mut::<Orphans>() {
            std::mem::swap(&mut next, &mut orphans.0);
        }
    }
    world.remove_resource::<Orphans>();
}

fn euler(q: Quat) -> Vec3 {
    crate::turn::degrees_from_quat(q)
}

/// Division qui laisse passer une échelle nulle (l'objet est alors écrasé : pas d'inverse).
fn safe_div3(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(safe_div(a.x, b.x), safe_div(a.y, b.y), safe_div(a.z, b.z))
}

fn safe_div(a: f32, b: f32) -> f32 {
    if b == 0.0 { a } else { a / b }
}

impl LocalTransform {
    /// Placement monde d'un enfant placé en `local` dans le repère de `self` (monde du
    /// parent). `None` si l'un est en 2D et l'autre en 3D.
    #[must_use]
    pub fn compose(&self, local: &Self) -> Option<Self> {
        Some(match (self, local) {
            (Self::D3(p), Self::D3(l)) => {
                // Rotation nulle d'un côté : l'autre est gardée telle quelle, sans l'arrondi
                // du passage par un quaternion.
                let rotation = if p.rotation == Vec3::ZERO {
                    l.rotation
                } else if l.rotation == Vec3::ZERO {
                    p.rotation
                } else {
                    euler(p.quat() * l.quat())
                };
                let offset = p.scale * l.translation;
                let offset = if p.rotation == Vec3::ZERO {
                    offset
                } else {
                    p.quat() * offset
                };
                let mut world = Transform3d {
                    rotation,
                    scale: p.scale * l.scale,
                    ..*p
                };
                world.translate(offset);
                Self::D3(world)
            }
            (Self::D2(p), Self::D2(l)) => Self::D2(Transform {
                translation: p.translation
                    + Vec2::from_angle(p.rotation).rotate(p.scale * l.translation),
                rotation: p.rotation + l.rotation,
                scale: p.scale * l.scale,
            }),
            _ => return None,
        })
    }

    /// Placement de `world` dans le repère de `self` (inverse de [`Self::compose`]).
    #[must_use]
    pub fn relative(&self, world: &Self) -> Option<Self> {
        Some(match (self, world) {
            (Self::D3(p), Self::D3(w)) => {
                let inverse = p.quat().inverse();
                let rotation = if p.rotation == Vec3::ZERO {
                    w.rotation
                } else if w.rotation == p.rotation {
                    Vec3::ZERO
                } else {
                    euler(inverse * w.quat())
                };
                let offset = (w.position() - p.position()).as_vec3();
                let offset = if p.rotation == Vec3::ZERO {
                    offset
                } else {
                    inverse * offset
                };
                Self::D3(Transform3d {
                    translation: safe_div3(offset, p.scale),
                    rotation,
                    scale: safe_div3(w.scale, p.scale),
                    fine: Vec3::ZERO,
                })
            }
            (Self::D2(p), Self::D2(w)) => {
                let offset = Vec2::from_angle(-p.rotation).rotate(w.translation - p.translation);
                Self::D2(Transform {
                    translation: Vec2::new(
                        safe_div(offset.x, p.scale.x),
                        safe_div(offset.y, p.scale.y),
                    ),
                    rotation: w.rotation - p.rotation,
                    scale: Vec2::new(
                        safe_div(w.scale.x, p.scale.x),
                        safe_div(w.scale.y, p.scale.y),
                    ),
                })
            }
            _ => return None,
        })
    }

    /// Placement du parent, sachant que l'enfant est en `self` dans le monde et en `local` dans ce
    /// parent : `parent.compose(local)` redonne `self`.
    #[must_use]
    pub fn parent_of(&self, local: &Self) -> Option<Self> {
        Some(match (self, local) {
            (Self::D3(w), Self::D3(l)) => {
                let turn = w.quat() * l.quat().inverse();
                let scale = safe_div3(w.scale, l.scale);
                let mut parent = Transform3d {
                    rotation: euler(turn),
                    scale,
                    ..*w
                };
                parent.translate(-(turn * (scale * l.translation)));
                Self::D3(parent)
            }
            (Self::D2(w), Self::D2(l)) => {
                let rotation = w.rotation - l.rotation;
                let scale = Vec2::new(
                    safe_div(w.scale.x, l.scale.x),
                    safe_div(w.scale.y, l.scale.y),
                );
                Self::D2(Transform {
                    translation: w.translation
                        - Vec2::from_angle(rotation).rotate(scale * l.translation),
                    rotation,
                    scale,
                })
            }
            _ => return None,
        })
    }

    /// Placement neutre de la même dimension.
    #[must_use]
    pub fn identity_like(&self) -> Self {
        match self {
            Self::D3(_) => Self::D3(Transform3d::IDENTITY),
            Self::D2(_) => Self::D2(Transform::IDENTITY),
        }
    }

    /// Mélange de deux placements de même dimension (`other` si elles diffèrent).
    #[must_use]
    pub fn lerp(&self, other: &Self, alpha: f32) -> Self {
        match (self, other) {
            (Self::D3(a), Self::D3(b)) => Self::D3(a.lerp(b, alpha)),
            (Self::D2(a), Self::D2(b)) => Self::D2(a.lerp(b, alpha)),
            _ => *other,
        }
    }
}

/// Transform monde de `entity` : `Transform3d` s'il existe, sinon `Transform`.
#[must_use]
pub fn world_transform(world: &World, entity: Entity) -> Option<LocalTransform> {
    let e = world.get_entity(entity).ok()?;
    e.get::<Transform3d>()
        .map(|t| LocalTransform::D3(*t))
        .or_else(|| e.get::<Transform>().map(|t| LocalTransform::D2(*t)))
}

fn write_world(world: &mut World, entity: Entity, pose: LocalTransform) {
    match pose {
        LocalTransform::D3(t) => {
            if let Some(mut current) = world.get_mut::<Transform3d>(entity) {
                current.set_if_neq(t);
            } else {
                world.entity_mut(entity).insert(t);
            }
        }
        LocalTransform::D2(t) => {
            if let Some(mut current) = world.get_mut::<Transform>(entity) {
                current.set_if_neq(t);
            } else {
                world.entity_mut(entity).insert(t);
            }
        }
    }
}

/// Parent direct de `entity`.
#[must_use]
pub fn parent_of(world: &World, entity: Entity) -> Option<Entity> {
    world.get::<AttachedTo>(entity).map(|a| a.0)
}

/// Enfants directs de `entity`, dans l'ordre d'attache.
#[must_use]
pub fn children_of(world: &World, entity: Entity) -> Vec<Entity> {
    world
        .get::<Attachments>(entity)
        .map(|a| a.0.clone())
        .unwrap_or_default()
}

/// Ancêtre le plus haut de `entity` (elle-même si elle n'est pas attachée).
#[must_use]
pub fn root_of(world: &World, entity: Entity) -> Entity {
    let mut current = entity;
    while let Some(parent) = parent_of(world, current) {
        current = parent;
    }
    current
}

/// Tous les descendants de `entity` (sans elle), chaque parent avant ses enfants.
#[must_use]
pub fn descendants_of(world: &World, entity: Entity) -> Vec<Entity> {
    let mut out = children_of(world, entity);
    let mut next = 0;
    while next < out.len() {
        let children = children_of(world, out[next]);
        out.extend(children);
        next += 1;
    }
    out
}

fn label(world: &World, entity: Entity) -> String {
    world
        .get::<EntityId>(entity)
        .map_or_else(|| entity.to_string(), ToString::to_string)
}

/// Vérifie que `child` peut être attachée à l'entité `parent`.
///
/// # Errors
/// [`EcsError::AttachCycle`] si `parent` est `child` elle-même ou l'un de ses descendants.
pub fn check_attach(world: &World, child: Entity, parent: Entity) -> Result<(), EcsError> {
    // Sans enfant, elle n'est l'ancêtre de personne : inutile de remonter la chaîne, ce qui
    // rendrait quadratique l'ouverture d'une longue file d'objets.
    if child != parent && world.get::<Attachments>(child).is_none() {
        return Ok(());
    }
    let mut current = Some(parent);
    while let Some(e) = current {
        if e == child {
            return Err(EcsError::AttachCycle {
                child: label(world, child),
                parent: label(world, parent),
            });
        }
        current = parent_of(world, e);
    }
    Ok(())
}

/// Attache `child` à `parent`. Sans `local`, l'enfant reste où il est dans le monde.
///
/// # Errors
/// [`EcsError::EntityNotFound`] ou [`EcsError::AttachCycle`].
pub fn attach(
    world: &mut World,
    child: Entity,
    parent: Entity,
    local: Option<LocalTransform>,
) -> Result<(), EcsError> {
    if world.get_entity(child).is_err() {
        return Err(EcsError::EntityNotFound(child.to_string()));
    }
    let id =
        ensure_id(world, parent).ok_or_else(|| EcsError::EntityNotFound(parent.to_string()))?;
    check_attach(world, child, parent)?;
    world.entity_mut(child).insert(Parent { id, local });
    refresh_attachments(world, child);
    Ok(())
}

/// Détache `child`, qui reste où elle est dans le monde. Renvoie `false` si elle n'était
/// pas attachée.
pub fn detach(world: &mut World, child: Entity) -> bool {
    world
        .get_entity_mut(child)
        .is_ok_and(|mut e| e.take::<Parent>().is_some())
}

/// Relie `child` à l'entité de son [`Parent`] si ce n'est pas déjà fait. `false` si le
/// parent n'existe pas (encore), ou si le lien formerait une boucle.
fn link(world: &mut World, child: Entity) -> bool {
    let Some(id) = world.get::<Parent>(child).map(|p| p.id) else {
        return false;
    };
    if let Some(parent) = parent_of(world, child)
        && world.get::<EntityId>(parent) == Some(&id)
    {
        return true;
    }
    match find_entity(world, id) {
        Some(parent) if check_attach(world, child, parent).is_ok() => {
            world.entity_mut(child).insert(AttachedTo(parent));
            true
        }
        _ => {
            world
                .entity_mut(child)
                .remove::<(AttachedTo, AttachState)>();
            false
        }
    }
}

/// Recalcule un enfant relié d'après le placement monde de son parent.
/// Une position locale n'a de sens qu'entre deux entités placées dans la même dimension : sans
/// cela, l'enfant garde sa place et n'est plus que rangé sous son parent. S'il en retrouve
/// une, l'attache se refait sur place.
fn forget_local(world: &mut World, child: Entity) {
    if let Some(mut link) = world.get_mut::<Parent>(child) {
        link.set_if_neq(Parent {
            id: link.id,
            local: None,
        });
    }
    if world.get::<AttachState>(child).is_some() {
        world.entity_mut(child).remove::<AttachState>();
    }
}

fn update_child(world: &mut World, child: Entity) {
    let Ok(entity) = world.get_entity(child) else {
        return;
    };
    let (Some(parent), Some(link)) = (entity.get::<AttachedTo>(), entity.get::<Parent>()) else {
        return;
    };
    let socket = entity
        .get::<crate::BoneSocket>()
        .map(|s| LocalTransform::D3(s.frame));
    let (parent, given) = (parent.0, link.local);
    let state = entity
        .get::<AttachState>()
        .filter(|s| s.parent == parent)
        .copied();
    let current = world_transform(world, child);
    // Parent sans placement (dossier, objet logique) : simple lien de regroupement.
    let Some(parent_world) = world_transform(world, parent) else {
        if current.is_some() {
            forget_local(world, child);
        } else if state.is_some() {
            world.entity_mut(child).remove::<AttachState>();
        }
        return;
    };
    // Phase 127 : l'enfant suit un os du parent.
    let parent_world = socket
        .and_then(|bone| parent_world.compose(&bone))
        .unwrap_or(parent_world);
    if let (Some(s), Some(given), Some(current)) = (&state, &given, &current)
        && s.parent_world == parent_world
        && s.local == *given
        && s.world == *current
    {
        return;
    }
    let wanted = match (given, &state, &current) {
        // Placement monde retiré à la main : l'enfant n'est plus qu'un lien logique.
        (Some(_), Some(_), None) => None,
        // L'enfant a bougé dans le monde (physique, script) : son local suit. Référence =
        // le parent tel qu'il était, pour qu'un passager qui marche sur un bateau en
        // mouvement avance avec lui.
        (Some(given), Some(s), Some(current)) if given == s.local && *current != s.world => {
            s.parent_world.relative(current)
        }
        (given, ..) => given,
    };
    let placed = |local: LocalTransform| {
        let pose = parent_world.compose(&local)?;
        // La place 3D l'emporte sur la place 2D : un enfant qui a les deux ne suit pas un
        // parent 2D.
        let hidden = matches!(
            (&pose, &current),
            (LocalTransform::D2(_), Some(LocalTransform::D3(_)))
        );
        (!hidden).then_some((local, pose))
    };
    // Sans position locale utilisable : attache sur place. Le résultat ne dépend ainsi que de
    // ce qui s'enregistre, et tous les éditeurs d'une session trouvent le même.
    let found = wanted.and_then(placed).or_else(|| {
        let here = parent_world.relative(current.as_ref()?)?;
        placed(here)
    });
    let Some((local, pose)) = found else {
        if current.is_some() || (given.is_some() && state.is_some()) {
            forget_local(world, child);
        } else if state.is_some() {
            world.entity_mut(child).remove::<AttachState>();
        }
        return;
    };
    write_world(world, child, pose);
    if let Some(mut link) = world.get_mut::<Parent>(child) {
        link.set_if_neq(Parent {
            id: link.id,
            local: Some(local),
        });
    }
    let state = AttachState {
        parent,
        parent_world,
        local,
        world: pose,
    };
    if let Some(mut s) = world.get_mut::<AttachState>(child) {
        *s = state;
    } else {
        world.entity_mut(child).insert(state);
    }
}

/// Met à jour les descendants de `root`, parents d'abord. `stack` sert de tampon.
fn update_subtree(world: &mut World, root: Entity, stack: &mut Vec<Entity>) {
    stack.clear();
    let push = |world: &World, stack: &mut Vec<Entity>, e: Entity| {
        if let Some(a) = world.get::<Attachments>(e) {
            stack.extend(a.0.iter().rev());
        }
    };
    push(world, stack, root);
    while let Some(child) = stack.pop() {
        update_child(world, child);
        push(world, stack, child);
    }
}

/// À appeler après avoir écrit le transform ou le [`Parent`] d'une entité hors d'un tick
/// (commandes, scripts, éditeur) : relie l'entité puis replace ses descendants tout de suite.
/// Ne coûte que quelques lectures pour une entité sans lien.
pub fn refresh_attachments(world: &mut World, entity: Entity) {
    let Ok(e) = world.get_entity(entity) else {
        return;
    };
    let (attached, has_children) = (e.contains::<Parent>(), e.contains::<Attachments>());
    if attached && link(world, entity) {
        update_child(world, entity);
    }
    if has_children {
        update_subtree(world, entity, &mut Vec::new());
    }
}

/// Refait les liens de ces entités après avoir remis leur [`Parent`] et leur position tels
/// quels (annulation). Rien n'est recalculé, sauf la place d'un enfant dont le parent a bougé
/// depuis (autre éditeur).
pub fn relink(world: &mut World, entities: &[Entity]) {
    for entity in entities {
        world.entity_mut(*entity).remove::<AttachState>();
    }
    // Un ancien lien pas encore refait peut faire croire à une boucle : on y revient.
    let mut left = entities.to_vec();
    loop {
        let before = left.len();
        left.retain(|entity| {
            let linked = link(world, *entity);
            if !linked {
                world.entity_mut(*entity).remove::<AttachedTo>();
            }
            !linked && world.get::<Parent>(*entity).is_some()
        });
        if left.is_empty() || left.len() == before {
            break;
        }
    }
    for entity in entities {
        if !keep_in_place(world, *entity) {
            refresh_attachments(world, *entity);
        }
    }
    // Enfants attachés depuis : eux suivent leur parent.
    for entity in entities {
        refresh_children(world, *entity);
    }
}

/// Note que `entity` est à sa place, si sa position est bien, à un arrondi près, celle que
/// donne son parent (ou ne dépend de personne). Sans cette note, son prochain déplacement
/// serait pris pour un écart à corriger.
fn keep_in_place(world: &mut World, entity: Entity) -> bool {
    let (Some(parent), Some(link)) = (
        world.get::<AttachedTo>(entity).map(|a| a.0),
        world.get::<Parent>(entity).copied(),
    ) else {
        return true;
    };
    if world.get::<crate::BoneSocket>(entity).is_some() {
        return false;
    }
    let current = world_transform(world, entity);
    match (world_transform(world, parent), link.local, current) {
        (None, Some(_), Some(_)) => false,
        (None, ..) | (_, None, None) => true,
        (Some(_), None, Some(_)) | (Some(_), Some(_), None) => false,
        (Some(parent_world), Some(local), Some(current)) => {
            let Some(wanted) = parent_world.compose(&local) else {
                return false;
            };
            let same_dimension =
                std::mem::discriminant(&wanted) == std::mem::discriminant(&current);
            if !same_dimension || !nearly(&wanted, &current) {
                return false;
            }
            world.entity_mut(entity).insert(AttachState {
                parent,
                parent_world,
                local,
                world: current,
            });
            true
        }
    }
}

fn nearly(a: &LocalTransform, b: &LocalTransform) -> bool {
    // Position à part, en `f64` : loin du centre, l'arrondi d'une matrice vaut des mètres.
    let parts = |t: &LocalTransform| match t {
        LocalTransform::D3(t) => (
            t.position(),
            glam::Mat3::from_quat(t.quat()) * glam::Mat3::from_diagonal(t.scale),
        ),
        LocalTransform::D2(t) => (
            t.translation.extend(0.0).as_dvec3(),
            glam::Mat3::from_rotation_z(t.rotation)
                * glam::Mat3::from_diagonal(t.scale.extend(1.0)),
        ),
    };
    let ((at_a, turn_a), (at_b, turn_b)) = (parts(a), parts(b));
    let size = turn_a.x_axis.length().max(1.0);
    let slack = 1e-3 * f64::from(size) + 1e-6 * at_a.abs().max_element();
    at_a.abs_diff_eq(at_b, slack) && turn_a.abs_diff_eq(turn_b, 1e-3 * size)
}

/// Replace seulement les descendants de `entity` (aperçu d'un déplacement dans l'éditeur :
/// l'enfant déplacé ne change pas encore de position locale).
pub fn refresh_children(world: &mut World, entity: Entity) {
    if world.get::<Attachments>(entity).is_some() {
        update_subtree(world, entity, &mut Vec::new());
    }
}

/// Appels de [`propagate_attachments`] entre deux nouveaux essais pour un parent introuvable
/// (la recherche parcourt tout le monde).
const ORPHAN_RETRY: u32 = 20;

struct HierarchyQueries {
    links: QueryState<(Entity, &'static Parent, Option<&'static AttachedTo>)>,
    ids: QueryState<&'static EntityId>,
    roots: QueryState<Entity, (With<Attachments>, Without<AttachedTo>)>,
}

/// Requêtes et tampons gardés d'un tick à l'autre (aucune allocation une fois chaud).
#[derive(Resource)]
struct HierarchyCache {
    world: WorldId,
    queries: HierarchyQueries,
    broken: Vec<(Entity, EntityId)>,
    roots: Vec<Entity>,
    stack: Vec<Entity>,
    orphans: HashMap<Entity, EntityId>,
    calls: u32,
}

/// Propage les placements des parents à tous leurs descendants, après avoir relié les
/// [`Parent`] nouveaux ou modifiés. Appelé à la fin de chaque tick et avant l'envoi réseau ;
/// sans entité attachée, le coût est nul.
pub fn propagate_attachments(world: &mut World) {
    let id = world.id();
    if world
        .get_resource::<HierarchyCache>()
        .is_none_or(|c| c.world != id)
    {
        let queries = HierarchyQueries {
            links: world.query(),
            ids: world.query(),
            roots: world.query_filtered(),
        };
        world.insert_resource(HierarchyCache {
            world: id,
            queries,
            broken: Vec::new(),
            roots: Vec::new(),
            stack: Vec::new(),
            orphans: HashMap::new(),
            calls: 0,
        });
    }
    world.resource_scope(|world, mut cache: Mut<'_, HierarchyCache>| {
        let cache = &mut *cache;
        cache.calls = cache.calls.wrapping_add(1);
        if cache.calls.is_multiple_of(ORPHAN_RETRY) {
            cache.orphans.clear();
        }
        cache.queries.ids.update_archetypes(world);
        cache.broken.clear();
        for (entity, parent, link) in cache.queries.links.iter(world) {
            let linked =
                link.is_some_and(|l| cache.queries.ids.get_manual(world, l.0) == Ok(&parent.id));
            if !linked && cache.orphans.get(&entity) != Some(&parent.id) {
                cache.broken.push((entity, parent.id));
            }
        }
        for (entity, id) in &cache.broken {
            if !link(world, *entity) {
                cache.orphans.insert(*entity, *id);
            }
        }
        cache.roots.clear();
        cache.roots.extend(cache.queries.roots.iter(world));
        for root in &cache.roots {
            update_subtree(world, *root, &mut cache.stack);
        }
    });
}

/// ID du parent cité par des composants sérialisés.
#[must_use]
pub fn parent_id(components: &SerializedComponents) -> Option<u64> {
    components.get(PARENT)?.get("id")?.as_u64()
}

/// Remplace l'ID du parent cité par des composants sérialisés ; `None` retire le lien.
pub fn set_parent_id(components: &mut SerializedComponents, id: Option<u64>) {
    match id {
        Some(id) => {
            if let Some(parent) = components.get_mut(PARENT).and_then(Value::as_object_mut) {
                parent.insert("id".to_owned(), Value::from(id));
            }
        }
        None => {
            components.remove(PARENT);
        }
    }
}

/// Range `items` pour que chaque parent vienne avant ses enfants, sans changer l'ordre
/// ailleurs. `key` donne `(id, id du parent)`. Un lien vers un absent ou une boucle est
/// ignoré : ces éléments gardent leur place.
#[must_use]
pub fn parents_first<T>(items: Vec<T>, key: impl Fn(&T) -> (Option<u64>, Option<u64>)) -> Vec<T> {
    let keys: Vec<_> = items.iter().map(&key).collect();
    if keys.iter().all(|(_, parent)| parent.is_none()) {
        return items;
    }
    let by_id: HashMap<u64, usize> = keys
        .iter()
        .enumerate()
        .filter_map(|(i, (id, _))| Some(((*id)?, i)))
        .collect();
    let mut placed = vec![false; items.len()];
    let mut order = Vec::with_capacity(items.len());
    let mut chain = Vec::new();
    for start in 0..items.len() {
        chain.clear();
        let mut current = Some(start);
        while let Some(i) = current
            && !placed[i]
        {
            placed[i] = true;
            chain.push(i);
            current = keys[i].1.and_then(|p| by_id.get(&p).copied());
        }
        order.extend(chain.iter().rev());
    }
    let mut items: Vec<Option<T>> = items.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|i: usize| items[i].take())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn car(world: &mut World) -> (Entity, Entity) {
        let car = world.spawn(Transform3d::from_xyz(10.0, 0.0, 0.0)).id();
        let wheel = world.spawn(Transform3d::from_xyz(11.0, 0.5, 2.0)).id();
        attach(world, wheel, car, None).unwrap();
        (car, wheel)
    }

    fn pos(world: &World, e: Entity) -> Vec3 {
        world.get::<Transform3d>(e).unwrap().translation
    }

    #[test]
    fn child_follows_parent_and_keeps_its_place() {
        let mut world = World::new();
        let (car, wheel) = car(&mut world);
        assert_eq!(pos(&world, wheel), Vec3::new(11.0, 0.5, 2.0));
        let mut t = world.get_mut::<Transform3d>(car).unwrap();
        t.translation.x = 20.0;
        t.rotation.y = 90.0;
        propagate_attachments(&mut world);
        // Local (1, 0,5, 2) tourné de 90° autour de Y : (2, 0,5, −1).
        let p = pos(&world, wheel);
        assert!((p - Vec3::new(22.0, 0.5, -1.0)).length() < 1e-5, "{p}");
        assert!((world.get::<Transform3d>(wheel).unwrap().rotation.y - 90.0).abs() < 1e-4);
    }

    #[test]
    fn moving_a_child_updates_its_local() {
        let mut world = World::new();
        let (car, wheel) = car(&mut world);
        // Le passager avance de 1 m pendant que la voiture avance de 5 m.
        world.get_mut::<Transform3d>(wheel).unwrap().translation.z += 1.0;
        world.get_mut::<Transform3d>(car).unwrap().translation.x += 5.0;
        propagate_attachments(&mut world);
        assert_eq!(pos(&world, wheel), Vec3::new(16.0, 0.5, 3.0));
        let Some(LocalTransform::D3(local)) = world.get::<Parent>(wheel).unwrap().local else {
            panic!("local 3D attendu");
        };
        assert_eq!(local.translation, Vec3::new(1.0, 0.5, 3.0));
    }

    #[test]
    fn writing_the_local_moves_the_child() {
        let mut world = World::new();
        let (_, wheel) = car(&mut world);
        world.get_mut::<Parent>(wheel).unwrap().local =
            Some(LocalTransform::D3(Transform3d::from_xyz(0.0, 3.0, 0.0)));
        propagate_attachments(&mut world);
        assert_eq!(pos(&world, wheel), Vec3::new(10.0, 3.0, 0.0));
    }

    #[test]
    fn chain_never_drifts() {
        let mut world = World::new();
        let (car, wheel) = car(&mut world);
        let bolt = world.spawn(Transform3d::from_xyz(11.0, 0.7, 2.0)).id();
        attach(&mut world, bolt, wheel, None).unwrap();
        let before = world.get::<Parent>(bolt).unwrap().local;
        for i in 0..10_000 {
            let mut t = world.get_mut::<Transform3d>(car).unwrap();
            t.translation.x = i as f32 * 0.3;
            t.rotation = Vec3::new(i as f32 * 0.7, i as f32 * 1.3, i as f32 * 0.1);
            propagate_attachments(&mut world);
        }
        assert_eq!(world.get::<Parent>(bolt).unwrap().local, before);
        let distance = (pos(&world, bolt) - pos(&world, wheel)).length();
        assert!((distance - 0.2).abs() < 1e-3, "{distance}");
    }

    #[test]
    fn removing_the_parent_removes_children_except_kept_ones() {
        let mut world = World::new();
        let (car, wheel) = car(&mut world);
        let bolt = world.spawn(Transform3d::IDENTITY).id();
        attach(&mut world, bolt, wheel, None).unwrap();
        let player = world
            .spawn((Transform3d::from_xyz(10.0, 1.0, 0.0), KeepWhenParentRemoved))
            .id();
        attach(&mut world, player, car, None).unwrap();
        world.despawn(car);
        assert!(world.get_entity(wheel).is_err() && world.get_entity(bolt).is_err());
        assert!(world.get::<Parent>(player).is_none());
        assert!(parent_of(&world, player).is_none());
        assert_eq!(pos(&world, player), Vec3::new(10.0, 1.0, 0.0));
    }

    #[test]
    fn cycles_are_refused() {
        let mut world = World::new();
        let (car, wheel) = car(&mut world);
        let err = attach(&mut world, car, wheel, None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("boucle"), "{err}");
        assert!(attach(&mut world, car, car, None).is_err());
        // Écrite à la main (fichier abîmé), la boucle est ignorée sans bloquer le moteur.
        let id = *world.get::<EntityId>(car).unwrap();
        world.entity_mut(car).insert(Parent::new(id));
        propagate_attachments(&mut world);
        assert!(parent_of(&world, car).is_none());
    }

    #[test]
    fn detach_leaves_the_child_in_place() {
        let mut world = World::new();
        let (car, wheel) = car(&mut world);
        assert!(detach(&mut world, wheel));
        assert!(!detach(&mut world, wheel));
        world.get_mut::<Transform3d>(car).unwrap().translation.x = 50.0;
        propagate_attachments(&mut world);
        assert_eq!(pos(&world, wheel), Vec3::new(11.0, 0.5, 2.0));
        assert!(children_of(&world, car).is_empty());
    }

    #[test]
    fn late_parent_is_linked_when_it_appears() {
        let mut world = World::new();
        let child = world
            .spawn((
                Transform3d::IDENTITY,
                Parent {
                    id: EntityId(7),
                    local: Some(LocalTransform::D3(Transform3d::from_xyz(1.0, 0.0, 0.0))),
                },
            ))
            .id();
        propagate_attachments(&mut world);
        assert_eq!(pos(&world, child), Vec3::ZERO);
        world.spawn((EntityId(7), Transform3d::from_xyz(5.0, 0.0, 0.0)));
        for _ in 0..ORPHAN_RETRY {
            propagate_attachments(&mut world);
        }
        assert_eq!(pos(&world, child), Vec3::new(6.0, 0.0, 0.0));
    }

    #[test]
    fn two_dimensions_and_scale() {
        let mut world = World::new();
        let ship = world
            .spawn(Transform {
                rotation: std::f32::consts::FRAC_PI_2,
                scale: Vec2::splat(2.0),
                ..Transform::from_xy(1.0, 1.0)
            })
            .id();
        let gun = world.spawn(Transform::IDENTITY).id();
        let local = LocalTransform::D2(Transform::from_xy(1.0, 0.0));
        attach(&mut world, gun, ship, Some(local)).unwrap();
        let t = *world.get::<Transform>(gun).unwrap();
        assert!(
            (t.translation - Vec2::new(1.0, 3.0)).length() < 1e-5,
            "{t:?}"
        );
        assert_eq!(t.scale, Vec2::splat(2.0));
    }

    #[test]
    fn json_is_readable_and_errors_explain_the_format() {
        let p: Parent = serde_json::from_str(
            r#"{"id":3,"local":{"translation":[0.8,0.3,1.2],"rotation":[0,90,0]}}"#,
        )
        .unwrap();
        assert!(matches!(p.local, Some(LocalTransform::D3(_))));
        let flat: Parent =
            serde_json::from_str(r#"{"id":3,"local":{"translation":[0.8,0.3]}}"#).unwrap();
        assert!(matches!(flat.local, Some(LocalTransform::D2(_))));
        let err = serde_json::from_str::<Parent>(r#"{"id":3,"local":{"pos":1}}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("translation"), "{err}");
    }

    #[test]
    fn parents_first_is_stable() {
        let items = vec![
            (1, Some(3)),
            (2, None),
            (3, Some(4)),
            (4, None),
            (5, Some(99)),
        ];
        let out = parents_first(items, |(id, p)| (Some(*id), *p));
        let ids: Vec<u64> = out.iter().map(|i| i.0).collect();
        assert_eq!(ids, [4, 3, 1, 2, 5]);
        let cycle = parents_first(vec![(1, Some(2)), (2, Some(1))], |(id, p)| (Some(*id), *p));
        assert_eq!(cycle.len(), 2);
    }

    /// L'ECS supprime les enfants l'un dans l'autre : une longue file débordait de la pile.
    #[test]
    fn a_long_chain_is_removed_on_a_small_stack() {
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                let mut world = World::new();
                let mut chain = vec![world.spawn(Transform3d::IDENTITY).id()];
                for _ in 1..20_000 {
                    let child = world.spawn(Transform3d::IDENTITY).id();
                    attach(&mut world, child, chain[chain.len() - 1], None).unwrap();
                    chain.push(child);
                }
                let passenger = chain[10_000];
                world.entity_mut(passenger).insert(KeepWhenParentRemoved);
                world.despawn(chain[0]);
                assert!(
                    chain[..10_000]
                        .iter()
                        .all(|e| world.get_entity(*e).is_err())
                );
                assert!(chain[10_000..].iter().all(|e| world.get_entity(*e).is_ok()));
                assert!(world.get::<Parent>(passenger).is_none());
                world.despawn(passenger);
                assert!(chain.iter().all(|e| world.get_entity(*e).is_err()));
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
