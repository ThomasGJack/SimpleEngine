//! Boucle d'un agent : demander au modèle, exécuter ses outils, recommencer jusqu'à la fin,
//! au budget ou au nombre d'étapes maximal. Tout est enregistré dans la session.

use serde::{Deserialize, Serialize};

use crate::{
    AgentRole, Budget, ChatMessage, ChatRole, CompletionRequest, LlmProvider, PriceTable, Session,
    SessionEvent, TokenUsage, ToolExecutor, ToolOutcome,
};

/// Étapes (tours de modèle) par défaut.
pub const DEFAULT_MAX_STEPS: usize = 32;

/// Réglages d'un agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConfig {
    /// Nom unique (journal IA : client « agent:<nom> »).
    pub name: String,
    /// Spécialité.
    pub role: AgentRole,
    /// Limites de consommation.
    #[serde(default)]
    pub budget: Budget,
    /// Tours de modèle au plus.
    #[serde(default = "default_steps")]
    pub max_steps: usize,
}

fn default_steps() -> usize {
    DEFAULT_MAX_STEPS
}

impl AgentConfig {
    /// Agent `name` de rôle `role`, sans budget.
    #[must_use]
    pub fn new(name: impl Into<String>, role: AgentRole) -> Self {
        Self {
            name: name.into(),
            role,
            budget: Budget::default(),
            max_steps: DEFAULT_MAX_STEPS,
        }
    }

    /// Nom de client dans le journal IA.
    #[must_use]
    pub fn client(&self) -> String {
        format!("agent:{}", self.name)
    }
}

/// Pourquoi l'agent s'est arrêté.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// Le modèle a terminé (plus d'outil demandé).
    Finished,
    /// Budget dépassé.
    Budget(String),
    /// Nombre d'étapes atteint.
    MaxSteps,
    /// Le fournisseur a échoué.
    ProviderError(String),
}

impl std::fmt::Display for StopReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Finished => write!(f, "terminé"),
            Self::Budget(m) => write!(f, "budget dépassé ({m})"),
            Self::MaxSteps => write!(f, "nombre d'étapes maximal atteint"),
            Self::ProviderError(m) => write!(f, "erreur du fournisseur : {m}"),
        }
    }
}

/// Bilan d'un agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentReport {
    /// Agent.
    pub name: String,
    /// Rôle.
    pub role: AgentRole,
    /// Tours de modèle.
    pub steps: usize,
    /// Appels d'outils.
    pub tool_calls: usize,
    /// Appels en erreur (outil refusé ou échoué).
    pub tool_errors: usize,
    /// Tokens consommés.
    pub usage: TokenUsage,
    /// Coût.
    pub cost: f64,
    /// Raison de l'arrêt.
    pub stop: StopReason,
    /// Dernier texte du modèle.
    pub final_text: String,
}

/// Un agent : réglages + fournisseur de modèle + tarifs.
pub struct Agent {
    /// Réglages.
    pub config: AgentConfig,
    provider: Box<dyn LlmProvider>,
    prices: PriceTable,
}

impl Agent {
    /// Agent avec ses réglages et son fournisseur ; tarifs par défaut (local = 0).
    #[must_use]
    pub fn new(config: AgentConfig, provider: Box<dyn LlmProvider>) -> Self {
        Self {
            config,
            provider,
            prices: PriceTable::default(),
        }
    }

    /// Remplace la table des tarifs.
    #[must_use]
    pub fn with_prices(mut self, prices: PriceTable) -> Self {
        self.prices = prices;
        self
    }

    /// Exécute `task` sur `executor` et note tout dans `session`.
    pub fn run(
        &mut self,
        task: &str,
        executor: &mut dyn ToolExecutor,
        session: &mut Session,
    ) -> AgentReport {
        let name = self.config.name.clone();
        let role = self.config.role;
        let client = self.config.client();
        let tools = role.filter_tools(&executor.tools());
        let mut messages = vec![
            ChatMessage::new(ChatRole::System, role.instructions()),
            ChatMessage::new(ChatRole::User, task),
        ];
        session.push(SessionEvent::Task {
            agent: name.clone(),
            role: role.as_str().to_owned(),
            text: task.to_owned(),
        });
        let mut report = AgentReport {
            name: name.clone(),
            role,
            steps: 0,
            tool_calls: 0,
            tool_errors: 0,
            usage: TokenUsage::default(),
            cost: 0.0,
            stop: StopReason::MaxSteps,
            final_text: String::new(),
        };
        while report.steps < self.config.max_steps {
            let request = CompletionRequest {
                messages: messages.clone(),
                tools: tools.clone(),
            };
            let completion = match self.provider.complete(&request) {
                Ok(c) => c,
                Err(e) => {
                    report.stop = StopReason::ProviderError(e.to_string());
                    break;
                }
            };
            report.steps += 1;
            let cost = self.prices.cost(self.provider.model(), completion.usage);
            report.usage += completion.usage;
            report.cost += cost;
            report.final_text.clone_from(&completion.text);
            session.push(SessionEvent::Completion {
                agent: name.clone(),
                text: completion.text.clone(),
                usage: completion.usage,
                cost,
            });
            if let Some(why) = self.config.budget.exceeded(report.usage, report.cost) {
                report.stop = StopReason::Budget(why);
                break;
            }
            if completion.tool_calls.is_empty() {
                report.stop = StopReason::Finished;
                break;
            }
            messages.push(ChatMessage::new(
                ChatRole::Assistant,
                serde_json::to_string(&completion.tool_calls).unwrap_or_default(),
            ));
            for call in completion.tool_calls {
                let outcome = if role.allows(&call.name) {
                    executor.call(&client, &call.name, &call.args)
                } else {
                    ToolOutcome::error(format!(
                        "outil « {} » refusé pour le rôle {} ; outils permis : {}",
                        call.name,
                        role.as_str(),
                        role.allowed_tools().join(", ")
                    ))
                };
                report.tool_calls += 1;
                if !outcome.ok {
                    report.tool_errors += 1;
                }
                messages.push(ChatMessage::new(
                    ChatRole::Tool,
                    format!("{} → {}", call.name, outcome.text),
                ));
                session.push(SessionEvent::ToolCall {
                    agent: name.clone(),
                    tool: call.name,
                    args: call.args,
                    outcome,
                });
            }
        }
        session.push(SessionEvent::Stopped {
            agent: name,
            reason: report.stop.to_string(),
        });
        report
    }
}
