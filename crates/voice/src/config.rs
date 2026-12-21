//! Réglages de la voix (`voice.toml`, versionné).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::VoiceError;

/// Version du fichier `voice.toml`.
pub const VOICE_CONFIG_VERSION: u32 = 1;

/// Courbe d'atténuation de la voix de proximité.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attenuation {
    /// Baisse linéaire jusqu'au rayon.
    Linear,
    /// Inverse de la distance (naturelle), ramenée à 0 au rayon.
    Inverse,
    /// Quadratique : forte près, s'éteint en douceur.
    Smooth,
}

impl Attenuation {
    /// Lit un nom (`linear`, `inverse`, `smooth`).
    ///
    /// # Errors
    /// Nom inconnu (la liste des noms valides est dans le message).
    pub fn parse(name: &str) -> Result<Self, VoiceError> {
        match name {
            "linear" => Ok(Self::Linear),
            "inverse" => Ok(Self::Inverse),
            "smooth" => Ok(Self::Smooth),
            other => Err(VoiceError::Config(format!(
                "courbe « {other} » inconnue ; courbes : linear, inverse, smooth"
            ))),
        }
    }
}

/// Réglages de la voix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    /// Version du fichier ([`VOICE_CONFIG_VERSION`]).
    pub version: u32,
    /// Distance au-delà de laquelle on n'entend plus (m).
    pub proximity_radius: f32,
    /// Distance en dessous de laquelle la voix est à plein volume (m).
    pub full_volume_distance: f32,
    /// Courbe entre les deux.
    pub attenuation: Attenuation,
    /// Nombre maximal de voix transmises à un auditeur par tick (les plus fortes) : borne le
    /// débit dans une foule (≈ 4,5 Ko/s par voix).
    pub max_streams_per_listener: usize,
    /// Gain sous lequel une voix n'est pas transmise (économie de débit).
    pub min_gain: f32,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            version: VOICE_CONFIG_VERSION,
            proximity_radius: 25.0,
            full_volume_distance: 1.5,
            attenuation: Attenuation::Inverse,
            max_streams_per_listener: 4,
            min_gain: 0.01,
        }
    }
}

impl VoiceConfig {
    /// Lit un `voice.toml`.
    ///
    /// # Errors
    /// Fichier absent, TOML invalide, version ou valeurs incohérentes.
    pub fn load(path: &Path) -> Result<Self, VoiceError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| VoiceError::Config(format!("« {} » : {e}", path.display())))?;
        Self::from_toml(&text)
    }

    /// Lit un texte TOML.
    ///
    /// # Errors
    /// TOML invalide, version inconnue, rayon ≤ distance de plein volume.
    pub fn from_toml(text: &str) -> Result<Self, VoiceError> {
        let config: Self = toml::from_str(text).map_err(|e| VoiceError::Config(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    /// Vérifie la cohérence.
    ///
    /// # Errors
    /// Message qui dit quelle valeur corriger.
    pub fn validate(&self) -> Result<(), VoiceError> {
        if self.version != VOICE_CONFIG_VERSION {
            return Err(VoiceError::Config(format!(
                "version {} non gérée (version attendue : {VOICE_CONFIG_VERSION})",
                self.version
            )));
        }
        if !(self.proximity_radius > self.full_volume_distance && self.full_volume_distance >= 0.0)
        {
            return Err(VoiceError::Config(format!(
                "proximity_radius ({}) doit être > full_volume_distance ({}) ≥ 0",
                self.proximity_radius, self.full_volume_distance
            )));
        }
        if self.max_streams_per_listener == 0 {
            return Err(VoiceError::Config(
                "max_streams_per_listener doit valoir au moins 1".to_owned(),
            ));
        }
        Ok(())
    }

    /// Gain (0.0 à 1.0) d'une voix de proximité entendue à `distance` mètres ; 0 au-delà du
    /// rayon.
    #[must_use]
    pub fn gain_at(&self, distance: f32) -> f32 {
        let near = self.full_volume_distance;
        let far = self.proximity_radius;
        if distance <= near {
            return 1.0;
        }
        if distance >= far {
            return 0.0;
        }
        let x = (distance - near) / (far - near);
        match self.attenuation {
            Attenuation::Linear => 1.0 - x,
            Attenuation::Smooth => (1.0 - x) * (1.0 - x),
            Attenuation::Inverse => {
                let reference = near.max(1.0);
                let g = reference / distance.max(reference);
                let g_far = reference / far;
                ((g - g_far) / (1.0 - g_far)).clamp(0.0, 1.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_decrease_to_zero() {
        for attenuation in [
            Attenuation::Linear,
            Attenuation::Inverse,
            Attenuation::Smooth,
        ] {
            let config = VoiceConfig {
                attenuation,
                ..VoiceConfig::default()
            };
            let mut last = 2.0;
            for d in 0..30 {
                let g = config.gain_at(d as f32);
                assert!(g <= last, "{attenuation:?} {d}");
                last = g;
            }
            assert_eq!(config.gain_at(0.0), 1.0);
            assert_eq!(config.gain_at(25.0), 0.0);
        }
    }

    #[test]
    fn toml_is_checked() {
        let config = VoiceConfig::from_toml("version = 1\nproximity_radius = 40.0").unwrap();
        assert_eq!(config.proximity_radius, 40.0);
        let err = VoiceConfig::from_toml("version = 1\nproximity_radius = 1.0")
            .unwrap_err()
            .to_string();
        assert!(err.contains("full_volume_distance"), "{err}");
        assert!(
            Attenuation::parse("cubic")
                .unwrap_err()
                .to_string()
                .contains("smooth")
        );
    }
}
