//! Endroits où la pesanteur n'est pas celle du monde (intérieur d'un vaisseau, phase 170).

use bevy_ecs::resource::Resource;
use glam::DVec3;

/// Boule où la pesanteur est `gravity`, vers le bas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GravityZone {
    /// Centre (m).
    pub center: DVec3,
    /// Rayon (m).
    pub reach: f64,
    /// Pesanteur (m/s²).
    pub gravity: f32,
}

/// Toutes les zones du monde. Les personnages les suivent, côté serveur comme dans la
/// prédiction du client.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct GravityZones(pub Vec<GravityZone>);

impl GravityZones {
    /// Pesanteur particulière en `position`, s'il y en a une.
    #[must_use]
    pub fn at(&self, position: DVec3) -> Option<f32> {
        (self.0.iter())
            .find(|z| z.center.distance_squared(position) <= z.reach * z.reach)
            .map(|z| z.gravity)
    }
}
