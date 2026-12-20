//! `se_agents` — phase 45 : agents IA spécialisés et autonomie.
//!
//! - [`AgentRole`] : level design, script, art, QA, économie, traduction ; chaque rôle a ses
//!   consignes et ne voit que les outils MCP de son métier.
//! - [`LlmProvider`] : interface d'un modèle ; [`ScriptedProvider`] est le faux fournisseur
//!   des tests (aucune clé API payante n'est utilisée par le moteur).
//! - [`Agent`] : boucle modèle → outils → modèle, avec [`Budget`] et coût ([`PriceTable`]).
//! - [`Session`] : tout est enregistré en JSON et [`replay`] le rejoue sans le modèle.
//! - [`SceneBranches`] : une branche de scène par agent, comparaison et fusion à trois voies.
//! - [`run_night`] : mode nuit, plusieurs agents en parallèle, chacun sur sa branche ; seules
//!   les branches dont les vérifications passent sont fusionnées ; rapport du matin.
//! - [`FleetGateway`] : passerelle MCP vers une flotte de serveurs, jetons OAuth 2
//!   (`client_credentials`) à durée limitée, toujours sur `127.0.0.1`.

mod agent;
mod branch;
mod cost;
mod error;
mod executor;
mod fleet;
mod night;
mod provider;
mod role;
mod session;

pub use agent::{Agent, AgentConfig, AgentReport, DEFAULT_MAX_STEPS, StopReason};
pub use branch::{
    MAIN_BRANCH, MergeReport, SceneBranches, SceneDiff, diff_scenes, entity_key, merge_scenes,
};
pub use cost::{Budget, ModelPrice, PRICE_TABLE_VERSION, PriceTable, TokenUsage, estimate_tokens};
pub use error::AgentError;
pub use executor::{
    EngineExecutor, ToolExecutor, ToolOutcome, engine_tool_specs, outcome_from_reply,
};
pub use fleet::{
    FLEET_CONFIG_VERSION, FleetConfig, FleetGateway, FleetServer, McpHttpClient, OAuthClient,
    OAuthIssuer, OAuthToken, hash_secret,
};
pub use night::{
    NIGHT_PLAN_VERSION, NightAgentPlan, NightAgentResult, NightOutcome, NightPlan, NightReport,
    NightTask, run_night,
};
pub use provider::{
    ChatMessage, ChatRole, Completion, CompletionRequest, LlmProvider, ScriptedProvider, ToolCall,
    ToolSpec,
};
pub use role::AgentRole;
pub use session::{ReplayDifference, ReplayReport, SESSION_VERSION, Session, SessionEvent, replay};
