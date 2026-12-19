//! Traduction IA : chaque message lu par un joueur d'une autre langue crée une tâche. L'IA
//! les traite par MCP (`chat_pending_translations` puis `chat_submit_translation`), ou un
//! [`Translator`] automatique les traite sur le serveur.

use std::collections::BTreeMap;

use serde::Serialize;

/// Traducteur automatique (modèle local, API…). L'IA via MCP reste la voie principale.
pub trait Translator {
    /// Traduit `text` de `from` vers `to` ; `None` si impossible.
    fn translate(&mut self, text: &str, from: &str, to: &str) -> Option<String>;
}

/// Traducteur par glossaire mot à mot (hors ligne, tests).
#[derive(Debug, Clone, Default)]
pub struct GlossaryTranslator {
    words: BTreeMap<(String, String), BTreeMap<String, String>>,
}

impl GlossaryTranslator {
    /// Ajoute une entrée `from` → `to`.
    pub fn add(&mut self, from: &str, to: &str, word: &str, translation: &str) {
        self.words
            .entry((from.to_owned(), to.to_owned()))
            .or_default()
            .insert(word.to_lowercase(), translation.to_owned());
    }
}

impl Translator for GlossaryTranslator {
    fn translate(&mut self, text: &str, from: &str, to: &str) -> Option<String> {
        let table = self.words.get(&(from.to_owned(), to.to_owned()))?;
        let out: Vec<String> = text
            .split_whitespace()
            .map(|w| {
                table
                    .get(&w.to_lowercase())
                    .cloned()
                    .unwrap_or_else(|| w.to_owned())
            })
            .collect();
        Some(out.join(" "))
    }
}

/// Une tâche de traduction en attente.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TranslationJob {
    /// Identifiant de la tâche (à rendre à `chat_submit_translation`).
    pub job: u64,
    /// Message à traduire.
    pub message_id: u64,
    /// Langue d'origine.
    pub from_language: String,
    /// Langue voulue.
    pub to_language: String,
    /// Auteur.
    pub from_name: String,
    /// Texte original.
    pub text: String,
    /// Joueurs qui attendent cette traduction.
    pub recipients: Vec<u32>,
    /// Tick de création.
    pub tick: u64,
}
