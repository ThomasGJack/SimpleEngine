//! Phase 88 (Greffe 3) : mods en multijoueur.
//!
//! Le serveur impose ses mods. Il publie dans le dossier de son serveur d'assets (niveau 2)
//! une archive `.semod` par mod et la liste `mods.json` (ids, versions, empreintes, tailles).
//! Le client lit cette liste avant de rejoindre (nombre de mods, taille à télécharger),
//! télécharge par hash ce qui manque (miroirs et CDN d'abord, puis le serveur), vérifie
//! l'empreinte de chaque archive, celle des fichiers et la signature, puis annonce ses mods
//! dans `hello` : le serveur refuse un mod absent, modifié ou non autorisé en nommant le mod.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ModError;
use crate::manifest::ModSide;
use crate::order::{LoadOrder, load_order};
use crate::package::{ModPackage, SignatureState, write_semod};
use crate::vfs::find_mods;

/// Fichier de la liste des mods dans le dossier publié.
pub const MOD_LIST_FILE: &str = "mods.json";
/// Dossier des archives dans le dossier publié.
pub const MOD_ARCHIVE_DIR: &str = "mods";
/// Version du format `mods.json`.
pub const MOD_LIST_VERSION: u32 = 1;
/// Taille maximale d'une archive téléchargée (256 Mo).
pub const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

/// Un mod imposé par le serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerModEntry {
    /// Identifiant.
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Version.
    pub version: String,
    /// Empreinte des fichiers (`sha256:<hex>`), annoncée dans `hello`.
    pub files_hash: String,
    /// SHA-256 de l'archive `.semod` (adresse de téléchargement `/files/<hash>`).
    pub archive: String,
    /// Taille de l'archive.
    pub size: u64,
    /// Côté.
    pub side: ModSide,
    /// Clé de l'auteur (`ed25519:…`), vide si non signé.
    #[serde(default)]
    pub key: String,
}

/// `mods.json` : ce que le joueur voit avant de rejoindre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerModList {
    /// Version du format.
    pub version: u32,
    /// Mods dans l'ordre de chargement.
    pub mods: Vec<ServerModEntry>,
    /// Taille totale des archives.
    pub total_bytes: u64,
    /// Miroirs et CDN (URL de base, même schéma `/files/<hash>`).
    #[serde(default)]
    pub mirrors: Vec<String>,
}

impl ServerModList {
    /// `true` si le serveur a des mods.
    #[must_use]
    pub fn is_modded(&self) -> bool {
        !self.mods.is_empty()
    }

    /// Résumé pour l'écran « rejoindre » : étiquette, liste, taille.
    #[must_use]
    pub fn join_summary(&self, cached: &dyn Fn(&ServerModEntry) -> bool) -> String {
        if self.mods.is_empty() {
            return "vanilla : aucun mod".to_owned();
        }
        let missing: u64 = self
            .mods
            .iter()
            .filter(|m| !cached(m))
            .map(|m| m.size)
            .sum();
        format!(
            "moddé : {} mod(s) [{}], {} Ko à télécharger",
            self.mods.len(),
            self.mods
                .iter()
                .map(|m| format!("{} {}", m.id, m.version))
                .collect::<Vec<_>>()
                .join(", "),
            missing.div_ceil(1024)
        )
    }
}

/// Mods d'un client annoncés dans `hello` : (id, version, empreinte).
pub type ClientMod = (String, String, String);

/// Règles du serveur pour les mods des clients.
#[derive(Debug, Clone, Default)]
pub struct ModPolicy {
    /// Mods imposés : id → empreinte des fichiers.
    pub required: BTreeMap<String, String>,
    /// Mods client optionnels autorisés : id → empreinte.
    pub client_whitelist: BTreeMap<String, String>,
    /// Partie classée : aucun mod client.
    pub ranked: bool,
    /// Mods coupés par le kill switch (refusés même s'ils sont imposés ailleurs).
    pub killed: BTreeMap<String, String>,
    /// Phase 90 : serveur avec anti-triche, qui refuse tout mod natif.
    pub refuse_native: bool,
}

impl ModPolicy {
    /// Lit une liste blanche `"auteur.mod@sha256:<hex>"`.
    ///
    /// # Errors
    /// Entrée sans `@`.
    pub fn parse_whitelist(entries: &[String]) -> Result<BTreeMap<String, String>, String> {
        entries
            .iter()
            .map(|e| {
                e.split_once('@')
                    .map(|(id, h)| (id.to_owned(), h.to_owned()))
                    .ok_or_else(|| {
                        format!(
                            "liste blanche : « {e} » doit avoir la forme auteur.mod@sha256:<hex>"
                        )
                    })
            })
            .collect()
    }

    /// Phase 90 : refuse les mods natifs annoncés si le serveur a un anti-triche.
    ///
    /// # Errors
    /// Mod natif sur un serveur avec anti-triche (le message le nomme).
    pub fn check_native(&self, native: &[String]) -> Result<(), String> {
        match native.first() {
            Some(id) if self.refuse_native => Err(format!(
                "le mod natif « {id} » (DLL) est refusé : ce serveur a un anti-triche ; jouez sans lui ou choisissez un autre profil"
            )),
            _ => Ok(()),
        }
    }

    /// Vérifie les mods d'un client ; `Err` nomme tous les mods manquants, sinon le premier
    /// mod refusé.
    ///
    /// # Errors
    /// Mod imposé absent ou modifié, mod coupé, mod client non autorisé ou partie classée.
    pub fn check(&self, client: &[ClientMod]) -> Result<(), String> {
        let have: BTreeMap<&str, (&str, &str)> = client
            .iter()
            .map(|(id, v, h)| (id.as_str(), (v.as_str(), h.as_str())))
            .collect();
        for (id, reason) in &self.killed {
            if have.contains_key(id.as_str()) {
                return Err(format!(
                    "le mod « {id} » a été coupé par l'administration ({reason}) : désactivez-le"
                ));
            }
        }
        let missing: Vec<&str> = self
            .required
            .keys()
            .filter(|id| !have.contains_key(id.as_str()))
            .map(String::as_str)
            .collect();
        match missing.as_slice() {
            [] => {}
            [id] => {
                return Err(format!(
                    "mod « {id} » manquant : il se télécharge automatiquement en rejoignant"
                ));
            }
            ids => {
                return Err(format!(
                    "{} mods manquants ({}) : ils se téléchargent automatiquement en rejoignant",
                    ids.len(),
                    ids.join(", ")
                ));
            }
        }
        for (id, hash) in &self.required {
            match have.get(id.as_str()) {
                None => {}
                Some((version, h)) if h != hash => {
                    return Err(format!(
                        "mod « {id} » {version} modifié (empreinte {h}, attendue {hash}) : supprimez-le, il sera retéléchargé"
                    ));
                }
                _ => {}
            }
        }
        for (id, (version, hash)) in &have {
            if self.required.contains_key(*id) {
                continue;
            }
            if self.ranked {
                return Err(format!(
                    "mod client « {id} » {version} refusé : les mods client sont désactivés en partie classée"
                ));
            }
            match self.client_whitelist.get(*id) {
                Some(h) if h == hash => {}
                Some(h) => {
                    return Err(format!(
                        "mod client « {id} » modifié (empreinte {hash}, autorisée {h})"
                    ));
                }
                None => {
                    return Err(format!(
                        "mod client « {id} » non autorisé sur ce serveur ; mods client autorisés : {}",
                        if self.client_whitelist.is_empty() {
                            "aucun".to_owned()
                        } else {
                            self.client_whitelist
                                .keys()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        }
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Mods publiés par un serveur.
#[derive(Debug, Clone)]
pub struct ServerMods {
    /// Liste publiée.
    pub list: ServerModList,
    /// Paquets ouverts (scripts serveur).
    pub packages: Vec<ModPackage>,
    /// Ordre de chargement.
    pub order: LoadOrder,
    /// Dossier publié (racine du serveur d'assets).
    pub publish_dir: PathBuf,
}

impl ServerMods {
    /// Règles de vérification des clients pour ces mods.
    #[must_use]
    pub fn policy(&self, client_whitelist: BTreeMap<String, String>, ranked: bool) -> ModPolicy {
        ModPolicy {
            required: self
                .list
                .mods
                .iter()
                .filter(|m| m.side != ModSide::Server)
                .map(|m| (m.id.clone(), m.files_hash.clone()))
                .collect(),
            client_whitelist,
            ranked,
            killed: BTreeMap::new(),
            refuse_native: false,
        }
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// Ouvre les mods de `mods_dir`, les range dans l'ordre des dépendances, écrit leurs
/// archives et `mods.json` dans `publish_dir` (servi par le serveur d'assets).
///
/// # Errors
/// Mod invalide, non signé alors que `verified_only`, dépendance absente, écriture impossible.
pub fn publish_server_mods(
    mods_dir: &Path,
    publish_dir: &Path,
    cache: &Path,
    verified_only: bool,
    mirrors: &[String],
) -> Result<ServerMods, ModError> {
    let mut packages = Vec::new();
    for path in find_mods(mods_dir) {
        let pkg = ModPackage::open(&path, cache)?;
        if pkg.manifest.is_native() {
            return Err(ModError::Refused {
                id: pkg.id().to_owned(),
                reason: "mod natif (DLL) : un serveur n'impose jamais de code natif à ses joueurs"
                    .to_owned(),
            });
        }
        if verified_only && pkg.signature == SignatureState::Unsigned {
            return Err(ModError::Signature {
                id: pkg.id().to_owned(),
                reason:
                    "mod non signé : un serveur n'impose que des mods signés (verified_only = true)"
                        .to_owned(),
            });
        }
        packages.push(pkg);
    }
    let order = load_order(&packages.iter().map(|p| &p.manifest).collect::<Vec<_>>())?;
    let archives = publish_dir.join(MOD_ARCHIVE_DIR);
    let _ = std::fs::remove_dir_all(&archives);
    std::fs::create_dir_all(&archives).map_err(|e| ModError::io(&archives, &e))?;
    let mut entries = Vec::new();
    for id in &order.ids {
        let Some(pkg) = packages.iter().find(|p| p.id() == id) else {
            continue;
        };
        let m = &pkg.manifest;
        let out = archives.join(format!("{}-{}.semod", m.id, m.mod_version));
        write_semod(&pkg.root, &out)?;
        let bytes = std::fs::read(&out).map_err(|e| ModError::io(&out, &e))?;
        entries.push(ServerModEntry {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.mod_version.clone(),
            files_hash: pkg.files_hash.clone(),
            archive: sha256_hex(&bytes),
            size: bytes.len() as u64,
            side: m.side.kind,
            key: match &pkg.signature {
                SignatureState::Signed(k) => k.clone(),
                SignatureState::Unsigned => String::new(),
            },
        });
    }
    let list = ServerModList {
        version: MOD_LIST_VERSION,
        total_bytes: entries.iter().map(|e| e.size).sum(),
        mods: entries,
        mirrors: mirrors.to_vec(),
    };
    let path = publish_dir.join(MOD_LIST_FILE);
    std::fs::write(&path, serde_json::to_vec_pretty(&list).unwrap_or_default())
        .map_err(|e| ModError::io(&path, &e))?;
    Ok(ServerMods {
        list,
        packages,
        order,
        publish_dir: publish_dir.to_path_buf(),
    })
}

/// Résultat du téléchargement des mods d'un serveur.
#[derive(Debug, Clone)]
pub struct DownloadedMods {
    /// Liste du serveur.
    pub list: ServerModList,
    /// Paquets vérifiés, dans l'ordre de chargement.
    pub packages: Vec<ModPackage>,
    /// Octets téléchargés (0 si tout était en cache).
    pub downloaded_bytes: u64,
    /// Archives déjà en cache (partagé entre serveurs).
    pub reused: usize,
}

impl DownloadedMods {
    /// Mods à annoncer dans `hello` (sans les mods purement serveur).
    #[must_use]
    pub fn hello_mods(&self) -> Vec<ClientMod> {
        self.packages
            .iter()
            .filter(|p| p.manifest.side.kind != ModSide::Server)
            .map(|p| {
                (
                    p.manifest.id.clone(),
                    p.manifest.mod_version.clone(),
                    p.files_hash.clone(),
                )
            })
            .collect()
    }
}

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into()
}

pub(crate) fn get(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>, String> {
    get_with(agent, url, limit, &mut |_| ())
}

/// [`get`], qui dit à `received` combien d'octets sont arrivés.
fn get_with(
    agent: &ureq::Agent,
    url: &str,
    limit: u64,
    received: &mut dyn FnMut(u64),
) -> Result<Vec<u8>, String> {
    use std::io::Read as _;

    let fail = |e: &dyn std::fmt::Display| format!("{url} : {e}");
    let mut response = agent.get(url).call().map_err(|e| fail(&e))?;
    let mut body = response.body_mut().with_config().limit(limit).reader();
    let mut bytes = Vec::new();
    loop {
        let more = (&mut body)
            .take(64 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| fail(&e))?;
        if more == 0 {
            return Ok(bytes);
        }
        received(bytes.len() as u64);
    }
}

/// Lit `mods.json` sur le serveur d'assets `server_url` (avant de rejoindre).
///
/// # Errors
/// Serveur injoignable ou liste illisible ; un serveur sans `mods.json` est vanilla.
pub fn fetch_mod_list(server_url: &str) -> Result<ServerModList, ModError> {
    let agent = agent();
    let fail = |reason: String| ModError::Io {
        path: server_url.to_owned(),
        reason,
    };
    let manifest_bytes =
        get(&agent, &format!("{server_url}/manifest"), 64 * 1024 * 1024).map_err(fail)?;
    let manifest: se_assets::AssetManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| fail(format!("manifeste illisible : {e}")))?;
    let Some(entry) = manifest.files.get(MOD_LIST_FILE) else {
        return Ok(ServerModList {
            version: MOD_LIST_VERSION,
            mods: Vec::new(),
            total_bytes: 0,
            mirrors: Vec::new(),
        });
    };
    let bytes = get(
        &agent,
        &format!("{server_url}/files/{}", entry.hash),
        16 * 1024 * 1024,
    )
    .map_err(fail)?;
    serde_json::from_slice(&bytes).map_err(|e| fail(format!("{MOD_LIST_FILE} illisible : {e}")))
}

/// Archive en cache (partagé entre serveurs, adressé par hash).
#[must_use]
pub fn cached_archive(cache: &Path, entry: &ServerModEntry) -> PathBuf {
    cache
        .join("objets")
        .join(format!("{}.semod", entry.archive))
}

/// Télécharge ce qui manque des mods de `list` (miroirs puis `server_url`), vérifie
/// empreintes et signatures et ouvre les paquets dans l'ordre du serveur.
///
/// # Errors
/// Téléchargement impossible partout, empreinte ou signature fausse (le message nomme le mod).
pub fn download_mods(
    server_url: &str,
    list: &ServerModList,
    cache: &Path,
    verified_only: bool,
) -> Result<DownloadedMods, ModError> {
    download_mods_with(server_url, list, cache, verified_only, &mut |_, _| ())
}

/// [`download_mods`], qui dit à `progress` les octets reçus et ceux à recevoir. Les archives
/// déjà reçues restent en cache : un nouvel essai reprend à la première qui manque.
///
/// # Errors
/// Comme [`download_mods`].
pub fn download_mods_with(
    server_url: &str,
    list: &ServerModList,
    cache: &Path,
    verified_only: bool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<DownloadedMods, ModError> {
    let agent = agent();
    let mut packages = Vec::new();
    let mut downloaded_bytes = 0;
    let mut reused = 0;
    let objects = cache.join("objets");
    std::fs::create_dir_all(&objects).map_err(|e| ModError::io(&objects, &e))?;
    let total = list.mods.iter().map(|m| m.size).sum();
    let mut before = 0;
    progress(0, total);
    for entry in &list.mods {
        let path = cached_archive(cache, entry);
        let ok_cached = std::fs::read(&path).is_ok_and(|b| sha256_hex(&b) == entry.archive);
        let mut received = |bytes: u64| progress(before + bytes.min(entry.size), total);
        if ok_cached {
            reused += 1;
            received(entry.size);
        } else {
            let mut errors = Vec::new();
            let mut got = None;
            for base in list.mirrors.iter().map(String::as_str).chain([server_url]) {
                let url = format!("{}/files/{}", base.trim_end_matches('/'), entry.archive);
                match get_with(&agent, &url, MAX_ARCHIVE_BYTES, &mut received) {
                    Ok(bytes) if sha256_hex(&bytes) == entry.archive => {
                        got = Some(bytes);
                        break;
                    }
                    Ok(_) => {
                        errors.push(format!("{url} : contenu différent de l'empreinte annoncée"))
                    }
                    Err(e) => errors.push(e),
                }
            }
            let Some(bytes) = got else {
                return Err(ModError::Io {
                    path: entry.id.clone(),
                    reason: format!("téléchargement impossible : {}", errors.join(" ; ")),
                });
            };
            downloaded_bytes += bytes.len() as u64;
            let tmp = path.with_extension("part");
            std::fs::write(&tmp, &bytes).map_err(|e| ModError::io(&tmp, &e))?;
            std::fs::rename(&tmp, &path).map_err(|e| ModError::io(&path, &e))?;
        }
        before += entry.size;
        let pkg = ModPackage::open(&path, &cache.join("extraits"))?;
        let refuse = |reason: String| ModError::Signature {
            id: entry.id.clone(),
            reason,
        };
        if pkg.id() != entry.id || pkg.files_hash != entry.files_hash {
            return Err(refuse(format!(
                "l'archive ne correspond pas à la liste du serveur ({} {}, attendu {} {})",
                pkg.id(),
                pkg.files_hash,
                entry.id,
                entry.files_hash
            )));
        }
        match &pkg.signature {
            SignatureState::Signed(k) if !entry.key.is_empty() && *k != entry.key => {
                return Err(refuse(format!(
                    "signé par {k}, le serveur annonce {}",
                    entry.key
                )));
            }
            SignatureState::Unsigned if verified_only => {
                return Err(refuse("mod non signé : refusé en multijoueur".to_owned()));
            }
            _ => {}
        }
        packages.push(pkg);
    }
    Ok(DownloadedMods {
        list: list.clone(),
        packages,
        downloaded_bytes,
        reused,
    })
}

/// Phase 88 : données des mods dans l'ECS (`Data`, clés `<id>:Nom`) et donc dans les
/// sauvegardes PostgreSQL. Retirer un mod propose ce nettoyage : renvoie le nombre de clés
/// effacées.
pub fn cleanup_mod_data(world: &mut bevy_ecs::world::World, id: &str) -> usize {
    let prefix = format!("{id}:");
    let mut removed = 0;
    let mut q = world.query::<&mut se_script::Data>();
    for mut data in q.iter_mut(world) {
        let before = data.0.len();
        data.0.retain(|k, _| !k.starts_with(&prefix));
        removed += before - data.0.len();
    }
    removed
}

/// Phase 88 : migration versionnée des données d'un mod. La version des données vit dans
/// l'ECS (clé `<id>:__version` du `Data` de chaque entité concernée) ; `migrate(clé, valeur)`
/// réécrit chaque valeur du mod écrite par une version antérieure à `to`. Renvoie le nombre
/// d'entités migrées.
pub fn migrate_mod_data(
    world: &mut bevy_ecs::world::World,
    id: &str,
    to: &str,
    mut migrate: impl FnMut(&str, &mut serde_json::Value),
) -> usize {
    let prefix = format!("{id}:");
    let version_key = format!("{id}:__version");
    let target = crate::manifest::lenient_version(to);
    let mut migrated = 0;
    let mut q = world.query::<&mut se_script::Data>();
    for mut data in q.iter_mut(world) {
        if !data.0.keys().any(|k| k.starts_with(&prefix)) {
            continue;
        }
        let current = data
            .0
            .get(&version_key)
            .and_then(serde_json::Value::as_str)
            .and_then(crate::manifest::lenient_version);
        if current.is_some() && current >= target {
            continue;
        }
        for (k, v) in data.0.iter_mut() {
            if k.starts_with(&prefix) && *k != version_key {
                migrate(&k[prefix.len()..], v);
            }
        }
        data.0.insert(
            version_key.clone(),
            serde_json::Value::String(to.to_owned()),
        );
        migrated += 1;
    }
    migrated
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn cm(id: &str, h: &str) -> ClientMod {
        (id.to_owned(), "1.0.0".to_owned(), h.to_owned())
    }

    #[test]
    fn policy_names_the_mod() {
        let mut p = ModPolicy::default();
        p.required.insert("a.voitures".into(), "sha256:aa".into());
        p.client_whitelist
            .insert("b.hud".into(), "sha256:bb".into());
        p.check(&[cm("a.voitures", "sha256:aa")]).unwrap();
        p.check(&[cm("a.voitures", "sha256:aa"), cm("b.hud", "sha256:bb")])
            .unwrap();
        let e = p.check(&[cm("a.voitures", "sha256:zz")]).unwrap_err();
        assert!(e.contains("a.voitures") && e.contains("modifié"), "{e}");
        let e = p.check(&[]).unwrap_err();
        assert!(e.contains("manquant"), "{e}");
        let e = p
            .check(&[cm("a.voitures", "sha256:aa"), cm("c.triche", "x")])
            .unwrap_err();
        assert!(e.contains("c.triche") && e.contains("b.hud"), "{e}");
        p.ranked = true;
        let e = p
            .check(&[cm("a.voitures", "sha256:aa"), cm("b.hud", "sha256:bb")])
            .unwrap_err();
        assert!(e.contains("classée"), "{e}");
        assert!(ModPolicy::parse_whitelist(&["x".into()]).is_err());
    }
}
