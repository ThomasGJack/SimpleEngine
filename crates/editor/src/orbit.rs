//! Caméra libre de la vue 3D de l'éditeur : elle tourne autour d'un point.

use glam::{DVec3, Vec2, Vec3};
use se_render::Camera3d;

/// Inclinaison maximale (radians), juste avant la verticale.
const MAX_PITCH: f32 = 1.55;

/// Caméra en orbite autour de [`Self::target`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    /// Point regardé, dans le monde.
    pub target: DVec3,
    /// Angle autour de la verticale, en radians (0 : l'œil est vers +Z).
    pub yaw: f32,
    /// Hauteur de l'œil, en radians (0 : à l'horizontale).
    pub pitch: f32,
    /// Distance de l'œil au point regardé, en mètres.
    pub distance: f32,
    /// Champ de vision vertical, en radians.
    pub fov_y: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self::from_camera(&Camera3d::default(), DVec3::ZERO)
    }
}

impl Orbit {
    /// Même point de vue que `camera`, mesurée depuis le point `origin` du monde.
    #[must_use]
    pub fn from_camera(camera: &Camera3d, origin: DVec3) -> Self {
        let offset = camera.position - camera.target;
        let distance = offset.length().max(0.1);
        Self {
            target: camera.target.as_dvec3() + origin,
            yaw: offset.x.atan2(offset.z),
            pitch: (offset.y / distance)
                .clamp(-1.0, 1.0)
                .asin()
                .clamp(-MAX_PITCH, MAX_PITCH),
            distance,
            fov_y: camera.fov_y,
        }
    }

    /// Du point regardé vers l'œil.
    fn offset(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(sy * cp, sp, cy * cp) * self.distance
    }

    /// Position de l'œil dans le monde.
    #[must_use]
    pub fn eye(&self) -> DVec3 {
        self.target + self.offset().as_dvec3()
    }

    /// Caméra du rendu, mesurée depuis le point `origin` du monde.
    #[must_use]
    pub fn camera(&self, origin: DVec3) -> Camera3d {
        let target = (self.target - origin).as_vec3();
        let mut camera = Camera3d::look_at(target + self.offset(), target);
        camera.fov_y = self.fov_y;
        camera.near = (self.distance * 0.01).clamp(0.02, 0.5);
        camera.far = (self.distance * 20.0).max(500.0);
        camera
    }

    /// Tourne d'un déplacement de souris `delta` (points d'écran).
    pub fn rotate(&mut self, delta: Vec2) {
        self.yaw -= delta.x * 0.008;
        self.pitch = (self.pitch + delta.y * 0.008).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Déplace la vue dans son plan ; `height` : hauteur de la vue à l'écran, en points.
    pub fn pan(&mut self, delta: Vec2, height: f32) {
        let camera = self.camera(self.target);
        let forward = (camera.target - camera.position).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward);
        let scale = 2.0 * self.distance * (self.fov_y * 0.5).tan() / height.max(1.0);
        self.target += ((up * delta.y - right * delta.x) * scale).as_dvec3();
    }

    /// Rapproche (`factor` < 1) ou éloigne l'œil.
    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(0.2, 5_000.0);
    }

    /// Cadre la boîte `min`–`max`, mesurée depuis `origin`, sans changer d'angle.
    pub fn frame(&mut self, min: Vec3, max: Vec3, origin: DVec3) {
        self.target = ((min + max) * 0.5).as_dvec3() + origin;
        let radius = ((max - min).length() * 0.5).max(0.5);
        self.distance = (radius / (self.fov_y * 0.5).sin()).clamp(0.2, 5_000.0);
    }
}

/// Rayon qui part de l'œil et passe par le point `ndc` de l'écran (−1 à 1, Y vers le haut).
#[must_use]
pub fn ray(camera: &Camera3d, ndc: Vec2, aspect: f32) -> (Vec3, Vec3) {
    let forward = (camera.target - camera.position).normalize_or_zero();
    let right = forward.cross(camera.up).normalize_or_zero();
    let up = right.cross(forward);
    let half = (camera.fov_y * 0.5).tan();
    let direction = forward + right * (ndc.x * half * aspect) + up * (ndc.y * half);
    (camera.position, direction.normalize_or_zero())
}

/// Position à l'écran (−1 à 1) d'un point du monde, `None` s'il est derrière l'œil.
#[must_use]
pub fn project(camera: &Camera3d, point: Vec3, aspect: f32) -> Option<Vec2> {
    let clip = camera.view_projection(aspect) * point.extend(1.0);
    (clip.w > camera.near * 0.5).then(|| Vec2::new(clip.x, clip.y) / clip.w)
}

/// Point où le rayon coupe le plan passant par `point`, de normale `normal`.
#[must_use]
pub fn on_plane((origin, direction): (Vec3, Vec3), point: Vec3, normal: Vec3) -> Option<Vec3> {
    let slope = direction.dot(normal);
    let t = (point - origin).dot(normal) / slope;
    (slope.abs() > 1e-4 && t > 0.0 && t < 10_000.0).then(|| origin + direction * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_point_of_view_of_a_camera() {
        let camera = Camera3d::look_at(Vec3::new(3.0, 7.0, 18.0), Vec3::new(0.0, 1.0, 8.0));
        let same = Orbit::from_camera(&camera, DVec3::ZERO).camera(DVec3::ZERO);
        assert!((same.position - camera.position).length() < 1e-3);
        assert!((same.target - camera.target).length() < 1e-3);
    }

    #[test]
    fn ray_and_projection_agree() {
        let camera = Orbit::default().camera(DVec3::ZERO);
        let point = Vec3::new(1.0, 0.5, -1.0);
        let ndc = project(&camera, point, 1.6).unwrap();
        let (origin, direction) = ray(&camera, ndc, 1.6);
        let along = (point - origin).dot(direction);
        assert!((origin + direction * along - point).length() < 1e-2);
        let hit = on_plane((origin, direction), point, Vec3::Y).unwrap();
        assert!((hit - point).length() < 1e-2);
    }

    #[test]
    fn framing_shows_the_whole_box() {
        let mut orbit = Orbit::default();
        let (min, max) = (Vec3::new(10.0, 0.0, 10.0), Vec3::new(14.0, 3.0, 12.0));
        orbit.frame(min, max, DVec3::ZERO);
        for corner in [min, max, Vec3::new(min.x, max.y, max.z)] {
            let p = project(&orbit.camera(DVec3::ZERO), corner, 1.0).unwrap();
            assert!(p.abs().max_element() <= 1.0, "{p}");
        }
    }
}
