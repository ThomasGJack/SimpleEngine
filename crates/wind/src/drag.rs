//! Poussée de l'air sur un corps : loi de la traînée, F = ½ ρ C A v².

use glam::{Quat, Vec3};
use se_matter::drag_coefficient;
use se_physics::ColliderShape3d;

/// Résistance au roulement d'une balle sur un sol dur (sans unité).
const ROLLING: f32 = 0.02;

/// Air sec à 20 °C et pression normale : densité (kg/m³) et viscosité (Pa·s) de la
/// bibliothèque de matériaux (`air`).
pub const AIR_DENSITY: f32 = 1.204_58;
const AIR_VISCOSITY: f32 = 1.821e-5;

/// Aspiration sur le dessus d'un bloc posé au sol (toit plat, Eurocode 1).
const ROOF_SUCTION: f32 = 0.7;

/// Forme vue par l'air, dans son propre repère.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Airfoil {
    /// Traînée de face × surface (m²), par axe local.
    drag: Vec3,
    /// Demi-tailles (m).
    half: Vec3,
    /// Inertie par kilogramme, par axe local (m²).
    unit_inertia: Vec3,
    volume: f32,
    round: bool,
    /// Sphère ou capsule : roule au lieu de basculer.
    rolls: bool,
}

/// Traînée d'un bloc à arêtes vives, face au vent, selon sa longueur rapportée à sa largeur :
/// plaque 1,2 ; cube 1,05 ; bloc long 0,85 (Hoerner, 1965).
fn box_drag(length: f32, width: f32) -> f32 {
    let ratio = length / width.max(1e-6);
    if ratio <= 1.0 {
        1.2 - 0.15 * ratio
    } else {
        1.05 - 0.1 * (ratio - 1.0).min(2.0)
    }
}

/// Poussée de l'air sur un corps.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AirPush {
    /// Force (N).
    pub force: Vec3,
    /// Couple (N·m).
    pub torque: Vec3,
}

impl Airfoil {
    /// Forme de collision mise à l'échelle.
    #[must_use]
    pub fn new(shape: ColliderShape3d, scale: Vec3) -> Self {
        let scale = scale.abs();
        let pi = std::f32::consts::PI;
        match shape {
            ColliderShape3d::Box { half_extents } => {
                let h = half_extents * scale;
                let face =
                    |a: f32, b: f32, along: f32| 4.0 * a * b * box_drag(along, (a * b).sqrt());
                let s = h * h;
                Self {
                    drag: Vec3::new(
                        face(h.y, h.z, h.x),
                        face(h.x, h.z, h.y),
                        face(h.x, h.y, h.z),
                    ),
                    half: h,
                    unit_inertia: Vec3::new(s.y + s.z, s.x + s.z, s.x + s.y) / 3.0,
                    volume: 8.0 * h.x * h.y * h.z,
                    round: false,
                    rolls: false,
                }
            }
            ColliderShape3d::Sphere { radius } => {
                let r = radius * scale.max_element();
                Self {
                    // Le coefficient d'une sphère dépend de la vitesse : voir `pressure`.
                    drag: Vec3::splat(pi * r * r),
                    half: Vec3::splat(r),
                    unit_inertia: Vec3::splat(0.4 * r * r),
                    volume: 4.0 / 3.0 * pi * r.powi(3),
                    round: true,
                    rolls: true,
                }
            }
            ColliderShape3d::Capsule {
                half_height,
                radius,
            } => {
                let (h, r) = (half_height * scale.y, radius * scale.x.max(scale.z));
                let side = 4.0 * h * r + pi * r * r;
                let half = Vec3::new(r, h + r, r);
                let s = half * half;
                Self {
                    // Cylindre court en travers ; bouts arrondis dans l'axe.
                    drag: Vec3::new(0.8 * side, 0.4 * pi * r * r, 0.8 * side),
                    half,
                    unit_inertia: Vec3::new(s.y + s.z, s.x + s.z, s.x + s.y) / 5.0,
                    volume: pi * r * r * (2.0 * h + 4.0 / 3.0 * r),
                    round: false,
                    rolls: true,
                }
            }
        }
    }

    /// Volume (m³).
    #[must_use]
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Plus grande force possible (N) sous un vent de `speed` m/s, aspiration comprise.
    #[must_use]
    pub fn most(&self, speed: f32) -> f32 {
        let coefficient = if self.round { 1.0 } else { 1.0 + ROOF_SUCTION };
        // Chaque axe reçoit au plus la part de vent qui le traverse : le pire borne la somme.
        0.5 * AIR_DENSITY * self.drag.max_element() * coefficient * speed * speed
    }

    /// Demi-hauteur dans l'orientation `rotation`.
    #[must_use]
    pub fn half_height(&self, rotation: Quat) -> f32 {
        if self.round {
            return self.half.x;
        }
        let up = (rotation.inverse() * Vec3::Y).abs();
        up.dot(self.half)
    }

    /// Demi-largeur la plus étroite au sol, dans l'orientation `rotation`. Une forme ronde ne
    /// touche qu'en un point : seule sa résistance au roulement la retient.
    #[must_use]
    pub fn half_base(&self, rotation: Quat) -> f32 {
        if self.rolls {
            return ROLLING * self.half.x;
        }
        let up = (rotation.inverse() * Vec3::Y).abs();
        // Les deux axes les moins verticaux portent la base.
        if up.x >= up.y && up.x >= up.z {
            self.half.y.min(self.half.z)
        } else if up.y >= up.z {
            self.half.x.min(self.half.z)
        } else {
            self.half.x.min(self.half.y)
        }
    }

    /// Force par m/s de vent relatif, par axe local.
    fn pressure(&self, speed: f32) -> Vec3 {
        let shape = if self.round {
            let reynolds = AIR_DENSITY * speed.max(1e-3) * 2.0 * self.half.x / AIR_VISCOSITY;
            self.drag * drag_coefficient(f64::from(reynolds)) as f32
        } else {
            self.drag
        };
        shape * (0.5 * AIR_DENSITY * speed)
    }

    /// Poussée d'un vent relatif `wind` (vent moins vitesse du corps). `gap` : distance du
    /// dessous du corps au sol (m), pour l'aspiration du dessus.
    #[must_use]
    pub fn push(&self, rotation: Quat, wind: Vec3, gap: f32) -> AirPush {
        let speed = wind.length();
        if speed < 1e-4 || !speed.is_finite() {
            return AirPush::default();
        }
        let local = rotation.inverse() * wind;
        let force = self.pressure(speed) * local;
        // Une plaque inclinée est poussée devant son centre (Rayleigh, 1876) : elle vacille.
        let mut torque = Vec3::ZERO;
        if !self.round {
            for axis in 0..3 {
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                let width = (self.half[a] * self.half[b]).sqrt();
                let thin = (1.0 - self.half[axis] / width.max(1e-6)).clamp(0.0, 1.0);
                if thin <= 0.0 {
                    continue;
                }
                let sine = local[axis].abs() / speed;
                let shift = 1.5 / (4.0 + std::f32::consts::PI * sine) * thin;
                let mut arm = Vec3::ZERO;
                arm[a] = -local[a] / speed * shift * self.half[a];
                arm[b] = -local[b] / speed * shift * self.half[b];
                let mut normal = Vec3::ZERO;
                normal[axis] = force[axis];
                torque += arm.cross(normal);
            }
        }
        let mut force = rotation * force;
        if !self.round {
            let height = self.half_height(rotation);
            let near = (-gap.max(0.0) / (0.5 * height).max(1e-3)).exp();
            let flat = Vec3::new(wind.x, 0.0, wind.z).length_squared();
            let top = self.volume / (2.0 * height).max(1e-6);
            force.y += 0.5 * AIR_DENSITY * ROOF_SUCTION * top * flat * near;
        }
        AirPush {
            force,
            torque: rotation * torque,
        }
    }

    /// Moment d'inertie autour de `axis` (monde, unitaire), par kilogramme.
    fn inertia_about(&self, rotation: Quat, axis: Vec3) -> f32 {
        let local = rotation.inverse() * axis;
        (local * local).dot(self.unit_inertia).max(1e-9)
    }

    /// Poussée à appliquer pendant `dt` : comme [`Self::push`], freinée pour qu'un corps très
    /// léger prenne la vitesse du vent sans la dépasser, avec le frein de l'air sur la rotation.
    #[must_use]
    pub fn push_during(
        &self,
        rotation: Quat,
        wind: Vec3,
        spin: Vec3,
        mass: f32,
        gap: f32,
        dt: f32,
    ) -> AirPush {
        let raw = self.push(rotation, wind, gap);
        let speed = wind.length();
        let grip = self.pressure(speed).max_element();
        let force = raw.force * (mass / (mass + dt * grip));
        // Chaque bout du corps qui tourne avance contre l'air.
        let arm = self.half.max_element();
        let turning = spin.length();
        let brake = self.pressure(speed + turning * arm).max_element() * arm * arm / 3.0;
        let axis = if turning > 1e-4 {
            spin / turning
        } else {
            raw.torque.normalize_or(Vec3::Y)
        };
        let inertia = mass * self.inertia_about(rotation, axis);
        let torque = (raw.torque - spin * brake) * (inertia / (inertia + dt * brake));
        AirPush { force, torque }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(x: f32, y: f32, z: f32) -> Airfoil {
        let half_extents = Vec3::new(x, y, z) / 2.0;
        Airfoil::new(ColliderShape3d::Box { half_extents }, Vec3::ONE)
    }

    #[test]
    fn a_square_metre_panel_receives_290_newtons_at_20_metres_per_second() {
        let panel = block(1.0, 1.0, 0.02);
        let push = panel.push(Quat::IDENTITY, Vec3::Z * 20.0, 100.0);
        assert!((push.force.z / 290.0 - 1.0).abs() < 0.05, "{push:?}");
        // Le double de vent pousse quatre fois plus.
        let twice = panel.push(Quat::IDENTITY, Vec3::Z * 40.0, 100.0);
        assert!((twice.force.z / push.force.z - 4.0).abs() < 1e-3);
        // De profil, presque rien.
        assert!(panel.push(Quat::IDENTITY, Vec3::X * 20.0, 100.0).force.x < 10.0);
    }

    #[test]
    fn the_density_of_air_is_the_library_one() {
        let library = se_matter::Library::builtin().unwrap();
        let air = library.fluid("air").unwrap();
        assert!((air.density as f32 - AIR_DENSITY).abs() < 1e-4);
        assert!((air.viscosity.value as f32 - AIR_VISCOSITY).abs() < 1e-8);
    }

    #[test]
    fn a_light_ball_takes_the_speed_of_the_wind_without_passing_it() {
        let ball = Airfoil::new(ColliderShape3d::Sphere { radius: 0.15 }, Vec3::ONE);
        let (mass, dt) = (0.005, 0.05);
        let mut speed = 0.0;
        for _ in 0..200 {
            let push = ball.push_during(
                Quat::IDENTITY,
                Vec3::X * (10.0 - speed),
                Vec3::ZERO,
                mass,
                9.0,
                dt,
            );
            speed += push.force.x / mass * dt;
            assert!(speed <= 10.0, "{speed}");
        }
        assert!(speed > 8.5, "{speed}");
    }

    #[test]
    fn the_wind_lifts_a_block_only_near_the_ground() {
        let crate_ = block(1.0, 1.0, 1.0);
        let on_ground = crate_.push(Quat::IDENTITY, Vec3::X * 30.0, 0.0);
        let aloft = crate_.push(Quat::IDENTITY, Vec3::X * 30.0, 10.0);
        assert!(on_ground.force.y > 300.0 && aloft.force.y < 1.0);
        assert!((on_ground.force.x - 569.0).abs() < 10.0, "{on_ground:?}");
    }
}
