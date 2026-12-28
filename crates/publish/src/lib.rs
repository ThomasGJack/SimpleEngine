//! Phase 214 : publier un jeu en un clic.
//!
//! 1. [`check`] cherche ce qui empêcherait de jouer (fichier absent, jeu qui ne démarre pas,
//!    taille, licences, accessibilité) ;
//! 2. [`PageSheet`] décrit la page du jeu : tout est proposé, puis modifiable
//!    (`publication.toml` à côté du `.seproj`) ;
//! 3. [`export`] écrit un dossier complet, à déposer chez n'importe quel hébergeur ;
//! 4. [`Service`] envoie le jeu à un service de publication (module `server`) et rend son lien.
//!
//! Le jeu part seulement après le « oui » d'une personne : voir `Desk` (feature `server`).
//!
//! Un jeu publié ne peut rien faire à la page qui le montre ni aux autres jeux : il tourne dans
//! un cadre sans origine et sans réseau. Le service ne reçoit que des données (archive, image,
//! fiche) ; il écrit lui-même la page et garde lui-même le programme du moteur.

mod check;
mod client;
#[cfg(feature = "server")]
mod desk;
mod engine;
mod error;
mod page;
#[cfg(feature = "server")]
pub mod server;
mod sheet;

/// Taille lisible : « 46 Ko », « 12,3 Mo ».
#[must_use]
pub fn size_text(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} Ko", bytes.div_ceil(1000))
    } else {
        format!("{:.1} Mo", bytes as f64 / 1e6).replace('.', ",")
    }
}

pub use check::{CheckReport, Issue, MAX_GAME_BYTES, Trial, check};
pub use client::{Published, Service, Upload, VersionInfo};
#[cfg(feature = "server")]
pub use desk::{Desk, LOCAL_SERVICE, Plan, State};
pub use engine::Engine;
pub use error::PublishError;
pub use page::{ExportReport, Package, export, pack, qr_cells, qr_svg};
pub use sheet::{AGES, KeyLine, PageSheet, Place, SHEET_FILE, Visibility};
