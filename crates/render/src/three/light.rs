//! Lumière directionnelle (soleil) et calcul de la vue de son ombre.

use glam::{Mat4, Vec3};

/// Lumière directionnelle : rayons parallèles, comme le soleil.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirectionalLight {
    /// Direction dans laquelle voyage la lumière (ex. vers le bas : `-Y`).
    pub direction: Vec3,
    /// Couleur RGB linéaire.
    pub color: Vec3,
    /// Intensité (multiplie `color`). 3 à 4 donne un plein soleil avec le tone mapping.
    pub intensity: f32,
    /// Lumière ambiante RGB ajoutée partout (évite les ombres totalement noires).
    pub ambient: Vec3,
    /// Calcule une carte d'ombre.
    pub shadows: bool,
}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self {
            direction: Vec3::new(-0.4, -1.0, -0.3).normalize(),
            color: Vec3::ONE,
            intensity: 3.0,
            ambient: Vec3::new(0.18, 0.2, 0.24),
            shadows: true,
        }
    }
}

impl DirectionalLight {
    /// Matrice projection × vue de la lumière, ajustée à une sphère englobant la scène
    /// (`center`, `radius`). Sert au rendu de la carte d'ombre.
    #[must_use]
    pub fn shadow_view_projection(&self, center: Vec3, radius: f32) -> Mat4 {
        let radius = radius.max(0.5);
        let dir = self.direction.normalize_or(Vec3::NEG_Y);
        let up = if dir.cross(Vec3::Y).length_squared() < 1e-6 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let eye = center - dir * radius * 2.0;
        let view = glam::camera::rh::view::look_at_mat4(eye, center, up);
        let proj = glam::camera::rh::proj::directx::orthographic(
            -radius,
            radius,
            -radius,
            radius,
            0.0,
            radius * 4.0,
        );
        proj * view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_sphere_fits_in_shadow_volume() {
        let light = DirectionalLight::default();
        let vp = light.shadow_view_projection(Vec3::new(10.0, 0.0, 0.0), 5.0);
        for p in [
            Vec3::new(15.0, 0.0, 0.0),
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(10.0, 5.0, 0.0),
            Vec3::new(10.0, -5.0, 0.0),
        ] {
            let c = vp * p.extend(1.0);
            assert!(
                c.x.abs() <= 1.0 + 1e-4 && c.y.abs() <= 1.0 + 1e-4 && (0.0..=1.0).contains(&c.z),
                "{p} → {c}"
            );
        }
    }
}
