//! Liste blanche du serveur : seuls les comptes listés entrent (fichier TOML versionné).
//!
//! ```toml
//! version = 1
//! enabled = true
//! accounts = ["steam:76561198000000000", "discord:80351110224678912", "dev:alice"]
//! ```

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::account::AccountId;
use crate::LobbyError;

/// Version du format de liste blanche.
pub const WHITELIST_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WhitelistFile {
    version: u32,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    accounts: BTreeSet<AccountId>,
}

fn yes() -> bool {
    true
}

/// Liste blanche (désactivée par défaut : tout le monde entre).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Whitelist {
    /// Active ou non.
    pub enabled: bool,
    accounts: BTreeSet<AccountId>,
    path: Option<PathBuf>,
}

/// Résultat d'un contrôle d'entrée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WhitelistCheck {
    /// Entrée permise.
    Allowed,
    /// Liste blanche active et aucun compte présenté.
    AccountRequired,
    /// Compte absent de la liste.
    NotListed(AccountId),
}

impl Whitelist {
    /// Liste active avec ces comptes, sans fichier.
    #[must_use]
    pub fn with_accounts(accounts: impl IntoIterator<Item = AccountId>) -> Self {
        Self {
            enabled: true,
            accounts: accounts.into_iter().collect(),
            path: None,
        }
    }

    /// Lit le fichier ; s'il n'existe pas, liste active et vide liée à ce chemin (créée au
    /// premier ajout).
    ///
    /// # Errors
    /// [`LobbyError::File`] (TOML invalide, version inconnue, compte mal formé).
    pub fn load(path: impl AsRef<Path>) -> Result<Self, LobbyError> {
        let path = path.as_ref();
        if !path.exists() {
            return Ok(Self {
                enabled: true,
                accounts: BTreeSet::new(),
                path: Some(path.to_owned()),
            });
        }
        let text = std::fs::read_to_string(path).map_err(|e| LobbyError::file(path, e))?;
        let file: WhitelistFile = toml::from_str(&text).map_err(|e| LobbyError::file(path, e))?;
        if file.version != WHITELIST_VERSION {
            return Err(LobbyError::file(
                path,
                format!(
                    "version {} inconnue (version gérée : {WHITELIST_VERSION})",
                    file.version
                ),
            ));
        }
        Ok(Self {
            enabled: file.enabled,
            accounts: file.accounts,
            path: Some(path.to_owned()),
        })
    }

    /// Écrit le fichier lié (rien si la liste n'a pas de fichier).
    ///
    /// # Errors
    /// [`LobbyError::File`] si l'écriture échoue.
    pub fn save(&self) -> Result<(), LobbyError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let file = WhitelistFile {
            version: WHITELIST_VERSION,
            enabled: self.enabled,
            accounts: self.accounts.clone(),
        };
        let text = toml::to_string(&file).map_err(|e| LobbyError::file(path, e))?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| LobbyError::file(path, e))?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text).map_err(|e| LobbyError::file(path, e))?;
        std::fs::rename(&tmp, path).map_err(|e| LobbyError::file(path, e))
    }

    /// Fichier lié.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Comptes listés, triés.
    pub fn accounts(&self) -> impl Iterator<Item = &AccountId> {
        self.accounts.iter()
    }

    /// Nombre de comptes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.accounts.len()
    }

    /// Aucun compte.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }

    /// Ajoute un compte (et active la liste). Renvoie `false` s'il y était déjà.
    pub fn add(&mut self, account: AccountId) -> bool {
        self.enabled = true;
        self.accounts.insert(account)
    }

    /// Retire un compte. Renvoie `false` s'il n'y était pas.
    pub fn remove(&mut self, account: &AccountId) -> bool {
        self.accounts.remove(account)
    }

    /// Vrai si le compte est listé.
    #[must_use]
    pub fn contains(&self, account: &AccountId) -> bool {
        self.accounts.contains(account)
    }

    /// Contrôle d'entrée.
    #[must_use]
    pub fn check(&self, account: Option<&AccountId>) -> WhitelistCheck {
        if !self.enabled {
            return WhitelistCheck::Allowed;
        }
        match account {
            None => WhitelistCheck::AccountRequired,
            Some(a) if self.accounts.contains(a) => WhitelistCheck::Allowed,
            Some(a) => WhitelistCheck::NotListed(a.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_roundtrip_and_checks() {
        let dir = std::env::temp_dir().join(format!("se_lobby_wl_{}", std::process::id()));
        let path = dir.join("whitelist.toml");
        let _ = std::fs::remove_file(&path);
        let mut wl = Whitelist::load(&path).unwrap();
        assert!(wl.enabled && wl.is_empty());
        let alice = AccountId::parse("dev:alice").unwrap();
        assert!(wl.add(alice.clone()));
        assert!(!wl.add(alice.clone()));
        wl.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("version = 1"), "{text}");
        let wl = Whitelist::load(&path).unwrap();
        assert_eq!(wl.check(Some(&alice)), WhitelistCheck::Allowed);
        assert_eq!(wl.check(None), WhitelistCheck::AccountRequired);
        let bob = AccountId::parse("dev:bob").unwrap();
        assert_eq!(wl.check(Some(&bob)), WhitelistCheck::NotListed(bob));
        std::fs::write(&path, "version = 9").unwrap();
        let err = Whitelist::load(&path).unwrap_err().to_string();
        assert!(err.contains("version 9"), "{err}");
        assert_eq!(Whitelist::default().check(None), WhitelistCheck::Allowed);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
