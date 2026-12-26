//! Journal des commandes : qui a fait quoi, avec quel résultat (journal IA de l'éditeur).

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::Command;

/// Nombre d'entrées gardées par défaut (les plus anciennes sont oubliées).
pub const DEFAULT_JOURNAL_LIMIT: usize = 10_000;

/// Origine d'une commande.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CommandSource {
    /// Action d'un humain dans l'éditeur.
    Editor,
    /// Outil MCP appelé par un client IA.
    Mcp {
        /// Nom du client (ex. « claude-code »).
        client: String,
        /// Outil appelé (ex. « create_entity »).
        tool: String,
    },
    /// Script Luau.
    Script {
        /// Fichier du script.
        file: String,
    },
    /// Moteur lui-même (chargement, tests).
    Engine,
}

impl CommandSource {
    /// Client MCP par lequel l'éditeur appelle ses propres outils, pour la personne.
    pub const EDITOR_CLIENT: &str = "editeur";

    /// `true` pour une IA branchée par MCP.
    #[must_use]
    pub fn is_ai(&self) -> bool {
        matches!(self, Self::Mcp { client, .. } if client != Self::EDITOR_CLIENT)
    }
}

impl std::fmt::Display for CommandSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Editor => f.write_str("éditeur"),
            Self::Mcp { client, tool } => write!(f, "MCP {client} ({tool})"),
            Self::Script { file } => write!(f, "script {file}"),
            Self::Engine => f.write_str("moteur"),
        }
    }
}

/// Ce qui a été fait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JournalAction {
    /// Exécution normale.
    Execute,
    /// Annulation.
    Undo,
    /// Rétablissement.
    Redo,
}

/// Une ligne du journal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JournalEntry {
    /// Numéro croissant, unique pour la session.
    pub seq: u64,
    /// Qui a demandé.
    pub source: CommandSource,
    /// Exécution, annulation ou rétablissement.
    pub action: JournalAction,
    /// La commande (pour une annulation : la commande annulée).
    pub command: Command,
    /// Résumé du succès ou message d'erreur.
    pub result: Result<String, String>,
}

/// Journal borné des commandes.
#[derive(Debug, Clone)]
pub struct Journal {
    entries: VecDeque<JournalEntry>,
    limit: usize,
    next_seq: u64,
}

impl Default for Journal {
    fn default() -> Self {
        Self::with_limit(DEFAULT_JOURNAL_LIMIT)
    }
}

impl Journal {
    /// Journal qui garde au plus `limit` entrées.
    #[must_use]
    pub fn with_limit(limit: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            limit: limit.max(1),
            next_seq: 1,
        }
    }

    pub(crate) fn push(
        &mut self,
        source: CommandSource,
        action: JournalAction,
        command: Command,
        result: Result<String, String>,
    ) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        if self.entries.len() == self.limit {
            self.entries.pop_front();
        }
        self.entries.push_back(JournalEntry {
            seq,
            source,
            action,
            command,
            result,
        });
        seq
    }

    /// Entrées, de la plus ancienne à la plus récente.
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &JournalEntry> {
        self.entries.iter()
    }

    /// Entrées de numéro strictement supérieur à `seq` (lecture incrémentale).
    pub fn since(&self, seq: u64) -> impl Iterator<Item = &JournalEntry> {
        self.entries.iter().filter(move |e| e.seq > seq)
    }

    /// Nombre d'entrées gardées.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` si le journal est vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
