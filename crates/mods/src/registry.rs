//! Phase 89 : dépôt de mods, profils de joueur et navigateur.
//!
//! Un dépôt est un dossier lisible : `depot.json` (fiches des mods, versions, notes,
//! téléchargements, mis en avant, modpacks par code court) et `objets/<sha256>.semod`
//! (archives adressées par leur contenu, comme le streaming d'assets). Le portail
//! se.simplegames.fr (phase 90) sert le même contenu en HTTP ; en attendant, un dépôt local
//! ou partagé suffit pour publier, chercher, installer et mettre à jour.
//!
//! Un profil est un jeu de mods installés à part (`profils/<nom>/mods/`) : chaque joueur, ou
//! chaque serveur fréquenté, a le sien sans mélanger les versions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::ModError;
use crate::manifest::ModManifest;
use crate::pack::{ModPack, PackEntry, normalize_code};
use crate::package::{ModPackage, SignatureState, write_semod};
use crate::vfs::find_mods;

/// Fichier d'index d'un dépôt.
pub const REGISTRY_FILE: &str = "depot.json";
/// Version du format de `depot.json`.
pub const REGISTRY_VERSION: u32 = 1;
/// Dossier des profils.
pub const PROFILES_DIR: &str = "profils";
/// Profil par défaut.
pub const DEFAULT_PROFILE: &str = "defaut";

/// Une version publiée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryVersion {
    /// Version (semver).
    pub version: String,
    /// SHA-256 de l'archive (`objets/<hash>.semod`).
    pub archive: String,
    /// Empreinte des fichiers.
    pub files_hash: String,
    /// Taille de l'archive.
    pub size: u64,
    /// Journal des changements.
    #[serde(default)]
    pub changelog: String,
}

/// Fiche d'un mod dans le dépôt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryMod {
    /// Identifiant.
    pub id: String,
    /// Nom.
    pub name: String,
    /// Description.
    #[serde(default)]
    pub description: String,
    /// Auteurs.
    #[serde(default)]
    pub authors: Vec<String>,
    /// Tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Licence.
    #[serde(default)]
    pub license: String,
    /// Jeu visé.
    #[serde(default)]
    pub game: String,
    /// Clé publique de l'auteur : toutes les versions doivent être signées par elle.
    pub key: String,
    /// Versions, la plus récente en dernier.
    pub versions: Vec<RegistryVersion>,
    /// Captures (chemins relatifs au mod).
    #[serde(default)]
    pub screenshots: Vec<String>,
    /// Téléchargements.
    #[serde(default)]
    pub downloads: u64,
    /// Notes de 1 à 5.
    #[serde(default)]
    pub ratings: Vec<u8>,
    /// Mis en avant par le créateur du jeu.
    #[serde(default)]
    pub featured: bool,
    /// Phase 90 : contient du code natif (jamais installé en un clic).
    #[serde(default)]
    pub native: bool,
}

impl RegistryMod {
    /// Dernière version.
    #[must_use]
    pub fn latest(&self) -> Option<&RegistryVersion> {
        self.versions.last()
    }

    /// Note moyenne (0 sans note).
    #[must_use]
    pub fn rating(&self) -> f32 {
        if self.ratings.is_empty() {
            return 0.0;
        }
        self.ratings.iter().map(|r| f32::from(*r)).sum::<f32>() / self.ratings.len() as f32
    }
}

/// Tri du navigateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowseSort {
    /// Mis en avant d'abord, puis les plus téléchargés.
    #[default]
    Trending,
    /// Meilleure note.
    Rating,
    /// Ordre alphabétique des noms.
    Name,
}

/// Contenu de `depot.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct RegistryIndex {
    version: u32,
    #[serde(default)]
    mods: Vec<RegistryMod>,
    /// Modpacks par code court.
    #[serde(default)]
    packs: BTreeMap<String, ModPack>,
    /// Collections nommées (listes d'ids).
    #[serde(default)]
    collections: BTreeMap<String, Vec<String>>,
}

/// Un dépôt de mods (dossier local ou partagé).
#[derive(Debug, Clone)]
pub struct ModRegistry {
    root: PathBuf,
    index: RegistryIndex,
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        })
}

impl ModRegistry {
    /// Ouvre (ou crée) un dépôt.
    ///
    /// # Errors
    /// `depot.json` illisible ou d'une version inconnue.
    pub fn open(root: &Path) -> Result<Self, ModError> {
        let path = root.join(REGISTRY_FILE);
        let index = if path.is_file() {
            let text = std::fs::read_to_string(&path).map_err(|e| ModError::io(&path, &e))?;
            let index: RegistryIndex =
                serde_json::from_str(&text).map_err(|e| ModError::io(&path, &e))?;
            if index.version != REGISTRY_VERSION {
                return Err(ModError::io(
                    &path,
                    &format!(
                        "version {} inconnue (gérée : {REGISTRY_VERSION})",
                        index.version
                    ),
                ));
            }
            index
        } else {
            RegistryIndex {
                version: REGISTRY_VERSION,
                ..RegistryIndex::default()
            }
        };
        Ok(Self {
            root: root.to_path_buf(),
            index,
        })
    }

    fn save(&self) -> Result<(), ModError> {
        std::fs::create_dir_all(&self.root).map_err(|e| ModError::io(&self.root, &e))?;
        let path = self.root.join(REGISTRY_FILE);
        let text = serde_json::to_string_pretty(&self.index).unwrap_or_default();
        std::fs::write(&path, text).map_err(|e| ModError::io(&path, &e))
    }

    /// Dossier du dépôt.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Chemin de l'archive d'une version.
    #[must_use]
    pub fn archive_path(&self, version: &RegistryVersion) -> PathBuf {
        self.root
            .join("objets")
            .join(format!("{}.semod", version.archive))
    }

    /// Tous les mods.
    #[must_use]
    pub fn mods(&self) -> &[RegistryMod] {
        &self.index.mods
    }

    /// Fiche d'un mod.
    ///
    /// # Errors
    /// Mod absent (le message liste ceux du dépôt).
    pub fn get(&self, id: &str) -> Result<&RegistryMod, ModError> {
        self.index
            .mods
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(|| ModError::Refused {
                id: id.to_owned(),
                reason: format!("absent du dépôt ; mods disponibles : {}", self.ids()),
            })
    }

    fn ids(&self) -> String {
        if self.index.mods.is_empty() {
            return "aucun".to_owned();
        }
        self.index
            .mods
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Publie un mod (dossier ou `.semod`) : il doit être signé ; une nouvelle version doit
    /// être signée par la même clé et avoir une version plus récente.
    ///
    /// # Errors
    /// Mod non signé, clé différente, version déjà publiée ou plus ancienne, écriture.
    pub fn publish(
        &mut self,
        source: &Path,
        cache: &Path,
        changelog: &str,
    ) -> Result<RegistryVersion, ModError> {
        let pkg = ModPackage::open(source, cache)?;
        let m = &pkg.manifest;
        let SignatureState::Signed(key) = &pkg.signature else {
            return Err(ModError::Signature {
                id: m.id.clone(),
                reason: "un mod publié doit être signé (outil mod_publish ou se_mods::sign_mod)"
                    .to_owned(),
            });
        };
        let version = m.semver()?;
        if let Some(existing) = self.index.mods.iter().find(|e| e.id == m.id) {
            if &existing.key != key {
                return Err(ModError::Signature {
                    id: m.id.clone(),
                    reason: format!(
                        "signé par une autre clé que les versions déjà publiées ({})",
                        existing.key
                    ),
                });
            }
            if let Some(last) = existing.latest() {
                let last_v = crate::manifest::lenient_version(&last.version);
                if last_v.is_some_and(|l| version <= l) {
                    return Err(ModError::Refused {
                        id: m.id.clone(),
                        reason: format!(
                            "version {} déjà publiée ou plus ancienne que {} : augmentez `version` dans mod.toml",
                            m.mod_version, last.version
                        ),
                    });
                }
            }
        }
        let objects = self.root.join("objets");
        std::fs::create_dir_all(&objects).map_err(|e| ModError::io(&objects, &e))?;
        let tmp = objects.join(format!("{}.tmp", m.id));
        write_semod(&pkg.root, &tmp)?;
        let bytes = std::fs::read(&tmp).map_err(|e| ModError::io(&tmp, &e))?;
        let archive = sha256_hex(&bytes);
        let out = objects.join(format!("{archive}.semod"));
        std::fs::rename(&tmp, &out).map_err(|e| ModError::io(&out, &e))?;
        let published = RegistryVersion {
            version: m.mod_version.clone(),
            archive,
            files_hash: pkg.files_hash.clone(),
            size: bytes.len() as u64,
            changelog: changelog.to_owned(),
        };
        let screenshots = pkg
            .files()?
            .into_iter()
            .filter(|f| f.starts_with("captures/"))
            .collect();
        match self.index.mods.iter_mut().find(|e| e.id == m.id) {
            Some(entry) => {
                fill_card(entry, m);
                entry.screenshots = screenshots;
                entry.versions.push(published.clone());
            }
            None => {
                let mut entry = RegistryMod {
                    id: m.id.clone(),
                    name: String::new(),
                    description: String::new(),
                    authors: Vec::new(),
                    tags: Vec::new(),
                    license: String::new(),
                    game: String::new(),
                    key: key.clone(),
                    versions: vec![published.clone()],
                    screenshots,
                    downloads: 0,
                    ratings: Vec::new(),
                    featured: false,
                    native: m.is_native(),
                };
                fill_card(&mut entry, m);
                self.index.mods.push(entry);
            }
        }
        self.save()?;
        Ok(published)
    }

    /// Recherche : texte (nom, id, description), tags (tous requis), jeu, tri.
    #[must_use]
    pub fn search(
        &self,
        query: &str,
        tags: &[String],
        game: &str,
        sort: BrowseSort,
    ) -> Vec<&RegistryMod> {
        let q = query.to_lowercase();
        let mut found: Vec<&RegistryMod> = self
            .index
            .mods
            .iter()
            .filter(|m| game.is_empty() || m.game.is_empty() || m.game == game)
            .filter(|m| {
                q.is_empty()
                    || m.name.to_lowercase().contains(&q)
                    || m.id.to_lowercase().contains(&q)
                    || m.description.to_lowercase().contains(&q)
            })
            .filter(|m| tags.iter().all(|t| m.tags.iter().any(|mt| mt == t)))
            .collect();
        match sort {
            BrowseSort::Trending => found.sort_by(|a, b| {
                b.featured
                    .cmp(&a.featured)
                    .then(b.downloads.cmp(&a.downloads))
                    .then(a.id.cmp(&b.id))
            }),
            BrowseSort::Rating => {
                found.sort_by(|a, b| b.rating().total_cmp(&a.rating()).then(a.id.cmp(&b.id)))
            }
            BrowseSort::Name => found.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id))),
        }
        found
    }

    /// Note un mod (1 à 5).
    ///
    /// # Errors
    /// Mod absent, note hors bornes.
    pub fn rate(&mut self, id: &str, stars: u8) -> Result<f32, ModError> {
        if !(1..=5).contains(&stars) {
            return Err(ModError::Refused {
                id: id.to_owned(),
                reason: format!("note {stars} invalide : de 1 à 5"),
            });
        }
        self.get(id)?;
        let entry = self.entry_mut(id);
        entry.ratings.push(stars);
        let r = entry.rating();
        self.save()?;
        Ok(r)
    }

    /// Met un mod en avant (choix du créateur du jeu).
    ///
    /// # Errors
    /// Mod absent.
    pub fn set_featured(&mut self, id: &str, featured: bool) -> Result<(), ModError> {
        self.get(id)?;
        self.entry_mut(id).featured = featured;
        self.save()
    }

    /// Ajoute des mods à une collection nommée.
    ///
    /// # Errors
    /// Mod absent.
    pub fn add_to_collection(&mut self, collection: &str, id: &str) -> Result<(), ModError> {
        self.get(id)?;
        let list = self
            .index
            .collections
            .entry(collection.to_owned())
            .or_default();
        if !list.iter().any(|i| i == id) {
            list.push(id.to_owned());
        }
        self.save()
    }

    /// Mods d'une collection.
    #[must_use]
    pub fn collection(&self, name: &str) -> Vec<&RegistryMod> {
        self.index
            .collections
            .get(name)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| self.index.mods.iter().find(|m| &m.id == id))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn entry_mut(&mut self, id: &str) -> &mut RegistryMod {
        let pos = self
            .index
            .mods
            .iter()
            .position(|m| m.id == id)
            .unwrap_or_default();
        &mut self.index.mods[pos]
    }

    /// Compte un téléchargement (portail : archive servie).
    ///
    /// # Errors
    /// Mod absent, écriture impossible.
    pub fn count_download(&mut self, id: &str) -> Result<u64, ModError> {
        self.get(id)?;
        let entry = self.entry_mut(id);
        entry.downloads += 1;
        let n = entry.downloads;
        self.save()?;
        Ok(n)
    }

    /// Crée un modpack à partir des dernières versions de `ids` et renvoie son code court.
    ///
    /// # Errors
    /// Mod absent.
    pub fn publish_pack(
        &mut self,
        name: &str,
        game: &str,
        ids: &[String],
    ) -> Result<(String, ModPack), ModError> {
        let mut pack = ModPack::new(name, game);
        for id in ids {
            let m = self.get(id)?;
            let Some(v) = m.latest() else {
                continue;
            };
            pack.mods.push(PackEntry {
                id: m.id.clone(),
                version: v.version.clone(),
                files_hash: v.files_hash.clone(),
            });
        }
        let code = pack.short_code();
        self.index.packs.insert(code.clone(), pack.clone());
        self.save()?;
        Ok((code, pack))
    }

    /// Enregistre un modpack venu d'un fichier `.semodpack` et renvoie son code.
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn add_pack(&mut self, pack: &ModPack) -> Result<String, ModError> {
        let code = pack.short_code();
        self.index.packs.insert(code.clone(), pack.clone());
        self.save()?;
        Ok(code)
    }

    /// Modpack d'un code court (tolère tirets, minuscules, `O`/`I`/`L`).
    ///
    /// # Errors
    /// Code inconnu.
    pub fn pack(&self, code: &str) -> Result<&ModPack, ModError> {
        let code = normalize_code(code);
        self.index
            .packs
            .get(&code)
            .ok_or_else(|| ModError::Refused {
                id: code.clone(),
                reason: format!(
                    "code de modpack inconnu dans ce dépôt ({} modpack(s) connus)",
                    self.index.packs.len()
                ),
            })
    }

    fn find_version(&self, id: &str, version: Option<&str>) -> Result<RegistryVersion, ModError> {
        let m = self.get(id)?;
        let found = match version {
            Some(v) => m.versions.iter().find(|x| x.version == v),
            None => m.latest(),
        };
        found.cloned().ok_or_else(|| ModError::Refused {
            id: id.to_owned(),
            reason: format!(
                "version {} absente ; versions publiées : {}",
                version.unwrap_or("?"),
                m.versions
                    .iter()
                    .map(|v| v.version.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
    }

    /// Installe un mod dans un profil (en un clic) : archive vérifiée, ancienne version
    /// remplacée. Renvoie le chemin installé.
    ///
    /// # Errors
    /// Mod ou version absents, archive altérée, écriture.
    pub fn install(
        &mut self,
        id: &str,
        version: Option<&str>,
        profile: &Profile,
    ) -> Result<PathBuf, ModError> {
        let v = self.find_version(id, version)?;
        let path = self.archive_path(&v);
        if self.get(id)?.native {
            return Err(ModError::Refused {
                id: id.to_owned(),
                reason: "mod natif (DLL) : il s'installe à la main seulement, après avoir lu l'avertissement".to_owned(),
            });
        }
        let bytes = std::fs::read(&path).map_err(|e| ModError::io(&path, &e))?;
        if sha256_hex(&bytes) != v.archive {
            return Err(ModError::Signature {
                id: id.to_owned(),
                reason: format!("archive {} altérée dans le dépôt", path.display()),
            });
        }
        let dir = profile.mods_dir();
        std::fs::create_dir_all(&dir).map_err(|e| ModError::io(&dir, &e))?;
        for (old_id, _, old_path) in profile.installed() {
            if old_id == id {
                let _ = if old_path.is_dir() {
                    std::fs::remove_dir_all(&old_path)
                } else {
                    std::fs::remove_file(&old_path)
                };
            }
        }
        let out = dir.join(format!("{id}-{}.semod", v.version));
        std::fs::write(&out, &bytes).map_err(|e| ModError::io(&out, &e))?;
        self.entry_mut(id).downloads += 1;
        self.save()?;
        Ok(out)
    }

    /// Installe tous les mods d'un modpack (code court) dans un profil. Renvoie les lignes
    /// du journal.
    ///
    /// # Errors
    /// Code inconnu, mod absent, empreinte différente de celle épinglée.
    pub fn install_pack(&mut self, code: &str, profile: &Profile) -> Result<Vec<String>, ModError> {
        let pack = self.pack(code)?.clone();
        let mut journal = vec![format!(
            "modpack « {} » ({}) : {} mod(s)",
            pack.name,
            pack.short_code(),
            pack.mods.len()
        )];
        for entry in &pack.mods {
            let v = self.find_version(&entry.id, Some(&entry.version))?;
            if v.files_hash != entry.files_hash {
                return Err(ModError::Signature {
                    id: entry.id.clone(),
                    reason: format!(
                        "empreinte {} différente de celle du modpack ({})",
                        v.files_hash, entry.files_hash
                    ),
                });
            }
            self.install(&entry.id, Some(&entry.version), profile)?;
            journal.push(format!("installé : {} {}", entry.id, entry.version));
        }
        Ok(journal)
    }

    /// Mises à jour disponibles pour un profil : (id, version installée, nouvelle, journal).
    #[must_use]
    pub fn updates(&self, profile: &Profile) -> Vec<(String, String, String, String)> {
        profile
            .installed()
            .into_iter()
            .filter_map(|(id, version, _)| {
                let m = self.index.mods.iter().find(|m| m.id == id)?;
                let last = m.latest()?;
                let newer = match (
                    crate::manifest::lenient_version(&last.version),
                    crate::manifest::lenient_version(&version),
                ) {
                    (Some(a), Some(b)) => a > b,
                    _ => false,
                };
                newer.then(|| {
                    let log = m
                        .versions
                        .iter()
                        .filter(|v| {
                            crate::manifest::lenient_version(&v.version)
                                .zip(crate::manifest::lenient_version(&version))
                                .is_some_and(|(a, b)| a > b)
                        })
                        .map(|v| format!("{} : {}", v.version, v.changelog))
                        .collect::<Vec<_>>()
                        .join(" ; ");
                    (id, version, last.version.clone(), log)
                })
            })
            .collect()
    }

    /// Met à jour tous les mods d'un profil ; renvoie le journal.
    ///
    /// # Errors
    /// Installation impossible.
    pub fn update_all(&mut self, profile: &Profile) -> Result<Vec<String>, ModError> {
        let mut journal = Vec::new();
        for (id, from, to, log) in self.updates(profile) {
            self.install(&id, Some(&to), profile)?;
            journal.push(format!("{id} : {from} → {to} ({log})"));
        }
        Ok(journal)
    }
}

fn fill_card(entry: &mut RegistryMod, m: &ModManifest) {
    entry.native = m.is_native();
    entry.name.clone_from(&m.name);
    entry.description.clone_from(&m.description);
    entry.authors.clone_from(&m.authors);
    entry.tags.clone_from(&m.tags);
    entry.license.clone_from(&m.license);
    entry.game.clone_from(&m.compat.game);
}

/// Profil de mods d'un joueur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Nom.
    pub name: String,
    /// Dossier du profil.
    pub dir: PathBuf,
}

impl Profile {
    /// Dossier des mods du profil (à passer au client avec `--mods`).
    #[must_use]
    pub fn mods_dir(&self) -> PathBuf {
        self.dir.join("mods")
    }

    /// Mods installés : (id, version, chemin).
    #[must_use]
    pub fn installed(&self) -> Vec<(String, String, PathBuf)> {
        find_mods(&self.mods_dir())
            .into_iter()
            .filter_map(|p| {
                let m = if p.is_dir() {
                    ModManifest::load(&p).ok()?
                } else {
                    read_archive_manifest(&p)?
                };
                Some((m.id, m.mod_version, p))
            })
            .collect()
    }
    /// Désinstalle un mod du profil (effet au prochain lancement : les mods se chargent au
    /// démarrage). Renvoie le chemin retiré.
    ///
    /// # Errors
    /// Mod absent du profil (la liste des mods installés est donnée), suppression impossible.
    pub fn uninstall(&self, id: &str) -> Result<PathBuf, ModError> {
        let installed = self.installed();
        let Some((_, _, path)) = installed.iter().find(|(i, _, _)| i == id) else {
            return Err(ModError::Refused {
                id: id.to_owned(),
                reason: format!(
                    "pas installé dans le profil « {} » ; mods installés : {}",
                    self.name,
                    if installed.is_empty() {
                        "aucun".to_owned()
                    } else {
                        installed
                            .iter()
                            .map(|(i, _, _)| i.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                ),
            });
        };
        let res = if path.is_dir() {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        };
        res.map_err(|e| ModError::io(path, &e))?;
        Ok(path.clone())
    }

    /// Installe une archive `.semod` venue d'une source de confiance (Steam Workshop) : le
    /// mod doit être **signé** et sans code natif ; l'ancienne version est remplacée.
    /// Renvoie (id, version, chemin installé, `true` si le profil a changé).
    ///
    /// # Errors
    /// Archive illisible, non signée ou altérée, mod natif, écriture impossible.
    pub fn install_verified(
        &self,
        archive: &Path,
    ) -> Result<(String, String, PathBuf, bool), ModError> {
        let pkg = ModPackage::open(archive, &self.dir.join("cache"))?;
        let id = pkg.id().to_owned();
        if !matches!(pkg.signature, SignatureState::Signed(_)) {
            return Err(ModError::Signature {
                id,
                reason: format!(
                    "{} n'est pas signé : seuls les mods signés s'installent depuis le Workshop",
                    archive.display()
                ),
            });
        }
        if pkg.manifest.is_native() {
            return Err(ModError::Refused {
                id,
                reason: "mod natif (DLL) : il s'installe à la main seulement, après avoir lu l'avertissement".to_owned(),
            });
        }
        let version = pkg.manifest.mod_version.clone();
        let dir = self.mods_dir();
        std::fs::create_dir_all(&dir).map_err(|e| ModError::io(&dir, &e))?;
        let out = dir.join(format!("{id}-{version}.semod"));
        let bytes = std::fs::read(archive).map_err(|e| ModError::io(archive, &e))?;
        if std::fs::read(&out).is_ok_and(|b| b == bytes) {
            return Ok((id, version, out, false));
        }
        for (old, _, path) in self.installed() {
            if old == id && path != out {
                let _ = if path.is_dir() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
            }
        }
        std::fs::write(&out, &bytes).map_err(|e| ModError::io(&out, &e))?;
        Ok((id, version, out, true))
    }

    /// Synchronise les objets du Steam Workshop (dossiers posés par Steam, voir
    /// `se_platform::Platform::workshop_items`) dans le profil : chaque archive `.semod`
    /// signée est installée. Un objet refusé n'arrête pas les autres. Renvoie le journal
    /// (les mods déjà à jour n'y figurent pas).
    #[must_use]
    pub fn sync_workshop(&self, folders: &[(u64, PathBuf)]) -> Vec<String> {
        let mut journal = Vec::new();
        for (item, folder) in folders {
            let archives: Vec<PathBuf> = std::fs::read_dir(folder)
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.path())
                        .filter(|p| p.extension().is_some_and(|x| x == crate::MOD_EXTENSION))
                        .collect()
                })
                .unwrap_or_default();
            if archives.is_empty() {
                journal.push(format!(
                    "Workshop {item} : aucune archive .semod dans {}",
                    folder.display()
                ));
            }
            for a in archives {
                match self.install_verified(&a) {
                    Ok((id, version, _, true)) => {
                        journal.push(format!("Workshop {item} : {id} {version} installé"));
                    }
                    Ok((_, _, _, false)) => {}
                    Err(e) => journal.push(format!("Workshop {item} refusé : {e}")),
                }
            }
        }
        journal
    }
}

fn read_archive_manifest(path: &Path) -> Option<ModManifest> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(file).ok()?;
    let mut entry = zip.by_name(crate::manifest::MOD_MANIFEST).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    ModManifest::from_toml(&text, &path.display().to_string()).ok()
}

/// Profils d'un jeu (`<racine>/profils/<nom>/`), le profil actif est noté dans `actif.txt`.
#[derive(Debug, Clone)]
pub struct Profiles {
    root: PathBuf,
}

impl Profiles {
    /// Profils rangés sous `root/profils`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.join(PROFILES_DIR),
        }
    }

    /// Noms des profils existants.
    #[must_use]
    pub fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Profil (créé s'il n'existe pas).
    ///
    /// # Errors
    /// Nom invalide, dossier impossible à créer.
    pub fn get(&self, name: &str) -> Result<Profile, ModError> {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(ModError::Refused {
                id: name.to_owned(),
                reason: "nom de profil invalide : lettres, chiffres, - et _ seulement".to_owned(),
            });
        }
        let dir = self.root.join(name);
        std::fs::create_dir_all(dir.join("mods")).map_err(|e| ModError::io(&dir, &e))?;
        Ok(Profile {
            name: name.to_owned(),
            dir,
        })
    }

    /// Profil actif (défaut : [`DEFAULT_PROFILE`]).
    ///
    /// # Errors
    /// Dossier impossible à créer.
    pub fn active(&self) -> Result<Profile, ModError> {
        let name = std::fs::read_to_string(self.root.join("actif.txt"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();
        self.get(if name.is_empty() {
            DEFAULT_PROFILE
        } else {
            &name
        })
    }

    /// Change le profil actif.
    ///
    /// # Errors
    /// Nom invalide, écriture impossible.
    pub fn set_active(&self, name: &str) -> Result<Profile, ModError> {
        let profile = self.get(name)?;
        let path = self.root.join("actif.txt");
        std::fs::write(&path, name).map_err(|e| ModError::io(&path, &e))?;
        Ok(profile)
    }
}
