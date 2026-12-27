//! `se_team` — phase 221 : serveur d'équipe, panneau web et comptes.
//!
//! Le propriétaire installe le serveur sur une machine Linux ; il y crée des projets et les
//! comptes de son équipe. Chacun s'y connecte ensuite depuis le panneau web ou l'éditeur.
//!
//! - [`roles`] : ce qu'un compte peut faire, projet par projet.
//! - [`client`] : accès au serveur depuis l'éditeur, certificat vérifié par empreinte.
//! - [`share`] : fichiers partagés d'un projet, règles communes au serveur et à l'éditeur.
//! - [`sync`] : copie d'un projet sur ce PC et ses échanges avec le serveur.
//! - [`room`] : connexion en direct d'un éditeur.
//! - [`work`] : réservations, et ce qu'une modification touche.
//! - `live` (feature `server`) : scènes modifiées à plusieurs et « Qui fait quoi ».
//! - `showcase` (feature `server`) : images, démos publiques et bugs signalés.
//! - `trial` (feature `server`) : serveurs de test, lancés à part et sous limites.
//! - [`Team`] (feature `server`) : comptes, projets, rôles, journal. **Toutes les permissions
//!   sont vérifiées ici**, jamais dans le panneau ni dans l'éditeur.
//! - [`TeamServer`] (feature `server`) : HTTPS, routes `/v1/…` et panneau web.
//!
//! Tout est rangé dans des fichiers lisibles : `equipe.json` (comptes, rôles, projets),
//! `sessions.json`, `journal.jsonl`, `projets/<id>/` (historique, vitrine), `objets/` (contenu des
//! fichiers) et `sauvegardes/`. Aucun mot de passe,
//! jeton ou code n'y est écrit en clair.

pub mod client;
pub mod roles;
pub mod room;
pub mod share;
pub mod sync;
pub mod work;

#[cfg(feature = "server")]
mod acme;
#[cfg(feature = "server")]
mod backup;
#[cfg(feature = "server")]
mod config;
#[cfg(feature = "server")]
mod guard;
#[cfg(feature = "server")]
mod live;
#[cfg(feature = "server")]
mod repo;
#[cfg(feature = "server")]
mod secret;
#[cfg(feature = "server")]
mod server;
#[cfg(feature = "server")]
mod showcase;
#[cfg(feature = "server")]
mod store;
#[cfg(feature = "server")]
mod team;
#[cfg(feature = "server")]
mod tls;
#[cfg(feature = "server")]
mod totp;
#[cfg(feature = "server")]
mod trial;
#[cfg(feature = "server")]
mod trial_run;

#[cfg(feature = "server")]
pub use backup::{BackupInfo, KEEP_DAYS};
#[cfg(feature = "server")]
pub use config::{CONFIG_FILE, TeamConfig, TlsMode};
#[cfg(feature = "server")]
pub use live::Enter;
#[cfg(feature = "server")]
pub use repo::{Piece, Version};
#[cfg(feature = "server")]
pub use server::TeamServer;
#[cfg(feature = "server")]
pub use showcase::{BugChange, DemoChange, NewBug, NewMedia, View};
#[cfg(feature = "server")]
pub use store::{Account, AiAccess, JournalEntry, Member, Project, TeamData};
#[cfg(feature = "server")]
pub use team::{
    Caller, INVITATION_SECONDS, NewProject, SETUP_SECONDS, SettingsChange, SignIn, Team,
    UPDATE_REQUEST,
};
#[cfg(feature = "server")]
pub use tls::fingerprint;
#[cfg(feature = "server")]
pub use totp::code_at as totp_code_at;
#[cfg(feature = "server")]
pub use trial::{TestLimits, serve_trial};

/// Port par défaut : celui du HTTPS, ouvert presque partout.
pub const DEFAULT_PORT: u16 = 443;

/// Nom interne du serveur dans son propre certificat. Un éditeur qui connaît l'empreinte du
/// serveur se connecte sous ce nom, quelle que soit l'adresse, et reçoit toujours ce
/// certificat-là.
pub const INTERNAL_NAME: &str = "equipe.simpleengine.internal";

/// En-tête qui signale une demande faite par une IA pour le compte connecté.
pub const ACTOR_HEADER: &str = "x-se-acteur";

/// Version de l'interface `/v1`.
pub const API_VERSION: u32 = 1;

/// Erreurs du serveur d'équipe et de son client.
#[derive(Debug, thiserror::Error)]
pub enum TeamError {
    /// Demande mal formée ou valeur refusée.
    #[error("{0}")]
    Invalid(String),
    /// Pas connecté, ou identifiants faux.
    #[error("{0}")]
    SignedOut(String),
    /// Connecté, mais sans le droit de le faire.
    #[error("{0}")]
    Forbidden(String),
    /// Compte, projet, rôle ou sauvegarde inconnu.
    #[error("{0}")]
    NotFound(String),
    /// Quelqu'un d'autre est passé avant : relire, puis recommencer.
    #[error("{0}")]
    Conflict(String),
    /// Trop d'essais : attendre.
    #[error("trop d'essais ratés : réessayer dans {seconds} s")]
    TooMany {
        /// Attente restante.
        seconds: u64,
    },
    /// Fichier illisible ou impossible à écrire.
    #[error("{path} : {message}")]
    File {
        /// Fichier concerné.
        path: String,
        /// Détail.
        message: String,
    },
    /// Réseau ou chiffrement.
    #[error("{0}")]
    Network(String),
    /// Le certificat du serveur n'est pas celui attendu.
    #[error(
        "ce serveur n'est pas celui de l'invitation : empreinte {found}, attendue {expected} ; \
         ne pas saisir de mot de passe et prévenir l'administrateur"
    )]
    WrongServer {
        /// Empreinte reçue.
        found: String,
        /// Empreinte de l'invitation.
        expected: String,
    },
}

impl TeamError {
    pub(crate) fn file(path: &std::path::Path, e: impl std::fmt::Display) -> Self {
        Self::File {
            path: path.display().to_string(),
            message: e.to_string(),
        }
    }
}

/// SHA-256 en hexadécimal.
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex(&Sha256::digest(data))
}

pub(crate) fn hex(data: &[u8]) -> String {
    use std::fmt::Write;
    data.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}
