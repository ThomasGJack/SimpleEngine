//! zstd **en Rust** pour tout le moteur (phase 148).
//!
//! Ce crate reprend le nom et l'API du paquet `zstd` de crates.io, qui compile la
//! bibliothèque C, et le remplace partout par `[patch.crates-io]` : nos crates, mais aussi
//! `zip` (archives `.sepak`) et toute dépendance future. Le codec est `structured-zstd`,
//! compatible dans les deux sens avec la bibliothèque C : les fichiers et les paquets déjà
//! écrits restent lisibles.
//!
//! Seule la partie de l'API dont le moteur se sert est fournie :
//! - [`bulk`] : trames en mémoire, avec ou sans dictionnaire (réseau, textures) ;
//! - [`stream`] : lecture et écriture en flux (archives zip) ;
//! - `dict` : entraînement d'un dictionnaire (feature `zdict_builder`).
//!
//! Le reste du moteur ne doit pas appeler `structured-zstd` directement : changer de codec ne
//! touche alors que ce crate.

pub mod bulk;
#[cfg(feature = "zdict_builder")]
pub mod dict;
pub mod stream;

pub use stream::read::Decoder;
pub use stream::write::Encoder;

/// Niveau utilisé quand l'appelant n'en choisit pas.
pub const DEFAULT_COMPRESSION_LEVEL: i32 = 3;

/// Niveaux acceptés : négatifs = plus rapides, 22 = le plus petit résultat.
#[must_use]
pub fn compression_level_range() -> std::ops::RangeInclusive<i32> {
    -131_072..=22
}

fn level(level: i32) -> structured_zstd::encoding::CompressionLevel {
    let range = compression_level_range();
    structured_zstd::encoding::CompressionLevel::from_level(
        level.clamp(*range.start(), *range.end()),
    )
}

/// Erreur du codec en erreur d'entrée/sortie, comme le paquet d'origine.
fn invalid(error: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string())
}
