//! Journal IA : chaque appel d'outil (client, outil, paramètres, résultat).

use std::collections::VecDeque;

use serde::Serialize;
use serde_json::Value;

/// Une ligne du journal IA.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct McpLogEntry {
    /// Numéro croissant.
    pub seq: u64,
    /// Client.
    pub client: String,
    /// Outil.
    pub tool: String,
    /// Paramètres (les sources de scripts sont abrégées).
    pub params: Value,
    /// Résumé du résultat ou message d'erreur.
    pub result: Result<String, String>,
}

/// Journal borné des appels MCP.
#[derive(Debug, Clone)]
pub struct McpLog {
    entries: VecDeque<McpLogEntry>,
    next_seq: u64,
}

impl Default for McpLog {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            next_seq: 1,
        }
    }
}

const LIMIT: usize = 5_000;

impl McpLog {
    /// Ajoute une ligne.
    pub fn push(
        &mut self,
        client: &str,
        tool: &str,
        params: Value,
        result: Result<String, String>,
    ) {
        if self.entries.len() == LIMIT {
            self.entries.pop_front();
        }
        self.entries.push_back(McpLogEntry {
            seq: self.next_seq,
            client: client.to_owned(),
            tool: tool.to_owned(),
            params,
            result,
        });
        self.next_seq += 1;
    }

    /// Lignes, de la plus ancienne à la plus récente.
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &McpLogEntry> {
        self.entries.iter()
    }

    /// Lignes de numéro strictement supérieur à `seq`.
    pub fn since(&self, seq: u64) -> impl Iterator<Item = &McpLogEntry> {
        self.entries.iter().filter(move |e| e.seq > seq)
    }

    /// Nombre de lignes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` si vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
