//! Caméra 3D perspective.

use glam::{Mat4, Vec3};

/// Caméra perspective : position, point visé, champ de vision vertical.
///
/// Repère main droite, Y vers le haut, 1 unité = 1 mètre (comme glTF et Blender exporté).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera3d {
    /// Position de l'œil, en mètres.
    pub position: Vec3,
    /// Point regardé.
    pub target: Vec3,
    /// Direction du haut (en général +Y).
    pub up: Vec3,
    /// Champ de vision vertical, en radians.
    pub fov_y: f32,
    /// Distance du plan proche (> 0).
    pub near: f32,
    /// Distance du plan lointain.
    pub far: f32,
}

impl Default for Camera3d {
    fn default() -> Self {
        Self {
            position: Vec3::new(6.0, 4.0, 8.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 50f32.to_radians(),
            near: 0.1,
            far: 500.0,
        }
    }
}

impl Camera3d {
    /// Caméra en `position` qui regarde `target`, champ de 50°.
    #[must_use]
    pub fn look_at(position: Vec3, target: Vec3) -> Self {
        Self {
            position,
            target,
            ..Self::default()
        }
    }

    /// Matrice vue (monde → caméra). Si la caméra regarde exactement selon `up`, un autre
    /// axe est utilisé pour éviter une matrice dégénérée.
    #[must_use]
    pub fn view(&self) -> Mat4 {
        let dir = (self.target - self.position).normalize_or(Vec3::NEG_Z);
        let up = if dir.cross(self.up).length_squared() < 1e-8 {
            Vec3::Z
        } else {
            self.up
        };
        glam::camera::rh::view::look_at_mat4(self.position, self.position + dir, up)
    }

    /// Matrice de projection pour un rapport largeur / hauteur (profondeur wgpu : 0..1).
    #[must_use]
    pub fn projection(&self, aspect: f32) -> Mat4 {
        let near = self.near.max(1e-4);
        glam::camera::rh::proj::directx::perspective(
            self.fov_y.clamp(0.01, 3.1),
            aspect.max(1e-4),
            near,
            self.far.max(near * 2.0),
        )
    }

    /// Projection × vue.
    #[must_use]
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
    }

    /// Place la caméra pour voir entièrement la boîte (min, max), depuis la direction
    /// `from` (ex. `Vec3::new(1.0, 0.7, 1.2)`).
    #[must_use]
    pub fn framing(min: Vec3, max: Vec3, from: Vec3, aspect: f32) -> Self {
        let center = (min + max) * 0.5;
        let radius = ((max - min).length() * 0.5).max(0.5);
        let base = Self::default();
        let half_v = base.fov_y * 0.5;
        let half_h = (half_v.tan() * aspect.max(1e-4)).atan();
        let half_fov = half_v.min(half_h);
        let distance = radius / half_fov.sin() * 1.05;
        let position = center + from.normalize_or(Vec3::new(1.0, 0.7, 1.2).normalize()) * distance;
        Self {
            position,
            target: center,
            near: (distance - radius * 1.5).max(0.05),
            far: distance + radius * 3.0,
            ..base
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_projects_to_screen_center() {
        let cam = Camera3d::look_at(Vec3::new(3.0, 2.0, 5.0), Vec3::new(0.0, 1.0, 0.0));
        let clip = cam.view_projection(16.0 / 9.0) * Vec3::new(0.0, 1.0, 0.0).extend(1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5);
        assert!((0.0..=1.0).contains(&ndc.z));
    }

    #[test]
    fn looking_straight_down_is_not_degenerate() {
        let cam = Camera3d::look_at(Vec3::new(0.0, 10.0, 0.0), Vec3::ZERO);
        assert!(cam.view().is_finite());
    }

    #[test]
    fn framing_keeps_box_corners_on_screen() {
        let (min, max) = (Vec3::new(-2.0, 0.0, -1.0), Vec3::new(2.0, 3.0, 1.0));
        let aspect = 0.5;
        let cam = Camera3d::framing(min, max, Vec3::new(1.0, 0.5, 1.0), aspect);
        let vp = cam.view_projection(aspect);
        for i in 0..8 {
            let p = Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            );
            let clip = vp * p.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            assert!(
                ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && (0.0..=1.0).contains(&ndc.z),
                "{p} → {ndc}"
            );
        }
    }
}
