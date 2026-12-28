//! Identité stable des assets (phase 133).
//!
//! Chaque asset a, à côté de lui, une petite fiche texte `<fichier>.semeta` (TOML) avec un
//! identifiant qui ne change jamais, son dernier chemin connu, ses anciens chemins et ses
//! réglages d'import. Les scènes et les scripts continuent d'écrire des chemins ; quand un
//! chemin n'existe plus, [`asset_path`] retrouve le fichier déplacé grâce aux fiches.
//! `id:<identifiant>` est accepté partout où un chemin l'est.
//!
//! Ce module ne fait que **lire** : l'écriture des fiches et la réécriture des liens sont
//! dans `se_assetpipe::ids`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Extension des fiches d'asset.
pub const META_EXTENSION: &str = "semeta";
/// Version actuelle du format `.semeta`.
pub const META_VERSION: u32 = 1;
/// Préfixe d'une référence par identifiant (`id:0123456789abcdef`).
pub const ASSET_ID_PREFIX: &str = "id:";
/// Index compact embarqué dans un jeu distribué, à la place des fiches.
pub const ASSET_INDEX_FILE: &str = "asset_index.json";
/// Anciens chemins gardés par fiche (les plus récents).
pub const MAX_FORMER_PATHS: usize = 32;

/// Extensions suivies : les fichiers qu'une scène, un prefab ou un script désigne par son
/// chemin. Les fichiers à nom fixe (`input.toml`, `*.seserver`…) n'ont pas de fiche.
pub const TRACKED_EXTENSIONS: &[&str] = &[
    "png",
    "jpg",
    "jpeg",
    "hdr",
    "ktx2",
    "cube",
    "ogg",
    "wav",
    "glb",
    "setree",
    "ttf",
    "otf",
    "luau",
    "seflow",
    "wgsl",
    "psd",
    "ase",
    "aseprite",
    "fbx",
    "blend",
    "sescene",
    "seprefab",
    "sesprite",
    "seanim",
    "sepalette",
    "seanimgraph",
    "seclip",
    "seface",
    "sefigure",
    "secharacter",
    "secine",
    "setrail",
    "seproc",
    "sepatine",
    "sebrain",
    "sedemo",
    "setalk",
    "sevehicle",
];
/// Suffixes doubles suivis (poids des mini IA et des modèles de dialogue).
const TRACKED_SUFFIXES: &[&str] = &[".sebrain.bin", ".setalk.bin"];
/// Dossiers organisés par le moteur lui-même (une ressource se déplace en entier).
const UNTRACKED_DIRS: &[&str] = &["resources", "i18n"];

/// Réglages d'import d'un asset (section `[import]` de sa fiche).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ImportSettings {
    /// Compression au build : `auto`, `compressed` (ou `bc7`, son ancien nom) ou `png`
    /// (absent : réglage du projet). Le format vient de la machine visée.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compress: Option<String>,
    /// Plus grand côté au build, en pixels : l'image est réduite si elle dépasse.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_size: Option<u32>,
    /// Filtrage 2D : `nearest` ou `linear` (absent : réglage du projet).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// Fichier `.psd` : un PNG par calque visible au lieu d'une image aplatie.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub layers: bool,
}

impl ImportSettings {
    /// `true` si rien n'est réglé (section omise à l'écriture).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Valeur inconnue, avec celles qui sont acceptées.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(c) = &self.compress
            && !["auto", "compressed", "bc7", "png"].contains(&c.as_str())
        {
            return Err(format!(
                "compress « {c} » inconnu ; valeurs : auto, compressed, png"
            ));
        }
        if let Some(f) = &self.filter
            && !["nearest", "linear"].contains(&f.as_str())
        {
            return Err(format!(
                "filter « {f} » inconnu ; valeurs : nearest, linear"
            ));
        }
        if let Some(m) = self.max_size
            && !(4..=16384).contains(&m)
        {
            return Err(format!("max_size {m} hors limites (4 à 16384 pixels)"));
        }
        Ok(())
    }
}

/// Dernier import d'un fichier source (`.psd`, `.ase`, `.fbx`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRecord {
    /// Empreinte de la source au moment de l'import.
    pub source_hash: String,
    /// Réglage `layers` utilisé.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub layers: bool,
    /// Fichiers produits, par nom d'origine (ils peuvent avoir été déplacés depuis).
    #[serde(default)]
    pub outputs: BTreeMap<String, ImportOutput>,
}

/// Fichier produit par un import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportOutput {
    /// Identifiant du fichier produit.
    pub id: String,
    /// Son empreinte juste après l'import : sert à voir une retouche faite à la main.
    pub hash: String,
}

/// Contenu d'une fiche `.semeta`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetMeta {
    /// Version du format ([`META_VERSION`]).
    pub version: u32,
    /// Identifiant stable (16 chiffres hexadécimaux).
    pub id: String,
    /// Dernier chemin connu, relatif aux assets : sert à voir qu'un fichier a bougé.
    pub path: String,
    /// Taille du contenu en octets.
    pub size: u64,
    /// Empreinte SHA-256 du contenu : retrouve un fichier déplacé sans sa fiche.
    pub hash: String,
    /// Anciens chemins, du plus ancien au plus récent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former: Vec<String>,
    /// Réglages d'import.
    #[serde(default, skip_serializing_if = "ImportSettings::is_default")]
    pub import: ImportSettings,
    /// Dernier import (fichiers sources seulement).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<ImportRecord>,
}

impl AssetMeta {
    /// Fiche d'un nouvel asset `path` de contenu `bytes`.
    #[must_use]
    pub fn new(path: &str, bytes: &[u8]) -> Self {
        let hash = content_hash(bytes);
        Self {
            version: META_VERSION,
            id: new_id(path, &hash, &BTreeSet::new()),
            path: path.to_owned(),
            size: bytes.len() as u64,
            hash,
            former: Vec::new(),
            import: ImportSettings::default(),
            imported: None,
        }
    }

    /// Lit une fiche ; `origin` sert aux messages d'erreur.
    ///
    /// # Errors
    /// TOML invalide, version inconnue ou identifiant mal formé.
    pub fn from_toml(text: &str, origin: &str) -> Result<Self, String> {
        let meta: Self =
            toml::from_str(text).map_err(|e| format!("fiche « {origin} » invalide : {e}"))?;
        if meta.version != META_VERSION {
            return Err(format!(
                "fiche « {origin} » en version {}, version lue : {META_VERSION}",
                meta.version
            ));
        }
        if !is_asset_id(&meta.id) {
            return Err(format!(
                "fiche « {origin} » : identifiant « {} » invalide (16 chiffres hexadécimaux attendus)",
                meta.id
            ));
        }
        meta.import
            .validate()
            .map_err(|e| format!("fiche « {origin} » : {e}"))?;
        Ok(meta)
    }

    /// Texte TOML de la fiche, déterministe.
    ///
    /// # Errors
    /// Sérialisation impossible.
    pub fn to_toml(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|e| format!("fiche de « {} » : {e}", self.path))
    }

    /// Enregistre un déplacement vers `path` (l'ancien chemin rejoint [`Self::former`]).
    pub fn moved_to(&mut self, path: &str) {
        if self.path == path {
            return;
        }
        let old = std::mem::replace(&mut self.path, path.to_owned());
        self.former.retain(|f| *f != old && f != path);
        self.former.push(old);
        let extra = self.former.len().saturating_sub(MAX_FORMER_PATHS);
        self.former.drain(..extra);
    }
}

/// `true` pour un identifiant d'asset bien formé (16 chiffres hexadécimaux minuscules).
#[must_use]
pub fn is_asset_id(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Chemin de la fiche de l'asset `rel` (`img/a.png` → `img/a.png.semeta`).
#[must_use]
pub fn meta_path(rel: &str) -> String {
    format!("{rel}.{META_EXTENSION}")
}

/// `true` si `rel` (chemin relatif aux assets) a une fiche.
#[must_use]
pub fn is_tracked(rel: &str) -> bool {
    let top = rel.split_once('/').map_or("", |(d, _)| d);
    if UNTRACKED_DIRS.contains(&top) {
        return false;
    }
    let lower = rel.to_ascii_lowercase();
    TRACKED_SUFFIXES.iter().any(|s| lower.ends_with(s))
        || lower
            .rsplit_once('.')
            .is_some_and(|(_, e)| TRACKED_EXTENSIONS.contains(&e))
}

/// Empreinte SHA-256 (hexadécimal) d'un contenu.
#[must_use]
pub fn content_hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn hash_path(path: &Path) -> Result<String, String> {
    let fail = |e: std::io::Error| format!("« {} » illisible : {e}", path.display());
    let mut file = std::fs::File::open(path).map_err(fail)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(fail)?;
    Ok(hex(&hasher.finalize()))
}

/// Identifiant d'un nouvel asset : tiré du chemin et du contenu, donc identique sur deux
/// machines qui ajoutent le même fichier ; `taken` évite les doublons.
fn new_id(rel: &str, hash: &str, taken: &BTreeSet<String>) -> String {
    let mut n = 0_u64;
    loop {
        let mut id = content_hash(format!("{rel}\n{hash}\n{n}").as_bytes());
        id.truncate(16);
        if !taken.contains(&id) {
            return id;
        }
        n += 1;
    }
}

/// Ce qui a changé pour un asset depuis sa dernière fiche.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetChange {
    /// Fiche à jour.
    None,
    /// Pas encore de fiche.
    New,
    /// Copie d'un asset (fiche copiée avec lui) : reçoit son propre identifiant.
    Copied,
    /// Fichier déplacé ou renommé.
    Moved {
        /// Chemin précédent.
        from: String,
    },
    /// Contenu modifié.
    Modified,
}

/// Un asset vu par [`scan_assets`], avec la fiche qu'il devrait avoir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedAsset {
    /// Chemin actuel, relatif aux assets.
    pub path: String,
    /// Fiche à jour (à écrire si [`Self::change`] n'est pas `None`).
    pub meta: AssetMeta,
    /// Ce qui a changé.
    pub change: AssetChange,
    /// Fiche laissée à l'ancien emplacement, à supprimer une fois la nouvelle écrite.
    pub stale_meta: Option<String>,
}

/// Résultat d'un parcours du dossier des assets. Rien n'est écrit sur le disque.
#[derive(Debug, Clone, Default)]
pub struct AssetScan {
    /// Assets suivis, triés par chemin.
    pub assets: Vec<ScannedAsset>,
    /// Fiches dont le fichier a disparu : (chemin du fichier, fiche).
    pub lost: Vec<(String, AssetMeta)>,
    /// Fiches illisibles (jamais écrasées).
    pub errors: Vec<String>,
}

impl AssetScan {
    /// Déplacements : ancien chemin → nouveau chemin.
    #[must_use]
    pub fn moves(&self) -> BTreeMap<String, String> {
        self.assets
            .iter()
            .filter_map(|a| match &a.change {
                AssetChange::Moved { from } => Some((from.clone(), a.path.clone())),
                _ => None,
            })
            .collect()
    }

    /// Index de résolution correspondant.
    #[must_use]
    pub fn index(&self) -> AssetIndex {
        AssetIndex::new(self.assets.iter().map(|a| IndexEntry {
            id: a.meta.id.clone(),
            path: a.path.clone(),
            former: a.meta.former.clone(),
            filter: a.meta.import.filter.clone(),
        }))
    }
}

/// Précision d'un parcours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth {
    /// Assez pour résoudre les liens : le contenu n'est lu que pour retrouver un fichier
    /// déplacé sans sa fiche ; les fichiers sans fiche sont ignorés.
    Links,
    /// Tout : nouveaux fichiers et contenus modifiés compris.
    Full,
}

/// Empreintes déjà calculées, par chemin : (taille, date en ns, empreinte). Évite de relire
/// les gros fichiers inchangés.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct HashCache {
    files: BTreeMap<String, (u64, u128, String)>,
}

/// Cache local des empreintes, relatif aux assets (dossier caché, hors Git et hors build).
const HASH_CACHE_FILE: &str = ".simpleengine/asset_hashes.json";

struct Hasher<'a> {
    root: &'a Path,
    old: HashCache,
    new: HashCache,
}

impl<'a> Hasher<'a> {
    fn load(root: &'a Path) -> Self {
        let old = std::fs::read_to_string(root.join(HASH_CACHE_FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            root,
            old,
            new: HashCache::default(),
        }
    }

    fn hash(&mut self, rel: &str) -> Result<String, String> {
        if let Some((_, _, h)) = self.new.files.get(rel) {
            return Ok(h.clone());
        }
        let path = self.root.join(rel);
        let stamp = std::fs::metadata(&path).ok().and_then(|m| {
            let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some((m.len(), t.as_nanos()))
        });
        let known = self.old.files.get(rel);
        let hash = match (stamp, known) {
            (Some((len, time)), Some((l, t, h))) if len == *l && time == *t => h.clone(),
            _ => hash_path(&path)?,
        };
        if let Some((len, time)) = stamp {
            self.new
                .files
                .insert(rel.to_owned(), (len, time, hash.clone()));
        }
        Ok(hash)
    }

    /// Garde les empreintes pour la prochaine fois. Simple cache : un échec est sans effet.
    fn save(&self) {
        if self.new.files == self.old.files {
            return;
        }
        let path = self.root.join(HASH_CACHE_FILE);
        if let Some(dir) = path.parent()
            && std::fs::create_dir_all(dir).is_ok()
            && let Ok(text) = serde_json::to_string(&self.new)
        {
            let _ = crate::write_atomic(&path, text);
        }
    }
}

/// Fichiers suivis (avec leur taille) et fiches présentes.
#[derive(Default)]
struct Listing {
    files: BTreeMap<String, u64>,
    metas: BTreeSet<String>,
}

fn list(root: &Path, dir: &Path, out: &mut Listing) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("dossier « {} » illisible : {e}", dir.display());
    for entry in std::fs::read_dir(dir).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            list(root, &path, out)?;
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if let Some(asset) = rel.strip_suffix(&format!(".{META_EXTENSION}")) {
            out.metas.insert(asset.to_owned());
        } else if is_tracked(&rel) {
            out.files
                .insert(rel, entry.metadata().map_or(0, |m| m.len()));
        }
    }
    Ok(())
}

/// Parcourt les assets de `root` : nouveaux fichiers, déplacements (avec ou sans leur
/// fiche), copies et contenus modifiés. Ne modifie ni les assets ni les fiches.
///
/// # Errors
/// Dossier ou fichier illisible.
pub fn scan_assets(root: &Path) -> Result<AssetScan, String> {
    scan(root, Depth::Full)
}

fn file_name(rel: &str) -> &str {
    rel.rsplit_once('/').map_or(rel, |(_, n)| n)
}

fn extension(rel: &str) -> String {
    file_name(rel)
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

#[allow(clippy::too_many_lines)]
fn scan(root: &Path, depth: Depth) -> Result<AssetScan, String> {
    let mut listing = Listing::default();
    list(root, root, &mut listing)?;
    let mut hasher = Hasher::load(root);
    let mut out = AssetScan::default();
    // Fiches lisibles, par emplacement ; une fiche illisible bloque son fichier.
    let mut metas: BTreeMap<String, AssetMeta> = BTreeMap::new();
    let mut blocked: BTreeSet<String> = BTreeSet::new();
    for at in &listing.metas {
        let rel = meta_path(at);
        let read = std::fs::read_to_string(root.join(&rel))
            .map_err(|e| format!("fiche « {rel} » illisible : {e}"))
            .and_then(|text| AssetMeta::from_toml(&text, &rel));
        match read {
            Ok(meta) => {
                metas.insert(at.clone(), meta);
            }
            Err(e) => {
                blocked.insert(at.clone());
                out.errors.push(e);
            }
        }
    }
    // Un identifiant porté par plusieurs fichiers : le fichier resté à sa place le garde,
    // sinon le premier par ordre alphabétique ; les autres sont des copies.
    let mut owner: BTreeMap<String, String> = BTreeMap::new();
    for (at, meta) in &metas {
        if !listing.files.contains_key(at) {
            continue;
        }
        let current = owner.entry(meta.id.clone()).or_insert_with(|| at.clone());
        if meta.path == *at {
            current.clone_from(at);
        }
    }
    let mut taken: BTreeSet<String> = metas.values().map(|m| m.id.clone()).collect();

    // Fiches orphelines dont l'identifiant n'est porté par aucun fichier présent.
    let mut lost: BTreeMap<String, AssetMeta> = metas
        .iter()
        .filter(|(at, m)| !listing.files.contains_key(*at) && !owner.contains_key(&m.id))
        .map(|(at, m)| (at.clone(), m.clone()))
        .collect();
    let mut bare: BTreeSet<String> = listing
        .files
        .keys()
        .filter(|f| !metas.contains_key(*f) && !blocked.contains(*f))
        .cloned()
        .collect();
    let mut found: BTreeMap<String, (String, AssetMeta)> = BTreeMap::new();
    // 1er passage : même contenu (même nom de préférence). 2e : même nom, unique des deux
    // côtés, contenu modifié entre-temps.
    for (at, meta) in &lost.clone() {
        let mut same: Vec<String> = Vec::new();
        for f in &bare {
            if extension(f) == extension(at)
                && listing.files.get(f) == Some(&meta.size)
                && hasher.hash(f)? == meta.hash
            {
                same.push(f.clone());
            }
        }
        let pick = same
            .iter()
            .find(|f| file_name(f) == file_name(at))
            .or_else(|| same.first());
        if let Some(f) = pick {
            bare.remove(f);
            lost.remove(at);
            found.insert(f.clone(), (at.clone(), meta.clone()));
        }
    }
    for (at, meta) in &lost.clone() {
        let name = file_name(at);
        let mut candidates = bare.iter().filter(|f| file_name(f) == name);
        let rivals = lost.keys().filter(|l| file_name(l) == name).count();
        if let (Some(f), None, 1) = (candidates.next().cloned(), candidates.next(), rivals) {
            bare.remove(&f);
            lost.remove(at);
            found.insert(f, (at.clone(), meta.clone()));
        }
    }

    for (rel, size) in &listing.files {
        if blocked.contains(rel) {
            continue;
        }
        let (mut meta, mut change, stale_meta) = if let Some(meta) = metas.get(rel) {
            if owner.get(&meta.id) == Some(rel) {
                (meta.clone(), AssetChange::None, None)
            } else {
                let mut copy = meta.clone();
                copy.id = new_id(rel, &meta.hash, &taken);
                taken.insert(copy.id.clone());
                copy.path.clone_from(rel);
                copy.former.clear();
                (copy, AssetChange::Copied, None)
            }
        } else if let Some((at, meta)) = found.get(rel) {
            (meta.clone(), AssetChange::None, Some(meta_path(at)))
        } else if depth == Depth::Full {
            let hash = hasher.hash(rel)?;
            let id = new_id(rel, &hash, &taken);
            taken.insert(id.clone());
            let meta = AssetMeta {
                version: META_VERSION,
                id,
                path: rel.clone(),
                size: *size,
                hash,
                former: Vec::new(),
                import: ImportSettings::default(),
                imported: None,
            };
            (meta, AssetChange::New, None)
        } else {
            continue;
        };
        if meta.path != *rel {
            // `path` peut manquer un déplacement fait par un autre outil : la fiche elle-même
            // a pu être posée ailleurs entre-temps.
            let from = meta.path.clone();
            meta.moved_to(rel);
            change = AssetChange::Moved { from };
        }
        if depth == Depth::Full {
            let hash = hasher.hash(rel)?;
            if hash != meta.hash || meta.size != *size {
                meta.hash = hash;
                meta.size = *size;
                if change == AssetChange::None {
                    change = AssetChange::Modified;
                }
            }
        }
        out.assets.push(ScannedAsset {
            path: rel.clone(),
            meta,
            change,
            stale_meta,
        });
    }
    out.lost = lost.into_iter().collect();
    if depth == Depth::Full {
        hasher.save();
    }
    Ok(out)
}

/// Ligne de l'index : un asset, où il est et où il a été.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexEntry {
    /// Identifiant.
    pub id: String,
    /// Chemin actuel.
    pub path: String,
    /// Anciens chemins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former: Vec<String>,
    /// Filtrage 2D imposé à cette image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
}

/// Table identifiant / ancien chemin → chemin actuel.
#[derive(Debug, Clone, Default)]
pub struct AssetIndex {
    entries: Vec<IndexEntry>,
    by_id: HashMap<String, usize>,
    by_path: HashMap<String, usize>,
    by_former: HashMap<String, usize>,
}

#[derive(Serialize, Deserialize)]
struct IndexFile {
    version: u32,
    assets: Vec<IndexEntry>,
}

impl AssetIndex {
    /// Index à partir de ses lignes. Un ancien chemin partagé par deux assets revient au
    /// dernier qui l'a quitté.
    #[must_use]
    pub fn new(entries: impl IntoIterator<Item = IndexEntry>) -> Self {
        let mut index = Self {
            entries: entries.into_iter().collect(),
            ..Self::default()
        };
        // Rang depuis la fin : 0 = dernier emplacement quitté.
        let mut ranks: HashMap<String, usize> = HashMap::new();
        for (i, e) in index.entries.iter().enumerate() {
            index.by_id.insert(e.id.clone(), i);
            index.by_path.insert(e.path.clone(), i);
            for (rank, old) in e.former.iter().rev().enumerate() {
                if ranks.get(old).is_none_or(|r| rank < *r) {
                    ranks.insert(old.clone(), rank);
                    index.by_former.insert(old.clone(), i);
                }
            }
        }
        index
    }

    /// Index du dossier `root` : [`ASSET_INDEX_FILE`] d'un jeu distribué, sinon les fiches.
    ///
    /// # Errors
    /// Dossier illisible ou index invalide.
    pub fn load(root: &Path) -> Result<Self, String> {
        let packed = root.join(ASSET_INDEX_FILE);
        if let Ok(text) = std::fs::read_to_string(&packed) {
            let file: IndexFile = serde_json::from_str(&text)
                .map_err(|e| format!("index « {} » invalide : {e}", packed.display()))?;
            return Ok(Self::new(file.assets));
        }
        Ok(scan(root, Depth::Links)?.index())
    }

    /// Texte JSON compact pour un jeu distribué.
    ///
    /// # Errors
    /// Sérialisation impossible.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(&IndexFile {
            version: META_VERSION,
            assets: self.entries.clone(),
        })
        .map_err(|e| e.to_string())
    }

    /// Lignes de l'index.
    #[must_use]
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    /// Asset à cet emplacement.
    #[must_use]
    pub fn at_path(&self, path: &str) -> Option<&IndexEntry> {
        self.by_path.get(path).and_then(|i| self.entries.get(*i))
    }

    /// Chemin actuel de `reference` : `id:<identifiant>` ou ancien chemin. `None` si elle
    /// est inconnue. Un chemin encore valable n'a pas besoin de l'index.
    #[must_use]
    pub fn resolve(&self, reference: &str) -> Option<&str> {
        let found = match reference.strip_prefix(ASSET_ID_PREFIX) {
            Some(id) => self.by_id.get(id),
            None => self.by_former.get(reference),
        };
        found
            .and_then(|i| self.entries.get(*i))
            .map(|e| e.path.as_str())
            .filter(|p| {
                // Un index embarqué ne doit jamais désigner un fichier hors des assets.
                Path::new(p)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
            })
    }

    /// Anciens chemins connus et chemin actuel de chacun.
    pub fn former_paths(&self) -> impl Iterator<Item = (&str, &str)> {
        self.by_former.iter().filter_map(|(old, i)| {
            let entry = self.entries.get(*i)?;
            Some((old.as_str(), entry.path.as_str()))
        })
    }
}

/// Index gardé en mémoire pour un dossier d'assets.
struct Cached {
    index: Arc<AssetIndex>,
    loaded: Instant,
    /// Délai avant une nouvelle lecture : double à chaque fois, pour qu'un lien vraiment
    /// cassé ne fasse pas relire le disque en boucle.
    wait: Duration,
}

const FIRST_WAIT: Duration = Duration::from_secs(1);
const MAX_WAIT: Duration = Duration::from_mins(1);

static ROOTS: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());
static CACHE: RwLock<BTreeMap<PathBuf, Cached>> = RwLock::new(BTreeMap::new());

/// Déclare un dossier d'assets : les sous-dossiers qui servent de base (`scripts/`) sont
/// alors résolus avec l'index du dossier entier.
pub fn register_asset_root(root: impl Into<PathBuf>) {
    let root = root.into();
    let mut roots = ROOTS.write().unwrap_or_else(PoisonError::into_inner);
    if !roots.contains(&root) {
        roots.push(root);
    }
}

/// Oublie l'index gardé en mémoire (à appeler après avoir déplacé des assets).
pub fn forget_asset_index(root: &Path) {
    CACHE
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(root);
}

/// Index du dossier `root`, gardé en mémoire. `refresh` : accepte une nouvelle lecture si la
/// précédente date.
fn cached_index(root: &Path, refresh: bool) -> Arc<AssetIndex> {
    let mut wait = FIRST_WAIT;
    if let Some(c) = CACHE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(root)
    {
        if !refresh || c.loaded.elapsed() < c.wait {
            return c.index.clone();
        }
        wait = (c.wait * 2).min(MAX_WAIT);
    }
    let index = Arc::new(AssetIndex::load(root).unwrap_or_default());
    CACHE
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(
            root.to_path_buf(),
            Cached {
                index: index.clone(),
                loaded: Instant::now(),
                wait,
            },
        );
    index
}

/// Dossier d'assets déclaré qui contient `base` (le plus proche), sinon `base` lui-même.
fn asset_root_of(base: &Path) -> PathBuf {
    ROOTS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|r| base.starts_with(r))
        .max_by_key(|r| r.components().count())
        .cloned()
        .unwrap_or_else(|| base.to_path_buf())
}

/// Fichier désigné par `reference`, relatif au dossier `base`.
///
/// Un chemin qui existe est renvoyé tel quel, sans autre coût. Sinon, `id:<identifiant>` et
/// les anciens chemins sont suivis jusqu'au fichier déplacé. Une référence inconnue renvoie
/// `base/reference`, pour que l'erreur de lecture montre le chemin demandé.
#[must_use]
pub fn asset_path(base: &Path, reference: &str) -> PathBuf {
    let direct = base.join(reference);
    let by_id = reference.starts_with(ASSET_ID_PREFIX);
    if reference.is_empty() || reference.starts_with('@') || (!by_id && direct.exists()) {
        return direct;
    }
    let root = asset_root_of(base);
    let key = if by_id {
        reference.to_owned()
    } else {
        direct.strip_prefix(&root).map_or_else(
            |_| reference.to_owned(),
            |p| p.to_string_lossy().replace('\\', "/"),
        )
    };
    if !by_id && !is_tracked(&key) {
        return direct;
    }
    for refresh in [false, true] {
        let index = cached_index(&root, refresh);
        if let Some(path) = index.resolve(&key) {
            let path = root.join(path);
            if path.exists() {
                return path;
            }
        }
    }
    direct
}

/// Fichier `reference` dans le premier dossier d'assets déclaré ([`register_asset_root`]) qui
/// l'a, pour un système qui ne connaît pas le dossier du jeu.
#[must_use]
pub fn declared_asset(reference: &str) -> Option<PathBuf> {
    let roots = ROOTS.read().unwrap_or_else(PoisonError::into_inner).clone();
    roots
        .iter()
        .map(|root| asset_path(root, reference))
        .find(|path| path.is_file())
}

/// Filtrage 2D imposé à l'image `reference` par sa fiche (`nearest` ou `linear`).
#[must_use]
pub fn asset_filter(root: &Path, reference: &str) -> Option<String> {
    let path = asset_path(root, reference);
    let rel = path
        .strip_prefix(root)
        .ok()?
        .to_string_lossy()
        .replace('\\', "/");
    if let Ok(text) = std::fs::read_to_string(root.join(meta_path(&rel))) {
        return AssetMeta::from_toml(&text, &rel).ok()?.import.filter;
    }
    if !root.join(ASSET_INDEX_FILE).is_file() {
        return None;
    }
    cached_index(root, false).at_path(&rel)?.filter.clone()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("se_ids_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn write_metas(root: &Path) {
        for a in scan_assets(root).unwrap().assets {
            put(root, &meta_path(&a.path), &a.meta.to_toml().unwrap());
            if let Some(old) = a.stale_meta {
                std::fs::remove_file(root.join(old)).unwrap();
            }
        }
        forget_asset_index(root);
    }

    fn mv(root: &Path, from: &str, to: &str) {
        std::fs::create_dir_all(root.join(to).parent().unwrap()).unwrap();
        std::fs::rename(root.join(from), root.join(to)).unwrap();
    }

    #[test]
    fn moved_with_and_without_its_sheet() {
        let d = dir("moves");
        put(&d, "img/a.png", "aaa");
        put(&d, "img/b.png", "bbb");
        put(&d, "img/c.png", "ccc");
        put(&d, "input.toml", "x = 1");
        write_metas(&d);
        assert!(
            !d.join("input.toml.semeta").exists(),
            "nom fixe : pas de fiche"
        );
        // a : avec sa fiche ; b : sans ; c : sans, et modifié.
        mv(&d, "img/a.png", "perso/heros.png");
        mv(&d, "img/a.png.semeta", "perso/heros.png.semeta");
        mv(&d, "img/b.png", "decor/arbre.png");
        mv(&d, "img/c.png", "decor/c.png");
        std::fs::write(d.join("decor/c.png"), "modifié").unwrap();
        let s = scan_assets(&d).unwrap();
        let moves = s.moves();
        assert_eq!(moves["img/a.png"], "perso/heros.png");
        assert_eq!(moves["img/b.png"], "decor/arbre.png");
        assert_eq!(moves["img/c.png"], "decor/c.png");
        // Le moteur suit les liens avant même que les fiches soient réécrites.
        for (old, new) in &moves {
            assert_eq!(asset_path(&d, old), d.join(new));
        }
        write_metas(&d);
        assert!(scan_assets(&d).unwrap().moves().is_empty());
        for (old, new) in &moves {
            assert_eq!(asset_path(&d, old), d.join(new));
        }
        let id = &s
            .assets
            .iter()
            .find(|a| a.path == "decor/c.png")
            .unwrap()
            .meta
            .id;
        assert_eq!(asset_path(&d, &format!("id:{id}")), d.join("decor/c.png"));
        assert_eq!(asset_path(&d, "img/zzz.png"), d.join("img/zzz.png"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn copy_gets_its_own_id_and_original_keeps_its() {
        let d = dir("copy");
        put(&d, "b.png", "x");
        write_metas(&d);
        let id = scan_assets(&d).unwrap().assets[0].meta.id.clone();
        std::fs::copy(d.join("b.png"), d.join("a.png")).unwrap();
        std::fs::copy(d.join("b.png.semeta"), d.join("a.png.semeta")).unwrap();
        let s = scan_assets(&d).unwrap();
        assert_eq!(s.assets[0].change, AssetChange::Copied);
        assert_ne!(s.assets[0].meta.id, id);
        assert_eq!(s.assets[1].change, AssetChange::None);
        assert_eq!(s.assets[1].meta.id, id);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn script_base_follows_a_file_moved_elsewhere() {
        let d = dir("base");
        put(&d, "scripts/porte.luau", "return {}");
        write_metas(&d);
        register_asset_root(&d);
        mv(&d, "scripts/porte.luau", "objets/porte.luau");
        assert_eq!(
            asset_path(&d.join("scripts"), "porte.luau"),
            d.join("objets/porte.luau")
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn broken_sheet_is_reported_and_kept() {
        let d = dir("broken");
        put(&d, "a.png", "x");
        put(
            &d,
            "a.png.semeta",
            "version = 1\nid = \"zz\"\npath=\"a.png\"\nsize=1\nhash=\"\"\n",
        );
        let s = scan_assets(&d).unwrap();
        assert!(s.assets.is_empty());
        assert!(s.errors[0].contains("identifiant"), "{:?}", s.errors);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn packed_index_replaces_the_sheets() {
        let d = dir("packed");
        put(&d, "new/a.png", "x");
        let index = AssetIndex::new([IndexEntry {
            id: "0123456789abcdef".into(),
            path: "new/a.png".into(),
            former: vec!["old/a.png".into()],
            filter: Some("linear".into()),
        }]);
        put(&d, ASSET_INDEX_FILE, &index.to_json().unwrap());
        assert_eq!(asset_path(&d, "old/a.png"), d.join("new/a.png"));
        assert_eq!(asset_filter(&d, "old/a.png").as_deref(), Some("linear"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
