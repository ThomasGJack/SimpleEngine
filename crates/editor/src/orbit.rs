//! Caméra libre de la vue 3D de l'éditeur : elle tourne autour d'un point.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{DVec3, Vec2, Vec3};
use se_render::Camera3d;

/// Inclinaison maximale (radians), juste avant la verticale.
const MAX_PITCH: f32 = 1.55;

/// Bornes de [`Orbit::distance`], en mètres.
const MIN_DISTANCE: f32 = 0.2;
const MAX_DISTANCE: f32 = 5_000.0;

/// Côté d'où regarder la scène.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Depuis +Z, le côté proche au départ.
    Front,
    /// Depuis −Z.
    Back,
    /// Depuis +X.
    Right,
    /// Depuis −X.
    Left,
    /// D'en haut.
    Top,
    /// D'en bas.
    Bottom,
}

impl Side {
    /// Les six côtés : nom dans l'outil `focus_view`, nom affiché, direction vers l'œil.
    pub const ALL: [(Self, &'static str, &'static str, Vec3); 6] = [
        (Self::Front, "front", "Vue de face", Vec3::Z),
        (Self::Back, "back", "Vue de derrière", Vec3::NEG_Z),
        (Self::Right, "right", "Vue de droite", Vec3::X),
        (Self::Left, "left", "Vue de gauche", Vec3::NEG_X),
        (Self::Top, "top", "Vue du dessus", Vec3::Y),
        (Self::Bottom, "bottom", "Vue du dessous", Vec3::NEG_Y),
    ];
}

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
    /// Distance vue au minimum, en mètres : approcher d'un objet n'efface pas l'horizon.
    pub far: f32,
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
            far: camera.far.max(500.0),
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
        camera.far = (self.distance * 20.0).max(self.far);
        camera
    }

    /// Droite, haut et avant de la vue.
    #[must_use]
    pub fn axes(&self) -> [Vec3; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let forward = -Vec3::new(sy * cp, sp, cy * cp);
        let right = Vec3::new(cy, 0.0, -sy);
        [right, right.cross(forward), forward]
    }

    fn aim(&mut self, delta: Vec2, per_point: f32) {
        self.yaw -= delta.x * per_point;
        self.pitch = (self.pitch + delta.y * per_point).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Tourne la tête : l'œil reste en place. `delta` : déplacement de souris (points d'écran).
    pub fn look(&mut self, delta: Vec2) {
        let eye = self.eye();
        self.aim(delta, 0.005);
        self.target = eye - self.offset().as_dvec3();
    }

    /// Tourne autour de `pivot`, qui garde sa place à l'écran.
    pub fn turn_around(&mut self, pivot: DVec3, delta: Vec2) {
        let seen = (self.target - pivot).as_vec3();
        let seen = self.axes().map(|axis| axis.dot(seen));
        self.aim(delta, 0.008);
        let [right, up, forward] = self.axes();
        let kept = right * seen[0] + up * seen[1] + forward * seen[2];
        self.target = pivot + kept.as_dvec3();
    }

    /// Fait glisser la vue dans son plan : un point à `depth` mètres devant l'œil suit la
    /// souris. `height` : hauteur de la vue à l'écran, en points.
    pub fn pan(&mut self, delta: Vec2, height: f32, depth: f32) {
        let [right, up, _] = self.axes();
        let scale = 2.0 * depth * (self.fov_y * 0.5).tan() / height.max(1.0);
        self.target += ((up * delta.y - right * delta.x) * scale).as_dvec3();
    }

    /// Avance l'œil de `by` mètres, sans tourner.
    pub fn walk(&mut self, by: Vec3) {
        self.target += by.as_dvec3();
    }

    /// Rapproche (`factor` < 1) ou éloigne l'œil de `anchor`, qui garde sa place à l'écran.
    /// Tout près, la vue continue d'avancer : elle ne reste jamais bloquée.
    pub fn zoom(&mut self, factor: f32, anchor: DVec3) {
        let eye = self.eye();
        let to = (anchor - eye).as_vec3();
        let reach = to.length().max(1.0);
        let by = to.normalize_or(self.axes()[2]) * reach * (1.0 - factor);
        let eye = eye + by.as_dvec3();
        let forward = self.axes()[2];
        self.refocus(eye, (anchor - eye).as_vec3().dot(forward));
    }

    /// Même direction, depuis `eye`, avec le point regardé `depth` mètres devant.
    fn refocus(&mut self, eye: DVec3, depth: f32) {
        self.distance = depth.clamp(MIN_DISTANCE, MAX_DISTANCE);
        self.target = eye - self.offset().as_dvec3();
    }

    /// Change la distance du point regardé sans que l'image bouge.
    pub fn look_at_depth(&mut self, depth: f32) {
        self.refocus(self.eye(), depth);
    }

    /// Entre `from` (0) et `to` (1).
    #[must_use]
    pub fn between(from: &Self, to: &Self, t: f32) -> Self {
        let turn = (to.yaw - from.yaw + PI).rem_euclid(TAU) - PI;
        Self {
            target: from.target.lerp(to.target, f64::from(t)),
            yaw: from.yaw + turn * t,
            pitch: from.pitch + (to.pitch - from.pitch) * t,
            distance: from.distance * (to.distance / from.distance).powf(t),
            ..*to
        }
    }

    /// Regarde depuis `side`, sans changer de point regardé.
    pub fn face(&mut self, side: Side) {
        (self.yaw, self.pitch) = match side {
            Side::Front => (0.0, 0.0),
            Side::Back => (PI, 0.0),
            Side::Right => (FRAC_PI_2, 0.0),
            Side::Left => (-FRAC_PI_2, 0.0),
            Side::Top => (0.0, MAX_PITCH),
            Side::Bottom => (0.0, -MAX_PITCH),
        };
    }

    /// Cadre la boîte `min`–`max`, mesurée depuis `origin`, sans changer d'angle.
    pub fn frame(&mut self, min: Vec3, max: Vec3, origin: DVec3) {
        self.target = ((min + max) * 0.5).as_dvec3() + origin;
        let radius = ((max - min).length() * 0.5).max(0.5);
        self.distance = (radius / (self.fov_y * 0.5).sin()).clamp(MIN_DISTANCE, MAX_DISTANCE);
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

    /// Place à l'écran d'un point du monde.
    fn seen(orbit: &Orbit, point: Vec3) -> Vec2 {
        project(&orbit.camera(DVec3::ZERO), point, 1.6).unwrap()
    }

    #[test]
    fn looking_around_keeps_the_eye_in_place() {
        let mut orbit = Orbit::default();
        let eye = orbit.eye();
        let right = orbit.axes()[0];
        orbit.look(Vec2::new(60.0, 0.0));
        assert!((orbit.eye() - eye).length() < 1e-4);
        assert!(
            orbit.axes()[2].dot(right) > 0.1,
            "souris à droite : regard à droite"
        );
    }

    #[test]
    fn turning_and_zooming_keep_the_pointed_place_under_the_mouse() {
        let point = Vec3::new(2.0, 0.5, -1.0);
        let mut orbit = Orbit::default();
        let before = seen(&orbit, point);
        orbit.turn_around(point.as_dvec3(), Vec2::new(90.0, -40.0));
        assert!((seen(&orbit, point) - before).length() < 1e-3);
        orbit.zoom(0.5, point.as_dvec3());
        assert!((seen(&orbit, point) - before).length() < 1e-3);
        orbit.zoom(3.0, point.as_dvec3());
        assert!((seen(&orbit, point) - before).length() < 1e-3);
    }

    #[test]
    fn panning_follows_the_mouse_at_the_grabbed_depth() {
        let mut orbit = Orbit::default();
        let depth = 25.0;
        let point = orbit.eye().as_vec3() + orbit.axes()[2] * depth;
        orbit.pan(Vec2::new(0.0, 100.0), 800.0, depth);
        // 100 points sur 800 : un quart de l'écran, qui va de −1 à 1.
        assert!((seen(&orbit, point) - Vec2::new(0.0, -0.25)).length() < 1e-3);
    }

    #[test]
    fn zooming_never_gets_stuck() {
        let mut orbit = Orbit::default();
        let (start, forward) = (orbit.eye(), orbit.axes()[2].as_dvec3());
        for _ in 0..100 {
            let ahead = orbit.eye() + forward * 0.3;
            orbit.zoom(0.8, ahead);
        }
        assert!((orbit.eye() - start).dot(forward) > 15.0);
    }

    #[test]
    fn sides_look_the_right_way_and_gliding_takes_the_short_way() {
        let mut orbit = Orbit::default();
        for (side, _, _, toward) in Side::ALL {
            orbit.face(side);
            assert!(orbit.axes()[2].dot(toward) < -0.99, "{side:?}");
        }
        let from = Orbit { yaw: 3.0, ..orbit };
        let to = Orbit { yaw: -3.0, ..orbit };
        let half = Orbit::between(&from, &to, 0.5);
        assert!((half.yaw - PI).abs() < 1e-3, "{}", half.yaw);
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
