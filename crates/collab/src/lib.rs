//! `se_collab` — phase 58 : plusieurs éditeurs (humains et IA) modifient la même scène.
//!
//! Tout passe déjà par [`Command`] : il suffit de faire circuler les commandes.
//!
//! - Un éditeur **héberge** la session ([`CollabSession::host`]), les autres la
//!   **rejoignent** ([`CollabSession::join`]) et reçoivent la scène de l'hôte.
//! - Chaque éditeur applique ses propres commandes tout de suite (aucune latence), puis les
//!   envoie à l'hôte ([`CollabSession::after_local`], qui lit
//!   [`CommandHistory::take_applied`]).
//! - L'hôte les applique dans l'ordre d'arrivée et les relaie à tous : cet ordre fait foi.
//!   Un éditeur rejoue ses propres commandes seulement si une commande d'un autre est passée
//!   entre-temps : tous les mondes finissent identiques.
//! - Chaque éditeur crée ses entités dans sa **plage d'IDs** (pas de collision).
//! - Une commande refusée par l'hôte (entité supprimée par un autre…) renvoie la scène
//!   entière à son auteur.
//! - Présence : nom, humain ou IA, entité sélectionnée.
//!
//! Phase 223 : la même session sert dans un **salon** d'un serveur d'équipe
//! ([`CollabSession::room`]). Le serveur tient l'ordre à la place de l'hôte, et l'éditeur porte
//! les messages.
//!
//! Transport : TCP, une ligne JSON par message, jeton de session obligatoire. Les écritures
//! de fichiers (`WriteFile`) restent locales.

mod session;
mod wire;

pub use session::{
    CollabEvent, CollabSession, DEFAULT_COLLAB_PORT, ID_RANGE, RoomEntity, Unsent, room_scene,
};
pub use wire::{PROTOCOL_VERSION, PeerInfo, PeerKind};

use se_command::Command;

/// Erreurs de la collaboration.
#[derive(Debug, thiserror::Error)]
pub enum CollabError {
    /// Réseau (adresse prise, hôte injoignable…).
    #[error("collaboration : {what} : {message}")]
    Io {
        /// Ce qui était tenté.
        what: String,
        /// Détail système.
        message: String,
    },
    /// L'hôte a refusé l'éditeur (jeton, version).
    #[error("collaboration refusée par l'hôte : {0}")]
    Refused(String),
    /// L'hôte n'a pas répondu à temps.
    #[error("collaboration : l'hôte {0} n'a pas répondu (session lancée ? bon port ?)")]
    Timeout(String),
}

/// Retire ce qui ne doit pas être partagé (écritures de fichiers, chemins locaux) ;
/// `None` si rien ne reste.
#[must_use]
pub fn shareable(command: Command) -> Option<Command> {
    match command {
        Command::WriteFile { .. }
        | Command::MoveFile { .. }
        | Command::MakeFolder { .. }
        | Command::RemoveFolder { .. } => None,
        Command::Batch { label, commands } => {
            let commands: Vec<Command> = commands.into_iter().filter_map(shareable).collect();
            (!commands.is_empty()).then_some(Command::Batch { label, commands })
        }
        other => Some(other),
    }
}
