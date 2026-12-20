//! `se_admin` — administration d'un serveur SimpleEngine (phase 39).
//!
//! Tout est indépendant du réseau et du moteur : le serveur de jeu (`crates/server`) branche
//! ces briques sur `GameServer` et expose les mêmes actions à trois portes d'entrée qui
//! partagent le même code : outils MCP (l'IA administre en langage naturel), console web
//! d'admin ([`web`]) et panneau en jeu (commandes texte [`command`]).
//!
//! - [`config`] : fichier `admin.toml` (rôles, administrateurs, console web, alertes).
//! - [`roles`] : rôles et permissions d'administration.
//! - [`sanctions`] : bans, mutes (durée, raison, auteur), fichier `sanctions.json`.
//! - [`history`] : historique des états d'un joueur pour le rollback.
//! - [`alerts`] : alertes Discord (webhook), envoyées sur un fil à part.
//! - [`prometheus`] : métriques au format texte Prometheus (Grafana).
//! - [`web`] : console web d'admin (HTTP 127.0.0.1, jeton).
//! - [`command`] : commandes texte du panneau en jeu (`/kick nom raison`…).
//! - [`tools`] : définitions des outils MCP d'administration.
//! - [`guard`] : anti-triche (phase 41) : vitesse, téléportation, gains anormaux…
//! - [`moderation`] : chat (limite, filtre, file d'examen pour l'IA), signalements.

pub mod alerts;
pub mod command;
pub mod config;
mod error;
pub mod guard;
pub mod history;
pub mod moderation;
pub mod prometheus;
pub mod roles;
pub mod sanctions;
pub mod tools;
pub mod web;

pub use alerts::{Alert, AlertLevel, AlertSink};
pub use command::{AdminCommand, parse_duration};
pub use config::{ADMIN_CONFIG_VERSION, AdminConfig, AdminUser, hash_token};
pub use error::AdminError;
pub use guard::{CheatGuard, CheatKind, Detection, GuardSettings, Verdict};
pub use history::{PlayerHistory, Snapshot};
pub use moderation::{ChatModerator, ChatRecord, ChatVerdict, ModerationSettings, Report};
pub use prometheus::{Metric, MetricKind, render_metrics};
pub use roles::{AdminPermission, Role};
pub use sanctions::{SANCTIONS_VERSION, Sanction, SanctionKind, Sanctions};
pub use tools::{admin_tool_defs, is_admin_tool, permission_of};
pub use web::{AdminWeb, WebRequest};

/// Heure actuelle (secondes Unix).
#[must_use]
pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
