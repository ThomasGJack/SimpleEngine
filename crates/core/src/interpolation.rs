//! Interpolation du rendu entre deux ticks logiques.
//!
//! La logique tourne à pas fixe (20 Hz par défaut) mais l'écran se rafraîchit plus vite :
//! on garde le `Transform` du tick précédent et le rendu affiche un mélange des deux.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::{EntityRef, World};
use se_ecs::{Transform, Transform3d};

/// `Transform` de l'entité au tick précédent. Géré par le moteur, jamais sauvegardé.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct PreviousTransform(pub Transform);

/// `Transform3d` de l'entité au tick précédent. Géré par le moteur, jamais sauvegardé.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct PreviousTransform3d(pub Transform3d);

/// Copie le `Transform` courant de chaque entité dans son [`PreviousTransform`]
/// (ajouté s'il manque). Appelé par [`crate::Engine::tick`] avant les systèmes.
pub fn snapshot_previous_transforms(world: &mut World) {
    let mut missing: Vec<(Entity, Transform)> = Vec::new();
    let mut query = world.query::<(Entity, &Transform, Option<&mut PreviousTransform>)>();
    for (entity, transform, previous) in query.iter_mut(world) {
        match previous {
            Some(mut previous) => previous.0 = *transform,
            None => missing.push((entity, *transform)),
        }
    }
    for (entity, transform) in missing {
        if let Ok(mut entity) = world.get_entity_mut(entity) {
            entity.insert(PreviousTransform(transform));
        }
    }
    let mut missing: Vec<(Entity, Transform3d)> = Vec::new();
    let mut query = world.query::<(Entity, &Transform3d, Option<&mut PreviousTransform3d>)>();
    for (entity, transform, previous) in query.iter_mut(world) {
        match previous {
            Some(mut previous) => previous.0 = *transform,
            None => missing.push((entity, *transform)),
        }
    }
    for (entity, transform) in missing {
        if let Ok(mut entity) = world.get_entity_mut(entity) {
            entity.insert(PreviousTransform3d(transform));
        }
    }
}

/// `Transform3d` à afficher pour `entity`, interpolé comme [`interpolated_transform`].
#[must_use]
pub fn interpolated_transform3d(entity: &EntityRef<'_>, alpha: f32) -> Option<Transform3d> {
    let current = entity.get::<Transform3d>()?;
    Some(match entity.get::<PreviousTransform3d>() {
        Some(previous) => previous.0.lerp(current, alpha.clamp(0.0, 1.0)),
        None => *current,
    })
}

/// `Transform` à afficher pour `entity` : interpolé entre le tick précédent et le courant.
///
/// Sans `PreviousTransform` (entité créée depuis le dernier tick), renvoie le courant.
#[must_use]
pub fn interpolated_transform(entity: &EntityRef<'_>, alpha: f32) -> Option<Transform> {
    let current = entity.get::<Transform>()?;
    Some(match entity.get::<PreviousTransform>() {
        Some(previous) => previous.0.lerp(current, alpha.clamp(0.0, 1.0)),
        None => *current,
    })
}
