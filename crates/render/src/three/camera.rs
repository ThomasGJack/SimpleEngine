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
    /// Phase 84 (VR) : pyramide décalée d'un œil, tangentes [gauche, droite, haut, bas]
    /// (gauche et bas négatives). Remplace `fov_y` et le rapport d'image dans la
    /// projection ; `fov_y` reste le champ englobant (ombres, niveaux de détail).
    pub off_axis: Option<[f32; 4]>,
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
            off_axis: None,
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

    /// Même caméra, déplacée de `offset`.
    #[must_use]
    pub fn moved(self, offset: Vec3) -> Self {
        Self {
            position: self.position + offset,
            target: self.target + offset,
            ..self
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
        if let Some(tangents) = self.off_axis {
            return off_axis_projection(tangents, near, self.far.max(near * 2.0));
        }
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

/// Perspective à pyramide décalée (main droite, profondeur 0..1), à partir des tangentes
/// [gauche, droite, haut, bas] des bords.
fn off_axis_projection([l, r, u, d]: [f32; 4], near: f32, far: f32) -> Mat4 {
    let w = (r - l).max(1e-4);
    let h = (u - d).max(1e-4);
    Mat4::from_cols_array(&[
        2.0 / w,
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 / h,
        0.0,
        0.0,
        (r + l) / w,
        (u + d) / h,
        far / (near - far),
        -1.0,
        0.0,
        0.0,
        near * far / (near - far),
        0.0,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_axis_matches_the_symmetric_projection_and_shifts_the_center() {
        let cam = Camera3d::default();
        let v = (cam.fov_y * 0.5).tan();
        let same = Camera3d {
            off_axis: Some([-v * 1.5, v * 1.5, v, -v]),
            ..cam
        };
        // `aspect` est ignoré avec une pyramide décalée.
        assert!(same.projection(9.0).abs_diff_eq(cam.projection(1.5), 1e-4));
        let shifted = Camera3d {
            off_axis: Some([-1.0, 0.5, 0.8, -1.2]),
            ..cam
        };
        let edge = shifted.projection(1.0) * Vec3::new(1.0, -2.4, -2.0).extend(1.0);
        let ndc = edge.truncate() / edge.w;
        assert!((ndc.x - 1.0).abs() < 1e-4 && (ndc.y + 1.0).abs() < 1e-4);
    }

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
