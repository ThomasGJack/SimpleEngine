//! Composants 3D (phase 17) : placement, modèle `.glb`, caméra perspective, soleil ;
//! phase 18 : [`Animator`] (animations squelettiques).
//!
//! Repère : Y vers le haut, 1 unité = 1 mètre, main droite (comme glTF et l'export Blender).
//! Les rotations sont en **degrés** (angles d'Euler, ordre Y puis X puis Z : lacet, tangage,
//! roulis), plus simples à écrire pour un humain ou une IA qu'un quaternion.

use crate::component::Component;
use glam::{DVec3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::turn::{degrees_from_quat, quat_from_degrees};

/// Position, rotation et échelle d'une entité dans le monde 3D.
///
/// Un `f32` ne place un objet qu'à 8 mm près à 100 km du centre. La position exacte est
/// `translation` plus un petit reste, `fine` : [`Self::position`] les réunit en `f64`,
/// [`Self::set_position`] et [`Self::translate`] les tiennent à jour. Le JSON, le MCP et Luau
/// ne voient qu'un nombre précis dans `translation`. Un code qui n'écrit que `translation`
/// reste juste : un reste qui ne va plus avec elle est ignoré.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[component(summary_tick)]
#[serde(from = "Transform3dText", into = "Transform3dText")]
pub struct Transform3d {
    /// Position en mètres, arrondie au `f32` le plus proche.
    pub translation: Vec3,
    /// Rotation en degrés autour de X, Y, Z (appliquée dans l'ordre Y, X, Z).
    pub rotation: Vec3,
    /// Échelle.
    pub scale: Vec3,
    /// Ce qui manque à `translation` pour être exacte. Nul à moins de [`FINE_FROM`] m du
    /// centre.
    pub fine: Vec3,
}

/// Distance au centre (m), par axe, à partir de laquelle [`Transform3d::fine`] sert. En deçà,
/// un `f32` est précis au dixième de millimètre.
pub const FINE_FROM: f32 = 1024.0;

/// [`Transform3d`] tel qu'écrit dans les fichiers, par le MCP et dans le journal.
#[derive(Serialize, Deserialize)]
#[serde(rename = "Transform3d", deny_unknown_fields)]
struct Transform3dText {
    #[serde(default)]
    translation: ExactPosition,
    #[serde(default)]
    rotation: Vec3,
    #[serde(default = "Transform3d::default_scale")]
    scale: Vec3,
}

/// Position lue en `f64`, écrite en `f32` quand il suffit (0.1 et non 0.10000000149).
#[derive(Default)]
struct ExactPosition(Vec3, Vec3);

impl Serialize for ExactPosition {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.1 == Vec3::ZERO {
            self.0.serialize(serializer)
        } else {
            join_position(self.0, self.1).serialize(serializer)
        }
    }
}

impl<'de> Deserialize<'de> for ExactPosition {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (rounded, fine) = split_position(DVec3::deserialize(deserializer)?);
        Ok(Self(rounded, fine))
    }
}

impl From<Transform3dText> for Transform3d {
    fn from(t: Transform3dText) -> Self {
        Self {
            translation: t.translation.0,
            rotation: t.rotation,
            scale: t.scale,
            fine: t.translation.1,
        }
    }
}

impl From<Transform3d> for Transform3dText {
    fn from(t: Transform3d) -> Self {
        let fine = if t.is_fine() { t.fine } else { Vec3::ZERO };
        Self {
            translation: ExactPosition(t.translation, fine),
            rotation: t.rotation,
            scale: t.scale,
        }
    }
}

/// Pas (m) des repères locaux loin du centre du monde ([`local_origin`]).
pub const LOCAL_STEP: f64 = 1024.0;

/// Phase 113 : origine d'un repère proche de `position`, où un calcul en simple précision reste
/// exact. C'est le centre du monde près de lui, sinon un multiple de 1 024 m sur X et Z.
#[must_use]
pub fn local_origin(position: DVec3) -> DVec3 {
    let flat = position.with_y(0.0);
    if !flat.is_finite() || flat.abs().max_element() < f64::from(FINE_FROM) {
        return DVec3::ZERO;
    }
    (flat / LOCAL_STEP).round() * LOCAL_STEP
}

/// Coupe une position en un `f32` arrondi et son reste ([`Transform3d::fine`]).
#[must_use]
pub fn split_position(position: DVec3) -> (Vec3, Vec3) {
    let rounded = position.as_vec3();
    let rest = (position - rounded.as_dvec3()).as_vec3();
    let far = rounded.abs().cmpge(Vec3::splat(FINE_FROM));
    (rounded, Vec3::select(far, rest, Vec3::ZERO))
}

/// Réunit une position et son reste, axe par axe ; un reste périmé (la position a changé sans
/// lui) est ignoré.
#[must_use]
pub fn join_position(rounded: Vec3, fine: Vec3) -> DVec3 {
    let base = rounded.as_dvec3();
    if fine == Vec3::ZERO {
        return base;
    }
    let exact = base + fine.as_dvec3();
    DVec3::select(exact.as_vec3().cmpeq(rounded), exact, base)
}

/// Angles (degrés, pour [`Transform3d::rotation`]) qui tournent l'avant (−Z) vers `direction`.
/// Une caméra qui suit s'oriente ainsi : un point regardé, en `f32`, sauterait loin du centre.
#[must_use]
pub fn look_rotation(direction: Vec3) -> Vec3 {
    let d = direction.normalize_or(Vec3::NEG_Z);
    let pitch = d.y.clamp(-1.0, 1.0).asin();
    let yaw = if d.x.hypot(d.z) < 1e-6 {
        0.0
    } else {
        (-d.x).atan2(-d.z)
    };
    Vec3::new(pitch.to_degrees(), yaw.to_degrees(), 0.0)
}

impl Default for Transform3d {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform3d {
    /// Origine, sans rotation, échelle 1.
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Vec3::ZERO,
        scale: Vec3::ONE,
        fine: Vec3::ZERO,
    };

    fn default_scale() -> Vec3 {
        Vec3::ONE
    }

    /// Transform placé en `(x, y, z)` mètres.
    #[must_use]
    pub fn from_xyz(x: f32, y: f32, z: f32) -> Self {
        Self {
            translation: Vec3::new(x, y, z),
            ..Self::IDENTITY
        }
    }

    /// Transform placé en `position`, exacte même loin du centre.
    #[must_use]
    pub fn at(position: DVec3) -> Self {
        let mut t = Self::IDENTITY;
        t.set_position(position);
        t
    }

    /// Position exacte (m).
    #[must_use]
    pub fn position(&self) -> DVec3 {
        join_position(self.translation, self.fine)
    }

    /// Place l'entité, sans perdre de précision loin du centre.
    pub fn set_position(&mut self, position: DVec3) {
        (self.translation, self.fine) = split_position(position);
    }

    /// Déplace l'entité de `delta` (m) : un petit pas compte, même à 100 km du centre.
    pub fn translate(&mut self, delta: Vec3) {
        self.set_position(self.position() + delta.as_dvec3());
    }

    /// Vrai si la position a un reste valable, donc plus de précision qu'un `f32`.
    #[must_use]
    pub fn is_fine(&self) -> bool {
        self.fine != Vec3::ZERO && self.position() != self.translation.as_dvec3()
    }

    /// Le même placement vu depuis `origin` : petits nombres, donc précis, pour le rendu, la
    /// physique et le son.
    #[must_use]
    pub fn seen_from(&self, origin: DVec3) -> Self {
        if origin == DVec3::ZERO {
            return *self;
        }
        Self {
            translation: (self.position() - origin).as_vec3(),
            fine: Vec3::ZERO,
            ..*self
        }
    }

    /// Rotation sous forme de quaternion.
    #[must_use]
    pub fn quat(&self) -> Quat {
        quat_from_degrees(self.rotation)
    }

    /// Matrice modèle → monde.
    #[must_use]
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.quat(), self.translation)
    }

    /// Direction « avant » (−Z local, convention glTF), dans le monde.
    #[must_use]
    pub fn forward(&self) -> Vec3 {
        self.quat() * Vec3::NEG_Z
    }

    /// Interpolation entre `self` (tick précédent) et `next` (tick courant).
    /// Chaque angle suit le plus court chemin.
    #[must_use]
    pub fn lerp(&self, next: &Self, alpha: f32) -> Self {
        // Immobile : exactement la même place à chaque image. Un arrondi qui change selon `alpha`
        // ferait redessiner toutes les ombres où l'objet se trouve.
        if self == next {
            return *next;
        }
        let shortest = |from: f32, to: f32| {
            let mut delta = (to - from) % 360.0;
            if delta > 180.0 {
                delta -= 360.0;
            } else if delta < -180.0 {
                delta += 360.0;
            }
            from + delta * alpha
        };
        // Près du nez en l'air, une petite rotation change beaucoup plusieurs angles à la fois :
        // l'interpolation passe alors par le plus court arc.
        let turned = (next.rotation - self.rotation)
            .abs()
            .cmpgt(Vec3::splat(5.0));
        let rotation = if turned.bitmask().count_ones() > 1 {
            let q = self.quat().slerp(next.quat(), alpha);
            degrees_from_quat(q)
        } else {
            Vec3::new(
                shortest(self.rotation.x, next.rotation.x),
                shortest(self.rotation.y, next.rotation.y),
                shortest(self.rotation.z, next.rotation.z),
            )
        };
        let (translation, fine) = if self.fine == Vec3::ZERO && next.fine == Vec3::ZERO {
            (self.translation.lerp(next.translation, alpha), Vec3::ZERO)
        } else {
            split_position(self.position().lerp(next.position(), f64::from(alpha)))
        };
        Self {
            translation,
            fine,
            rotation,
            scale: self.scale.lerp(next.scale, alpha),
        }
    }
}

/// Modèle 3D (`.glb`) affiché à la place du [`Transform3d`] de l'entité.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model3d {
    /// Chemin du `.glb`, relatif au dossier d'assets (séparateur `/`).
    pub model: String,
    /// Teinte RGBA multipliée aux matériaux (1.0 = inchangé).
    #[serde(default = "Model3d::default_tint")]
    pub tint: [f32; 4],
}

impl Model3d {
    fn default_tint() -> [f32; 4] {
        [1.0; 4]
    }

    /// Modèle sans teinte.
    #[must_use]
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            tint: Self::default_tint(),
        }
    }
}

/// Caméra perspective, placée par le [`Transform3d`] de son entité.
///
/// Avec `target`, elle regarde ce point ; sans, elle regarde vers l'avant du `Transform3d`
/// (−Z local, tourné par `rotation`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera3d {
    /// Champ de vision vertical en degrés.
    #[serde(default = "Camera3d::default_fov")]
    pub fov: f32,
    /// Plan proche en mètres.
    #[serde(default = "Camera3d::default_near")]
    pub near: f32,
    /// Plan lointain en mètres.
    #[serde(default = "Camera3d::default_far")]
    pub far: f32,
    /// Point regardé (mètres), facultatif.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Vec3>,
}

impl Default for Camera3d {
    fn default() -> Self {
        Self {
            fov: Self::default_fov(),
            near: Self::default_near(),
            far: Self::default_far(),
            target: None,
        }
    }
}

impl Camera3d {
    fn default_fov() -> f32 {
        50.0
    }
    fn default_near() -> f32 {
        0.1
    }
    fn default_far() -> f32 {
        500.0
    }
}

/// Lumière directionnelle (soleil) avec ombre, plus la lumière ambiante de la scène.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectionalLight {
    /// Direction de propagation (ex. `[-0.4, -1, -0.3]` : du haut vers le bas).
    #[serde(default = "DirectionalLight::default_direction")]
    pub direction: Vec3,
    /// Couleur RGB linéaire.
    #[serde(default = "DirectionalLight::default_color")]
    pub color: [f32; 3],
    /// Intensité (3 ≈ plein soleil).
    #[serde(default = "DirectionalLight::default_intensity")]
    pub intensity: f32,
    /// Lumière ambiante RGB.
    #[serde(default = "DirectionalLight::default_ambient")]
    pub ambient: [f32; 3],
    /// Ombres portées.
    #[serde(default = "DirectionalLight::default_shadows")]
    pub shadows: bool,
    /// Éclairement en lux (plein soleil : 100 000 ; ciel couvert : 10 000 ; pleine lune : 0,25) ;
    /// remplace `intensity`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lux: Option<f32>,
}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self {
            direction: Self::default_direction(),
            color: Self::default_color(),
            intensity: Self::default_intensity(),
            ambient: Self::default_ambient(),
            shadows: true,
            lux: None,
        }
    }
}

impl DirectionalLight {
    fn default_direction() -> Vec3 {
        Vec3::new(-0.4, -1.0, -0.3)
    }
    fn default_color() -> [f32; 3] {
        [1.0, 0.97, 0.92]
    }
    fn default_intensity() -> f32 {
        3.0
    }
    fn default_ambient() -> [f32; 3] {
        [0.18, 0.2, 0.24]
    }
    fn default_shadows() -> bool {
        true
    }
}

/// Le personnage ne se déplace plus par les touches du joueur : une animation, un script ou
/// une scène le conduit (phase 125). Le serveur ignore ses entrées de marche et son client
/// affiche la position du serveur au lieu de la prédire.
#[derive(Component, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveLock {
    /// Qui conduit (ex. « emote ») : seul celui qui a posé le verrou l'enlève.
    #[serde(default)]
    pub by: String,
}

/// Lecture d'une animation squelettique du [`Model3d`] de l'entité (phase 18).
///
/// L'état (clip, temps) vit dans l'ECS : avancé à chaque tick par le moteur, répliqué par le
/// serveur, modifiable par l'IA, un script ou l'éditeur.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Animator {
    /// Nom du clip (nom de l'action Blender, ex. « marche »).
    pub clip: String,
    /// Temps écoulé dans le clip, en secondes.
    #[serde(default)]
    pub time: f32,
    /// Vitesse de lecture (1 = normale, 0 = figée).
    #[serde(default = "Animator::default_speed")]
    pub speed: f32,
    /// Rejoue en boucle (sinon s'arrête sur la dernière image).
    #[serde(default = "Animator::default_looping")]
    pub looping: bool,
}

impl Animator {
    fn default_speed() -> f32 {
        1.0
    }
    fn default_looping() -> bool {
        true
    }

    /// Joue `clip` en boucle depuis le début.
    #[must_use]
    pub fn new(clip: impl Into<String>) -> Self {
        Self {
            clip: clip.into(),
            time: 0.0,
            speed: 1.0,
            looping: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_is_in_degrees_yaw_first() {
        let t = Transform3d {
            rotation: Vec3::new(0.0, 90.0, 0.0),
            ..Transform3d::IDENTITY
        };
        // Lacet de 90° : l'avant (−Z) tourne vers −X.
        assert!(
            (t.forward() - Vec3::NEG_X).length() < 1e-5,
            "{}",
            t.forward()
        );
        let p = t.matrix().transform_point3(Vec3::X);
        assert!((p - Vec3::NEG_Z).length() < 1e-5, "{p}");
    }

    #[test]
    fn lerp_takes_shortest_angle() {
        let a = Transform3d {
            rotation: Vec3::new(0.0, 350.0, 0.0),
            ..Transform3d::IDENTITY
        };
        let b = Transform3d {
            rotation: Vec3::new(0.0, 10.0, 0.0),
            translation: Vec3::new(2.0, 0.0, 0.0),
            ..Transform3d::IDENTITY
        };
        let mid = a.lerp(&b, 0.5);
        assert!((mid.rotation.y - 360.0).abs() < 1e-4, "{}", mid.rotation.y);
        assert_eq!(mid.translation, Vec3::new(1.0, 0.0, 0.0));
    }

    #[test]
    fn a_still_object_does_not_tremble_between_ticks() {
        let ground = Transform3d {
            translation: Vec3::new(1.7, -0.1, 0.3),
            rotation: Vec3::new(12.3, 45.6, 7.8),
            scale: Vec3::new(14.2, 0.2, 14.2),
            ..Transform3d::IDENTITY
        };
        for k in 0..=100 {
            assert_eq!(ground.lerp(&ground, k as f32 / 100.0), ground);
        }
    }

    #[test]
    fn small_steps_count_far_from_the_centre() {
        let mut t = Transform3d::from_xyz(100_000.0, 0.0, -100_000.0);
        for _ in 0..1000 {
            t.translate(Vec3::new(0.001, 0.002, 0.001));
        }
        let error = t.position() - DVec3::new(100_001.0, 2.0, -99_999.0);
        assert!(error.length() < 1e-4, "{error}");
        // Interpolation de deux poses proches : au dixième de millimètre.
        let mut next = t;
        next.translate(Vec3::X * 0.004);
        let mid = t.lerp(&next, 0.25).position() - t.position();
        assert!((mid.x - 0.001).abs() < 1e-6, "{mid}");
    }

    #[test]
    fn exact_position_survives_text_and_ignores_a_stale_rest() {
        let json = r#"{"translation":[100000.003,2.0,-54321.00625]}"#;
        let t: Transform3d = serde_json::from_str(json).unwrap();
        assert!((t.position().x - 100_000.003).abs() < 1e-9);
        let back: Transform3d = serde_json::from_value(serde_json::to_value(t).unwrap()).unwrap();
        assert_eq!(t, back);
        // Un code qui ne connaît que `translation` : pas de décalage oublié.
        let mut moved = t;
        moved.translation = Vec3::new(1.5, 2.0, 3.0);
        assert_eq!(moved.position(), DVec3::new(1.5, 2.0, 3.0));
        assert!(!moved.is_fine());
    }

    #[test]
    fn near_the_centre_nothing_changes() {
        let t: Transform3d = serde_json::from_str(r#"{"translation":[0.1,900.7,-3.3]}"#).unwrap();
        assert_eq!(t, Transform3d::from_xyz(0.1, 900.7, -3.3));
        assert_eq!(
            serde_json::to_string(&t).unwrap(),
            serde_json::to_string(&Transform3d::from_xyz(0.1, 900.7, -3.3)).unwrap()
        );
        assert!(
            serde_json::to_string(&t)
                .unwrap()
                .contains("[0.1,900.7,-3.3]")
        );
        let mut a = t;
        a.translate(Vec3::splat(0.3));
        assert_eq!(a.translation, t.translation + Vec3::splat(0.3));
    }

    #[test]
    fn json_defaults_are_filled() {
        let t: Transform3d = serde_json::from_str(r#"{"translation":[1,2,3]}"#).unwrap();
        assert_eq!(t, Transform3d::from_xyz(1.0, 2.0, 3.0));
        let c: Camera3d = serde_json::from_str("{}").unwrap();
        assert_eq!(c, Camera3d::default());
        let l: DirectionalLight = serde_json::from_str(r#"{"intensity":2}"#).unwrap();
        assert_eq!(l.intensity, 2.0);
        assert!(l.shadows);
        let a: Animator = serde_json::from_str(r#"{"clip":"marche"}"#).unwrap();
        assert_eq!(a, Animator::new("marche"));
        let m: Model3d = serde_json::from_str(r#"{"model":"models/a.glb"}"#).unwrap();
        assert_eq!(m, Model3d::new("models/a.glb"));
    }
}
