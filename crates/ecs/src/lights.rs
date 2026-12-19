//! Composants d'éclairage de la phase 20 : lumières ponctuelles et sonde de réflexion. La
//! position vient du [`crate::Transform3d`] de l'entité. Le cycle jour / nuit est porté par
//! [`crate::Environment`] (phase 22).

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Lumière ponctuelle (ampoule, torche, feu) placée au `Transform3d` de l'entité.
///
/// Au plus 8 sont prises en compte par image, et les 4 premières avec `shadows` projettent
/// des ombres.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointLight {
    /// Couleur RGB linéaire.
    #[serde(default = "PointLight::default_color")]
    pub color: [f32; 3],
    /// Intensité (8 ≈ torche à 2 m).
    #[serde(default = "PointLight::default_intensity")]
    pub intensity: f32,
    /// Portée en mètres (s'éteint doucement à cette distance).
    #[serde(default = "PointLight::default_range")]
    pub range: f32,
    /// Ombres portées (cubemap d'ombre).
    #[serde(default = "PointLight::default_shadows")]
    pub shadows: bool,
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            color: Self::default_color(),
            intensity: Self::default_intensity(),
            range: Self::default_range(),
            shadows: Self::default_shadows(),
        }
    }
}

impl PointLight {
    fn default_color() -> [f32; 3] {
        [1.0, 0.8, 0.55]
    }
    fn default_intensity() -> f32 {
        8.0
    }
    fn default_range() -> f32 {
        8.0
    }
    fn default_shadows() -> bool {
        true
    }
}

/// Sonde de réflexion : les reflets de la scène sont vus depuis le `Transform3d` de
/// l'entité. Sans sonde, elle se place au centre de la scène, 1,5 m au-dessus du sol.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReflectionProbe {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_uses_defaults() {
        let l: PointLight = serde_json::from_str(r#"{"intensity": 3}"#).unwrap();
        assert_eq!(l.range, 8.0);
        assert!(l.shadows);
        let p: ReflectionProbe = serde_json::from_str("{}").unwrap();
        assert_eq!(p, ReflectionProbe {});
        assert!(serde_json::from_str::<PointLight>(r#"{"power": 3}"#).is_err());
    }
}
