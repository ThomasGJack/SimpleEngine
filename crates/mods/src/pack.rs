//! Phase 89 : modpacks `.semodpack` (liste de mods épinglés par empreinte) et codes courts.
//!
//! Un modpack est un petit fichier TOML lisible ; son code court (8 caractères, alphabet
//! Crockford sans `I`, `L`, `O`, `U`) se partage à l'oral ou dans un chat et se résout dans
//! un dépôt ([`crate::ModRegistry::pack`]).

use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::ModError;

/// Extension d'un modpack.
pub const MODPACK_EXTENSION: &str = "semodpack";
/// Version du format `.semodpack`.
pub const MODPACK_VERSION: u32 = 1;
/// Longueur d'un code court.
pub const SHORT_CODE_LEN: usize = 8;
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Un mod d'un modpack, épinglé par version et empreinte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackEntry {
    /// Identifiant `auteur.nom`.
    pub id: String,
    /// Version exacte.
    pub version: String,
    /// Empreinte des fichiers (`sha256:<hex>`).
    pub files_hash: String,
}

/// Modpack `.semodpack`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModPack {
    /// Version du format.
    pub version: u32,
    /// Nom affiché.
    pub name: String,
    /// Description.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Jeu visé (`[compat] game`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub game: String,
    /// Mods, dans l'ordre où ils ont été ajoutés (l'ordre de chargement reste celui des
    /// dépendances).
    #[serde(default)]
    pub mods: Vec<PackEntry>,
}

impl ModPack {
    /// Modpack vide.
    #[must_use]
    pub fn new(name: &str, game: &str) -> Self {
        Self {
            version: MODPACK_VERSION,
            name: name.to_owned(),
            description: String::new(),
            game: game.to_owned(),
            mods: Vec::new(),
        }
    }

    /// Lit un modpack TOML.
    ///
    /// # Errors
    /// TOML invalide, version inconnue.
    pub fn from_toml(text: &str, origin: &str) -> Result<Self, ModError> {
        let pack: Self = toml::from_str(text).map_err(|e| ModError::Io {
            path: origin.to_owned(),
            reason: e.to_string(),
        })?;
        if pack.version != MODPACK_VERSION {
            return Err(ModError::Io {
                path: origin.to_owned(),
                reason: format!(
                    "version {} de .semodpack inconnue (version gérée : {MODPACK_VERSION})",
                    pack.version
                ),
            });
        }
        Ok(pack)
    }

    /// Lit un fichier `.semodpack`.
    ///
    /// # Errors
    /// Fichier illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, ModError> {
        let text = std::fs::read_to_string(path).map_err(|e| ModError::io(path, &e))?;
        Self::from_toml(&text, &path.display().to_string())
    }

    /// Texte TOML.
    #[must_use]
    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Écrit le modpack.
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn save(&self, path: &Path) -> Result<(), ModError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ModError::io(parent, &e))?;
        }
        std::fs::write(path, self.to_toml()).map_err(|e| ModError::io(path, &e))
    }

    /// Code court stable : il ne dépend que du contenu (nom et mods épinglés).
    #[must_use]
    pub fn short_code(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.name.as_bytes());
        for m in &self.mods {
            h.update(b"\n");
            h.update(m.id.as_bytes());
            h.update(b"@");
            h.update(m.version.as_bytes());
            h.update(b"#");
            h.update(m.files_hash.as_bytes());
        }
        let digest = h.finalize();
        // 8 caractères × 5 bits = 40 bits, pris dans les 5 premiers octets.
        let mut bits: u64 = 0;
        for b in digest.iter().take(5) {
            bits = (bits << 8) | u64::from(*b);
        }
        (0..SHORT_CODE_LEN)
            .rev()
            .map(|i| char::from(CROCKFORD[((bits >> (i * 5)) & 31) as usize]))
            .collect()
    }
}

/// Normalise un code tapé par un joueur (`ab12-cd34`, `o` lu comme `0`, `i`/`l` comme `1`).
#[must_use]
pub fn normalize_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_stable_and_readable() {
        let mut pack = ModPack::new("Ville RP", "demo");
        pack.mods.push(PackEntry {
            id: "thomas.voitures".into(),
            version: "1.0.0".into(),
            files_hash: "sha256:00".into(),
        });
        let code = pack.short_code();
        assert_eq!(code.len(), SHORT_CODE_LEN);
        assert_eq!(code, pack.short_code());
        let back = ModPack::from_toml(&pack.to_toml(), "test").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(back.short_code(), code);
        let typed = format!("{}-{}", &code[..4], &code[4..]).to_lowercase();
        assert_eq!(normalize_code(&typed), code);
    }
}
