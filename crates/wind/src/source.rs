//! Sources locales : jets de ventilateur, souffle de rotor, tornades.

use std::f32::consts::SQRT_2;

use glam::{Quat, Vec3};
use se_ecs::{Transform3d, WindSource, WindSourceKind};

/// Sous cette vitesse (m/s), une source ne compte plus.
const FAINT: f32 = 0.2;
/// Longueur du cœur d'un jet rond, en diamètres (Rajaratnam, 1976).
const CORE: f32 = 6.0;
/// Rayon le plus grand d'une source (m).
pub(crate) const MAX_RADIUS: f32 = 2000.0;
/// Souffle le plus fort d'une source (m/s).
pub(crate) const MAX_SPEED: f32 = 200.0;

/// Souffle d'un rotor en vol, pour un tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotorWash {
    /// Centre du rotor.
    pub position: Vec3,
    /// Sens du souffle (unitaire).
    pub down: Vec3,
    /// Rayon des pales (m).
    pub radius: f32,
    /// Vitesse de l'air sous les pales (m/s), une fois le jet resserré.
    pub speed: f32,
}

/// Rotors en vol. Les véhicules la remplissent à chaque tick ; tissus, fumées et objets légers
/// sentent leur souffle par [`crate::WindField::at`]. Le vent moyen, que lisent les véhicules
/// prédits par leur conducteur, l'ignore : serveur et client ne placent pas les appareils
/// voisins au même endroit au même instant.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default, PartialEq)]
pub struct RotorWashes(pub Vec<RotorWash>);

/// Source placée dans le monde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placed {
    pub source: WindSource,
    pub position: Vec3,
    /// Sens du souffle (unitaire).
    pub axis: Vec3,
    /// Hauteur du sol sous la source.
    pub ground: f32,
}

/// Jet rond libre : la quantité de mouvement se conserve, le jet s'élargit et ralentit.
fn jet(radius: f32, speed: f32, along: f32, across: f32) -> f32 {
    let spread = (along / (CORE * 2.0 * radius)).max(1.0);
    let width = SQRT_2 * radius * spread;
    let edge = across / width;
    speed / spread * (-edge * edge).exp()
}

impl Placed {
    pub(crate) fn new(mut source: WindSource, t: &Transform3d, ground: f32) -> Option<Self> {
        let usable = source.on
            && source.radius.is_finite()
            && source.radius > 0.0
            && source.speed.is_finite()
            && source.speed > 0.0
            && t.translation.is_finite();
        source.radius = source.radius.min(MAX_RADIUS);
        source.speed = source.speed.min(MAX_SPEED);
        let rotation: Quat = t.quat();
        usable.then(|| Self {
            source,
            position: t.translation,
            axis: match source.kind {
                WindSourceKind::Fan => (rotation * Vec3::Z).normalize_or(Vec3::Z),
                WindSourceKind::Rotor => (rotation * Vec3::NEG_Y).normalize_or(Vec3::NEG_Y),
                WindSourceKind::Tornado => Vec3::Y,
            },
            ground,
        })
    }

    /// Rotor en vol.
    pub(crate) fn wash(w: &RotorWash, ground: f32) -> Option<Self> {
        let usable = w.position.is_finite()
            && w.down.is_normalized()
            && w.radius.is_finite()
            && w.radius > 0.0
            && w.speed.is_finite()
            && w.speed > FAINT;
        usable.then(|| Self {
            source: WindSource {
                radius: w.radius,
                speed: w.speed,
                ..WindSource::new(WindSourceKind::Rotor)
            },
            position: w.position,
            axis: w.down,
            ground,
        })
    }

    /// `p` est-il assez près pour sentir ce souffle ? Au-delà, il tombe sous 5 %.
    pub(crate) fn is_near(&self, p: Vec3) -> bool {
        (p - self.position).length_squared() < (20.0 * self.source.radius).powi(2)
    }

    /// Un mur entre la source et le point arrête-t-il ce souffle ?
    pub(crate) fn is_blocked_by_walls(&self) -> bool {
        self.source.kind != WindSourceKind::Tornado
    }

    /// Souffle en `p` (m/s).
    pub(crate) fn at(&self, p: Vec3) -> Vec3 {
        let WindSource {
            radius: r, speed, ..
        } = self.source;
        let d = p - self.position;
        match self.source.kind {
            WindSourceKind::Fan => self.stream(d, r, speed),
            WindSourceKind::Rotor => {
                let above_ground = (p.y - self.ground).max(0.0);
                let height = (self.position.y - self.ground).max(0.0);
                // Près du sol, l'air qui descend tourne et part sur les côtés.
                let turned = (-above_ground / r).exp();
                let down = self.stream(d, r, speed) * (1.0 - turned);
                let flat = Vec3::new(d.x, 0.0, d.z);
                let far = flat.length();
                if far < 1e-3 || d.y > 0.0 {
                    return down;
                }
                let arriving = jet(r, speed, height, 0.0);
                let layer = 0.25 * far.max(r);
                let speed_out =
                    arriving * (far / r).min(r / far) * (-(above_ground / layer).powi(2)).exp();
                down + flat / far * speed_out
            }
            WindSourceKind::Tornado => {
                let agl = p.y - self.ground;
                let top = self.source.height.max(1.0);
                let fade = (1.0 - (agl / top - 0.8) / 0.2).clamp(0.0, 1.0);
                let flat = Vec3::new(d.x, 0.0, d.z);
                let far = flat.length();
                if fade <= 0.0 || far > r * speed / FAINT {
                    return Vec3::ZERO;
                }
                let x = far / r;
                // Tourbillon de Burgers et Rott : maximum `speed` à la distance `r`.
                let spin = if x < 1e-3 {
                    0.0
                } else {
                    speed * 1.3979 / x * (1.0 - (-1.2564 * x * x).exp())
                };
                let out = flat.normalize_or_zero();
                let around = Vec3::new(out.z, 0.0, -out.x);
                // Le frottement du sol casse l'équilibre : l'air y est aspiré vers le centre.
                let inflow = 0.4 * spin * (-agl.max(0.0) / (0.5 * r)).exp();
                let lift = 0.6 * speed * (-x * x).exp() * (agl / (0.3 * r)).clamp(0.0, 1.0);
                (around * spin - out * inflow + Vec3::Y * lift) * fade
            }
        }
    }

    /// Jet devant les pales, aspiration derrière.
    fn stream(&self, d: Vec3, r: f32, speed: f32) -> Vec3 {
        let along = d.dot(self.axis);
        let side = d - self.axis * along;
        if along >= 0.0 {
            let v = jet(r, speed, along, side.length());
            if v < FAINT { Vec3::ZERO } else { self.axis * v }
        } else {
            // Puits : le même débit, réparti sur une demi-sphère.
            let v = speed * (r * r / (2.0 * d.length_squared())).min(1.0);
            if v < FAINT {
                Vec3::ZERO
            } else {
                -d.normalize_or_zero() * v
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(kind: WindSourceKind, y: f32) -> Placed {
        let t = Transform3d {
            translation: Vec3::Y * y,
            ..Transform3d::default()
        };
        Placed::new(WindSource::new(kind), &t, 0.0).unwrap()
    }

    #[test]
    fn a_jet_keeps_its_momentum() {
        let momentum = |along: f32| -> f32 {
            (0..4000)
                .map(|i| {
                    let r = (i as f32 + 0.5) * 0.005;
                    jet(0.5, 8.0, along, r).powi(2) * r * 0.005 * std::f32::consts::TAU
                })
                .sum()
        };
        let source = 64.0 * std::f32::consts::PI * 0.25;
        for along in [0.0, 5.0, 12.0, 20.0] {
            let m = momentum(along);
            assert!(
                (m / source - 1.0).abs() < 0.03,
                "{along} m : {m} contre {source}"
            );
        }
    }

    #[test]
    fn a_fan_blows_forward() {
        let fan = placed(WindSourceKind::Fan, 1.0);
        let front = fan.at(Vec3::new(0.0, 1.0, 3.0));
        assert!((front.z - 8.0).abs() < 0.1, "{front}");
        assert!(fan.at(Vec3::new(0.0, 1.0, 30.0)).z < 2.0);
        assert!(fan.at(Vec3::new(4.0, 1.0, 3.0)).length() < 0.2);
        // Derrière, l'air vient vers les pales.
        assert!(fan.at(Vec3::new(0.0, 1.0, -1.0)).z > 0.5);
    }

    #[test]
    fn a_rotor_washes_the_ground_outward() {
        let rotor = placed(WindSourceKind::Rotor, 12.0);
        assert!(rotor.at(Vec3::new(0.0, 9.0, 0.0)).y < -12.0);
        let ground = rotor.at(Vec3::new(7.0, 0.5, 0.0));
        assert!(ground.x > 8.0 && ground.y.abs() < 3.0, "{ground}");
    }

    #[test]
    fn a_tornado_turns_sucks_in_and_lifts() {
        let t = placed(WindSourceKind::Tornado, 0.0);
        let wall = t.at(Vec3::new(25.0, 30.0, 0.0));
        assert!((wall.z.abs() - 45.0).abs() < 1.0, "{wall}");
        assert!(t.at(Vec3::new(25.0, 1.0, 0.0)).x < -5.0);
        assert!(t.at(Vec3::new(0.0, 30.0, 0.0)).y > 20.0);
        assert!(t.at(Vec3::new(400.0, 5.0, 0.0)).length() < 6.0);
    }
}
