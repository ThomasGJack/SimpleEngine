//! Système de fichiers virtuel en couches.
//!
//! Le `.sepak` (extrait dans le cache) reste intact : c'est la couche de base. Chaque mod
//! se pose par-dessus dans l'ordre des dépendances :
//!
//! - `assets/<chemin>` : fichier ajouté, ou remplacé si l'asset de base est marqué
//!   remplaçable par le créateur du jeu (sinon le mod est refusé) ;
//! - `patches/<chemin>.patch` : JSON Merge Patch du fichier `<chemin>` (JSON ou TOML) ;
//! - `patches/<chemin>.jsonpatch` : JSON Patch (RFC 6902).
//!
//! Le résultat est écrit une fois dans un dossier du cache (liens physiques vers la base
//! quand c'est possible), réutilisé tant que les mods ne changent pas.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use se_build::ModsSettings;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::ModError;
use crate::manifest::{MOD_EXTENSION, MOD_MANIFEST};
use crate::order::{LoadOrder, load_order};
use crate::package::{ModPackage, SignatureState};
use crate::patch::{diff_paths, json_patch, json_to_toml, merge_patch, overlaps, toml_to_json};

/// Suffixe d'un JSON Merge Patch dans `patches/`.
pub const MERGE_PATCH_SUFFIX: &str = ".patch";
/// Suffixe d'un JSON Patch (RFC 6902) dans `patches/`.
pub const JSON_PATCH_SUFFIX: &str = ".jsonpatch";
/// Marqueur d'une couche écrite en entier.
const OVERLAY_MARKER: &str = ".mods-ok";

/// Jeu sur lequel les mods se posent.
#[derive(Debug, Clone)]
pub struct GameInfo {
    /// Identifiant du jeu (`[compat] game`).
    pub game_id: String,
    /// Version du jeu.
    pub game_version: String,
    /// Ce que le créateur a ouvert.
    pub mods: ModsSettings,
}

impl GameInfo {
    /// Depuis un projet `.seproj`.
    #[must_use]
    pub fn from_project(project: &se_build::ProjectFile) -> Self {
        Self {
            game_id: project.game_id(),
            game_version: project.game_version.clone(),
            mods: project.mods.clone(),
        }
    }
}

/// Réglages du chargement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadPolicy {
    /// Accepte les mods non signés (solo : oui ; multijoueur : non par défaut).
    pub allow_unsigned: bool,
}

impl Default for LoadPolicy {
    fn default() -> Self {
        Self {
            allow_unsigned: true,
        }
    }
}

/// Ce qu'un mod a changé.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModLayer {
    /// Identifiant.
    pub id: String,
    /// Version.
    pub version: String,
    /// Empreinte des fichiers.
    pub files_hash: String,
    /// Fichiers ajoutés.
    pub added: Vec<String>,
    /// Assets remplacés.
    pub replaced: Vec<String>,
    /// Fichiers patchés.
    pub patched: Vec<String>,
}

/// Mod refusé et pourquoi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedMod {
    /// Identifiant (ou nom du fichier si le manifeste est illisible).
    pub id: String,
    /// Raison lisible.
    pub reason: String,
}

/// Résultat de l'activation des mods.
#[derive(Debug, Clone)]
pub struct ModsActivation {
    /// Dossier des assets vus par le jeu (base + mods).
    pub assets: PathBuf,
    /// Mods actifs, dans l'ordre de chargement.
    pub active: Vec<ModLayer>,
    /// Mods refusés.
    pub refused: Vec<RefusedMod>,
    /// `true` si la couche existait déjà dans le cache.
    pub reused: bool,
    /// Phase 87 : paquets des mods actifs (scripts Luau à charger) et leur ordre.
    pub packages: Vec<ModPackage>,
    /// Ordre de chargement des mods actifs.
    pub order: LoadOrder,
}

impl ModsActivation {
    /// Résumé d'une ligne pour la console.
    #[must_use]
    pub fn summary(&self) -> String {
        let count = |f: fn(&ModLayer) -> usize| self.active.iter().map(f).sum::<usize>();
        format!(
            "mods : {} actif(s) [{}], {} asset(s) remplacé(s), {} fichier(s) ajouté(s), {} patch(s), {} refusé(s)",
            self.active.len(),
            self.active
                .iter()
                .map(|m| format!("{} {}", m.id, m.version))
                .collect::<Vec<_>>()
                .join(", "),
            count(|m| m.replaced.len()),
            count(|m| m.added.len()),
            count(|m| m.patched.len()),
            self.refused.len()
        )
    }
}

/// Mods trouvés dans un dossier `mods/` : dossiers avec `mod.toml` et archives `.semod`.
#[must_use]
pub fn find_mods(mods_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(mods_dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            (p.is_dir() && p.join(MOD_MANIFEST).is_file())
                || p.extension().and_then(|e| e.to_str()) == Some(MOD_EXTENSION)
        })
        .collect();
    found.sort();
    found
}

/// Ouvre les mods de `mods_dir` et les pose sur les assets `base` du jeu ; la couche est
/// écrite dans `cache`. Les mods invalides sont refusés un par un avec leur raison.
///
/// # Errors
/// Conflit de patchs entre deux mods sans lien (le lancement est bloqué), dépendances en
/// boucle, cache impossible à écrire.
pub fn activate(
    base: &Path,
    game: &GameInfo,
    mods_dir: &Path,
    cache: &Path,
    policy: LoadPolicy,
) -> Result<ModsActivation, ModError> {
    let mut refused = Vec::new();
    let mut packages = Vec::new();
    if !game.mods.enabled {
        for path in find_mods(mods_dir) {
            refused.push(RefusedMod {
                id: file_label(&path),
                reason: "ce jeu n'accepte pas de mods ([mods] enabled = false)".to_owned(),
            });
        }
        return Ok(ModsActivation {
            assets: base.to_path_buf(),
            active: Vec::new(),
            refused,
            reused: true,
            packages: Vec::new(),
            order: load_order(&[])?,
        });
    }
    for path in find_mods(mods_dir) {
        match open_checked(&path, game, cache, policy) {
            Ok(p) => packages.push(p),
            Err(e) => refused.push(RefusedMod {
                id: file_label(&path),
                reason: e.to_string(),
            }),
        }
    }
    let (packages, order) = settle_dependencies(packages, &mut refused)?;
    let mut fs = Layers::new(base)?;
    let mut active = Vec::new();
    for id in &order.ids {
        let Some(pkg) = packages.iter().find(|p| p.id() == id) else {
            continue;
        };
        match fs.apply(pkg, &game.mods, &order) {
            Ok(layer) => active.push(layer),
            Err(e @ ModError::Conflict { .. }) => return Err(e),
            Err(e) => refused.push(RefusedMod {
                id: id.clone(),
                reason: e.to_string(),
            }),
        }
    }
    let kept: Vec<ModPackage> = packages
        .into_iter()
        .filter(|p| active.iter().any(|a| a.id == p.id()))
        .collect();
    let order = load_order(&kept.iter().map(|p| &p.manifest).collect::<Vec<_>>())?;
    if active.is_empty() {
        return Ok(ModsActivation {
            assets: base.to_path_buf(),
            active,
            refused,
            reused: true,
            packages: kept,
            order,
        });
    }
    let (assets, reused) = fs.materialize(cache, &active)?;
    Ok(ModsActivation {
        assets,
        active,
        refused,
        reused,
        packages: kept,
        order,
    })
}

fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn open_checked(
    path: &Path,
    game: &GameInfo,
    cache: &Path,
    policy: LoadPolicy,
) -> Result<ModPackage, ModError> {
    let pkg = ModPackage::open(path, &cache.join("semod"))?;
    pkg.manifest.check_compat(
        &game.game_id,
        &game.game_version,
        se_build::engine_version(),
    )?;
    if pkg.signature == SignatureState::Unsigned && !policy.allow_unsigned {
        return Err(ModError::Signature {
            id: pkg.id().to_owned(),
            reason: "mod non signé : refusé ici (seuls les mods signés et vérifiés sont acceptés)"
                .to_owned(),
        });
    }
    Ok(pkg)
}

/// Retire les mods dont une dépendance manque ou a la mauvaise version, puis calcule l'ordre.
fn settle_dependencies(
    mut packages: Vec<ModPackage>,
    refused: &mut Vec<RefusedMod>,
) -> Result<(Vec<ModPackage>, LoadOrder), ModError> {
    loop {
        let ids: BTreeMap<String, String> = packages
            .iter()
            .map(|p| (p.id().to_owned(), p.manifest.mod_version.clone()))
            .collect();
        let problem = |dep: &String, req: &String| -> Option<String> {
            match ids.get(dep) {
                None => Some(format!("dépend de « {dep} » {req}, absent ou refusé")),
                Some(v) => {
                    let bad = semver::VersionReq::parse(req)
                        .ok()
                        .zip(crate::manifest::lenient_version(v))
                        .is_some_and(|(r, v)| !r.matches(&v));
                    bad.then(|| format!("dépend de « {dep} » {req}, installé : {v}"))
                }
            }
        };
        let broken = packages.iter().position(|p| {
            p.manifest
                .dependencies
                .iter()
                .any(|(d, r)| problem(d, r).is_some())
        });
        let Some(i) = broken else { break };
        let pkg = packages.remove(i);
        let reasons: Vec<String> = pkg
            .manifest
            .dependencies
            .iter()
            .filter_map(|(d, r)| problem(d, r))
            .collect();
        refused.push(RefusedMod {
            id: pkg.id().to_owned(),
            reason: reasons.join(" ; "),
        });
    }
    let manifests: Vec<_> = packages.iter().map(|p| &p.manifest).collect();
    let order = load_order(&manifests)?;
    Ok((packages, order))
}

/// Provenance d'un fichier de la vue finale.
#[derive(Debug, Clone)]
enum Source {
    Base,
    Mod { path: PathBuf },
    Patched { bytes: Vec<u8> },
}

struct Layers {
    base: PathBuf,
    base_files: std::collections::BTreeSet<String>,
    files: BTreeMap<String, Source>,
    /// Fichier → mod qui l'a ajouté (pour les remplacements entre mods).
    owner: BTreeMap<String, String>,
    /// (fichier, pointeur) → mod qui a modifié la clé.
    touched: Vec<(String, String, String)>,
}

fn is_toml(path: &str) -> bool {
    [
        ".toml",
        ".seres",
        ".seproj",
        ".seserver",
        ".sebrain",
        ".setalk",
    ]
    .iter()
    .any(|ext| path.ends_with(ext))
}

impl Layers {
    fn new(base: &Path) -> Result<Self, ModError> {
        let list = se_build::pak::list_files(base).map_err(|e| ModError::io(base, &e))?;
        Ok(Self {
            base: base.to_path_buf(),
            base_files: list.iter().cloned().collect(),
            files: list.into_iter().map(|f| (f, Source::Base)).collect(),
            owner: BTreeMap::new(),
            touched: Vec::new(),
        })
    }

    fn read(&self, rel: &str) -> Result<Vec<u8>, ModError> {
        match self.files.get(rel) {
            Some(Source::Base) => {
                let p = self.base.join(rel);
                std::fs::read(&p).map_err(|e| ModError::io(&p, &e))
            }
            Some(Source::Mod { path, .. }) => {
                std::fs::read(path).map_err(|e| ModError::io(path, &e))
            }
            Some(Source::Patched { bytes }) => Ok(bytes.clone()),
            None => Err(ModError::Io {
                path: rel.to_owned(),
                reason: "fichier absent".to_owned(),
            }),
        }
    }

    /// Pose un mod ; tout ou rien (rien n'est changé si le mod est refusé).
    fn apply(
        &mut self,
        pkg: &ModPackage,
        rules: &ModsSettings,
        order: &LoadOrder,
    ) -> Result<ModLayer, ModError> {
        let id = pkg.id().to_owned();
        let refuse = |reason: String| ModError::Refused {
            id: id.clone(),
            reason,
        };
        let mut layer = ModLayer {
            id: id.clone(),
            version: pkg.manifest.mod_version.clone(),
            files_hash: pkg.files_hash.clone(),
            ..ModLayer::default()
        };
        // Phase 87 : une conversion totale passe outre les listes, si le créateur l'autorise.
        let total = pkg.manifest.total_conversion;
        if total && !rules.total_conversion {
            return Err(refuse(
                "conversion totale refusée : le créateur du jeu ne l'autorise pas ([mods] total_conversion = false)".to_owned(),
            ));
        }
        let mut new_files: BTreeMap<String, Source> = BTreeMap::new();
        let mut new_owner = Vec::new();
        let mut new_touched = Vec::new();
        let files = pkg.files()?;
        for rel in files.iter().filter_map(|f| f.strip_prefix("assets/")) {
            let source = Source::Mod {
                path: pkg.root.join("assets").join(rel),
            };
            if self.base_files.contains(rel) {
                if !total && !rules.is_replaceable(rel) {
                    return Err(refuse(format!(
                        "l'asset « {rel} » n'est pas remplaçable (le créateur du jeu ne l'a pas ouvert) ; assets remplaçables : {}",
                        if rules.replaceable.is_empty() {
                            "aucun".to_owned()
                        } else {
                            rules.replaceable.join(", ")
                        }
                    )));
                }
                layer.replaced.push(rel.to_owned());
            } else if let Some(other) = self.owner.get(rel) {
                if !order.depends_on(&id, other) {
                    return Err(refuse(format!(
                        "« {rel} » appartient déjà au mod « {other} » : déclarez-le en dépendance pour le remplacer"
                    )));
                }
                layer.replaced.push(rel.to_owned());
            } else {
                layer.added.push(rel.to_owned());
                new_owner.push(rel.to_owned());
            }
            new_files.insert(rel.to_owned(), source);
        }
        for patch in files.iter().filter_map(|f| f.strip_prefix("patches/")) {
            let (target, merge) = if let Some(t) = patch.strip_suffix(MERGE_PATCH_SUFFIX) {
                (t, true)
            } else if let Some(t) = patch.strip_suffix(JSON_PATCH_SUFFIX) {
                (t, false)
            } else {
                return Err(refuse(format!(
                    "patches/{patch} : suffixe attendu « {MERGE_PATCH_SUFFIX} » (JSON Merge Patch) ou « {JSON_PATCH_SUFFIX} » (JSON Patch)"
                )));
            };
            let patch_err = |reason: String| ModError::Patch {
                id: id.clone(),
                file: format!("patches/{patch}"),
                reason,
            };
            let from_base = self.base_files.contains(target);
            if from_base && !total && !rules.is_patchable(target) {
                return Err(refuse(format!(
                    "« {target} » n'est pas moddable (le créateur du jeu ne l'a pas ouvert) ; données moddables : {}",
                    if rules.data.is_empty() && rules.prefabs.is_empty() {
                        "aucune".to_owned()
                    } else {
                        [rules.data.clone(), rules.prefabs.clone()]
                            .concat()
                            .join(", ")
                    }
                )));
            }
            let current = match new_files.get(target) {
                Some(Source::Patched { bytes }) => bytes.clone(),
                Some(Source::Mod { path, .. }) => {
                    std::fs::read(path).map_err(|e| ModError::io(path, &e))?
                }
                _ if self.files.contains_key(target) => self.read(target)?,
                _ => {
                    return Err(patch_err(format!(
                        "fichier cible « {target} » introuvable dans le jeu ni dans les mods chargés avant"
                    )));
                }
            };
            let text = String::from_utf8(current)
                .map_err(|_| patch_err("cible non textuelle".to_owned()))?;
            let toml = is_toml(target);
            let before = if toml {
                toml_to_json(&text)
            } else {
                serde_json::from_str(&text).map_err(|e| e.to_string())
            }
            .map_err(|e| patch_err(format!("cible « {target} » illisible : {e}")))?;
            let path = pkg.root.join("patches").join(patch);
            let patch_text = std::fs::read_to_string(&path).map_err(|e| ModError::io(&path, &e))?;
            let patch_value: Value = serde_json::from_str(&patch_text)
                .map_err(|e| patch_err(format!("JSON invalide : {e}")))?;
            let mut after = before.clone();
            if merge {
                merge_patch(&mut after, &patch_value);
            } else {
                json_patch(&mut after, &patch_value).map_err(patch_err)?;
            }
            let changed = diff_paths(&before, &after);
            if !total && (target.ends_with(".sescene") || target.ends_with(".seprefab")) {
                check_components(&before, &after, &changed, rules).map_err(&refuse)?;
            }
            for pointer in changed {
                if let Some((_, _, other)) = self.touched.iter().find(|(f, p, m)| {
                    f == target && overlaps(p, &pointer) && !order.related(m, &id)
                }) {
                    return Err(ModError::Conflict {
                        first: other.clone(),
                        second: id.clone(),
                        file: target.to_owned(),
                        pointer,
                    });
                }
                new_touched.push((target.to_owned(), pointer, id.clone()));
            }
            let bytes = if toml {
                json_to_toml(&after).map_err(patch_err)?.into_bytes()
            } else {
                serde_json::to_vec_pretty(&after).unwrap_or_default()
            };
            new_files.insert(target.to_owned(), Source::Patched { bytes });
            layer.patched.push(target.to_owned());
        }
        for rel in new_owner {
            self.owner.insert(rel, id.clone());
        }
        self.files.extend(new_files);
        self.touched.extend(new_touched);
        Ok(layer)
    }

    /// Écrit la vue finale dans le cache (réutilisée si les mods n'ont pas changé).
    fn materialize(&self, cache: &Path, active: &[ModLayer]) -> Result<(PathBuf, bool), ModError> {
        let mut hasher = Sha256::new();
        hasher.update(self.base.display().to_string().as_bytes());
        for f in &self.base_files {
            hasher.update(f.as_bytes());
            let len = std::fs::metadata(self.base.join(f)).map_or(0, |m| m.len());
            hasher.update(len.to_le_bytes());
        }
        for m in active {
            hasher.update(m.id.as_bytes());
            hasher.update(m.files_hash.as_bytes());
        }
        let digest = hasher.finalize();
        let name: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        let dir = cache.join("couches").join(name);
        if dir.join(OVERLAY_MARKER).exists() {
            return Ok((dir, true));
        }
        let _ = std::fs::remove_dir_all(&dir);
        for (rel, source) in &self.files {
            let dest = dir.join(rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| ModError::io(parent, &e))?;
            }
            match source {
                Source::Base => {
                    let src = self.base.join(rel);
                    if std::fs::hard_link(&src, &dest).is_err() {
                        std::fs::copy(&src, &dest).map_err(|e| ModError::io(&src, &e))?;
                    }
                }
                Source::Mod { path, .. } => {
                    std::fs::copy(path, &dest).map_err(|e| ModError::io(path, &e))?;
                }
                Source::Patched { bytes } => {
                    std::fs::write(&dest, bytes).map_err(|e| ModError::io(&dest, &e))?;
                }
            }
        }
        std::fs::write(dir.join(OVERLAY_MARKER), "ok").map_err(|e| ModError::io(&dir, &e))?;
        Ok((dir, false))
    }
}

/// Dans une scène ou un prefab, les composants ajoutés ou modifiés doivent être moddables.
fn check_components(
    before: &Value,
    after: &Value,
    changed: &[String],
    rules: &ModsSettings,
) -> Result<(), String> {
    let mut names = std::collections::BTreeSet::new();
    for pointer in changed {
        let tokens: Vec<&str> = pointer.split('/').skip(1).collect();
        match tokens.as_slice() {
            // Entité ajoutée ou retirée : tous ses composants.
            ["entities", i] => {
                for doc in [after, before] {
                    if let Some(c) = doc
                        .pointer(&format!("/entities/{i}/components"))
                        .and_then(Value::as_object)
                    {
                        names.extend(c.keys().cloned());
                    }
                }
            }
            ["entities", _, "components", name, ..] | ["components", name, ..] => {
                names.insert((*name).replace("~1", "/").replace("~0", "~"));
            }
            _ => {}
        }
    }
    let closed: Vec<String> = names
        .into_iter()
        .filter(|n| !rules.is_component_moddable(n))
        .collect();
    if closed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "composant(s) non moddable(s) : {} ; composants moddables : {}",
            closed.join(", "),
            if rules.components.is_empty() {
                "aucun".to_owned()
            } else {
                rules.components.join(", ")
            }
        ))
    }
}
