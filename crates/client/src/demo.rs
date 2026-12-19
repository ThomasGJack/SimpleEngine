//! Système de démonstration (`--demo-spin`) : fait tourner la scène pour montrer
//! l'interpolation entre deux ticks. Sans état : chaque tick applique une petite rotation.

use bevy_ecs::system::{Query, Res};
use glam::Vec2;
use se_core::FixedStep;
use se_ecs::Transform;

/// Vitesse de rotation de la scène autour de l'origine, en radians par seconde.
pub const SPIN_SPEED: f32 = 0.3;

/// Tourne chaque entité autour de l'origine et sur elle-même.
pub fn spin_scene(step: Res<FixedStep>, mut query: Query<&mut Transform>) {
    let angle = SPIN_SPEED * step.0;
    let rotation = Vec2::from_angle(angle);
    for mut transform in &mut query {
        transform.translation = rotation.rotate(transform.translation);
        transform.rotation = (transform.rotation + angle * 4.0) % std::f32::consts::TAU;
    }
}
