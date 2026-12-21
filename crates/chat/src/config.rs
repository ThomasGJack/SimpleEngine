//! Réglages du chat (`chat.toml`) et filtre de mots (`chat_filter.json`), versionnés.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::ChatError;

/// Version de `chat.toml`.
pub const CHAT_CONFIG_VERSION: u32 = 1;
/// Version de `chat_filter.json`.
pub const CHAT_FILTER_VERSION: u32 = 1;

/// Réglages du chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatConfig {
    /// Version ([`CHAT_CONFIG_VERSION`]).
    pub version: u32,
    /// Portée du chat de proximité, `/me` et `/do` (m).
    pub proximity_radius: f32,
    /// Durée d'affichage d'une bulle (s).
    pub bubble_seconds: f32,
    /// Longueur maximale d'un message (caractères).
    pub max_length: usize,
    /// Messages autorisés d'affilée.
    pub rate_burst: u32,
    /// Messages par seconde ensuite.
    pub rate_per_second: f32,
    /// Messages gardés dans l'historique (outil MCP `chat_history`).
    pub history_limit: usize,
    /// Langue par défaut des joueurs (code ISO, ex. `fr`).
    pub default_language: String,
}

impl Default for ChatConfig {
    fn default() -> Self {
        Self {
            version: CHAT_CONFIG_VERSION,
            proximity_radius: 20.0,
            bubble_seconds: 6.0,
            max_length: 256,
            rate_burst: 5,
            rate_per_second: 1.0,
            history_limit: 500,
            default_language: "fr".to_owned(),
        }
    }
}

impl ChatConfig {
    /// Lit un texte TOML.
    ///
    /// # Errors
    /// TOML invalide ou version inconnue.
    pub fn from_toml(text: &str) -> Result<Self, ChatError> {
        let config: Self =
            toml::from_str(text).map_err(|e| ChatError::File(format!("chat.toml : {e}")))?;
        if config.version != CHAT_CONFIG_VERSION {
            return Err(ChatError::File(format!(
                "chat.toml : version {} non gérée (attendue : {CHAT_CONFIG_VERSION})",
                config.version
            )));
        }
        Ok(config)
    }
}

/// Filtre de mots : chaque mot interdit (mot entier, sans tenir compte de la casse) est
/// remplacé par des `*`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatFilter {
    /// Version ([`CHAT_FILTER_VERSION`]).
    pub version: u32,
    /// Mots interdits.
    pub words: Vec<String>,
}

impl ChatFilter {
    /// Filtre avec ces mots.
    #[must_use]
    pub fn new(words: impl IntoIterator<Item = String>) -> Self {
        let mut words: Vec<String> = words
            .into_iter()
            .map(|w| w.trim().to_lowercase())
            .filter(|w| !w.is_empty())
            .collect();
        words.sort();
        words.dedup();
        Self {
            version: CHAT_FILTER_VERSION,
            words,
        }
    }

    /// Lit un `chat_filter.json`.
    ///
    /// # Errors
    /// Fichier absent, JSON invalide, version inconnue.
    pub fn load(path: &Path) -> Result<Self, ChatError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| ChatError::File(format!("« {} » : {e}", path.display())))?;
        Self::from_json(&text)
    }

    /// Lit un texte JSON.
    ///
    /// # Errors
    /// JSON invalide, version inconnue.
    pub fn from_json(text: &str) -> Result<Self, ChatError> {
        let filter: Self = serde_json::from_str(text)
            .map_err(|e| ChatError::File(format!("chat_filter.json : {e}")))?;
        if filter.version != CHAT_FILTER_VERSION {
            return Err(ChatError::File(format!(
                "chat_filter.json : version {} non gérée (attendue : {CHAT_FILTER_VERSION})",
                filter.version
            )));
        }
        Ok(Self::new(filter.words))
    }

    /// JSON lisible (à écrire dans `chat_filter.json`).
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Remplace les mots interdits. Renvoie le texte et `true` si quelque chose a changé.
    #[must_use]
    pub fn apply(&self, text: &str) -> (String, bool) {
        if self.words.is_empty() {
            return (text.to_owned(), false);
        }
        let mut out = String::with_capacity(text.len());
        let mut changed = false;
        let mut word = String::new();
        let flush = |word: &mut String, out: &mut String, changed: &mut bool| {
            if word.is_empty() {
                return;
            }
            if self.words.binary_search(&word.to_lowercase()).is_ok() {
                out.extend(std::iter::repeat_n('*', word.chars().count()));
                *changed = true;
            } else {
                out.push_str(word);
            }
            word.clear();
        };
        for c in text.chars() {
            if c.is_alphanumeric() {
                word.push(c);
            } else {
                flush(&mut word, &mut out, &mut changed);
                out.push(c);
            }
        }
        flush(&mut word, &mut out, &mut changed);
        (out, changed)
    }
}
