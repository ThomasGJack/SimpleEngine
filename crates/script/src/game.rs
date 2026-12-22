//! Ressources ECS qui relient les scripts au jeu : actions d'entrée, demandes audio, traductions.
//!
//! Les scripts ne touchent ni au clavier, ni à la carte son, ni aux fichiers : la fenêtre
//! (client, éditeur) remplit [`ScriptActions`] et [`ScriptI18n`], et joue les demandes
//! déposées dans [`ScriptAudio`]. Tout cet état vit dans le monde ECS, rien dans Luau.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::resource::Resource;
use se_i18n::Translator;

/// État des actions (`input.toml`) vu par les scripts, mis à jour à chaque image.
///
/// Les fronts (`just_pressed`, `just_released`) sont gardés jusqu'au tick de scripts suivant :
/// un appui court entre deux ticks n'est jamais perdu, et n'est vu qu'une fois.
#[derive(Resource, Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScriptActions {
    known: BTreeSet<String>,
    pressed: BTreeSet<String>,
    values: BTreeMap<String, f32>,
    just_pressed: BTreeSet<String>,
    just_released: BTreeSet<String>,
}

impl ScriptActions {
    /// Actions connues (noms d'`input.toml`), toutes relâchées.
    #[must_use]
    pub fn new(actions: impl IntoIterator<Item = String>) -> Self {
        Self {
            known: actions.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Noms des actions connues.
    pub fn known(&self) -> impl Iterator<Item = &str> {
        self.known.iter().map(String::as_str)
    }

    /// Vrai si l'action existe.
    #[must_use]
    pub fn contains(&self, action: &str) -> bool {
        self.known.contains(action)
    }

    /// Note l'état d'une action pour cette image (`value` entre 0 et 1).
    pub fn record(&mut self, action: &str, pressed: bool, value: f32) {
        let was = self.pressed.contains(action);
        if pressed && !was {
            self.pressed.insert(action.to_owned());
            self.just_pressed.insert(action.to_owned());
        } else if !pressed && was {
            self.pressed.remove(action);
            self.just_released.insert(action.to_owned());
        }
        if value > 0.0 {
            self.values.insert(action.to_owned(), value.min(1.0));
        } else {
            self.values.remove(action);
        }
    }

    /// Relâche tout (perte de focus, arrêt de la simulation).
    pub fn release_all(&mut self) {
        let names: Vec<String> = self.pressed.iter().cloned().collect();
        for name in names {
            self.record(&name, false, 0.0);
        }
        self.values.clear();
    }

    /// Oublie les fronts déjà vus par un tick de scripts.
    pub fn end_tick(&mut self) {
        self.just_pressed.clear();
        self.just_released.clear();
    }

    /// Action enfoncée.
    #[must_use]
    pub fn pressed(&self, action: &str) -> bool {
        self.pressed.contains(action)
    }

    /// Action enfoncée depuis le tick précédent.
    #[must_use]
    pub fn just_pressed(&self, action: &str) -> bool {
        self.just_pressed.contains(action)
    }

    /// Action relâchée depuis le tick précédent.
    #[must_use]
    pub fn just_released(&self, action: &str) -> bool {
        self.just_released.contains(action)
    }

    /// Valeur analogique (0 à 1).
    #[must_use]
    pub fn value(&self, action: &str) -> f32 {
        self.values.get(action).copied().unwrap_or(0.0)
    }
}

/// Demande audio d'un script, jouée par la fenêtre après le tick.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioRequest {
    /// Joue un son une fois sur un bus (`music`, `effects`, `ui`).
    Play {
        /// Bus.
        bus: String,
        /// Chemin relatif aux assets.
        path: String,
    },
    /// Lance une musique en boucle (remplace la précédente).
    Music {
        /// Chemin relatif aux assets.
        path: String,
    },
    /// Arrête la musique.
    StopMusic,
    /// Demande un état de musique dynamique (`audio/music.toml`), ex. « combat ».
    MusicState {
        /// Nom de l'état.
        state: String,
        /// Durée en secondes ; `None` = jusqu'à `release`.
        hold_secs: Option<f32>,
        /// `true` : retire la demande au lieu de la poser.
        release: bool,
    },
    /// Change le volume d'un bus (0 à 1).
    Volume {
        /// Bus.
        bus: String,
        /// Volume.
        volume: f32,
    },
}

/// Nombre maximal de demandes audio en attente.
pub const MAX_PENDING_AUDIO: usize = 256;

/// Bus audio acceptés par l'API Luau.
pub const AUDIO_BUSES: [&str; 3] = ["music", "effects", "ui"];

/// File des demandes audio des scripts + volumes demandés (lisibles par `audio.volume`).
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct ScriptAudio {
    requests: Vec<AudioRequest>,
    volumes: BTreeMap<String, f32>,
}

impl Default for ScriptAudio {
    fn default() -> Self {
        Self {
            requests: Vec::new(),
            volumes: AUDIO_BUSES.iter().map(|b| ((*b).to_owned(), 1.0)).collect(),
        }
    }
}

impl ScriptAudio {
    /// Ajoute une demande (le volume est mémorisé tout de suite).
    pub fn push(&mut self, request: AudioRequest) {
        if let AudioRequest::Volume { bus, volume } = &request {
            self.volumes.insert(bus.clone(), volume.clamp(0.0, 1.0));
        }
        // Sans fenêtre (serveur, headless), personne ne vide la file : on garde les plus récentes.
        if self.requests.len() >= MAX_PENDING_AUDIO {
            self.requests.remove(0);
        }
        self.requests.push(request);
    }

    /// Volume actuel d'un bus.
    #[must_use]
    pub fn volume(&self, bus: &str) -> Option<f32> {
        self.volumes.get(bus).copied()
    }

    /// Fixe un volume sans créer de demande (réglages chargés par le jeu).
    pub fn set_known_volume(&mut self, bus: &str, volume: f32) {
        self.volumes.insert(bus.to_owned(), volume.clamp(0.0, 1.0));
    }

    /// Récupère et vide les demandes en attente.
    pub fn drain(&mut self) -> Vec<AudioRequest> {
        std::mem::take(&mut self.requests)
    }

    /// Demandes en attente (tests).
    #[must_use]
    pub fn pending(&self) -> &[AudioRequest] {
        &self.requests
    }
}

/// Traductions du jeu, lisibles par `i18n.t`.
#[derive(Resource, Debug, Clone)]
pub struct ScriptI18n(pub Translator);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_survive_until_tick() {
        let mut a = ScriptActions::new(["jump".to_owned()]);
        a.record("jump", true, 1.0);
        a.record("jump", true, 1.0);
        assert!(a.just_pressed("jump") && a.pressed("jump"));
        a.end_tick();
        assert!(!a.just_pressed("jump") && a.pressed("jump"));
        // Appui puis relâchement entre deux ticks : les deux fronts sont vus.
        a.record("jump", false, 0.0);
        a.record("jump", true, 1.0);
        a.record("jump", false, 0.0);
        assert!(a.just_pressed("jump") && a.just_released("jump") && !a.pressed("jump"));
    }

    #[test]
    fn audio_queue_keeps_volumes() {
        let mut q = ScriptAudio::default();
        q.push(AudioRequest::Volume {
            bus: "music".into(),
            volume: 2.0,
        });
        assert_eq!(q.volume("music"), Some(1.0));
        assert_eq!(q.drain().len(), 1);
        assert!(q.pending().is_empty());
    }
}
