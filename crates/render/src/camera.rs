//! Caméra 2D orthographique. Repère : Y vers le haut, 1 unité = 1 mètre.

use glam::{Mat4, Vec2};

/// Caméra 2D orthographique.
///
/// La hauteur visible (`view_height`, en mètres) est fixe : agrandir la fenêtre en hauteur
/// garde le même cadrage, l'élargir montre plus de monde sur les côtés.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera2d {
    /// Point du monde au centre de l'écran, en mètres.
    pub position: Vec2,
    /// Hauteur du monde visible à l'écran, en mètres (zoom). Toujours > 0.
    pub view_height: f32,
}

impl Default for Camera2d {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            view_height: 10.0,
        }
    }
}

impl Camera2d {
    /// Hauteur visible minimale acceptée, pour éviter une matrice dégénérée.
    pub const MIN_VIEW_HEIGHT: f32 = 0.01;

    /// Crée une caméra centrée sur `position` montrant `view_height` mètres en hauteur.
    #[must_use]
    pub fn new(position: Vec2, view_height: f32) -> Self {
        Self {
            position,
            view_height: view_height.max(Self::MIN_VIEW_HEIGHT),
        }
    }

    /// Taille du monde visible (largeur, hauteur) en mètres pour un rapport largeur/hauteur donné.
    #[must_use]
    pub fn visible_size(&self, aspect: f32) -> Vec2 {
        let h = self.view_height.max(Self::MIN_VIEW_HEIGHT);
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        Vec2::new(h * aspect, h)
    }

    /// Matrice vue × projection (monde → coordonnées normalisées wgpu).
    ///
    /// `aspect` = largeur / hauteur de la cible de rendu, en pixels.
    #[must_use]
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let half = self.visible_size(aspect) * 0.5;
        let min = self.position - half;
        let max = self.position + half;
        // Convention wgpu (comme DirectX) : NDC Y vers le haut, Z dans [0, 1].
        // Profondeur inutilisée en 2D : plage [-1, 1] autour de z = 0.
        glam::camera::rh::proj::directx::orthographic(min.x, max.x, min.y, max.y, -1.0, 1.0)
    }

    /// Convertit une position écran (pixels, origine en haut à gauche) en position monde.
    #[must_use]
    pub fn screen_to_world(&self, screen: Vec2, screen_size: Vec2) -> Vec2 {
        let size = screen_size.max(Vec2::ONE);
        let visible = self.visible_size(size.x / size.y);
        let normalized = Vec2::new(screen.x / size.x - 0.5, 0.5 - screen.y / size.y);
        self.position + normalized * visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec4;

    fn project(camera: &Camera2d, aspect: f32, world: Vec2) -> Vec2 {
        let clip = camera.view_projection(aspect) * Vec4::new(world.x, world.y, 0.0, 1.0);
        Vec2::new(clip.x / clip.w, clip.y / clip.w)
    }

    #[test]
    fn camera_center_maps_to_screen_center() {
        let camera = Camera2d::new(Vec2::new(3.0, -2.0), 10.0);
        let ndc = project(&camera, 16.0 / 9.0, camera.position);
        assert!(ndc.length() < 1e-5);
    }

    #[test]
    fn y_points_up() {
        let camera = Camera2d::new(Vec2::ZERO, 10.0);
        // Le haut du cadre (y = +5 m) doit arriver en haut de l'écran (NDC y = +1).
        let top = project(&camera, 1.0, Vec2::new(0.0, 5.0));
        assert!((top.y - 1.0).abs() < 1e-5);
        let right = project(&camera, 2.0, Vec2::new(10.0, 0.0));
        assert!((right.x - 1.0).abs() < 1e-5);
    }

    #[test]
    fn one_unit_is_one_meter_whatever_the_window() {
        let camera = Camera2d::new(Vec2::ZERO, 8.0);
        assert_eq!(camera.visible_size(1.0), Vec2::new(8.0, 8.0));
        assert_eq!(camera.visible_size(2.0), Vec2::new(16.0, 8.0));
        // Taille de fenêtre absurde (minimisée) : pas de NaN.
        assert!(camera.view_projection(0.0).is_finite());
        assert!(camera.view_projection(f32::NAN).is_finite());
    }

    #[test]
    fn zoom_is_clamped() {
        let camera = Camera2d::new(Vec2::ZERO, 0.0);
        assert!(camera.view_height >= Camera2d::MIN_VIEW_HEIGHT);
        assert!(camera.view_projection(1.0).is_finite());
    }

    #[test]
    fn screen_to_world_matches_projection() {
        let camera = Camera2d::new(Vec2::new(1.0, 1.0), 10.0);
        let size = Vec2::new(800.0, 400.0);
        assert_eq!(camera.screen_to_world(size * 0.5, size), camera.position);
        // Coin haut gauche : x = 1 - 10, y = 1 + 5.
        let top_left = camera.screen_to_world(Vec2::ZERO, size);
        assert!((top_left - Vec2::new(-9.0, 6.0)).length() < 1e-5);
    }
}
