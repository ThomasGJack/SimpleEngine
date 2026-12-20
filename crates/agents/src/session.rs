//! Sessions IA : tout ce qu'un ou plusieurs agents ont fait, enregistré en JSON, puis
//! rejouable sur un moteur neuf sans rappeler le modèle (donc sans coût).

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AgentError, TokenUsage, ToolExecutor, ToolOutcome};

/// Version du format de session.
pub const SESSION_VERSION: u32 = 1;

/// Un événement de session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionEvent {
    /// Tâche confiée à un agent.
    Task {
        /// Agent.
        agent: String,
        /// Rôle de l'agent.
        role: String,
        /// Texte de la tâche.
        text: String,
    },
    /// Réponse du modèle.
    Completion {
        /// Agent.
        agent: String,
        /// Texte du modèle.
        text: String,
        /// Tokens consommés par ce tour.
        usage: TokenUsage,
        /// Coût de ce tour.
        cost: f64,
    },
    /// Appel d'outil et son résultat.
    ToolCall {
        /// Agent.
        agent: String,
        /// Outil.
        tool: String,
        /// Arguments.
        args: Value,
        /// Résultat obtenu.
        outcome: ToolOutcome,
    },
    /// Fin de l'agent.
    Stopped {
        /// Agent.
        agent: String,
        /// Raison (terminé, budget, étapes…).
        reason: String,
    },
}

/// Fichier de session (`.simpleengine/sessions/<nom>.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Version du format.
    pub version: u32,
    /// Nom de la session.
    pub name: String,
    /// Événements dans l'ordre.
    #[serde(default)]
    pub events: Vec<SessionEvent>,
}

impl Session {
    /// Session vide nommée `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            version: SESSION_VERSION,
            name: name.into(),
            events: Vec::new(),
        }
    }

    /// Ajoute un événement.
    pub fn push(&mut self, event: SessionEvent) {
        self.events.push(event);
    }

    /// Ajoute les événements d'une autre session (agents parallèles fusionnés).
    pub fn extend(&mut self, other: Session) {
        self.events.extend(other.events);
    }

    /// Événements d'un seul agent (pour le rejouer sur son propre moteur).
    #[must_use]
    pub fn for_agent(&self, agent: &str) -> Self {
        let events = self
            .events
            .iter()
            .filter(|e| {
                let (SessionEvent::Task { agent: a, .. }
                | SessionEvent::Completion { agent: a, .. }
                | SessionEvent::ToolCall { agent: a, .. }
                | SessionEvent::Stopped { agent: a, .. }) = e;
                a == agent
            })
            .cloned()
            .collect();
        Self {
            version: SESSION_VERSION,
            name: format!("{}-{agent}", self.name),
            events,
        }
    }

    /// Tokens consommés au total.
    #[must_use]
    pub fn usage(&self) -> TokenUsage {
        let mut total = TokenUsage::default();
        for e in &self.events {
            if let SessionEvent::Completion { usage, .. } = e {
                total += *usage;
            }
        }
        total
    }

    /// Coût total.
    #[must_use]
    pub fn cost(&self) -> f64 {
        self.events
            .iter()
            .map(|e| match e {
                SessionEvent::Completion { cost, .. } => *cost,
                _ => 0.0,
            })
            .sum()
    }

    /// Appels d'outils, dans l'ordre.
    pub fn tool_calls(&self) -> impl Iterator<Item = (&str, &str, &Value, &ToolOutcome)> {
        self.events.iter().filter_map(|e| match e {
            SessionEvent::ToolCall {
                agent,
                tool,
                args,
                outcome,
            } => Some((agent.as_str(), tool.as_str(), args, outcome)),
            _ => None,
        })
    }

    /// Écrit la session en JSON lisible.
    ///
    /// # Errors
    /// [`AgentError::Io`] si l'écriture échoue.
    pub fn save(&self, path: &Path) -> Result<(), AgentError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| AgentError::io(dir, &e))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| AgentError::format(path, e))?;
        std::fs::write(path, text + "\n").map_err(|e| AgentError::io(path, &e))
    }

    /// Lit une session.
    ///
    /// # Errors
    /// [`AgentError`] si le fichier est illisible, invalide ou d'une autre version.
    pub fn load(path: &Path) -> Result<Self, AgentError> {
        let text = std::fs::read_to_string(path).map_err(|e| AgentError::io(path, &e))?;
        let session: Self = serde_json::from_str(&text).map_err(|e| AgentError::format(path, e))?;
        if session.version != SESSION_VERSION {
            return Err(AgentError::format(
                path,
                format!(
                    "version {} non prise en charge (attendue : {SESSION_VERSION})",
                    session.version
                ),
            ));
        }
        Ok(session)
    }
}

/// Écart constaté en rejouant une session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayDifference {
    /// Rang de l'appel (0 = premier).
    pub index: usize,
    /// Outil.
    pub tool: String,
    /// Résultat enregistré.
    pub expected: ToolOutcome,
    /// Résultat obtenu en rejouant.
    pub got: ToolOutcome,
}

/// Bilan d'un rejeu.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplayReport {
    /// Appels rejoués.
    pub calls: usize,
    /// Appels au résultat identique.
    pub identical: usize,
    /// Écarts.
    pub differences: Vec<ReplayDifference>,
}

impl ReplayReport {
    /// `true` si tout s'est reproduit à l'identique.
    #[must_use]
    pub fn is_identical(&self) -> bool {
        self.differences.is_empty()
    }
}

/// Rejoue tous les appels d'outils de `session` sur `executor`, au nom de leurs agents.
pub fn replay(session: &Session, executor: &mut dyn ToolExecutor) -> ReplayReport {
    let mut report = ReplayReport::default();
    for (index, (agent, tool, args, expected)) in session.tool_calls().enumerate() {
        let got = executor.call(agent, tool, args);
        report.calls += 1;
        if &got == expected {
            report.identical += 1;
        } else {
            report.differences.push(ReplayDifference {
                index,
                tool: tool.to_owned(),
                expected: expected.clone(),
                got,
            });
        }
    }
    report
}
