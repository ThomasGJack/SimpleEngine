//! Balles tirées d'un coup (lancer de rayon) : ce qu'elles ont touché pendant le tick, pour les
//! systèmes que l'impact intéresse (la destruction, phase 119).

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use glam::Vec3;

/// Impact d'une balle sur le décor ou un objet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BulletImpact {
    /// Entité touchée.
    pub entity: Entity,
    /// Tireur.
    pub shooter: Entity,
    /// Point touché (monde, m).
    pub point: Vec3,
    /// Direction de la balle, unitaire.
    pub direction: Vec3,
    /// Masse (kg).
    pub mass: f32,
    /// Vitesse (m/s).
    pub speed: f32,
    /// Rayon (m).
    pub radius: f32,
}

/// Impacts pas encore lus. Présente seulement si un système les lit : sans lui, rien ne
/// s'accumule.
#[derive(Resource, Debug, Default)]
pub struct BulletImpacts(pub Vec<BulletImpact>);
