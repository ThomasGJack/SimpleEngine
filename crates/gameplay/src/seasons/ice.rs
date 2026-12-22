//! Glace des lacs : à partir de 10 cm, on marche dessus.

use bevy_ecs::prelude::{Commands, Entity, Query};
use glam::Vec3;
use se_ecs::{IceCover, Water};
use se_physics::{Collider3d, ColliderShape3d};

/// Épaisseur (m) de la dalle solide, sous la surface.
const SLAB: f32 = 0.4;

/// Dalle de glace qui couvre `water`.
#[must_use]
pub fn ice_collider(water: &Water) -> Collider3d {
    let mut c = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(water.size[0], SLAB, water.size[1]) / 2.0,
    });
    // Glace vers 0 °C sous une semelle ou un pneu.
    c.friction = 0.08;
    c.offset = Vec3::new(0.0, -SLAB / 2.0, 0.0);
    c
}

/// Système : rend solide l'eau gelée, et la rouvre au dégel. Une étendue qui porte déjà une
/// autre forme n'est pas touchée.
pub fn ice_system(
    waters: Query<'_, '_, (Entity, &Water, Option<&IceCover>, Option<&Collider3d>)>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, water, ice, collider) in &waters {
        let bears = ice.is_some_and(|i| i.thickness >= IceCover::BEARS);
        match collider {
            None if bears => {
                commands.entity(entity).insert(ice_collider(water));
            }
            Some(c) if !bears && *c == ice_collider(water) => {
                commands.entity(entity).remove::<Collider3d>();
            }
            _ => {}
        }
    }
}
