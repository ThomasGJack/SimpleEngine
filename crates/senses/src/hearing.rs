//! Ouïe : propagation du son en décibels.
//!
//! - **Distance** : onde sphérique, −6 dB à chaque doublement (20·log₁₀ d).
//! - **Murs** : un `AudioOccluder` retire ce que son absorption indique ; un collider fixe sans
//!   `AudioOccluder` retire [`WALL_LOSS_DB`].
//! - **Détour** : s'il y a un mur, le son peut aussi faire le tour par le chemin à pied
//!   (porte ouverte, couloir), avec la distance parcourue et 3 dB par coin. Le trajet le plus
//!   fort l'emporte.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_audio::{Acoustics, AudioOccluder};
use se_command::Noise;
use se_ecs::root_of;
use se_nav::{LinkMask, NavWorld};
use se_physics::{Physics, Physics3d};

use crate::sight::entity_from;

/// Perte (dB) à travers un collider fixe sans `AudioOccluder` : cloison ordinaire.
pub const WALL_LOSS_DB: f32 = 30.0;
/// Perte (dB) à chaque coin d'un détour.
const CORNER_LOSS_DB: f32 = 3.0;
/// Au-delà, aucun bruit n'est entendu (m).
pub const MAX_AUDIBLE_RANGE: f32 = 500.0;
/// Hauteur du trajet du son au-dessus du sol dans un détour (m).
const DETOUR_HEIGHT: f32 = 1.0;

/// Niveau (dB) à `distance` mètres d'une source de `loudness` dB à 1 m, sans obstacle.
#[must_use]
pub fn level_at(loudness: f32, distance: f32) -> f32 {
    loudness - 20.0 * distance.max(1.0).log10()
}

/// Distance (m) à laquelle un bruit tombe au seuil `threshold`, sans obstacle.
#[must_use]
pub fn audible_range(loudness: f32, threshold: f32) -> f32 {
    if loudness <= threshold {
        return 0.0;
    }
    10_f32
        .powf((loudness - threshold) / 20.0)
        .min(MAX_AUDIBLE_RANGE)
}

/// Ce qu'une oreille reçoit d'un bruit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    /// Niveau reçu (dB).
    pub level: f32,
    /// Distance directe (m).
    pub distance: f32,
    /// Perte à travers les murs, en ligne droite (dB).
    pub wall_loss: f32,
    /// Longueur du détour, s'il est plus fort que la ligne droite (m).
    pub detour: Option<f32>,
}

/// Niveau reçu en `ear` par l'entité `listener`. `floor` : niveau sous lequel il est inutile
/// de chercher un détour.
#[must_use]
pub fn hear(
    world: &World,
    acoustics: &Acoustics,
    listener: Entity,
    ear: Vec3,
    noise: &Noise,
    source: Option<Entity>,
    floor: f32,
) -> Heard {
    // Un pas est un bruit au ras du sol : le trajet part juste au-dessus.
    let origin = if noise.flat {
        noise.position
    } else {
        noise.position + Vec3::Y * 0.2
    };
    let distance = (origin - ear).length();
    let open = level_at(noise.loudness, distance);
    let mut out = Heard {
        level: open,
        distance,
        wall_loss: 0.0,
        detour: None,
    };
    if open < floor {
        return out;
    }
    let ignored = [
        Some(root_of(world, listener)),
        source.map(|e| root_of(world, e)),
    ];
    out.wall_loss = wall_loss(world, acoustics, origin, ear, noise.flat, ignored);
    out.level = open - out.wall_loss;
    if out.wall_loss > 0.0
        && !noise.flat
        && let Some((length, corners)) = detour(
            world,
            acoustics,
            noise.position,
            ear,
            ignored,
            noise.loudness,
            floor,
        )
    {
        #[allow(clippy::cast_precision_loss)]
        let around = level_at(noise.loudness, length) - CORNER_LOSS_DB * corners as f32;
        if around > out.level {
            out.level = around;
            out.detour = Some(length);
        }
    }
    out
}

/// Perte (dB) des obstacles traversés par le segment.
fn wall_loss(
    world: &World,
    acoustics: &Acoustics,
    a: Vec3,
    b: Vec3,
    flat: bool,
    ignored: [Option<Entity>; 2],
) -> f32 {
    let mut loss = 0.0;
    for o in &acoustics.obstacles {
        let around_both = o.bounds.contains(a) && o.bounds.contains(b);
        if !around_both && o.bounds.hits_segment(a, b) {
            loss += -20.0 * (1.0 - o.absorption.clamp(0.0, 0.999)).log10();
        }
    }
    let length = (b - a).length();
    let Some(direction) = (b - a).try_normalize() else {
        return loss;
    };
    let counts = |user_data: u128| {
        let e = entity_from(user_data);
        world.get::<AudioOccluder>(e).is_none() && !ignored.contains(&Some(root_of(world, e)))
    };
    let mut walls: Vec<Entity> = if flat {
        use se_physics::rapier2d::prelude as rp;
        let Some(physics) = world.get_resource::<Physics>() else {
            return loss;
        };
        let ray = rp::Ray::new(
            rp::Vector::new(a.x, a.y),
            rp::Vector::new(direction.x, direction.y),
        );
        let filter = rp::QueryFilter::exclude_dynamic().exclude_sensors();
        physics
            .rapier()
            .intersect_ray(ray, length, true, filter)
            .filter(|(_, c, _)| counts(c.user_data))
            .map(|(_, c, _)| entity_from(c.user_data))
            .collect()
    } else {
        use se_physics::rapier3d::prelude as rp;
        let Some(physics) = world.get_resource::<Physics3d>() else {
            return loss;
        };
        let ray = rp::Ray::new(
            rp::Vector::new(a.x, a.y, a.z),
            rp::Vector::new(direction.x, direction.y, direction.z),
        );
        let filter = rp::QueryFilter::exclude_dynamic().exclude_sensors();
        physics
            .rapier()
            .intersect_ray(ray, length, true, filter)
            .filter(|(_, c, _)| counts(c.user_data))
            .map(|(_, c, _)| entity_from(c.user_data))
            .collect()
    };
    walls.sort_unstable();
    walls.dedup();
    #[allow(clippy::cast_precision_loss)]
    let count = walls.len() as f32;
    loss + WALL_LOSS_DB * count
}

/// Longueur et nombre de coins du chemin à pied, s'il laisse vraiment passer le son.
fn detour(
    world: &World,
    acoustics: &Acoustics,
    from: Vec3,
    ear: Vec3,
    ignored: [Option<Entity>; 2],
    loudness: f32,
    floor: f32,
) -> Option<(f32, usize)> {
    let nav = world.get_resource::<NavWorld>()?;
    let route = nav.mesh.find_path_3d(from, ear, LinkMask::NONE).ok()?;
    let points: Vec<Vec3> = route
        .points
        .iter()
        .zip(&route.heights)
        .map(|(p, h)| Vec3::new(p.x, h + DETOUR_HEIGHT, p.y))
        .collect();
    let length: f32 = points.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    let corners = points.len().saturating_sub(2);
    if level_at(loudness, length) < floor {
        return None;
    }
    // Le navmesh peut ignorer un mur : le son, lui, ne passe pas.
    let open = points
        .windows(2)
        .all(|w| wall_loss(world, acoustics, w[0], w[1], false, ignored) <= 0.0);
    open.then_some((length, corners))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_loses_six_decibels_when_distance_doubles() {
        let loss = level_at(60.0, 5.0) - level_at(60.0, 10.0);
        assert!((loss - 6.0206).abs() < 0.001, "{loss}");
        assert!((level_at(60.0, 0.1) - 60.0).abs() < 1e-6);
    }

    #[test]
    fn range_matches_the_level() {
        let r = audible_range(50.0, 30.0);
        assert!((r - 10.0).abs() < 0.001, "{r}");
        assert!((level_at(50.0, r) - 30.0).abs() < 0.001);
        assert!(audible_range(20.0, 30.0).abs() < f32::EPSILON);
        assert!((audible_range(140.0, 30.0) - MAX_AUDIBLE_RANGE).abs() < f32::EPSILON);
    }
}
