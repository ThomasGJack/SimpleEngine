//! Fichiers partagés d'un projet : règles communes au serveur et à l'éditeur.
//!
//! Un projet partagé est une liste `chemin -> empreinte`. Les mêmes règles s'appliquent des deux
//! côtés, si bien qu'un fichier refusé par le serveur n'est jamais proposé par l'éditeur.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::TeamError;
use crate::roles::clean_path;

/// Taille d'un morceau de fichier : une coupure ne fait perdre que lui.
pub const CHUNK: usize = 8 << 20;
/// Les fichiers plus petits voyagent groupés, dans un lot de [`CHUNK`] octets au plus.
pub const SMALL_FILE: u64 = 1 << 20;
/// Fichiers d'un projet au plus.
pub const MAX_FILES: usize = 200_000;
/// Longueur d'un chemin (octets) ; Windows s'arrête à 260 caractères, dossier du projet compris.
pub const MAX_PATH: usize = 200;

/// Contenu d'un fichier : son empreinte et sa taille.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FileRef {
    /// SHA-256 en hexadécimal.
    pub hash: String,
    /// Octets.
    pub size: u64,
}

/// Fichiers d'un projet à un moment donné.
pub type Files = BTreeMap<String, FileRef>;

/// Changement d'un fichier, tel qu'on le propose au serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// Empreinte que l'auteur avait sous les yeux ; `None` : le fichier n'existait pas.
    pub from: Option<String>,
    /// Nouveau contenu ; `None` : fichier supprimé.
    pub to: Option<FileRef>,
}

/// Envoi d'une nouvelle version.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    /// Phrase de l'auteur, ou vide.
    #[serde(default)]
    pub message: String,
    /// Version du moteur de l'auteur.
    #[serde(default)]
    pub engine: String,
    /// Passe le projet à cette version du moteur (permission « membres »).
    #[serde(default)]
    pub raise_engine: bool,
    /// Scènes ouvertes en direct que l'auteur enregistre pour tous, et jusqu'à quel changement.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub live: BTreeMap<String, u64>,
    /// Changements, par chemin.
    #[serde(default)]
    pub changes: BTreeMap<String, Change>,
}

/// `true` pour une empreinte bien formée.
#[must_use]
pub fn is_hash(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `0.3` pour `0.3.1` : deux corrections d'une même version ouvrent les mêmes fichiers.
#[must_use]
pub fn engine_series(version: &str) -> (u64, u64) {
    let mut parts = version
        .split(['.', '-', '+'])
        .map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// Compare la version du moteur d'une personne à celle du projet.
///
/// # Errors
/// Message qui dit lequel des deux est à mettre à jour.
pub fn check_engine(project: &str, mine: &str) -> Result<(), String> {
    let (p, m) = (engine_series(project), engine_series(mine));
    if project.is_empty() || p == m {
        return Ok(());
    }
    if m < p {
        return Err(format!(
            "ce projet utilise SimpleEngine {project} et cet éditeur est en {mine} : mettre \
             l'éditeur à jour avant de l'ouvrir, sinon il pourrait abîmer des fichiers"
        ));
    }
    Err(format!(
        "cet éditeur est en {mine} et le projet en {project} : quand toute l'équipe est à jour, \
         un chef de projet passe le projet à la nouvelle version"
    ))
}

/// Vérifie qu'un chemin marche sur tous les systèmes et n'est pas un fichier privé.
///
/// # Errors
/// Raison lisible.
pub fn check_path(path: &str) -> Result<(), String> {
    if clean_path(path).as_deref() != Some(path) {
        return Err("chemin qui sort du projet ou mal écrit".to_owned());
    }
    if path.len() > MAX_PATH {
        return Err(format!("chemin trop long ({MAX_PATH} octets au plus)"));
    }
    for part in path.split('/') {
        if part
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        {
            return Err("caractère interdit sous Windows".to_owned());
        }
        if part.ends_with('.') || part.ends_with(' ') {
            return Err("un nom ne peut pas finir par un point ou une espace".to_owned());
        }
        let stem = part.split('.').next().unwrap_or_default().to_uppercase();
        let numbered = |p: &str| {
            stem.strip_prefix(p)
                .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
        };
        if matches!(stem.trim_end(), "CON" | "PRN" | "AUX" | "NUL")
            || numbered("COM")
            || numbered("LPT")
        {
            return Err(format!("« {part} » est un nom réservé par Windows"));
        }
    }
    if let Some(why) = ignored(path) {
        return Err(why.to_owned());
    }
    Ok(())
}

/// Raison de ne pas partager ce fichier : il est propre à une machine, ou se refait tout seul.
#[must_use]
pub fn ignored(path: &str) -> Option<&'static str> {
    let lower = path.to_lowercase();
    let mut parts = lower.split('/').peekable();
    while let Some(part) = parts.next() {
        let last = parts.peek().is_none();
        // Réglages d'outils et historique Git : propres à chacun, et certains lancent des
        // programmes à l'ouverture.
        if part.starts_with('.') && !(last && matches!(part, ".gitignore" | ".gitattributes")) {
            return Some("fichier caché, propre à chaque PC");
        }
        if !last && part == "dist" && lower.starts_with("dist/") {
            return Some("jeu exporté, qui se refait");
        }
        if !last && part == "captures" && lower.starts_with("captures/") {
            return Some("captures d'écran, propres à chacun");
        }
        if !last && matches!(part, "target" | "node_modules" | "__pycache__") {
            return Some("dossier qui se refait tout seul");
        }
        if last
            && (matches!(part, "thumbs.db" | "desktop.ini")
                || [".autosave", ".tmp", ".part"]
                    .iter()
                    .any(|e| part.ends_with(e)))
        {
            return Some("fichier temporaire");
        }
    }
    None
}

/// Fin de l'en-tête d'une clé privée, tous formats confondus.
pub(crate) const PRIVATE_KEY: &str = "PRIVATE KEY-----";
/// Débuts connus de jetons, et nombre de caractères qui suivent au moins.
pub(crate) const TOKENS: [(&str, usize); 8] = [
    ("AKIA", 16),
    ("ghp_", 30),
    ("github_pat_", 30),
    ("glpat-", 18),
    ("sk_live_", 16),
    ("sk-ant-", 20),
    ("xoxb-", 20),
    ("AIza", 35),
];

/// Raison de penser qu'un fichier contient un secret, d'après son nom et son début.
#[must_use]
pub fn suspect(path: &str, start: &[u8]) -> Option<&'static str> {
    let lower = path.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or_default();
    let key_file = [".pem", ".key", ".pfx", ".p12", ".jks", ".keystore", ".ppk"];
    if name.starts_with("id_rsa") || name.starts_with("id_ed25519") {
        return Some("clé SSH");
    }
    if key_file.iter().any(|e| name.ends_with(e)) {
        return Some("fichier de clé");
    }
    if name.ends_with(".env")
        || matches!(
            name,
            "credentials.json" | "secrets.toml" | "secrets.json" | "mcp.toml"
        )
        || name.starts_with("service-account")
    {
        return Some("fichier de mots de passe ou de jetons");
    }
    let has = |needle: &str| start.windows(needle.len()).any(|w| w == needle.as_bytes());
    if has(PRIVATE_KEY) {
        return Some("clé privée");
    }
    // Début connu d'un jeton, suivi d'assez de caractères pour en être un.
    let token = |prefix: &str, length: usize| {
        let p = prefix.as_bytes();
        start.windows(p.len() + length).any(|w| {
            w.starts_with(p)
                && w[p.len()..]
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
        })
    };
    TOKENS
        .iter()
        .any(|(p, n)| token(p, *n))
        .then_some("jeton d'accès à un service")
}

/// Empreinte et taille d'un fichier, lu par morceaux, avec son début (64 Kio) pour [`suspect`].
///
/// # Errors
/// Fichier illisible.
pub fn hash_file(path: &Path) -> Result<(FileRef, Vec<u8>), TeamError> {
    use sha2::{Digest, Sha256};
    let err = |e: std::io::Error| TeamError::file(path, e);
    let mut file = std::fs::File::open(path).map_err(err)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 << 10];
    let mut start = Vec::new();
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buffer).map_err(err)?;
        if n == 0 {
            break;
        }
        if start.len() < 64 << 10 {
            start.extend_from_slice(&buffer[..n.min((64 << 10) - start.len())]);
        }
        hasher.update(&buffer[..n]);
        size += n as u64;
    }
    let hash = crate::hex(&hasher.finalize());
    Ok((FileRef { hash, size }, start))
}

/// Ajoute un fichier à un lot : empreinte (32 octets), taille (8 octets, gros-boutiste), contenu.
pub fn pack(lot: &mut Vec<u8>, hash: &str, bytes: &[u8]) {
    for pair in hash.as_bytes().chunks(2) {
        let hex = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
        lot.push(hex(pair[0]) << 4 | pair.get(1).map_or(0, |b| hex(*b)));
    }
    lot.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    lot.extend_from_slice(bytes);
}

/// Relit un lot de [`pack`], en vérifiant l'empreinte de chaque fichier.
///
/// # Errors
/// Lot coupé, ou contenu différent de son empreinte.
pub fn unpack(mut lot: &[u8]) -> Result<Vec<(FileRef, &[u8])>, String> {
    let mut out = Vec::new();
    while !lot.is_empty() {
        let (head, rest) = lot.split_at_checked(40).ok_or("lot de fichiers coupé")?;
        let mut length = [0u8; 8];
        length.copy_from_slice(&head[32..]);
        let size = u64::from_be_bytes(length);
        let (bytes, rest) = usize::try_from(size)
            .ok()
            .and_then(|n| rest.split_at_checked(n))
            .ok_or("lot de fichiers coupé")?;
        let hash = crate::hex(&head[..32]);
        if crate::sha256_hex(bytes) != hash {
            return Err(format!("fichier {hash} abîmé pendant l'envoi"));
        }
        out.push((FileRef { hash, size }, bytes));
        lot = rest;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn paths_work_on_every_system() {
        for good in [
            "jeu.seproj",
            "assets/sons/Porte 2.ogg",
            ".gitignore",
            "a/élan.png",
            "console.luau",
        ] {
            assert_eq!(check_path(good), Ok(()), "{good}");
        }
        for bad in [
            "",
            "../x",
            "/x",
            "a//b",
            "a/./b",
            "a\\b",
            "C:/x",
            "a/con.png",
            "NUL",
            "com1.txt",
            "fin.",
            "fin ",
            "a?b",
            ".git/hooks/pre-commit",
            ".claude/settings.json",
            "a/.env",
            "target/debug/x",
            "ville.sescene.autosave",
            "Thumbs.db",
        ] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
        assert!(check_path(&"x".repeat(MAX_PATH + 1)).is_err());
    }

    #[test]
    fn secrets_are_noticed_and_ordinary_files_are_not() {
        assert!(suspect("cles/serveur.PEM", b"").is_some());
        assert!(suspect("prod.env", b"").is_some());
        assert!(suspect("a.txt", b"x\n-----BEGIN OPENSSH PRIVATE KEY-----\n").is_some());
        assert!(
            suspect(
                "a.luau",
                b"local t = \"ghp_0123456789abcdefghijABCDEFGHIJ012345\""
            )
            .is_some()
        );
        for (path, text) in [
            ("scripts/porte.luau", "local key = \"ghp_\" -- AKIA"),
            ("keyboard.png", "x"),
            ("environnement.toml", "x"),
        ] {
            assert_eq!(suspect(path, text.as_bytes()), None, "{path}");
        }
    }

    #[test]
    fn engine_versions_say_who_must_update() {
        assert!(check_engine("", "0.3.0").is_ok());
        assert!(check_engine("0.3.0", "0.3.7").is_ok());
        assert!(
            check_engine("0.4.0", "0.3.7")
                .unwrap_err()
                .contains("mettre l'éditeur")
        );
        assert!(
            check_engine("0.3.0", "0.4.0")
                .unwrap_err()
                .contains("chef de projet")
        );
    }

    #[test]
    fn a_batch_is_read_back_or_refused() {
        let files: [&[u8]; 3] = [b"un", b"", b"trois"];
        let mut lot = Vec::new();
        for f in files {
            pack(&mut lot, &crate::sha256_hex(f), f);
        }
        let read = unpack(&lot).unwrap();
        assert_eq!(read.iter().map(|(_, b)| *b).collect::<Vec<_>>(), files);
        assert!(unpack(&lot[..lot.len() - 1]).is_err());
        assert!(unpack(&lot[..20]).is_err());
        let last = lot.len() - 1;
        lot[last] ^= 1;
        assert!(unpack(&lot).unwrap_err().contains("abîmé"));
    }
}
