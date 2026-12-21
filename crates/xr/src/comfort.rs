//! Réglages VR (`xr.toml`) et confort : déplacement continu ou téléportation, rotation
//! par crans, vignette pendant le mouvement, mode assis.

use glam::{Vec2, Vec3};
use se_net::MoveInput;
use serde::{Deserialize, Serialize};

use crate::{XrError, XrPose};

/// Fichier des réglages VR d'un projet.
pub const XR_SETTINGS_FILE: &str = "xr.toml";
/// Version du format de `xr.toml`.
pub const XR_SETTINGS_VERSION: u32 = 1;

/// Façon de se déplacer avec le stick gauche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Locomotion {
    /// Marche continue dans la direction du regard (avec vignette).
    Smooth,
    /// Viser au sol puis relâcher pour s'y téléporter (le plus confortable).
    #[default]
    Teleport,
}

/// Réglages VR (texte, versionné).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XrSettings {
    /// Version du format.
    pub version: u32,
    /// Déplacement.
    pub locomotion: Locomotion,
    /// Rotation par crans (degrés, 0 = rotation continue).
    pub snap_turn_degrees: f32,
    /// Rotation continue (degrés par seconde, si `snap_turn_degrees = 0`).
    pub smooth_turn_speed: f32,
    /// Force de la vignette (0 = jamais, 1 = forte).
    pub vignette: f32,
    /// Portée maximale d'une téléportation (m).
    pub teleport_range: f32,
    /// Mode assis : la tête est relevée à `standing_height`.
    pub seated: bool,
    /// Hauteur des yeux visée en mode assis (m).
    pub standing_height: f32,
    /// Distance interpupillaire si le casque ne la donne pas (m).
    pub ipd: f32,
    /// Main dominante (« left » ou « right ») : celle qui vise la téléportation.
    pub dominant_hand: crate::Hand,
    /// Définition des images de chaque œil, par rapport à celle que conseille le casque.
    pub resolution_scale: f32,
}

impl Default for XrSettings {
    fn default() -> Self {
        Self {
            version: XR_SETTINGS_VERSION,
            locomotion: Locomotion::Teleport,
            snap_turn_degrees: 30.0,
            smooth_turn_speed: 90.0,
            vignette: 0.6,
            teleport_range: 10.0,
            seated: false,
            standing_height: 1.65,
            ipd: crate::DEFAULT_IPD,
            dominant_hand: crate::Hand::Right,
            resolution_scale: 1.0,
        }
    }
}

impl XrSettings {
    /// Lit un `xr.toml`.
    ///
    /// # Errors
    /// TOML invalide, version inconnue ou valeur hors limites (le champ est nommé).
    pub fn from_toml(text: &str) -> Result<Self, XrError> {
        let settings: Self = toml::from_str(text).map_err(|e| XrError::Settings(e.to_string()))?;
        if settings.version != XR_SETTINGS_VERSION {
            return Err(XrError::Settings(format!(
                "version {} inconnue (attendue : {XR_SETTINGS_VERSION})",
                settings.version
            )));
        }
        settings.validate()?;
        Ok(settings)
    }

    /// Texte TOML.
    #[must_use]
    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Vérifie les bornes.
    ///
    /// # Errors
    /// Champ hors limites, avec ses bornes.
    pub fn validate(&self) -> Result<(), XrError> {
        let checks = [
            ("snap_turn_degrees", self.snap_turn_degrees, 0.0, 90.0),
            ("smooth_turn_speed", self.smooth_turn_speed, 10.0, 360.0),
            ("vignette", self.vignette, 0.0, 1.0),
            ("teleport_range", self.teleport_range, 1.0, 30.0),
            ("standing_height", self.standing_height, 1.0, 2.2),
            ("ipd", self.ipd, 0.05, 0.08),
            ("resolution_scale", self.resolution_scale, 0.3, 2.0),
        ];
        for (name, value, min, max) in checks {
            if !(value.is_finite() && (min..=max).contains(&value)) {
                return Err(XrError::Settings(format!(
                    "« {name} » = {value} hors limites ({min} à {max})"
                )));
            }
        }
        Ok(())
    }
}

/// Rotation par crans : un cran par poussée franche du stick droit (relâcher pour le
/// suivant), ou rotation continue.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SnapTurn {
    armed: bool,
}

impl SnapTurn {
    /// Rotation (rad, positive vers la gauche) à appliquer pour cette image.
    pub fn update(&mut self, settings: &XrSettings, stick_x: f32, dt: f32) -> f32 {
        if settings.snap_turn_degrees <= 0.0 {
            return -stick_x * settings.smooth_turn_speed.to_radians() * dt;
        }
        if stick_x.abs() < 0.3 {
            self.armed = true;
            return 0.0;
        }
        if self.armed && stick_x.abs() > 0.7 {
            self.armed = false;
            return -stick_x.signum() * settings.snap_turn_degrees.to_radians();
        }
        0.0
    }
}

/// Force de la vignette (0 à 1) : monte avec la vitesse et la rotation continues, rien à
/// l'arrêt ni pendant une téléportation.
#[must_use]
pub fn vignette_amount(settings: &XrSettings, speed: f32, turn_rate: f32) -> f32 {
    let motion = (speed / 4.0).max(turn_rate.abs() / 90f32.to_radians());
    (motion.clamp(0.0, 1.0) * settings.vignette).clamp(0.0, 1.0)
}

/// Point d'arrivée d'une téléportation : arc parabolique tiré par la main, jusqu'au sol
/// (`ground(x, z)` = hauteur). `None` si l'arc ne touche rien à portée.
#[must_use]
pub fn teleport_target(
    hand: &XrPose,
    range: f32,
    ground: &dyn Fn(f32, f32) -> f32,
) -> Option<Vec3> {
    let dir = hand.forward();
    // Vitesse initiale choisie pour que l'arc à 45° porte à `range`.
    let speed = (range * 9.81).sqrt();
    let mut p = hand.position;
    let mut v = dir * speed;
    let dt = 0.02;
    for _ in 0..200 {
        let next = p + v * dt;
        v.y -= 9.81 * dt;
        let floor = ground(next.x, next.z);
        if next.y <= floor {
            let flat = Vec2::new(next.x - hand.position.x, next.z - hand.position.z);
            return (flat.length() <= range).then_some(Vec3::new(next.x, floor, next.z));
        }
        p = next;
    }
    None
}

/// Entrée de déplacement continu : stick gauche dans la direction du regard, ramené aux
/// axes du réseau (−1, 0, 1 ; y = vers −Z du monde).
#[must_use]
pub fn smooth_move(stick: Vec2, head_yaw: f32) -> MoveInput {
    if stick.length() < 0.25 {
        return MoveInput::default();
    }
    // Avant = −Z tourné de `head_yaw` ; droite = +X tourné.
    let (s, c) = head_yaw.sin_cos();
    let forward = Vec2::new(-s, -c);
    let right = Vec2::new(c, -s);
    let world = right * stick.x + forward * stick.y;
    // Plan du réseau : x = +X, y = −Z.
    let plane = Vec2::new(world.x, -world.y).normalize_or_zero();
    let q = |v: f32| -> i8 {
        if v > 0.38 {
            1
        } else if v < -0.38 {
            -1
        } else {
            0
        }
    };
    MoveInput::new(q(plane.x), q(plane.y))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn settings_round_trip_and_bounds() {
        let s = XrSettings::default();
        let back = XrSettings::from_toml(&s.to_toml()).unwrap();
        assert_eq!(back, s);
        let err = XrSettings::from_toml("version = 1\nvignette = 3.0")
            .unwrap_err()
            .to_string();
        assert!(err.contains("vignette"), "{err}");
        let err = XrSettings::from_toml("version = 4")
            .unwrap_err()
            .to_string();
        assert!(err.contains("version 4"), "{err}");
    }

    #[test]
    fn snap_turn_needs_a_release_between_steps() {
        let s = XrSettings::default();
        let mut snap = SnapTurn::default();
        assert_eq!(snap.update(&s, 0.0, 0.016), 0.0);
        let a = snap.update(&s, 1.0, 0.016);
        assert!((a + 30f32.to_radians()).abs() < 1e-5);
        assert_eq!(snap.update(&s, 1.0, 0.016), 0.0);
        snap.update(&s, 0.0, 0.016);
        assert!(snap.update(&s, -0.9, 0.016) > 0.0);
        let smooth = XrSettings {
            snap_turn_degrees: 0.0,
            ..s
        };
        assert!(snap.update(&smooth, 1.0, 0.5) < -0.7);
    }

    #[test]
    fn vignette_follows_motion() {
        let s = XrSettings::default();
        assert_eq!(vignette_amount(&s, 0.0, 0.0), 0.0);
        assert!((vignette_amount(&s, 8.0, 0.0) - 0.6).abs() < 1e-5);
        assert!(vignette_amount(&s, 1.0, 0.0) < vignette_amount(&s, 3.0, 0.0));
    }

    #[test]
    fn teleport_lands_on_ground_within_range() {
        let hand = XrPose {
            position: Vec3::new(0.0, 1.2, 0.0),
            orientation: glam::Quat::from_rotation_x(20f32.to_radians()),
        };
        let target = teleport_target(&hand, 10.0, &|_, _| 0.0).unwrap();
        assert!(
            target.y == 0.0 && target.z < -2.0 && target.z > -10.0,
            "{target}"
        );
        // Pointé vers le ciel au-dessus d'un ravin : rien à portée.
        let up = XrPose {
            position: Vec3::new(0.0, 1.2, 0.0),
            orientation: glam::Quat::from_rotation_x(80f32.to_radians()),
        };
        assert!(teleport_target(&up, 3.0, &|_, _| -50.0).is_none());
    }

    #[test]
    fn smooth_move_follows_head() {
        // Regard vers −Z : avant = y réseau +1.
        assert_eq!(smooth_move(Vec2::new(0.0, 1.0), 0.0), MoveInput::new(0, 1));
        // Tête tournée de 90° à gauche (vers −X) : avant = x −1.
        assert_eq!(
            smooth_move(Vec2::new(0.0, 1.0), std::f32::consts::FRAC_PI_2),
            MoveInput::new(-1, 0)
        );
        assert_eq!(smooth_move(Vec2::new(0.1, 0.1), 0.0), MoveInput::default());
    }
}
