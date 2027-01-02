//! Fiches d'asset et liens (phase 133) : création des fiches `.semeta`, réparation des
//! liens après un déplacement, déplacement et réimport d'assets.
//!
//! Tout est calculé sans rien écrire : chaque fonction renvoie un [`FilePlan`], appliqué par
//! l'éditeur et le MCP avec des commandes annulables, ou par [`FilePlan::apply`] en ligne de
//! commande.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use se_core::{
    ASSET_ID_PREFIX, AssetChange, AssetIndex, AssetMeta, AssetScan, ImportOutput, ImportRecord,
    ImportSettings, IndexEntry, is_tracked, meta_path, scan_assets,
};
use serde::Serialize;
use serde_json::Value;

use crate::import::{ImportedFile, SourceKind, import_file};
use crate::refs::{bases, list_files, normalize};
use crate::{PipeError, folders};

/// Fichiers texte où un lien peut être réécrit.
const TEXT_EXTENSIONS: &[&str] = &[
    "sescene",
    "seprefab",
    "seanim",
    "seanimgraph",
    "sesprite",
    "seclip",
    "selight",
    "seface",
    "sefigure",
    "secharacter",
    "secine",
    "setrail",
    "seproc",
    "sebrain",
    "setalk",
    "sevehicle",
    "seui",
    "seworld",
    "sekit",
    "seinstances",
    "seres",
    "seserver",
    "secluster",
    "seflow",
    "json",
    "toml",
    "luau",
];
/// Extension des projets, à côté du dossier des assets.
const PROJECT_EXTENSION: &str = "seproj";
/// Extensions d'un sprite et de ce que le moteur en exporte à côté.
const SPRITE: &[&str] = &["sesprite", "png", "seanim"];
/// Longueur maximale d'un chemin entre guillemets.
const MAX_LITERAL: usize = 260;

pub(crate) fn invalid(what: &str, reason: impl Into<String>) -> PipeError {
    PipeError::Invalid {
        what: what.to_owned(),
        reason: reason.into(),
    }
}

/// Une opération sur un fichier. Chemins complets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOp {
    /// Écrit (ou remplace) un fichier ; `None` : le supprime.
    Write(PathBuf, Option<Vec<u8>>),
    /// Déplace un fichier.
    Move(PathBuf, PathBuf),
    /// Crée un dossier.
    MakeDir(PathBuf),
    /// Retire un dossier s'il est vide.
    RemoveDir(PathBuf),
}

/// Liens réécrits dans un fichier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Relink {
    /// Fichier, relatif aux assets (ou nom du `.seproj`).
    pub file: String,
    /// Nombre de liens réécrits.
    pub links: usize,
}

/// Opérations à faire, dans l'ordre, et leur bilan.
#[derive(Debug, Clone, Default)]
pub struct FilePlan {
    /// Opérations, dans l'ordre d'exécution.
    pub ops: Vec<FileOp>,
    /// Déplacements : ancien chemin → nouveau.
    pub moves: BTreeMap<String, String>,
    /// Fichiers dont les liens changent.
    pub relinked: Vec<Relink>,
    /// Tous les liens à suivre (déplacements d'avant compris), pour mettre aussi à jour la
    /// scène ouverte avec [`relink_value`].
    pub links_map: BTreeMap<String, String>,
}

impl FilePlan {
    /// Nombre total de liens réécrits.
    #[must_use]
    pub fn links(&self) -> usize {
        self.relinked.iter().map(|r| r.links).sum()
    }

    /// Exécute le plan (outils en ligne de commande, tests). L'éditeur et le MCP passent
    /// par des commandes annulables.
    ///
    /// # Errors
    /// Écriture ou déplacement impossible.
    pub fn apply(&self) -> Result<(), PipeError> {
        for op in &self.ops {
            match op {
                FileOp::Write(path, Some(bytes)) => {
                    if let Some(dir) = path.parent() {
                        std::fs::create_dir_all(dir).map_err(|e| PipeError::io(dir, &e))?;
                    }
                    se_core::write_atomic(path, bytes).map_err(|e| PipeError::io(path, &e))?;
                }
                FileOp::Write(path, None) => {
                    if path.exists() {
                        std::fs::remove_file(path).map_err(|e| PipeError::io(path, &e))?;
                    }
                }
                FileOp::Move(from, to) => {
                    if to.exists() {
                        return Err(invalid(&to.display().to_string(), "existe déjà"));
                    }
                    if let Some(dir) = to.parent() {
                        std::fs::create_dir_all(dir).map_err(|e| PipeError::io(dir, &e))?;
                    }
                    std::fs::rename(from, to).map_err(|e| PipeError::io(from, &e))?;
                }
                FileOp::MakeDir(dir) => {
                    std::fs::create_dir_all(dir).map_err(|e| PipeError::io(dir, &e))?;
                }
                FileOp::RemoveDir(dir) => {
                    let empty = std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none());
                    if empty {
                        std::fs::remove_dir(dir).map_err(|e| PipeError::io(dir, &e))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Écrit les fiches `sheets` ; celles des fichiers réécrits par ce plan reçoivent leur
    /// nouvelle empreinte. `known` : fiches des autres assets, par chemin d'arrivée.
    fn write_sheets(
        &mut self,
        assets: &Path,
        mut sheets: BTreeMap<String, AssetMeta>,
        known: &BTreeMap<String, AssetMeta>,
    ) -> Result<(), PipeError> {
        for op in &self.ops {
            let FileOp::Write(path, Some(bytes)) = op else {
                continue;
            };
            let Ok(rel) = path.strip_prefix(assets) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            let Some(meta) = sheets.get(&rel).or_else(|| known.get(&rel)) else {
                continue;
            };
            let mut meta = meta.clone();
            meta.size = bytes.len() as u64;
            meta.hash = se_core::content_hash(bytes);
            sheets.insert(rel, meta);
        }
        sheets
            .values()
            .try_for_each(|meta| self.write_sheet(assets, meta))
    }

    fn write_sheet(&mut self, assets: &Path, meta: &AssetMeta) -> Result<(), PipeError> {
        let text = meta.to_toml().map_err(|e| invalid(&meta.path, e))?;
        self.ops.push(FileOp::Write(
            assets.join(meta_path(&meta.path)),
            Some(text.into_bytes()),
        ));
        Ok(())
    }
}

/// Bilan de [`plan_sync`].
#[derive(Debug, Clone, Default)]
pub struct SyncReport {
    /// Opérations à faire.
    pub plan: FilePlan,
    /// Assets suivis.
    pub assets: usize,
    /// Assets qui reçoivent une fiche.
    pub created: Vec<String>,
    /// Assets au contenu modifié depuis leur dernière fiche.
    pub modified: Vec<String>,
    /// Fiches dont le fichier a disparu.
    pub lost: Vec<String>,
    /// Fiches illisibles.
    pub errors: Vec<String>,
}

impl SyncReport {
    /// Résumé en une ligne.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut text = format!(
            "{} asset(s) suivi(s), {} fiche(s) créée(s), {} fichier(s) déplacé(s), {} lien(s) réparé(s) dans {} fichier(s)",
            self.assets,
            self.created.len(),
            self.plan.moves.len(),
            self.plan.links(),
            self.plan.relinked.len()
        );
        if !self.lost.is_empty() {
            text += &format!(", {} fichier(s) disparu(s)", self.lost.len());
        }
        if !self.errors.is_empty() {
            text += &format!(", {} fiche(s) illisible(s)", self.errors.len());
        }
        text
    }
}

/// Liens à suivre pendant une réécriture : ancien chemin → nouveau.
struct Relinker<'a> {
    /// Anciens chemins et leur nouvelle place.
    moves: &'a BTreeMap<String, String>,
    /// Fichiers présents avant le déplacement.
    files: &'a BTreeSet<String>,
    /// Remplace aussi `id:…` par le chemin (build).
    ids: Option<&'a AssetIndex>,
}

impl Relinker<'_> {
    /// Nouveau texte du lien `text`, écrit dans un fichier passé de `old_file` à `new_file`.
    fn link(&self, text: &str, old_file: &str, new_file: &str) -> Option<String> {
        let (path, clip) = match text.split_once('#') {
            Some((p, c)) => (p, Some(c)),
            None => (text, None),
        };
        let with_clip = |p: String| match clip {
            Some(c) => format!("{p}#{c}"),
            None => p,
        };
        if path.starts_with(ASSET_ID_PREFIX) {
            return self
                .ids
                .and_then(|i| i.resolve(path))
                .map(|p| with_clip(p.to_owned()));
        }
        // Un fichier sans fiche (kit, réglages…) n'a pas d'ancien chemin à suivre : son lien
        // doit changer ici.
        if !is_tracked(path) && !path.contains('.') {
            return None;
        }
        let old_dir = old_file.rsplit_once('/').map_or("", |(d, _)| d);
        for base in bases(path, old_file) {
            let Some(full) = normalize(&format!("{base}/{path}")) else {
                continue;
            };
            let target = match self.moves.get(&full) {
                Some(new) => new,
                None if self.files.contains(&full) => &full,
                None => continue,
            };
            // Un lien relatif au dossier du fichier suit aussi le déplacement du fichier.
            let new_base = if !base.is_empty() && base == old_dir {
                new_file.rsplit_once('/').map_or("", |(d, _)| d)
            } else {
                &base
            };
            let written = if new_base.is_empty() {
                target.clone()
            } else {
                // Hors du dossier de base : le moteur suit l'ancien chemin par la fiche.
                target.strip_prefix(new_base)?.strip_prefix('/')?.to_owned()
            };
            return (written != path).then(|| with_clip(written));
        }
        None
    }

    /// Réécrit les chemins entre guillemets de `text`. La mise en forme, les commentaires et
    /// l'ordre des clés ne changent pas.
    fn text(&self, text: &str, old_file: &str, new_file: &str) -> (String, usize) {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let (mut copied, mut i, mut count) = (0, 0, 0);
        while i < bytes.len() {
            let quote = bytes[i];
            if quote != b'"' && quote != b'\'' {
                i += 1;
                continue;
            }
            let start = i + 1;
            let end = bytes[start..]
                .iter()
                .take(MAX_LITERAL)
                .position(|b| *b == quote || *b == b'\n' || *b == b'\\')
                .map(|n| start + n);
            // Sans guillemet fermant (apostrophe d'un commentaire…), on repart juste après.
            i = start;
            let Some(end) = end.filter(|e| bytes[*e] == quote) else {
                continue;
            };
            if let Some(new) = self.link(&text[start..end], old_file, new_file) {
                out.push_str(&text[copied..start]);
                out.push_str(&new);
                copied = end;
                count += 1;
                i = end + 1;
            }
        }
        out.push_str(&text[copied..]);
        (out, count)
    }

    /// Réécrit les liens de tous les fichiers texte des assets et des projets voisins.
    /// `place` donne le nouvel emplacement d'un fichier.
    fn files(
        &self,
        assets: &Path,
        place: impl Fn(&str) -> (String, String),
        plan: &mut FilePlan,
    ) -> Result<(), PipeError> {
        for rel in list_files(assets)? {
            let is_text = rel
                .rsplit_once('.')
                .is_some_and(|(_, e)| TEXT_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
            if !is_text || rel == se_core::ASSET_INDEX_FILE {
                continue;
            }
            let path = assets.join(&rel);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue; // binaire malgré son extension
            };
            let (old, new) = place(&rel);
            let (text, links) = self.text(&text, &old, &new);
            if links > 0 {
                plan.ops
                    .push(FileOp::Write(assets.join(&new), Some(text.into_bytes())));
                plan.relinked.push(Relink { file: new, links });
            }
        }
        for path in projects_of(assets) {
            let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
            let (text, links) = self.text(&text, "", "");
            if links > 0 {
                let file = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                plan.ops.push(FileOp::Write(path, Some(text.into_bytes())));
                plan.relinked.push(Relink { file, links });
            }
        }
        Ok(())
    }
}

/// Projets `.seproj` à côté du dossier des assets qui utilisent ce dossier.
fn projects_of(assets: &Path) -> Vec<PathBuf> {
    let Some((parent, name)) = assets.parent().zip(assets.file_name()) else {
        return Vec::new();
    };
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let mut out: Vec<PathBuf> = std::fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == PROJECT_EXTENSION))
        .filter(|p| {
            std::fs::read_to_string(p)
                .ok()
                .and_then(|t| t.parse::<toml::Table>().ok())
                .is_some_and(|t| {
                    let dir = t.get("assets").and_then(toml::Value::as_str);
                    Path::new(dir.unwrap_or("assets")).file_name() == Some(name)
                })
        })
        .collect();
    out.sort();
    out
}

/// Ancien chemin → chemin actuel, pour les liens à réparer. Un ancien chemin repris par un
/// autre fichier n'est pas un lien cassé : il désigne ce fichier.
fn repairs(scan: &AssetScan) -> BTreeMap<String, String> {
    let moves = scan.moves();
    let here: BTreeMap<&str, &AssetChange> = scan
        .assets
        .iter()
        .map(|a| (a.path.as_str(), &a.change))
        .collect();
    let index = scan.index();
    index
        .former_paths()
        .map(|(old, new)| (old.to_owned(), new.to_owned()))
        .filter(|(old, _)| match here.get(old.as_str()) {
            None => true,
            // Deux fichiers échangés : chacun a une fiche qui prouve son déplacement.
            Some(AssetChange::Moved { .. }) => moves.contains_key(old),
            Some(_) => false,
        })
        .collect()
}

/// Met les fiches à jour et répare les liens de tout le projet : crée les fiches manquantes,
/// suit les fichiers déplacés (avec ou sans leur fiche) et réécrit les scènes, prefabs,
/// scripts et projets qui les désignent. `clean` retire les fiches des fichiers disparus.
///
/// # Errors
/// Dossier ou fichier illisible.
pub fn plan_sync(assets: &Path, clean: bool) -> Result<SyncReport, PipeError> {
    let scan = scan_assets(assets).map_err(|e| invalid("fiches d'asset", e))?;
    let mut report = SyncReport {
        assets: scan.assets.len(),
        lost: scan.lost.iter().map(|(p, _)| p.clone()).collect(),
        errors: scan.errors.clone(),
        ..SyncReport::default()
    };
    report.plan.moves = scan.moves();
    let mut stale = Vec::new();
    let mut sheets = BTreeMap::new();
    for asset in &scan.assets {
        match asset.change {
            AssetChange::None => continue,
            AssetChange::New | AssetChange::Copied => report.created.push(asset.path.clone()),
            AssetChange::Modified => report.modified.push(asset.path.clone()),
            AssetChange::Moved { .. } => {}
        }
        sheets.insert(asset.path.clone(), asset.meta.clone());
        stale.extend(asset.stale_meta.clone());
    }
    if clean {
        stale.extend(scan.lost.iter().map(|(p, _)| meta_path(p)));
    }
    let moves = repairs(&scan);
    if !moves.is_empty() {
        let files: BTreeSet<String> = scan.assets.iter().map(|a| a.path.clone()).collect();
        let back: BTreeMap<String, String> = report
            .plan
            .moves
            .iter()
            .map(|(old, new)| (new.clone(), old.clone()))
            .collect();
        let place = |rel: &str| {
            let old = back.get(rel).cloned().unwrap_or_else(|| rel.to_owned());
            (old, rel.to_owned())
        };
        Relinker {
            moves: &moves,
            files: &files,
            ids: None,
        }
        .files(assets, place, &mut report.plan)?;
        report.plan.links_map = moves;
    }
    let known = scan
        .assets
        .iter()
        .map(|a| (a.path.clone(), a.meta.clone()))
        .collect();
    report.plan.write_sheets(assets, sheets, &known)?;
    // En dernier : si l'opération est interrompue, l'ancienne fiche est encore là.
    let written: BTreeSet<PathBuf> = report
        .plan
        .ops
        .iter()
        .filter_map(|op| match op {
            FileOp::Write(p, Some(_)) => Some(p.clone()),
            _ => None,
        })
        .collect();
    for rel in stale {
        let path = assets.join(rel);
        if !written.contains(&path) {
            report.plan.ops.push(FileOp::Write(path, None));
        }
    }
    Ok(report)
}

/// Chemin relatif sûr et normalisé.
pub(crate) fn clean_rel(rel: &str) -> Result<String, PipeError> {
    let normal = Path::new(rel)
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    let hidden = rel.split(['/', '\\']).any(|p| p.starts_with('.'));
    match normalize(rel) {
        Some(n) if normal && !hidden && !n.is_empty() => Ok(n),
        _ => Err(invalid(
            rel,
            "chemin refusé : il doit être relatif aux assets, sans « .. », ni racine, ni dossier caché",
        )),
    }
}

/// Déplace ou renomme des fichiers ou des dossiers : `(de, vers)`, relatifs aux assets. Les
/// fiches et les fichiers liés (`x.sebrain.bin`, `x.seflow`) suivent, et tous les liens du
/// projet sont réécrits. Un `vers` fini par « / » est le dossier d'arrivée (« / » seul : la
/// racine des assets). Un dossier part avec ses sous-dossiers, même vides.
///
/// # Errors
/// Source absente, destination existante, chemin refusé.
pub fn plan_move(assets: &Path, pairs: &[(String, String)]) -> Result<FilePlan, PipeError> {
    let all: BTreeSet<String> = list_files(assets)?.into_iter().collect();
    let mut plan = FilePlan::default();
    let (mut made, mut left) = (BTreeSet::new(), BTreeSet::new());
    let mut beside = Vec::new();
    for (from, to) in pairs {
        let from = clean_rel(from)?;
        let name = from.rsplit_once('/').map_or(from.as_str(), |(_, n)| n);
        let to = match to.strip_suffix('/') {
            Some("") => name.to_owned(),
            Some(dir) => format!("{}/{name}", clean_rel(dir)?),
            None => clean_rel(to)?,
        };
        if from == to {
            continue;
        }
        folders::check_move(&from, &to)?;
        let is_dir = assets.join(&from).is_dir();
        if is_dir {
            for dir in folders::tree(assets, &from) {
                let rest = dir.strip_prefix(&from).unwrap_or_default();
                made.insert(format!("{to}{rest}"));
                left.insert(dir);
            }
        }
        let prefix = format!("{from}/");
        let mut group: Vec<(String, String)> = all
            .iter()
            .filter_map(|f| {
                let rest = f.strip_prefix(&prefix)?;
                Some((f.clone(), format!("{to}/{rest}")))
            })
            .collect();
        if all.contains(&from) {
            group.push((from.clone(), to.clone()));
            // Fichiers qui vont avec : `ia.sebrain.bin` avec `ia.sebrain`, `a.seflow` avec
            // `a.luau`.
            for f in &all {
                if let Some(rest) = f.strip_prefix(&from).filter(|r| r.starts_with('.')) {
                    group.push((f.clone(), format!("{to}{rest}")));
                }
            }
            // Un sprite et ses exports : `heros.sesprite`, `heros.png`, `heros.seanim`.
            if let (Some((old, ext)), Some((new, _))) = (from.rsplit_once('.'), to.rsplit_once('.'))
                && SPRITE.contains(&ext)
                && all.contains(&format!("{old}.sesprite"))
            {
                for ext in SPRITE {
                    let file = format!("{old}.{ext}");
                    if all.contains(&file) {
                        beside.push((file, format!("{new}.{ext}")));
                    }
                }
            }
            // Images calculées d'une matière : `brique.patine/` avec `brique.sepatine`.
            if let (Some(old), Some(new)) =
                (from.strip_suffix(".sepatine"), to.strip_suffix(".sepatine"))
            {
                let (old, new) = (format!("{old}.patine"), format!("{new}.patine"));
                for f in &all {
                    if let Some(rest) = f.strip_prefix(&old).filter(|r| r.starts_with('/')) {
                        group.push((f.clone(), format!("{new}{rest}")));
                        left.insert(old.clone());
                    }
                }
            }
            if let (Some(old), Some(new)) = (from.strip_suffix(".luau"), to.strip_suffix(".luau")) {
                let flow = format!("{old}.seflow");
                if all.contains(&flow) {
                    group.push((flow, format!("{new}.seflow")));
                }
            }
        }
        if group.is_empty() && !is_dir {
            let name = from.rsplit_once('/').map_or(from.as_str(), |(_, n)| n);
            let near: Vec<&str> = all
                .iter()
                .filter(|f| f.contains(name))
                .map(String::as_str)
                .take(10)
                .collect();
            return Err(PipeError::Missing {
                what: "asset à déplacer".to_owned(),
                path: from,
                hint: if near.is_empty() {
                    "aucun fichier de ce nom (voir asset_folders)".to_owned()
                } else {
                    format!("fichiers proches : {}", near.join(", "))
                },
            });
        }
        plan.moves.extend(group);
    }
    // Une place demandée l'emporte sur celle du fichier d'à côté.
    for (from, to) in beside {
        plan.moves.entry(from).or_insert(to);
    }
    plan.moves.retain(|from, to| from != to);
    let mut targets = BTreeSet::new();
    for (from, to) in &plan.moves {
        if all.contains(to) || !targets.insert(to.clone()) {
            return Err(invalid(
                from,
                format!("déplacement vers « {to} » impossible : ce fichier existe déjà"),
            ));
        }
        let ext = |p: &str| {
            Path::new(p)
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
        };
        if ext(from) != ext(to) {
            return Err(invalid(
                from,
                format!("déplacement vers « {to} » refusé : garder la même extension"),
            ));
        }
    }
    if let Some(taken) = made.iter().find(|d| assets.join(d).is_file()) {
        return Err(invalid(taken, "un fichier porte déjà ce nom"));
    }
    // Écrits dans le plan, les dossiers créés ou vidés reviennent avec l'annulation.
    made.extend(plan.moves.values().filter_map(|to| {
        let (dir, _) = to.rsplit_once('/')?;
        Some(dir.to_owned())
    }));
    plan.ops.extend(
        made.iter()
            .map(|d| assets.join(d))
            .filter(|d| !d.exists())
            .map(FileOp::MakeDir),
    );
    let scan = scan_assets(assets).map_err(|e| invalid("fiches d'asset", e))?;
    let metas: BTreeMap<&str, &AssetMeta> = scan
        .assets
        .iter()
        .map(|a| (a.path.as_str(), &a.meta))
        .collect();
    let mut sheets = BTreeMap::new();
    for (from, to) in plan.moves.clone() {
        plan.ops
            .push(FileOp::Move(assets.join(&from), assets.join(&to)));
        if let Some(meta) = metas.get(from.as_str()) {
            let mut meta = (*meta).clone();
            meta.moved_to(&to);
            sheets.insert(to, meta);
            plan.ops
                .push(FileOp::Write(assets.join(meta_path(&from)), None));
        }
    }
    // Les liens encore à l'ancien nom d'un déplacement précédent suivent aussi.
    let mut moves = repairs(&scan);
    for target in moves.values_mut() {
        if let Some(new) = plan.moves.get(target) {
            target.clone_from(new);
        }
    }
    moves.extend(plan.moves.clone());
    let place = {
        let moves = plan.moves.clone();
        move |rel: &str| {
            let new = moves.get(rel).cloned().unwrap_or_else(|| rel.to_owned());
            (rel.to_owned(), new)
        }
    };
    Relinker {
        moves: &moves,
        files: &all,
        ids: None,
    }
    .files(assets, place, &mut plan)?;
    let known = scan
        .assets
        .iter()
        .filter(|a| !plan.moves.contains_key(&a.path))
        .map(|a| (a.path.clone(), a.meta.clone()))
        .collect();
    plan.write_sheets(assets, sheets, &known)?;
    // Le plus profond d'abord.
    plan.ops.extend(
        left.iter()
            .rev()
            .filter(|d| !made.contains(*d))
            .map(|d| FileOp::RemoveDir(assets.join(d))),
    );
    plan.links_map = moves;
    Ok(plan)
}

/// Réécrit dans `value` (composant, scène) les chemins déplacés ; `true` si un lien change.
/// Sert à mettre à jour la scène ouverte en même temps que les fichiers.
pub fn relink_value(value: &mut Value, moves: &BTreeMap<String, String>) -> bool {
    let files = BTreeSet::new();
    let relinker = Relinker {
        moves,
        files: &files,
        ids: None,
    };
    fn walk(value: &mut Value, r: &Relinker<'_>) -> bool {
        match value {
            Value::String(s) => match r.link(s, "", "") {
                Some(new) => {
                    *s = new;
                    true
                }
                None => false,
            },
            Value::Array(items) => items.iter_mut().fold(false, |acc, v| walk(v, r) | acc),
            Value::Object(map) => map.values_mut().fold(false, |acc, v| walk(v, r) | acc),
            _ => false,
        }
    }
    walk(value, &relinker)
}

/// Remplace dans la copie `out` d'un build les identifiants et les anciens chemins par les
/// chemins actuels, puis écrit l'index des liens que seul le jeu peut suivre (chemins
/// calculés par un script, filtres par image).
///
/// # Errors
/// Fichier illisible ou écriture impossible.
pub(crate) fn settle_links(assets: &Path, out: &Path) -> Result<usize, PipeError> {
    let index = AssetIndex::load(assets).map_err(|e| invalid("fiches d'asset", e))?;
    if index.entries().is_empty() {
        return Ok(0);
    }
    let files: BTreeSet<String> = list_files(out)?.into_iter().collect();
    let moves: BTreeMap<String, String> = index
        .former_paths()
        .filter(|(old, _)| !files.contains(*old))
        .map(|(o, n)| (o.to_owned(), n.to_owned()))
        .collect();
    let mut plan = FilePlan::default();
    let same = |rel: &str| (rel.to_owned(), rel.to_owned());
    Relinker {
        moves: &moves,
        files: &files,
        ids: Some(&index),
    }
    .files(out, same, &mut plan)?;
    // Les projets voisins du dossier de sortie ne nous regardent pas.
    plan.ops
        .retain(|op| matches!(op, FileOp::Write(p, _) if p.starts_with(out)));
    plan.apply()?;
    if let Some(text) = runtime_index(&index, &files)? {
        let path = out.join(se_core::ASSET_INDEX_FILE);
        std::fs::write(&path, text).map_err(|e| PipeError::io(&path, &e))?;
    }
    Ok(plan.links())
}

/// Index embarqué dans un jeu distribué : seulement les assets de `files` qui ont un ancien
/// chemin ou un filtre. `None` : aucun, rien à embarquer.
///
/// # Errors
/// Sérialisation impossible.
pub fn runtime_index(
    index: &AssetIndex,
    files: &BTreeSet<String>,
) -> Result<Option<String>, PipeError> {
    let kept: Vec<IndexEntry> = index
        .entries()
        .iter()
        .filter(|e| files.contains(&e.path) && (!e.former.is_empty() || e.filter.is_some()))
        .cloned()
        .collect();
    if kept.is_empty() {
        return Ok(None);
    }
    AssetIndex::new(kept)
        .to_json()
        .map(Some)
        .map_err(|e| invalid(se_core::ASSET_INDEX_FILE, e))
}

/// Lien cassé d'une scène ou d'un prefab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrokenLink {
    /// Fichier qui contient le lien.
    pub file: String,
    /// Lien écrit.
    pub link: String,
    /// Fichiers du même nom, à proposer.
    pub similar: Vec<String>,
}

/// Liens des scènes et des prefabs qui ne mènent à aucun fichier, même en suivant les
/// fiches.
///
/// # Errors
/// Dossier illisible.
pub fn broken_links(assets: &Path) -> Result<Vec<BrokenLink>, PipeError> {
    fn strings(value: &Value, out: &mut BTreeSet<String>) {
        match value {
            Value::String(s) => {
                out.insert(s.clone());
            }
            Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
            Value::Object(m) => m.values().for_each(|v| strings(v, out)),
            _ => {}
        }
    }
    let all = list_files(assets)?;
    let files: BTreeSet<&str> = all.iter().map(String::as_str).collect();
    let index = AssetIndex::load(assets).map_err(|e| invalid("fiches d'asset", e))?;
    let mut out = Vec::new();
    for rel in all
        .iter()
        .filter(|f| f.ends_with(".sescene") || f.ends_with(".seprefab"))
    {
        let path = assets.join(rel);
        let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let mut found = BTreeSet::new();
        strings(&value, &mut found);
        for link in found {
            let path = link.split_once('#').map_or(link.as_str(), |(p, _)| p);
            let by_id = path.starts_with(ASSET_ID_PREFIX);
            if path.starts_with('@') || (!by_id && (!is_tracked(path) || path.contains(' '))) {
                continue;
            }
            let ok = index.resolve(path).is_some_and(|p| files.contains(p))
                || bases(path, rel).iter().any(|base| {
                    normalize(&format!("{base}/{path}")).is_some_and(|p| {
                        files.contains(p.as_str())
                            || index.resolve(&p).is_some_and(|p| files.contains(p))
                    })
                })
                // Script d'une ressource : relatif au dossier `resources/`.
                || files.contains(format!("resources/{path}").as_str());
            if ok {
                continue;
            }
            let name = path.rsplit_once('/').map_or(path, |(_, n)| n);
            out.push(BrokenLink {
                file: rel.clone(),
                similar: all
                    .iter()
                    .filter(|f| f.rsplit_once('/').map_or(f.as_str(), |(_, n)| n) == name)
                    .cloned()
                    .collect(),
                link,
            });
        }
    }
    Ok(out)
}

/// Fiche de l'asset `rel` (celle du disque, ou celle qu'il recevrait).
///
/// # Errors
/// Asset absent ou non suivi, fiche illisible.
pub fn sheet_of(assets: &Path, rel: &str) -> Result<AssetMeta, PipeError> {
    let rel = clean_rel(rel)?;
    let path = assets.join(&rel);
    if !path.is_file() {
        return Err(PipeError::Missing {
            what: "asset".to_owned(),
            path: rel,
            hint: format!("dossier des assets : {}", assets.display()),
        });
    }
    if !is_tracked(&rel) {
        return Err(invalid(
            &rel,
            "ce type de fichier n'a pas de fiche (nom fixe ou dossier géré par le moteur)",
        ));
    }
    let sheet = assets.join(meta_path(&rel));
    if sheet.is_file() {
        let text = std::fs::read_to_string(&sheet).map_err(|e| PipeError::io(&sheet, &e))?;
        return AssetMeta::from_toml(&text, &rel).map_err(|e| invalid(&rel, e));
    }
    let bytes = std::fs::read(&path).map_err(|e| PipeError::io(&path, &e))?;
    Ok(AssetMeta::new(&rel, &bytes))
}

/// Change les réglages d'import de l'asset `rel`.
///
/// # Errors
/// Asset absent, réglage invalide.
pub fn plan_settings(
    assets: &Path,
    rel: &str,
    settings: ImportSettings,
) -> Result<FilePlan, PipeError> {
    settings.validate().map_err(|e| invalid(rel, e))?;
    let mut meta = sheet_of(assets, rel)?;
    meta.import = settings;
    let mut plan = FilePlan::default();
    plan.write_sheet(assets, &meta)?;
    Ok(plan)
}

/// Bilan d'un import.
#[derive(Debug, Clone, Default)]
pub struct ImportPlan {
    /// Opérations à faire.
    pub plan: FilePlan,
    /// Fichiers écrits : (chemin, octets).
    pub written: Vec<(String, usize)>,
    /// Fichiers produits déjà présents et retouchés à la main depuis le dernier import (ou
    /// jamais importés) : à confirmer avant d'écraser.
    pub conflicts: Vec<String>,
}

/// Importe la source `rel` et prépare l'écriture des fichiers produits, à leur place
/// actuelle s'ils ont été déplacés depuis le dernier import.
///
/// # Errors
/// Voir [`import_file`].
pub fn plan_import(
    assets: &Path,
    rel: &str,
    layers: Option<bool>,
) -> Result<ImportPlan, PipeError> {
    let rel = clean_rel(rel)?;
    SourceKind::from_path(&rel)?;
    let mut sheet = sheet_of(assets, &rel)?;
    if let Some(layers) = layers {
        sheet.import.layers = layers;
    }
    let source = assets.join(&rel);
    let bytes = std::fs::read(&source).map_err(|e| PipeError::io(&source, &e))?;
    let files = import_file(assets, &rel, sheet.import.layers)?;
    let index = AssetIndex::load(assets).map_err(|e| invalid("fiches d'asset", e))?;
    let previous = sheet.imported.take().map(|r| r.outputs).unwrap_or_default();
    let name_of = |p: &str| p.rsplit_once('/').map_or(p, |(_, n)| n).to_owned();
    // Place de chaque fichier produit, suivie par son identifiant.
    let places: BTreeMap<String, String> = files
        .iter()
        .map(|f| {
            let place = previous
                .get(&name_of(&f.path))
                .and_then(|o| index.resolve(&format!("{ASSET_ID_PREFIX}{}", o.id)))
                .filter(|p| assets.join(p).is_file())
                .unwrap_or(&f.path);
            (f.path.clone(), place.to_owned())
        })
        .collect();
    let moved: BTreeMap<String, String> = places
        .iter()
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect();
    let mut out = ImportPlan::default();
    let mut outputs = BTreeMap::new();
    for ImportedFile { path, bytes } in files {
        let name = name_of(&path);
        let place = places.get(&path).cloned().unwrap_or(path);
        let bytes = match String::from_utf8(bytes) {
            // Un fichier produit peut en désigner un autre (`.seanim` → `.png`).
            Ok(text) if !moved.is_empty() => {
                let r = Relinker {
                    moves: &moved,
                    files: &BTreeSet::new(),
                    ids: None,
                };
                r.text(&text, &place, &place).0.into_bytes()
            }
            Ok(text) => text.into_bytes(),
            Err(e) => e.into_bytes(),
        };
        let target = assets.join(&place);
        let mut meta = AssetMeta::new(&place, &bytes);
        if target.is_file() {
            let current = std::fs::read(&target).map_err(|e| PipeError::io(&target, &e))?;
            let current = se_core::content_hash(&current);
            if current != meta.hash && previous.get(&name).is_none_or(|o| o.hash != current) {
                out.conflicts.push(place.clone());
            }
            let old = sheet_of(assets, &place)?;
            meta.id = old.id;
            meta.former = old.former;
            meta.import = old.import;
        }
        outputs.insert(
            name,
            ImportOutput {
                id: meta.id.clone(),
                hash: meta.hash.clone(),
            },
        );
        out.written.push((place.clone(), bytes.len()));
        out.plan.ops.push(FileOp::Write(target, Some(bytes)));
        if is_tracked(&place) {
            out.plan.write_sheet(assets, &meta)?;
        }
    }
    sheet.size = bytes.len() as u64;
    sheet.hash = se_core::content_hash(&bytes);
    sheet.imported = Some(ImportRecord {
        source_hash: sheet.hash.clone(),
        layers: sheet.import.layers,
        outputs,
    });
    out.plan.write_sheet(assets, &sheet)?;
    Ok(out)
}

/// Sources déjà importées dont le contenu ou les réglages ont changé depuis : les seules à
/// réimporter.
///
/// # Errors
/// Dossier illisible.
pub fn outdated_sources(assets: &Path) -> Result<Vec<String>, PipeError> {
    let scan = scan_assets(assets).map_err(|e| invalid("fiches d'asset", e))?;
    Ok(scan
        .assets
        .into_iter()
        .filter(|a| {
            a.meta
                .imported
                .as_ref()
                .is_some_and(|r| r.source_hash != a.meta.hash || r.layers != a.meta.import.layers)
        })
        .map(|a| a.path)
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("se_ids_pipe_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("assets")).unwrap();
        d.join("assets")
    }

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn get(root: &Path, rel: &str) -> String {
        std::fs::read_to_string(root.join(rel)).unwrap()
    }

    const SCENE: &str = r#"{"version": 1, "entities": [
  {"components": {"Sprite": {"image": "img/a.png"}, "Script": {"path": "porte.luau"}}},
  {"components": {"Clip": {"clip": "img/b.glb#marche"}}}
]}"#;

    fn sample(name: &str) -> PathBuf {
        let a = dir(name);
        put(&a, "scenes/main.sescene", SCENE);
        put(&a, "img/a.png", "a");
        put(&a, "img/b.glb", "b");
        put(
            &a,
            "scripts/porte.luau",
            "-- l'image d'ici\nlocal i = 'img/a.png'\n",
        );
        put(
            &a,
            "../jeu.seproj",
            "# mon jeu\nversion = 1\nstart_scene = \"scenes/main.sescene\"\n",
        );
        plan_sync(&a, false).unwrap().plan.apply().unwrap();
        a
    }

    #[test]
    fn move_rewrites_every_kind_of_link_and_keeps_layout() {
        let a = sample("move");
        let pairs = [
            ("img".to_owned(), "visuel/2d".to_owned()),
            (
                "scripts/porte.luau".into(),
                "scripts/objets/porte.luau".into(),
            ),
            ("scenes/main.sescene".into(), "niveaux/".into()),
        ];
        let plan = plan_move(&a, &pairs).unwrap();
        plan.apply().unwrap();
        assert_eq!(
            get(&a, "niveaux/main.sescene"),
            SCENE
                .replace("img/a.png", "visuel/2d/a.png")
                .replace("img/b.glb", "visuel/2d/b.glb")
                .replace("porte.luau", "objets/porte.luau")
        );
        assert_eq!(
            get(&a, "scripts/objets/porte.luau"),
            "-- l'image d'ici\nlocal i = 'visuel/2d/a.png'\n"
        );
        assert_eq!(
            get(&a, "../jeu.seproj"),
            "# mon jeu\nversion = 1\nstart_scene = \"niveaux/main.sescene\"\n"
        );
        assert!(!a.join("img/a.png.semeta").exists());
        assert!(broken_links(&a).unwrap().is_empty());
        let again = plan_sync(&a, false).unwrap();
        assert!(again.plan.ops.is_empty(), "{:?}", again.plan.ops);
        let e = plan_move(&a, &[("img/zz.png".into(), "x.png".into())]).unwrap_err();
        assert!(e.to_string().contains("introuvable"), "{e}");
        assert!(plan_move(&a, &[("visuel".into(), "../dehors".into())]).is_err());
    }

    #[test]
    fn sync_repairs_files_moved_by_hand() {
        let a = sample("hand");
        std::fs::create_dir_all(a.join("props")).unwrap();
        std::fs::rename(a.join("img/a.png"), a.join("props/a.png")).unwrap();
        // Nouveau fichier à l'ancienne place d'un autre : il garde les liens.
        std::fs::rename(a.join("img/b.glb"), a.join("props/vieux.glb")).unwrap();
        std::fs::rename(a.join("img/b.glb.semeta"), a.join("props/vieux.glb.semeta")).unwrap();
        put(&a, "img/b.glb", "nouveau");
        let report = plan_sync(&a, false).unwrap();
        report.plan.apply().unwrap();
        assert_eq!(
            get(&a, "scenes/main.sescene"),
            SCENE.replace("img/a.png", "props/a.png")
        );
        assert!(!a.join("img/a.png.semeta").exists(), "fiche déplacée");
        assert!(a.join("props/a.png.semeta").exists());
        // Une vieille scène (autre branche Git) est réparée elle aussi.
        put(&a, "scenes/main.sescene", SCENE);
        let again = plan_sync(&a, false).unwrap();
        assert_eq!(again.plan.links(), 1, "{}", again.summary());
    }

    #[test]
    fn swapped_files_swap_their_links() {
        let a = dir("swap");
        put(&a, "a.png", "A");
        put(&a, "b.png", "B");
        put(&a, "s.sescene", r#"["a.png", "b.png"]"#);
        plan_sync(&a, false).unwrap().plan.apply().unwrap();
        for (from, to) in [("a.png", "t"), ("b.png", "a.png"), ("t", "b.png")] {
            std::fs::rename(a.join(from), a.join(to)).unwrap();
            let sheet = |n: &str| a.join(format!("{n}.semeta"));
            std::fs::rename(sheet(from), sheet(to)).unwrap();
        }
        plan_sync(&a, false).unwrap().plan.apply().unwrap();
        assert_eq!(get(&a, "s.sescene"), r#"["b.png", "a.png"]"#);
    }

    #[test]
    fn reimports_only_what_changed_and_follows_moved_outputs() {
        let a = dir("import");
        let psd = crate::import::tests::tiny_psd();
        std::fs::write(a.join("x.psd"), &psd).unwrap();
        std::fs::write(a.join("y.psd"), &psd).unwrap();
        for f in ["x.psd", "y.psd"] {
            let p = plan_import(&a, f, None).unwrap();
            assert!(p.conflicts.is_empty());
            p.plan.apply().unwrap();
        }
        assert!(outdated_sources(&a).unwrap().is_empty());
        plan_move(&a, &[("x.png".into(), "ui/logo.png".into())])
            .unwrap()
            .apply()
            .unwrap();
        let mut changed = psd;
        *changed.last_mut().unwrap() ^= 0xff;
        std::fs::write(a.join("x.psd"), &changed).unwrap();
        assert_eq!(outdated_sources(&a).unwrap(), ["x.psd"]);
        let before = std::fs::read(a.join("ui/logo.png")).unwrap();
        let p = plan_import(&a, "x.psd", None).unwrap();
        assert_eq!(p.written[0].0, "ui/logo.png");
        assert!(p.conflicts.is_empty());
        p.plan.apply().unwrap();
        assert_ne!(std::fs::read(a.join("ui/logo.png")).unwrap(), before);
        assert!(outdated_sources(&a).unwrap().is_empty());
        // Retouche à la main : signalée avant d'écraser.
        std::fs::write(a.join("ui/logo.png"), "retouche").unwrap();
        let p = plan_import(&a, "x.psd", None).unwrap();
        assert_eq!(p.conflicts, ["ui/logo.png"]);
    }
}
