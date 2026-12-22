//! Choix du joueur, lus dans les écrans du jeu : un menu d'options n'a qu'à nommer ses réglages
//! `options.camera.*`, sans script.

use bevy_ecs::world::World;
use se_ui::{AccessibilitySettings, UiFlow, UiValue};

/// Tremblement, 0 à 100 ; 50 : celui du jeu.
pub const SHAKE: &str = "options.camera.shake";
/// Champ de vision horizontal d'un écran 16:9, en degrés (60 à 100).
pub const FOV: &str = "options.camera.fov";
/// Flou de mouvement, 0 à 100.
pub const MOTION_BLUR: &str = "options.camera.motion_blur";
/// Vue d'accident, oui ou non.
pub const CRASH: &str = "options.camera.crash";
/// Sensibilité du regard, 0 à 100 ; 50 : celle du jeu.
pub const SENSITIVITY: &str = "options.camera.sensitivity";
/// Regard vertical inversé, oui ou non.
pub const INVERT_Y: &str = "options.camera.invert_y";

/// Choix du joueur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraOptions {
    /// Multiplie le tremblement du jeu (0 à 2).
    pub shake: f32,
    /// Champ de vision horizontal en 16:9 (degrés) ; absent : celui du jeu.
    pub fov: Option<f32>,
    /// Flou de mouvement (0 à 1) ; absent : celui du jeu.
    pub motion_blur: Option<f32>,
    /// Montrer les accidents au ralenti.
    pub crash: bool,
    /// Multiplie la vitesse du regard.
    pub sensitivity: f32,
    /// Regard vertical inversé.
    pub invert_y: bool,
    /// Accessibilité « moins de mouvement » : ni tremblement, ni ralenti, ni élargissement.
    pub reduced_motion: bool,
}

impl Default for CameraOptions {
    fn default() -> Self {
        Self {
            shake: 1.0,
            fov: None,
            motion_blur: None,
            crash: true,
            sensitivity: 1.0,
            invert_y: false,
            reduced_motion: false,
        }
    }
}

impl CameraOptions {
    /// Lit les choix du joueur ; ce qui n'est réglé nulle part garde sa valeur par défaut.
    #[must_use]
    pub fn read(world: &World) -> Self {
        let mut out = Self {
            reduced_motion: world
                .get_resource::<AccessibilitySettings>()
                .is_some_and(|a| a.reduced_motion),
            ..Self::default()
        };
        let Some(flow) = world.get_non_send::<UiFlow>() else {
            return out;
        };
        let number = |key: &str| match flow.value(key) {
            Ok(UiValue::Number(n)) if n.is_finite() => Some(n as f32),
            _ => None,
        };
        let choice = |key: &str| match flow.value(key) {
            Ok(UiValue::Bool(b)) => Some(b),
            _ => None,
        };
        if let Some(v) = number(SHAKE) {
            out.shake = v.clamp(0.0, 100.0) / 50.0;
        }
        out.fov = number(FOV).map(|v| v.clamp(60.0, 100.0));
        out.motion_blur = number(MOTION_BLUR).map(|v| v.clamp(0.0, 100.0) / 100.0);
        if let Some(v) = number(SENSITIVITY) {
            out.sensitivity = (v.clamp(0.0, 100.0) / 50.0).max(0.05);
        }
        out.crash = choice(CRASH).unwrap_or(true);
        out.invert_y = choice(INVERT_Y).unwrap_or(false);
        out
    }

    /// Champ vertical (degrés) voulu par le joueur.
    #[must_use]
    pub fn vertical_fov(&self) -> Option<f32> {
        let half = self.fov?.to_radians() * 0.5;
        Some((half.tan() * 9.0 / 16.0).atan().to_degrees() * 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_view_becomes_a_vertical_angle() {
        let options = CameraOptions {
            fov: Some(90.0),
            ..CameraOptions::default()
        };
        assert!((options.vertical_fov().unwrap() - 58.7).abs() < 0.1);
        assert_eq!(CameraOptions::read(&World::new()), CameraOptions::default());
    }
}
