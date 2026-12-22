//! Vagues d'une mer ou d'un lac : la même houle que l'image (`gerstner` dans `liquid.wgsl`).

use glam::{Vec2, Vec3};

/// Angle avec le vent (rad) et longueur (m) de chaque train de vagues.
const TRAINS: [(f32, f32); 4] = [(0.0, 38.0), (0.6, 21.0), (-0.45, 13.0), (1.2, 7.0)];
/// Pesanteur de la relation de dispersion en eau profonde (m/s²).
const GRAVITY: f32 = 9.81;
/// Essais pour retrouver le point au repos qui arrive sous un point donné.
const TRIES: usize = 4;

/// Houle d'une étendue à un instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Waves {
    /// Hauteur réglée (m).
    pub height: f32,
    /// Vent (X, Z) en m/s.
    pub wind: Vec2,
    /// Instant (s).
    pub time: f32,
}

/// Surface en un point, au-dessus du niveau moyen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WavePoint {
    /// Hauteur (m).
    pub rise: f32,
    /// Pente (X, Z).
    pub slope: Vec2,
    /// Vitesse de l'eau à la surface (m/s) : elle tourne au passage de la vague.
    pub velocity: Vec3,
}

impl Waves {
    /// Ce que fait la surface à la verticale de `p` (X, Z du monde).
    #[must_use]
    pub fn at(&self, p: Vec2) -> WavePoint {
        let mut rest = p;
        let mut found = self.lifted(rest);
        for _ in 1..TRIES {
            rest = p - found.0;
            found = self.lifted(rest);
        }
        found.1
    }

    /// Point au repos `rest` : son déplacement horizontal et la surface là où il arrive.
    fn lifted(&self, rest: Vec2) -> (Vec2, WavePoint) {
        let wind = if self.wind.length_squared() < 0.01 {
            Vec2::X
        } else {
            self.wind
        };
        let base = wind.y.atan2(wind.x);
        let strength = (self.wind.length() / 6.0).clamp(0.3, 2.0);
        let mut shift = Vec2::ZERO;
        let mut point = WavePoint::default();
        for (angle, length) in TRAINS {
            let (sin, cos) = (base + angle).sin_cos();
            let d = Vec2::new(cos, sin);
            let k = std::f32::consts::TAU / length;
            let speed = (GRAVITY / k).sqrt();
            let amplitude = self.height * strength * length / 38.0 * 0.5;
            let q = (0.55 / (k * amplitude * 4.0 + 0.001)).min(1.0) * amplitude;
            let (s, c) = (k * (d.dot(rest) - speed * self.time)).sin_cos();
            shift += d * q * c;
            point.rise += amplitude * s;
            point.slope += d * k * amplitude * c;
            let turn = k * speed;
            point.velocity += Vec3::new(d.x * q * s, -amplitude * c, d.y * q * s) * turn;
        }
        (shift, point)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slope_and_speed_are_those_of_the_surface() {
        let waves = |time| Waves {
            height: 0.6,
            wind: Vec2::new(5.0, 2.0),
            time,
        };
        let e = 0.01;
        for i in 0..200 {
            let p = Vec2::new(i as f32 * 1.7, i as f32 * -0.9);
            let here = waves(3.0).at(p);
            // Le point repart de sa place au repos : la hauteur trouvée est bien celle au-dessus
            // de `p`, sans saut d'un point au suivant.
            let next = waves(3.0).at(p + Vec2::X * e);
            assert!((next.rise - here.rise).abs() < 0.01, "{p}");
            let measured = (next.rise - here.rise) / e;
            assert!(
                (measured - here.slope.x).abs() < 0.15,
                "{measured} {here:?}"
            );
            let later = waves(3.0 + e).at(p);
            assert!((later.rise - here.rise).abs() < 0.05);
            assert!(here.velocity.length() < 3.0);
        }
    }
}
