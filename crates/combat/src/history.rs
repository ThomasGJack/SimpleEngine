//! Historique des positions par tick, pour rembobiner le monde au moment vu par un tireur.

use std::collections::{HashMap, VecDeque};

use glam::{Vec2, Vec3};
use se_ecs::Transform;
use se_net::{POSITION_STEP, dequantize_angle, quantize_angle};

/// Position interpolable : [`Vec2`] dans un monde 2D, [`Vec3`] dans un monde 3D.
pub trait Position: Copy {
    /// Mélange linéaire de `self` (0) à `to` (1).
    #[must_use]
    fn mix(self, to: Self, t: f32) -> Self;
}

impl Position for Vec2 {
    fn mix(self, to: Self, t: f32) -> Self {
        self.lerp(to, t)
    }
}

impl Position for Vec3 {
    fn mix(self, to: Self, t: f32) -> Self {
        self.lerp(to, t)
    }
}

/// Pieds et cap d'un personnage d'un monde 3D (phase 141).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stance {
    /// Pieds (m), arrondis au sol comme dans les instantanés.
    pub position: Vec3,
    /// Cap (radians), arrondi comme dans les instantanés.
    yaw: f32,
}

impl Stance {
    /// `yaw` en degrés.
    #[must_use]
    pub fn new(position: Vec3, yaw: f32) -> Self {
        let rounded = |value: f32| (value / POSITION_STEP).round() * POSITION_STEP;
        Self {
            position: Vec3::new(rounded(position.x), position.y, rounded(position.z)),
            yaw: dequantize_angle(quantize_angle(yaw.to_radians())),
        }
    }

    /// Cap (degrés).
    #[must_use]
    pub fn yaw_degrees(&self) -> f32 {
        self.yaw.to_degrees()
    }
}

impl Position for Stance {
    fn mix(self, to: Self, t: f32) -> Self {
        // Le même calcul que chez le client, sur les mêmes valeurs : dans un demi-tour, les
        // deux font tourner le corps du même côté.
        let turn = |yaw: f32| Transform {
            rotation: yaw,
            ..Transform::IDENTITY
        };
        Self {
            position: self.position.lerp(to.position, t),
            yaw: turn(self.yaw).lerp(&turn(to.yaw), t).rotation,
        }
    }
}

/// Positions des entités combattantes à chacun des derniers ticks (≈ 1 s).
#[derive(Debug, Clone, Default)]
pub struct PositionHistory<P = Vec2> {
    frames: VecDeque<(u32, HashMap<u32, P>)>,
    capacity: usize,
}

impl<P: Position> PositionHistory<P> {
    /// Historique de `capacity` ticks.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            frames: VecDeque::with_capacity(capacity.max(2)),
            capacity: capacity.max(2),
        }
    }

    /// Enregistre les positions du tick `tick` (un tick plus ancien ou égal au dernier
    /// remplace l'historique à partir de lui).
    pub fn record(&mut self, tick: u32, positions: impl IntoIterator<Item = (u32, P)>) {
        while self.frames.back().is_some_and(|(t, _)| *t >= tick) {
            self.frames.pop_back();
        }
        self.frames
            .push_back((tick, positions.into_iter().collect()));
        while self.frames.len() > self.capacity {
            self.frames.pop_front();
        }
    }

    /// Plus ancien et plus récent ticks enregistrés.
    #[must_use]
    pub fn range(&self) -> Option<(u32, u32)> {
        Some((self.frames.front()?.0, self.frames.back()?.0))
    }

    /// Ticks enregistrés.
    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// `true` si vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Identifiants présents au tick (entier) le plus proche de `tick`.
    #[must_use]
    pub fn ids_near(&self, tick: f64) -> Vec<u32> {
        let frame = self.frames.iter().min_by(|a, b| {
            (f64::from(a.0) - tick)
                .abs()
                .total_cmp(&(f64::from(b.0) - tick).abs())
        });
        frame.map_or_else(Vec::new, |(_, m)| m.keys().copied().collect())
    }

    /// Position de `id` au tick fractionnaire `tick`, interpolée entre les deux ticks
    /// encadrants (comme l'interpolation du client). Hors historique : la valeur la plus
    /// proche. `None` si l'entité n'y figure pas.
    #[must_use]
    pub fn sample(&self, id: u32, tick: f64) -> Option<P> {
        let mut before: Option<(f64, P)> = None;
        for (t, frame) in &self.frames {
            let Some(p) = frame.get(&id) else {
                continue;
            };
            let t = f64::from(*t);
            if t >= tick {
                return Some(match before {
                    Some((t0, p0)) if t > t0 => p0.mix(*p, ((tick - t0) / (t - t0)) as f32),
                    _ => *p,
                });
            }
            before = Some((t, *p));
        }
        before.map(|(_, p)| p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_and_forgets() {
        let mut h = PositionHistory::new(3);
        for tick in 10..14u32 {
            h.record(tick, [(1, Vec2::new(tick as f32, 0.0))]);
        }
        assert_eq!(h.range(), Some((11, 13)));
        assert_eq!(h.sample(1, 12.25), Some(Vec2::new(12.25, 0.0)));
        assert_eq!(h.sample(1, 5.0), Some(Vec2::new(11.0, 0.0)));
        assert_eq!(h.sample(1, 99.0), Some(Vec2::new(13.0, 0.0)));
        assert_eq!(h.sample(2, 12.0), None);
        h.record(12, [(1, Vec2::ZERO)]);
        assert_eq!(h.range(), Some((11, 12)));
    }
}
