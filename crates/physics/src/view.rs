//! Affichage des formes de collision, demandé par une touche, l'éditeur ou l'IA.

use bevy_ecs::prelude::Resource;
use bevy_ecs::world::World;

/// `true` : le rendu dessine les formes de collision par-dessus les modèles.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CollisionView(pub bool);

impl CollisionView {
    /// Affichage demandé dans ce monde ?
    #[must_use]
    pub fn is_on(world: &World) -> bool {
        world.get_resource::<Self>().is_some_and(|v| v.0)
    }

    /// Montre les formes, ou les cache.
    pub fn toggle(world: &mut World) {
        let on = Self::is_on(world);
        world.insert_resource(Self(!on));
    }
}
