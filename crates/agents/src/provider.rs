//! Fournisseur de modèle (LLM) : interface commune et faux fournisseur scripté.
//!
//! Le moteur n'appelle aucune API payante par lui-même. Un fournisseur réel (modèle local
//! type LM Studio, ou API distante avec l'accord de Thomas) implémente [`LlmProvider`] ;
//! les tests et les démonstrations utilisent [`ScriptedProvider`].

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AgentError, TokenUsage, estimate_tokens};

/// Auteur d'un message de conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    /// Consignes de l'agent.
    System,
    /// Demande (tâche confiée à l'agent).
    User,
    /// Réponse du modèle.
    Assistant,
    /// Résultat d'un outil.
    Tool,
}

/// Message de la conversation envoyée au modèle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Auteur.
    pub role: ChatRole,
    /// Texte.
    pub content: String,
}

impl ChatMessage {
    /// Message de `role` avec `content`.
    #[must_use]
    pub fn new(role: ChatRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}

/// Appel d'outil demandé par le modèle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    /// Nom de l'outil MCP.
    pub name: String,
    /// Arguments JSON.
    #[serde(default)]
    pub args: Value,
}

impl ToolCall {
    /// Appel de `name` avec `args`.
    #[must_use]
    pub fn new(name: impl Into<String>, args: Value) -> Self {
        Self {
            name: name.into(),
            args,
        }
    }
}

/// Outil proposé au modèle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// Nom.
    pub name: String,
    /// Description pour le modèle.
    pub description: String,
    /// Schéma JSON des arguments.
    pub schema: Value,
}

/// Requête envoyée au modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct CompletionRequest {
    /// Conversation complète.
    pub messages: Vec<ChatMessage>,
    /// Outils autorisés pour cet agent.
    pub tools: Vec<ToolSpec>,
}

/// Réponse du modèle : texte, appels d'outils, consommation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Completion {
    /// Texte (raisonnement ou conclusion).
    #[serde(default)]
    pub text: String,
    /// Outils à appeler ; vide = l'agent a terminé.
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
    /// Tokens consommés (estimés si le fournisseur ne les donne pas).
    #[serde(default)]
    pub usage: TokenUsage,
}

/// Un modèle capable de répondre à une conversation avec des outils.
pub trait LlmProvider: Send {
    /// Nom du fournisseur (journal, erreurs).
    fn name(&self) -> &str;
    /// Modèle utilisé (clé de la table des tarifs).
    fn model(&self) -> &str;
    /// Répond à la conversation.
    ///
    /// # Errors
    /// [`AgentError::Provider`] si le modèle est injoignable ou répond mal.
    fn complete(&mut self, request: &CompletionRequest) -> Result<Completion, AgentError>;
}

/// Faux fournisseur : rejoue des réponses écrites à l'avance (tests, démos, mode nuit sans
/// clé API). Quand le script est épuisé, il répond « terminé » sans outil.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScriptedProvider {
    turns: VecDeque<Completion>,
}

impl ScriptedProvider {
    /// Fournisseur qui renverra `turns` dans l'ordre.
    #[must_use]
    pub fn new(turns: impl IntoIterator<Item = Completion>) -> Self {
        Self {
            turns: turns.into_iter().collect(),
        }
    }

    /// Raccourci : un tour par liste d'appels d'outils, puis la fin.
    #[must_use]
    pub fn from_calls(turns: impl IntoIterator<Item = Vec<ToolCall>>) -> Self {
        Self::new(turns.into_iter().map(|tool_calls| Completion {
            text: String::new(),
            tool_calls,
            usage: TokenUsage::default(),
        }))
    }

    /// Tours restants.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.turns.len()
    }
}

impl LlmProvider for ScriptedProvider {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn model(&self) -> &'static str {
        "fake"
    }

    fn complete(&mut self, request: &CompletionRequest) -> Result<Completion, AgentError> {
        let mut turn = self.turns.pop_front().unwrap_or_else(|| Completion {
            text: "terminé".to_owned(),
            ..Completion::default()
        });
        if turn.usage == TokenUsage::default() {
            let prompt: String = request
                .messages
                .iter()
                .map(|m| m.content.as_str())
                .collect();
            let answer = serde_json::to_string(&turn.tool_calls).unwrap_or_default();
            turn.usage = TokenUsage {
                input: estimate_tokens(&prompt),
                output: estimate_tokens(&turn.text) + estimate_tokens(&answer),
            };
        }
        Ok(turn)
    }
}
