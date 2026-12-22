//! Guides de l'éditeur : brancher une IA ([`software`], [`check`]), parcours guidés
//! ([`paths`]), aide ([`help`]). Leurs fenêtres sont dans `panels/learn.rs` et
//! `panels/ai_link.rs`.

pub mod check;
pub mod help;
pub mod paths;
pub mod software;

use se_mcp::link::{LinkStatus, allow_client};

use self::check::Problem;
use self::software::{LinkProgram, Software};
use crate::state::EditorState;

/// État de l'accès des IA, pour la barre du haut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiStatus {
    /// Accès coupé dans les réglages.
    Off,
    /// Le serveur n'a pas pu démarrer.
    Error(String),
    /// Prêt, aucune IA ouverte.
    Ready,
    /// Une ou plusieurs IA branchées et ouvertes : leurs noms.
    Connected(Vec<String>),
}

impl AiStatus {
    /// Texte court.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Off => "IA : accès coupé".into(),
            Self::Error(_) => "IA : erreur".into(),
            Self::Ready => "Brancher une IA".into(),
            Self::Connected(names) if names.len() == 1 => format!("{} branché", names[0]),
            Self::Connected(names) => format!("{} IA branchées", names.len()),
        }
    }
}

/// Nom affiché d'un client de `mcp.toml`.
fn client_title(client: &str) -> String {
    Software::ALL
        .iter()
        .find(|s| s.id() == client)
        .map_or_else(|| client.to_owned(), |s| s.title().to_owned())
}

impl EditorState {
    /// État de l'accès des IA.
    #[must_use]
    pub fn ai_status(&self) -> AiStatus {
        match (&self.mcp, &self.mcp_error) {
            (Some(server), _) => {
                let open: Vec<String> = server
                    .links()
                    .all()
                    .into_iter()
                    .filter(|(_, status)| status.connected())
                    .map(|(client, _)| client_title(&client))
                    .collect();
                if open.is_empty() {
                    AiStatus::Ready
                } else {
                    AiStatus::Connected(open)
                }
            }
            (None, Some(e)) => AiStatus::Error(e.clone()),
            (None, None) => AiStatus::Off,
        }
    }

    /// Dernier signe de vie de `software`.
    #[must_use]
    pub fn link_status(&self, software: Software) -> Option<LinkStatus> {
        self.mcp
            .as_ref()
            .and_then(|s| s.links().all().remove(software.id()))
    }

    /// Une IA est branchée, ou en a déjà utilisé un outil.
    #[must_use]
    pub fn ai_connected(&self) -> bool {
        matches!(self.ai_status(), AiStatus::Connected(_)) || self.ai_calls() > 0
    }

    /// Outils appelés par des IA depuis le démarrage du serveur.
    #[must_use]
    pub fn ai_calls(&self) -> u64 {
        self.mcp
            .as_ref()
            .map_or(0, |s| s.links().all().values().map(|l| l.calls).sum())
    }

    /// Pourquoi une IA ne pourrait pas joindre l'éditeur en ce moment.
    #[must_use]
    pub fn ai_blocked(&self) -> Option<Problem> {
        match self.ai_status() {
            AiStatus::Off => Some(Problem::Off),
            AiStatus::Error(e) => Some(Problem::Server(e)),
            _ => None,
        }
    }

    /// Rouvre l'accès des IA (bouton « Autoriser les IA »).
    pub fn allow_ai(&mut self) {
        self.mcp_config.enabled = true;
        self.save_mcp_config();
    }

    /// Inscrit `software` parmi les clients autorisés.
    ///
    /// # Errors
    /// Fichier des clients impossible à lire ou à écrire.
    pub fn allow_software(&mut self, software: Software) -> Result<(), String> {
        let entry = allow_client(&self.link_dir, software.id())?;
        // Même fichier : la fenêtre des réglages ne doit pas l'effacer en enregistrant.
        if self.own_link_config() && !self.mcp_config.clients.iter().any(|c| c.name == entry.name) {
            self.mcp_config.clients.push(entry);
        }
        Ok(())
    }

    /// Retire `software` des clients autorisés : il est refusé tout de suite.
    ///
    /// # Errors
    /// Fichier des clients impossible à lire ou à écrire.
    pub fn forbid_software(&mut self, software: Software) -> Result<(), String> {
        let path = self.link_dir.join(se_mcp::link::CONFIG_FILE);
        let mut config = se_mcp::McpConfig::load_or_create(&path).map_err(|e| e.to_string())?;
        config.clients.retain(|c| c.name != software.id());
        config.save(&path).map_err(|e| e.to_string())?;
        let known = self.mcp_config.clients.len();
        self.mcp_config.clients.retain(|c| c.name != software.id());
        if self.mcp_config.clients.len() != known && self.mcp.is_some() {
            // Le serveur avait démarré avec ce client.
            self.start_mcp();
        }
        Ok(())
    }

    fn own_link_config(&self) -> bool {
        self.mcp_config_path == self.link_dir.join(se_mcp::link::CONFIG_FILE)
    }

    /// Commande à donner aux logiciels d'IA pour joindre cet éditeur.
    ///
    /// # Errors
    /// Programme en cours introuvable.
    pub fn link_program(&self) -> Result<LinkProgram, String> {
        LinkProgram::current(&self.link_dir)
    }
}
