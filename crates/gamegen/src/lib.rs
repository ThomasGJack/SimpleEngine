//! `se_gamegen` — phase 47 : un jeu en une conversation.
//!
//! - [`GameSpec::from_description`] lit une description libre (modèle de projet, décor,
//!   métiers, joueurs).
//! - Modèles de projets [`GameTemplate`] : MMO, survie, RP, life, ferme.
//! - [`generate_level`], [`create_npc`], [`create_quest`], [`balance_game`] : les briques,
//!   aussi exposées en outils MCP (`se_mcp`).
//! - [`create_game`] assemble tout et écrit un projet jouable en multijoueur : `.seproj`,
//!   scène, `.seserver`, ressource serveur Luau générée depuis `data/*.json`.

mod economy;
mod error;
mod level;
mod npc;
mod project;
mod quest;
mod spec;

pub use economy::{BalanceReport, ECONOMY_VERSION, Economy, balance_game};
pub use error::GameGenError;
pub use level::{Level, Zone, generate_level};
pub use npc::{NPC_VERSION, Npc, create_npc};
pub use project::{
    GameProject, PLAYER_SPRITE, TICK_RATE, WrittenProject, core_script, create_game, load_project,
    write_core_script, write_project,
};
pub use quest::{QUEST_VERSION, Quest, QuestStep, create_quest, validate_quest};
pub use spec::{GameSpec, GameTemplate, ROLES, Setting, base_wage, safe_slug, zone_of};
