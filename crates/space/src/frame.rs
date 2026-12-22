//! Du ciel au monde du jeu : le centre du monde est un lieu de l'astre d'attache, X vers l'est,
//! Y vers le haut, Z vers le sud. Ce repère tourne avec l'astre, comme une base de lancement.

use glam::{DMat3, DQuat, DVec3};

use crate::kepler::Motion;
use crate::sky::Body;

/// Repère du monde du jeu à un instant donné, vu du centre de l'astre d'attache.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Centre du monde (m).
    pub origin: DVec3,
    /// Axes du monde vers axes fixes.
    pub turn: DQuat,
}

impl Frame {
    /// Lieu de `body` à `latitude` et `longitude` (degrés), à l'instant `time` (s).
    #[must_use]
    pub fn at(body: &Body, (latitude, longitude): (f64, f64), time: f64) -> Self {
        let (lat, lon) = (
            latitude.to_radians(),
            longitude.to_radians() + (body.spin() * time) % std::f64::consts::TAU,
        );
        let up = DVec3::new(lat.cos() * lon.cos(), lat.sin(), -lat.cos() * lon.sin());
        let east = DVec3::new(-lon.sin(), 0.0, -lon.cos());
        Self {
            origin: up * body.radius,
            turn: DQuat::from_mat3(&DMat3::from_cols(east, up, east.cross(up))),
        }
    }

    /// Point du ciel, donné autour de l'astre d'attache, dans le monde du jeu.
    #[must_use]
    pub fn to_world(&self, position: DVec3) -> DVec3 {
        self.turn.inverse() * (position - self.origin)
    }

    /// Point du monde du jeu, autour de l'astre d'attache.
    #[must_use]
    pub fn to_sky(&self, position: DVec3) -> DVec3 {
        self.origin + self.turn * position
    }

    /// Mouvement dans le ciel d'un point immobile dans le monde du jeu.
    #[must_use]
    pub fn fixed(&self, body: &Body, position: DVec3) -> Motion {
        let position = self.to_sky(position);
        Motion {
            position,
            velocity: body.surface_velocity(position),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky::earth;

    #[test]
    fn the_world_stands_upright_and_turns_with_the_planet() {
        let body = earth();
        for (place, time) in [
            ((0.0, 0.0), 0.0),
            ((48.8, 2.3), 5_000.0),
            ((-60.0, -170.0), 80_000.0),
        ] {
            let frame = Frame::at(&body, place, time);
            assert!((frame.turn * DVec3::Y - frame.origin.normalize()).length() < 1e-9);
            // Le nord est vers −Z.
            assert!((frame.turn * DVec3::NEG_Z).y > 0.0);
            let p = DVec3::new(120.0, 5.0, -40.0);
            assert!((frame.to_world(frame.to_sky(p)) - p).length() < 1e-6);
            // Vitesse du sol : celle qu'on mesure en dérivant la position.
            let later = Frame::at(&body, place, time + 1e-3);
            let measured = (later.to_sky(p) - frame.to_sky(p)) / 1e-3;
            assert!((measured - frame.fixed(&body, p).velocity).length() < 1e-2);
        }
    }
}
