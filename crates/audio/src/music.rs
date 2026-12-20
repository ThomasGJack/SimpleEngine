//! Musique dynamique : des états (exploration, combat, nuit…) avec une priorité ; la musique
//! suit l'état actif le plus prioritaire, avec un fondu enchaîné.
//!
//! Fichier texte (TOML), par défaut `assets/audio/music.toml` :
//!
//! ```toml
//! version = 1
//! default = "exploration"
//! fade_secs = 2.0
//!
//! [[states]]
//! name = "exploration"
//! track = "audio/music_exploration.ogg"
//!
//! [[states]]
//! name = "combat"
//! track = "audio/music_combat.ogg"
//! priority = 10
//! hold_secs = 6.0   # reste actif 6 s après le dernier déclencheur
//! fade_secs = 0.8
//! ```
//!
//! L'état vit dans la ressource ECS [`MusicDirector`] : scripts (`audio.music_state`), outils
//! MCP et composants [`crate::MusicTrigger`] la modifient, la boucle audio l'applique.

use std::collections::BTreeMap;
use std::path::Path;

use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};

use crate::AudioError;

/// Version actuelle du format `music.toml`.
pub const MUSIC_CONFIG_VERSION: u32 = 1;

/// Chemin par défaut du fichier de musique dynamique, relatif aux assets.
pub const MUSIC_CONFIG_FILE: &str = "audio/music.toml";

fn default_fade() -> f32 {
    2.0
}

/// Un état musical.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicState {
    /// Nom (ex. « combat »).
    pub name: String,
    /// Musique jouée en boucle, relative aux assets (`""` = silence).
    pub track: String,
    /// Priorité : l'état actif le plus prioritaire l'emporte.
    #[serde(default)]
    pub priority: i32,
    /// Durée pendant laquelle l'état reste actif après un déclencheur (`trigger`), en secondes.
    #[serde(default)]
    pub hold_secs: f32,
    /// Durée du fondu vers cet état ; absent = `fade_secs` global.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_secs: Option<f32>,
}

/// Contenu de `music.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicConfig {
    /// Version du format.
    pub version: u32,
    /// État joué quand aucun autre n'est demandé.
    pub default: String,
    /// Durée de fondu par défaut (s).
    #[serde(default = "default_fade")]
    pub fade_secs: f32,
    /// États, dans l'ordre du fichier.
    #[serde(default)]
    pub states: Vec<MusicState>,
}

impl Default for MusicConfig {
    fn default() -> Self {
        Self {
            version: MUSIC_CONFIG_VERSION,
            default: "silence".to_owned(),
            fade_secs: default_fade(),
            states: vec![MusicState {
                name: "silence".to_owned(),
                track: String::new(),
                priority: 0,
                hold_secs: 0.0,
                fade_secs: None,
            }],
        }
    }
}

impl MusicConfig {
    /// Lit et vérifie un fichier `music.toml`.
    ///
    /// # Errors
    /// [`AudioError::Music`] si le fichier manque, est mal formé ou incohérent.
    pub fn load(path: &Path) -> Result<Self, AudioError> {
        let err = |reason: String| AudioError::Music {
            path: path.to_path_buf(),
            reason,
        };
        let text = std::fs::read_to_string(path).map_err(|e| err(e.to_string()))?;
        let config: Self = toml::from_str(&text).map_err(|e| err(e.to_string()))?;
        config.validate().map_err(err)?;
        Ok(config)
    }

    /// Écrit le fichier (TOML lisible).
    ///
    /// # Errors
    /// [`AudioError::Music`] si la configuration est incohérente ou l'écriture échoue.
    pub fn save(&self, path: &Path) -> Result<(), AudioError> {
        let err = |reason: String| AudioError::Music {
            path: path.to_path_buf(),
            reason,
        };
        self.validate().map_err(err)?;
        let text = toml::to_string_pretty(self).map_err(|e| err(e.to_string()))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| err(e.to_string()))?;
        }
        std::fs::write(path, text).map_err(|e| err(e.to_string()))
    }

    /// Vérifie la cohérence : version, noms uniques, état par défaut existant.
    ///
    /// # Errors
    /// Message lisible décrivant le problème et ce qui existe.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != MUSIC_CONFIG_VERSION {
            return Err(format!(
                "version {} non prise en charge (attendue : {MUSIC_CONFIG_VERSION})",
                self.version
            ));
        }
        for (i, s) in self.states.iter().enumerate() {
            if s.name.trim().is_empty() {
                return Err(format!("l'état n° {} n'a pas de nom", i + 1));
            }
            if self.states[..i].iter().any(|o| o.name == s.name) {
                return Err(format!("état « {} » défini deux fois", s.name));
            }
        }
        if self.state(&self.default).is_none() {
            return Err(format!(
                "état par défaut « {} » absent ; états : {}",
                self.default,
                self.names()
            ));
        }
        Ok(())
    }

    /// Un état par nom.
    #[must_use]
    pub fn state(&self, name: &str) -> Option<&MusicState> {
        self.states.iter().find(|s| s.name == name)
    }

    /// Noms des états, séparés par des virgules (messages d'erreur).
    #[must_use]
    pub fn names(&self) -> String {
        if self.states.is_empty() {
            return "(aucun)".to_owned();
        }
        self.states
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Ajoute ou remplace un état. Renvoie l'ancien s'il existait.
    pub fn upsert(&mut self, state: MusicState) -> Option<MusicState> {
        if let Some(slot) = self.states.iter_mut().find(|s| s.name == state.name) {
            return Some(std::mem::replace(slot, state));
        }
        self.states.push(state);
        None
    }
}

/// Changement de musique à appliquer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MusicChange {
    /// Nouvel état.
    pub state: String,
    /// Musique (relative aux assets, `""` = silence).
    pub track: String,
    /// Durée du fondu enchaîné (s).
    pub fade_secs: f32,
}

/// Chef d'orchestre : états demandés + état joué. Ressource ECS, déterministe.
#[derive(Resource, Debug, Clone, Default)]
pub struct MusicDirector {
    config: MusicConfig,
    /// État demandé → secondes restantes (`f32::INFINITY` = jusqu'à `release`).
    requests: BTreeMap<String, f32>,
    current: Option<String>,
    changes: u32,
    active: bool,
}

impl MusicDirector {
    /// Chef d'orchestre pour une configuration.
    #[must_use]
    pub fn new(config: MusicConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    /// Configuration actuelle.
    #[must_use]
    pub fn config(&self) -> &MusicConfig {
        &self.config
    }

    /// Remplace la configuration (rechargement à chaud) ; les demandes en cours sont gardées
    /// si leur état existe encore.
    pub fn set_config(&mut self, config: MusicConfig) {
        self.requests.retain(|name, _| config.state(name).is_some());
        self.config = config;
    }

    fn check(&self, name: &str) -> Result<&MusicState, AudioError> {
        self.config
            .state(name)
            .ok_or_else(|| AudioError::UnknownMusicState {
                name: name.to_owned(),
                known: self.config.names(),
            })
    }

    /// Demande un état pendant `hold_secs` secondes (`None` = jusqu'à [`Self::release`]).
    ///
    /// # Errors
    /// [`AudioError::UnknownMusicState`] avec la liste des états.
    pub fn request(&mut self, name: &str, hold_secs: Option<f32>) -> Result<(), AudioError> {
        self.check(name)?;
        self.active = true;
        let hold = hold_secs.map_or(f32::INFINITY, |s| s.max(0.0));
        let slot = self.requests.entry(name.to_owned()).or_insert(0.0);
        *slot = slot.max(hold);
        Ok(())
    }

    /// Déclencheur ponctuel (ennemi proche, alarme…) : l'état reste actif `hold_secs` (fichier).
    ///
    /// # Errors
    /// [`AudioError::UnknownMusicState`].
    pub fn trigger(&mut self, name: &str) -> Result<(), AudioError> {
        let hold = self.check(name)?.hold_secs;
        self.request(name, Some(hold))
    }

    /// Retire une demande.
    pub fn release(&mut self, name: &str) {
        self.requests.remove(name);
    }

    /// États demandés et secondes restantes (infini = sans limite).
    #[must_use]
    pub fn requests(&self) -> &BTreeMap<String, f32> {
        &self.requests
    }

    /// État le plus prioritaire parmi les demandes et l'état par défaut.
    /// À priorité égale, le premier dans le fichier gagne.
    #[must_use]
    pub fn desired(&self) -> Option<&MusicState> {
        let default = self.config.state(&self.config.default);
        self.config
            .states
            .iter()
            .filter(|s| self.requests.contains_key(&s.name))
            .chain(default)
            .reduce(|best, s| if s.priority > best.priority { s } else { best })
    }

    /// État actuellement joué.
    #[must_use]
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// Nombre de changements de musique depuis le début (tests, métriques).
    #[must_use]
    pub fn change_count(&self) -> u32 {
        self.changes
    }

    /// Active la musique dynamique : l'état par défaut joue dès la prochaine mise à jour.
    /// Elle s'active seule à la première demande ou quand la scène contient un `MusicTrigger`,
    /// pour ne pas couper la musique d'un jeu qui n'utilise que `audio.music`.
    pub fn activate(&mut self) {
        self.active = true;
    }

    /// `true` si la musique dynamique pilote le bus musique.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Avance le temps : expire les demandes et renvoie le changement de musique éventuel.
    pub fn update(&mut self, dt: f32) -> Option<MusicChange> {
        if !self.active {
            return None;
        }
        // L'état est choisi avant l'expiration : une demande dure au moins une mise à jour.
        let desired = self.desired().cloned();
        for left in self.requests.values_mut() {
            *left -= dt;
        }
        self.requests.retain(|_, left| *left > 0.0);
        let desired = desired?;
        if self.current.as_deref() == Some(desired.name.as_str()) {
            return None;
        }
        self.current = Some(desired.name.clone());
        self.changes += 1;
        Some(MusicChange {
            fade_secs: desired.fade_secs.unwrap_or(self.config.fade_secs).max(0.0),
            state: desired.name,
            track: desired.track,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
version = 1
default = "exploration"
fade_secs = 2.0

[[states]]
name = "exploration"
track = "audio/music_exploration.ogg"

[[states]]
name = "combat"
track = "audio/music_combat.ogg"
priority = 10
hold_secs = 3.0
fade_secs = 0.5

[[states]]
name = "menu"
track = "audio/music_menu.ogg"
priority = 20
"#;

    fn director() -> MusicDirector {
        let config: MusicConfig = toml::from_str(SAMPLE).unwrap();
        config.validate().unwrap();
        MusicDirector::new(config)
    }

    #[test]
    fn combat_takes_over_then_holds_then_returns() {
        let mut d = director();
        assert_eq!(d.update(0.05), None, "inactif tant que rien n'est demandé");
        d.activate();
        let first = d.update(0.05).unwrap();
        assert_eq!(first.state, "exploration");
        d.trigger("combat").unwrap();
        let change = d.update(0.05).unwrap();
        assert_eq!((change.state.as_str(), change.fade_secs), ("combat", 0.5));
        // Pas de nouveau déclencheur : la musique de combat tient 3 s puis revient.
        let mut back = None;
        let mut t = 0.0;
        while back.is_none() && t < 10.0 {
            back = d.update(0.05);
            t += 0.05;
        }
        let back = back.unwrap();
        assert_eq!(back.state, "exploration");
        assert!((2.8..3.2).contains(&t), "retour après {t} s");
        assert_eq!(d.change_count(), 3);
    }

    #[test]
    fn priority_and_release() {
        let mut d = director();
        d.request("combat", None).unwrap();
        d.request("menu", None).unwrap();
        assert_eq!(d.update(0.05).unwrap().state, "menu");
        d.release("menu");
        assert_eq!(d.update(100.0).unwrap().state, "combat");
        assert_eq!(d.update(0.05), None);
    }

    #[test]
    fn unknown_state_lists_states() {
        let mut d = director();
        let err = d.request("boss", None).unwrap_err().to_string();
        assert!(err.contains("exploration, combat, menu"), "{err}");
    }

    #[test]
    fn validate_catches_missing_default() {
        let mut c: MusicConfig = toml::from_str(SAMPLE).unwrap();
        c.default = "nuit".into();
        assert!(c.validate().unwrap_err().contains("nuit"));
    }
}
