use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{AudioEngine, AudioError, Bus, Listening};

/// Version actuelle du format des réglages audio.
pub const AUDIO_SETTINGS_VERSION: u32 = 1;

/// Volumes du joueur (0.0 à 1.0), enregistrés en TOML.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioSettings {
    /// Version du format.
    pub version: u32,
    /// Volume général.
    pub master: f32,
    /// Bus musique.
    pub music: f32,
    /// Bus effets.
    pub effects: f32,
    /// Bus interface.
    pub ui: f32,
    /// Bus voix (phase 128 ; absent des anciens fichiers).
    #[serde(default = "full")]
    pub voice: f32,
    /// Bus ambiance.
    #[serde(default = "full")]
    pub ambience: f32,
    /// Bus radio.
    #[serde(default = "full")]
    pub radio: f32,
    /// Casque, enceintes ou choix automatique (phase 129).
    #[serde(default)]
    pub listening: Listening,
}

fn full() -> f32 {
    1.0
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            version: AUDIO_SETTINGS_VERSION,
            master: 1.0,
            music: 0.7,
            effects: 1.0,
            ui: 1.0,
            voice: 1.0,
            ambience: 1.0,
            radio: 1.0,
            listening: Listening::Auto,
        }
    }
}

impl AudioSettings {
    /// Volume d'un bus. Un bus du projet n'a pas de réglage à lui : il suit son parent.
    #[must_use]
    pub fn volume(&self, bus: Bus) -> f32 {
        match bus {
            Bus::Music => self.music,
            Bus::Effects => self.effects,
            Bus::Ui => self.ui,
            Bus::Voice => self.voice,
            Bus::Ambience => self.ambience,
            Bus::Radio => self.radio,
            Bus::Custom(_) => 1.0,
        }
    }

    /// Change le volume d'un bus standard (borné entre 0 et 1) ; sans effet sur un bus du projet.
    pub fn set_volume(&mut self, bus: Bus, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        match bus {
            Bus::Music => self.music = volume,
            Bus::Effects => self.effects = volume,
            Bus::Ui => self.ui = volume,
            Bus::Voice => self.voice = volume,
            Bus::Ambience => self.ambience = volume,
            Bus::Radio => self.radio = volume,
            Bus::Custom(_) => {}
        }
    }

    /// Applique tous les volumes au moteur.
    pub fn apply(&self, audio: &mut AudioEngine) {
        audio.set_master_volume(self.master);
        for bus in Bus::ALL {
            audio.set_volume(bus, self.volume(bus));
        }
        audio.set_listening(self.listening);
    }

    /// Lit un fichier de réglages.
    ///
    /// # Errors
    /// [`AudioError::Settings`] si le fichier est illisible ou d'une version inconnue.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, AudioError> {
        let path = path.as_ref();
        let err = |reason: String| AudioError::Settings {
            path: path.to_path_buf(),
            reason,
        };
        let text = std::fs::read_to_string(path).map_err(|e| err(e.to_string()))?;
        let settings: Self = toml::from_str(&text).map_err(|e| err(e.to_string()))?;
        if settings.version != AUDIO_SETTINGS_VERSION {
            return Err(err(format!(
                "version {} inconnue (version gérée : {AUDIO_SETTINGS_VERSION})",
                settings.version
            )));
        }
        Ok(settings)
    }

    /// Lit les réglages, ou renvoie les valeurs par défaut si le fichier n'existe pas.
    ///
    /// # Errors
    /// Voir [`AudioSettings::load`] (un fichier absent n'est pas une erreur).
    pub fn load_or_default(path: impl AsRef<Path>) -> Result<Self, AudioError> {
        if path.as_ref().exists() {
            Self::load(path)
        } else {
            Ok(Self::default())
        }
    }

    /// Écrit les réglages en TOML.
    ///
    /// # Errors
    /// [`AudioError::Settings`] si l'écriture échoue.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), AudioError> {
        let path = path.as_ref();
        let err = |reason: String| AudioError::Settings {
            path: path.to_path_buf(),
            reason,
        };
        let text = toml::to_string_pretty(self).map_err(|e| err(e.to_string()))?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| err(e.to_string()))?;
        }
        std::fs::write(path, text).map_err(|e| err(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_clamp() {
        let dir = std::env::temp_dir().join(format!("se_audio_settings_{}", std::process::id()));
        let path = dir.join("audio.toml");
        let mut s = AudioSettings::default();
        s.set_volume(Bus::Music, 1.7);
        s.set_volume(Bus::Effects, 0.25);
        assert_eq!(s.music, 1.0);
        s.save(&path).unwrap();
        assert_eq!(AudioSettings::load(&path).unwrap(), s);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn older_files_get_the_new_buses() {
        let old = "version = 1\nmaster = 1.0\nmusic = 0.3\neffects = 1.0\nui = 1.0\n";
        let s: AudioSettings = toml::from_str(old).unwrap();
        assert_eq!((s.volume(Bus::Music), s.volume(Bus::Voice)), (0.3, 1.0));
    }

    #[test]
    fn missing_file_gives_defaults() {
        let s = AudioSettings::load_or_default("/chemin/inexistant/audio.toml").unwrap();
        assert_eq!(s, AudioSettings::default());
    }
}
