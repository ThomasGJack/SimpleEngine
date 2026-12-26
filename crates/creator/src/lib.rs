//! Phase 164 : outils pour les créateurs.
//!
//! Côté jeu :
//! - [`Consent`] : rien n'est noté ni envoyé sans l'accord du joueur, plantages et statistiques
//!   séparément ; un refus n'ouvre aucune connexion ;
//! - [`CreatorLink`] : partie en cours (niveaux, durée, images par seconde), file d'envoi sur le
//!   disque, envoi en arrière-plan ;
//! - [`SaveStore`] : parties enregistrées sur le PC, synchronisées avec un compte de sauvegarde
//!   sans adresse e-mail, lié à un autre PC par un code court.
//!
//! Côté créateur : [`server`] (feature `server`, chez soi ou à côté du portail de mods) range
//! ces données dans des fichiers lisibles, [`group`] réunit les plantages identiques en une
//! fiche et [`dashboard`] calcule le tableau de bord. [`CreatorApi`] les relit.
//!
//! Phase 226 : le même serveur reçoit les rapports de l'éditeur du moteur
//! ([`CreatorLink::open_engine`]), nettoyés par [`strict`].

pub mod anonymize;
mod api;
mod consent;
pub mod dashboard;
mod engine;
mod error;
#[cfg(feature = "server")]
mod github;
pub mod group;
mod link;
mod saves;
#[cfg(feature = "server")]
pub mod server;
mod session;
mod strict;
#[cfg(feature = "server")]
pub mod studio;

pub use api::{CreatorApi, check_url};
pub use consent::{CONSENT_FILE, Consent};
pub use engine::{
    ENGINE_ERASE_DAYS, ENGINE_GAME, ENGINE_KEEP_DAYS, ENGINE_REPORTS_URL, Preview, engine_config,
};
pub use error::CreatorError;
pub use link::{CreatorConfig, CreatorLink, Sent};
pub use saves::{
    Conflict, Keep, SAVE_EXTENSION, SAVE_VERSION, SaveFile, SaveMeta, SaveStore, SlotSync,
    check_slot,
};
pub use session::{Fps, LevelVisit, Machine, PlaySession, SESSION_VERSION};
pub use strict::{strict, strict_names};

/// Secondes depuis 1970.
#[must_use]
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Identifiant ou jeton tiré au hasard : `bytes` octets en hexadécimal.
///
/// # Errors
/// Générateur du système indisponible.
pub fn random_id(bytes: usize) -> Result<String, CreatorError> {
    let mut raw = vec![0u8; bytes];
    getrandom::getrandom(&mut raw).map_err(|e| CreatorError::Random(e.to_string()))?;
    Ok(hex(&raw))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// SHA-256 en hexadécimal.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex(&sha2::Sha256::digest(bytes))
}

/// Vrai pour un identifiant en hexadécimal de `len` caractères.
#[must_use]
pub fn is_hex(id: &str, len: usize) -> bool {
    id.len() == len && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Vérifie un nom de jeu : lettres, chiffres, « - », « _ », 1 à 64 caractères.
///
/// # Errors
/// [`CreatorError::Name`].
pub fn check_game(name: &str) -> Result<(), CreatorError> {
    check_name("jeu", name, 64)
}

pub(crate) fn check_name(what: &'static str, name: &str, max: usize) -> Result<(), CreatorError> {
    let ok = (1..=max).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(CreatorError::Name {
            what,
            name: name.chars().take(80).collect(),
            max,
        })
    }
}
