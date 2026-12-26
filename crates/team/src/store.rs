//! Données du serveur, telles qu'elles sont écrites sur le disque.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::TeamError;
use crate::roles::{Permission, Role};

/// Version de `equipe.json`.
pub const DATA_VERSION: u32 = 1;
pub const DATA_FILE: &str = "equipe.json";
pub const SESSIONS_FILE: &str = "sessions.json";
pub const JOURNAL_FILE: &str = "journal.jsonl";
pub const PROJECTS_DIR: &str = "projets";
pub const BACKUPS_DIR: &str = "sauvegardes";
pub const TLS_DIR: &str = "tls";
pub const SETUP_FILE: &str = "installation.json";

/// Ce que l'IA d'un compte peut faire à sa place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiAccess {
    /// Autant que la personne, sauf gérer les comptes et le serveur.
    #[default]
    Full,
    /// Regarder seulement.
    Read,
    /// Rien.
    None,
}

/// Code à usage unique, gardé haché.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneTimeCode {
    /// SHA-256 du code.
    pub hash: String,
    /// Fin de validité (secondes Unix).
    pub expires: u64,
}

/// Double authentification d'un compte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totp {
    /// Secret partagé avec le téléphone (base 32).
    pub secret: String,
    /// Dernière période utilisée : un code ne sert qu'une fois.
    #[serde(default)]
    pub last: u64,
    /// Codes de secours restants, hachés.
    #[serde(default)]
    pub recovery: Vec<String>,
}

/// Compte d'une personne. La clé du compte est son nom en minuscules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Nom affiché.
    pub name: String,
    /// Administrateur du serveur.
    #[serde(default)]
    pub admin: bool,
    /// Empreinte Argon2id ; absente tant que l'invitation n'est pas acceptée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Double authentification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<Totp>,
    /// Invitation ou remise à zéro du mot de passe en attente.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite: Option<OneTimeCode>,
    /// Compte suspendu.
    #[serde(default)]
    pub disabled: bool,
    /// Droits de son IA.
    #[serde(default)]
    pub ai: AiAccess,
    /// Création (secondes Unix).
    pub created: u64,
    /// Dernière connexion.
    #[serde(default)]
    pub last_seen: u64,
}

/// Place d'un compte dans un projet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    /// Identifiant du rôle.
    pub role: String,
    /// Permissions ajoutées à celles du rôle (« si autorisé »).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub extra: BTreeSet<Permission>,
}

/// Projet partagé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Nom affiché.
    pub name: String,
    /// Une ou deux phrases.
    #[serde(default)]
    pub description: String,
    /// Création (secondes Unix).
    pub created: u64,
    /// Compte qui l'a créé.
    pub by: String,
    /// Membres, par clé de compte.
    #[serde(default)]
    pub members: BTreeMap<String, Member>,
    /// Minutes sans activité avant qu'une réservation se libère.
    #[serde(default = "hold_minutes")]
    pub hold_minutes: u64,
    /// Limites de ses serveurs de test.
    #[serde(default)]
    pub tests: crate::trial::TestLimits,
}

fn hold_minutes() -> u64 {
    crate::work::HOLD_MINUTES
}

/// Contenu d'`equipe.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamData {
    /// Version du format.
    pub version: u32,
    /// Nom de l'équipe.
    pub name: String,
    /// Double authentification obligatoire pour les administrateurs.
    #[serde(default)]
    pub admins_need_totp: bool,
    /// Heure (UTC) de la sauvegarde quotidienne.
    #[serde(default = "default_hour")]
    pub backup_hour: u8,
    /// Comptes, par clé.
    pub accounts: BTreeMap<String, Account>,
    /// Rôles sur mesure, par identifiant.
    #[serde(default)]
    pub roles: BTreeMap<String, Role>,
    /// Projets, par identifiant.
    pub projects: BTreeMap<String, Project>,
}

fn default_hour() -> u8 {
    3
}

impl Default for TeamData {
    fn default() -> Self {
        Self {
            version: DATA_VERSION,
            name: "Mon équipe".to_owned(),
            admins_need_totp: false,
            backup_hour: default_hour(),
            accounts: BTreeMap::new(),
            roles: BTreeMap::new(),
            projects: BTreeMap::new(),
        }
    }
}

/// Appareil connecté. Les sessions ne sont pas dans les sauvegardes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// Numéro affichable (le jeton, lui, n'est gardé que haché).
    pub id: String,
    /// Clé du compte.
    pub account: String,
    /// Appareil annoncé (« Éditeur sur PC-LEA »).
    pub device: String,
    /// Connexion.
    pub created: u64,
    /// Dernière activité.
    pub seen: u64,
}

/// Une ligne du journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    /// Secondes Unix.
    pub time: u64,
    /// Nom de la personne (vide : le serveur).
    pub who: String,
    /// Fait par l'IA de cette personne.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ai: bool,
    /// Projet concerné.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Phrase lisible.
    pub what: String,
}

/// Lit un fichier JSON ; `None` s'il n'existe pas.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, TeamError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| TeamError::file(path, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(TeamError::file(path, e)),
    }
}

/// Écrit un fichier JSON d'un bloc, lisible seulement par l'utilisateur du serveur.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), TeamError> {
    let text = serde_json::to_vec_pretty(value).map_err(|e| TeamError::file(path, e))?;
    write_private(path, &text)
}

pub fn write_private(path: &Path, data: &[u8]) -> Result<(), TeamError> {
    se_core::write_atomic(path, data).map_err(|e| TeamError::file(path, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| TeamError::file(path, e))?;
    }
    Ok(())
}

pub fn append_journal(root: &Path, entry: &JournalEntry) -> Result<(), TeamError> {
    let path = root.join(JOURNAL_FILE);
    let mut line = serde_json::to_string(entry).map_err(|e| TeamError::file(&path, e))?;
    line.push('\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| f.write_all(line.as_bytes()))
        .map_err(|e| TeamError::file(&path, e))
}

/// Dernières lignes du journal qui passent `keep`, la plus récente d'abord. Une ligne coupée
/// par un arrêt brutal est ignorée.
pub fn read_journal(
    root: &Path,
    limit: usize,
    keep: impl Fn(&JournalEntry) -> bool,
) -> Result<Vec<JournalEntry>, TeamError> {
    let path = root.join(JOURNAL_FILE);
    let file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(TeamError::file(&path, e)),
    };
    let mut last = std::collections::VecDeque::new();
    for line in BufReader::new(file).split(b'\n') {
        let line = line.map_err(|e| TeamError::file(&path, e))?;
        if let Ok(entry) = serde_json::from_slice::<JournalEntry>(&line)
            && keep(&entry)
        {
            if last.len() == limit {
                last.pop_front();
            }
            last.push_back(entry);
        }
    }
    Ok(last.into_iter().rev().collect())
}

/// Dossier d'un projet ; `id` vient toujours des données, jamais d'une demande.
pub fn project_dir(root: &Path, id: &str) -> PathBuf {
    root.join(PROJECTS_DIR).join(id)
}
