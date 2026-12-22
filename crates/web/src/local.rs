//! Monde simulé dans la page, sans serveur : ses entités prêtes à dessiner.

use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::{EntityRef, World};
use se_core::PreviousTransform3d;
use se_ecs::{Environment, Transform, Transform3d};
use se_net::NetPose;

use crate::session::{DrawAnimation, DrawEntity, Look, WebScene};

impl WebScene {
    /// Entités visibles de `world`, placées entre ses deux derniers ticks (`alpha` : 0 à 1).
    /// `time` : temps du jeu (s).
    #[must_use]
    pub fn of_world(world: &mut World, time: f32, alpha: f32) -> Self {
        let mut scene = Self {
            time,
            ..Self::default()
        };
        scene.wind = world.get_resource::<se_wind::WindField>().cloned();
        let mut entities = world.query::<EntityRef>();
        let mut found: Vec<(Entity, DrawEntity)> = Vec::new();
        for e in entities.iter(world) {
            if let Some(environment) = e.get::<Environment>() {
                scene.environment = Some(*environment);
            }
            let look = Look::of(e);
            if look.is_empty() {
                continue;
            }
            if scene.sun.is_none() {
                scene.sun = look.sun;
            }
            let transform3d = e.get::<Transform3d>().map(|now| {
                e.get::<PreviousTransform3d>()
                    .map_or(*now, |before| before.0.lerp(now, alpha))
            });
            scene.is_3d |= transform3d.is_some();
            let transform = match (&transform3d, e.get::<Transform>()) {
                (Some(t), _) => NetPose::from_3d(t).transform,
                (None, Some(t)) => *t,
                (None, None) => continue,
            };
            let animation = e.get::<se_ecs::Animator>().map(|a| DrawAnimation {
                clip: a.clip.clone(),
                time: a.time,
                looping: a.looping,
            });
            found.push((
                e.id(),
                DrawEntity {
                    net_id: e.id().index_u32(),
                    own: false,
                    transform,
                    transform3d,
                    look: Arc::new(look),
                    animation,
                },
            ));
        }
        // L'ordre de dessin en 2D : celui de la création.
        found.sort_by_key(|(e, _)| e.index_u32());
        scene.entities = found.into_iter().map(|(_, e)| e).collect();
        scene
    }
}
