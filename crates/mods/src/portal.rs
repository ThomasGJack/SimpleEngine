//! Phase 90 : client du portail de mods (se.simplegames.fr) : recherche et installation en
//! jeu d'un mod publié et approuvé, vérifié par hash et par la clé de son auteur.

use std::path::PathBuf;

use serde_json::Value;

use crate::error::ModError;
use crate::net::{agent, get, sha256_hex};
use crate::package::{ModPackage, SignatureState};
use crate::registry::Profile;

fn fail(id: &str, reason: String) -> ModError {
    ModError::Refused {
        id: id.to_owned(),
        reason,
    }
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b',' => {
                char::from(b).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// Cherche des mods approuvés sur le portail (`query`, tags, jeu). Renvoie les fiches JSON.
///
/// # Errors
/// Portail injoignable ou réponse illisible.
pub fn portal_search(
    portal: &str,
    query: &str,
    tags: &[String],
    game: &str,
) -> Result<Vec<Value>, ModError> {
    let url = format!(
        "{portal}/v1/mods?q={}&tags={}&game={}",
        encode(query),
        encode(&tags.join(",")),
        encode(game)
    );
    let bytes = get(&agent(), &url, 16 * 1024 * 1024).map_err(|e| fail("portail", e))?;
    let v: Value = serde_json::from_slice(&bytes)
        .map_err(|e| fail("portail", format!("réponse illisible : {e}")))?;
    Ok(v["mods"].as_array().cloned().unwrap_or_default())
}

/// Installe la dernière version d'un mod du portail dans un profil : archive vérifiée par
/// SHA-256, empreinte des fichiers et clé de l'auteur comparées à la fiche. Un mod natif
/// n'est jamais installé ainsi.
///
/// # Errors
/// Mod inconnu, en revue ou natif, téléchargement impossible, archive altérée.
pub fn portal_install(portal: &str, id: &str, profile: &Profile) -> Result<PathBuf, ModError> {
    let agent = agent();
    let card = get(
        &agent,
        &format!("{portal}/v1/mods/{}", encode(id)),
        4 * 1024 * 1024,
    )
    .map_err(|e| fail(id, e))?;
    let card: Value =
        serde_json::from_slice(&card).map_err(|e| fail(id, format!("fiche illisible : {e}")))?;
    if card["native"] == Value::Bool(true) {
        return Err(fail(
            id,
            "mod natif (DLL) : il s'installe à la main seulement, après avoir lu l'avertissement"
                .to_owned(),
        ));
    }
    if card["status"] != "approuve" {
        return Err(fail(
            id,
            format!("mod pas en ligne (état {})", card["status"]),
        ));
    }
    let latest = card["versions"]
        .as_array()
        .and_then(|v| v.last())
        .ok_or_else(|| fail(id, "aucune version publiée".to_owned()))?;
    let archive = latest["archive"].as_str().unwrap_or_default();
    let version = latest["version"].as_str().unwrap_or_default();
    let bytes = get(
        &agent,
        &format!("{portal}/objets/{archive}"),
        256 * 1024 * 1024,
    )
    .map_err(|e| fail(id, e))?;
    if sha256_hex(&bytes) != archive {
        return Err(fail(
            id,
            "archive altérée pendant le téléchargement".to_owned(),
        ));
    }
    let dir = profile.mods_dir();
    std::fs::create_dir_all(&dir).map_err(|e| ModError::io(&dir, &e))?;
    for (old, _, path) in profile.installed() {
        if old == id {
            let _ = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
        }
    }
    let out = dir.join(format!("{id}-{version}.semod"));
    std::fs::write(&out, &bytes).map_err(|e| ModError::io(&out, &e))?;
    let pkg = ModPackage::open(&out, &profile.dir.join("cache"))?;
    let key_ok = matches!(&pkg.signature, SignatureState::Signed(k) if Some(k.as_str()) == card["key"].as_str());
    if pkg.files_hash != latest["files_hash"].as_str().unwrap_or_default() || !key_ok {
        let _ = std::fs::remove_file(&out);
        return Err(fail(
            id,
            "empreinte ou clé d'auteur différente de la fiche du portail : installation annulée"
                .to_owned(),
        ));
    }
    Ok(out)
}
