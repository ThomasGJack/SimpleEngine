//! Pipeline complet appliqué au build : copie des seuls assets utilisés, atlas, textures
//! KTX2 au format de la machine visée, JSON compacté, puis vérification qu'aucune référence n'a été cassée.
//!
//! Les sources du projet ne sont jamais modifiées : tout se passe dans une copie (`out`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use se_core::ImportSettings;
use serde::Serialize;
use serde_json::Value;

use crate::PipeError;
use crate::atlas::{AtlasTable, MAX_ATLAS_ITEM, build_atlas_from_files, rewrite_sprites};
use crate::refs::{RefKind, UnusedAsset, UsageReport, analyze, list_files};
use crate::textures::{
    CompressedTexture, TextureMode, TextureTarget, TextureUsage, cached, compress_file, is_hdr,
    png_size, should_compress, shrink_file,
};

/// Fichier témoin d'un dossier produit par le pipeline (seul cas où il est vidé).
pub const PIPELINE_MARKER: &str = ".se-pipeline";
/// Dossier des atlas générés, dans la copie.
pub const ATLAS_DIR: &str = "atlas";

/// Réglages du pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PipelineOptions {
    /// Racines : scène de départ, fichiers `keep` du projet (motifs et dossiers acceptés).
    pub roots: Vec<String>,
    /// Exclut les assets inutilisés.
    pub strip_unused: bool,
    /// Regroupe les petites images de sprites dans un atlas.
    pub atlas: bool,
    /// Compression des textures.
    pub textures: TextureMode,
    /// Machine visée : elle fixe le format des textures compressées (phase 134).
    pub target: TextureTarget,
    /// Filtre 2D du projet = `linear` (le pixel art reste en PNG en mode `auto`).
    pub linear_filter: bool,
    /// Réécrit les JSON de données sans espaces.
    pub minify_json: bool,
    /// Suit le réglage `compress` de chaque fiche d'asset. Désactivé quand les mods peuvent
    /// remplacer les images : elles gardent alors leur nom et leur format.
    pub asset_compression: bool,
}

impl PipelineOptions {
    /// Réglages par défaut pour la scène de départ `start_scene`.
    #[must_use]
    pub fn for_scene(start_scene: &str) -> Self {
        Self {
            roots: vec![start_scene.to_owned()],
            strip_unused: true,
            atlas: true,
            textures: TextureMode::Auto,
            target: TextureTarget::Pc,
            linear_filter: false,
            minify_json: true,
            asset_compression: true,
        }
    }
}

/// Atlas produit par le pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AtlasInfo {
    /// Image de l'atlas (relative aux assets).
    pub image: String,
    /// Taille.
    pub size: [u32; 2],
    /// Images regroupées.
    pub images: Vec<String>,
    /// Sprites réécrits dans les scènes et prefabs.
    pub sprites_rewritten: usize,
}

/// Bilan du pipeline.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PipelineReport {
    /// Fichiers et octets du dossier source.
    pub files_before: usize,
    /// Octets du dossier source.
    pub bytes_before: u64,
    /// Fichiers et octets de la copie optimisée.
    pub files_after: usize,
    /// Octets de la copie optimisée.
    pub bytes_after: u64,
    /// Assets exclus (inutilisés).
    pub removed: Vec<UnusedAsset>,
    /// Atlas créé.
    pub atlas: Option<AtlasInfo>,
    /// Textures converties en KTX2.
    pub textures: Vec<CompressedTexture>,
    /// JSON compactés et octets gagnés.
    pub minified: (usize, u64),
    /// Références cassées déjà présentes dans les sources (signalées, pas corrigées).
    pub missing: Vec<(String, String)>,
    /// Étapes, en phrases.
    pub steps: Vec<String>,
}

impl PipelineReport {
    /// Baisse de taille en pourcentage (0 à 100).
    #[must_use]
    pub fn reduction_percent(&self) -> f64 {
        if self.bytes_before == 0 {
            return 0.0;
        }
        #[allow(clippy::cast_precision_loss)]
        let r = 100.0 * (1.0 - self.bytes_after as f64 / self.bytes_before as f64);
        r
    }

    /// Résumé en une ligne.
    #[must_use]
    pub fn summary(&self) -> String {
        // De toutes petites images grossissent une fois réunies dans une planche.
        let percent = self.reduction_percent().round();
        let sign = if percent < 0.0 { '+' } else { '−' };
        format!(
            "assets : {} fichiers / {} octets → {} fichiers / {} octets ({sign}{:.0} %)",
            self.files_before,
            self.bytes_before,
            self.files_after,
            self.bytes_after,
            percent.abs()
        )
    }
}

fn dir_bytes(dir: &Path, files: &[String]) -> u64 {
    files
        .iter()
        .map(|f| std::fs::metadata(dir.join(f)).map(|m| m.len()).unwrap_or(0))
        .sum()
}

fn prepare_out(out: &Path) -> Result<(), PipeError> {
    if out.exists() {
        let empty = std::fs::read_dir(out)
            .map_err(|e| PipeError::io(out, &e))?
            .next()
            .is_none();
        if !empty && !out.join(PIPELINE_MARKER).is_file() {
            return Err(PipeError::Invalid {
                what: out.display().to_string(),
                reason: "dossier non vide qui ne vient pas du pipeline : refus de le vider (choisir un autre dossier)".to_owned(),
            });
        }
        std::fs::remove_dir_all(out).map_err(|e| PipeError::io(out, &e))?;
    }
    std::fs::create_dir_all(out).map_err(|e| PipeError::io(out, &e))?;
    std::fs::write(out.join(PIPELINE_MARKER), b"ok").map_err(|e| PipeError::io(out, &e))
}

fn is_data_json(rel: &str) -> bool {
    [".sescene", ".seprefab", ".seanim", ".json"]
        .iter()
        .any(|e| rel.ends_with(e))
}

/// Images calculées des matières Patine gardées.
fn patine_images(keep: &[&String]) -> Vec<String> {
    let kept: BTreeSet<&str> = keep.iter().map(|f| f.as_str()).collect();
    (keep.iter())
        .filter(|f| se_ecs::is_patine_file(f))
        .flat_map(|f| {
            let folder = se_ecs::patine_folder(f);
            ["color", "normal", "surface", "emission"].map(|m| format!("{folder}/{m}.png"))
        })
        .filter(|f| kept.contains(f.as_str()))
        .collect()
}

fn all_refs(usage: &UsageReport, path: &str, ok: impl Fn(RefKind) -> bool) -> bool {
    usage
        .used
        .get(path)
        .is_some_and(|refs| !refs.is_empty() && refs.iter().all(|r| ok(r.kind)))
}

/// Applique `edit` à chaque JSON de données de `out` ; réécrit ceux qui changent.
fn edit_json(out: &Path, mut edit: impl FnMut(&mut Value) -> bool) -> Result<usize, PipeError> {
    let mut changed = 0;
    for rel in list_files(out)?.into_iter().filter(|f| is_data_json(f)) {
        let path = out.join(&rel);
        let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
        let Ok(mut value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if edit(&mut value) {
            let text = serde_json::to_string_pretty(&value).map_err(|e| PipeError::Invalid {
                what: rel.clone(),
                reason: e.to_string(),
            })?;
            std::fs::write(&path, text).map_err(|e| PipeError::io(&path, &e))?;
            changed += 1;
        }
    }
    Ok(changed)
}

fn replace_strings(value: &mut Value, from: &str, to: &str) -> bool {
    match value {
        Value::String(s) if s == from => {
            to.clone_into(s);
            true
        }
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |acc, v| replace_strings(v, from, to) | acc),
        Value::Object(map) => map
            .values_mut()
            .fold(false, |acc, v| replace_strings(v, from, to) | acc),
        _ => false,
    }
}

/// Textures compressées gardées d'un build à l'autre, relatif aux assets (dossier caché,
/// hors Git et hors build).
const TEXTURE_CACHE_DIR: &str = ".simpleengine/textures";
/// Une entrée du cache inutilisée depuis ce délai est supprimée.
const TEXTURE_CACHE_AGE: std::time::Duration = std::time::Duration::from_hours(30 * 24);

/// Supprime les vieilles entrées du cache que ce build n'a pas utilisées.
fn purge_cache(cache: &Path, used: &BTreeSet<String>) {
    for entry in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > TEXTURE_CACHE_AGE);
        if old && !used.contains(entry.file_name().to_string_lossy().as_ref()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `true` si un JSON de `out` découpe l'image `rel` en pixels (région de sprite, tuiles,
/// images d'animation) : la réduire décalerait les zones.
fn cut_in_pixels(out: &Path, rel: &str) -> Result<bool, PipeError> {
    fn cuts(value: &Value, rel: &str) -> bool {
        match value {
            Value::Array(items) => items.iter().any(|v| cuts(v, rel)),
            Value::Object(map) => {
                let here = map.values().any(|v| v.as_str() == Some(rel));
                let zones = ["region", "tile_px", "frame_size"]
                    .iter()
                    .any(|k| map.get(*k).is_some_and(|v| !v.is_null()));
                (here && zones) || map.values().any(|v| cuts(v, rel))
            }
            _ => false,
        }
    }
    for file in list_files(out)?.into_iter().filter(|f| is_data_json(f)) {
        let path = out.join(&file);
        let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
        if serde_json::from_str::<Value>(&text).is_ok_and(|v| cuts(&v, rel)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Rôle de l'image `rel` d'après les JSON de `out` : une normal map n'est désignée que par
/// des composants `SpriteNormal`.
fn usage_of(out: &Path, rel: &str) -> Result<TextureUsage, PipeError> {
    fn count(value: &Value, parent: &str, rel: &str, found: &mut (u32, u32)) {
        match value {
            Value::String(s) if s == rel => {
                if parent == "SpriteNormal" {
                    found.0 += 1;
                } else {
                    found.1 += 1;
                }
            }
            Value::Array(items) => items.iter().for_each(|v| count(v, parent, rel, found)),
            Value::Object(map) => {
                for (key, v) in map {
                    // `{"SpriteNormal": {"image": …}}` : le nom du composant suit la valeur.
                    let parent = if v.is_object() || v.is_array() {
                        key
                    } else {
                        parent
                    };
                    count(v, parent, rel, found);
                }
            }
            _ => {}
        }
    }
    let mut found = (0, 0);
    for file in list_files(out)?.into_iter().filter(|f| is_data_json(f)) {
        let path = out.join(&file);
        let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            count(&value, "", rel, &mut found);
        }
    }
    Ok(match found {
        (1.., 0) => TextureUsage::Normal,
        _ => TextureUsage::Color,
    })
}

/// Recompresse les textures des modèles `.glb` de `out`. Renvoie leurs bilans.
fn compress_models(
    out: &Path,
    models: &[(&str, TextureMode)],
    options: &PipelineOptions,
    cache: &Path,
    used: &mut BTreeSet<String>,
) -> Result<Vec<CompressedTexture>, PipeError> {
    let mut done = Vec::new();
    for (rel, mode) in models {
        let path = out.join(rel);
        let source = std::fs::read(&path).map_err(|e| PipeError::io(&path, &e))?;
        let kind = match mode {
            TextureMode::Auto => "glb-auto",
            TextureMode::Compressed => "glb-compressed",
            TextureMode::Png => continue,
        };
        // Un modèle sans rien à convertir a une entrée vide dans le cache.
        let (packed, entry) = cached(
            Some(cache),
            &format!("{}-{kind}", options.target.name()),
            &source,
            || {
                Ok(crate::glb::compress_glb(&source, *mode, options.target)
                    .map_err(|e| PipeError::Invalid {
                        what: (*rel).to_owned(),
                        reason: e.to_string(),
                    })?
                    .unwrap_or_default())
            },
        )?;
        used.extend(entry);
        if packed.is_empty() {
            continue;
        }
        done.extend(crate::glb::describe_glb(rel, &source, &packed));
        std::fs::write(&path, &packed).map_err(|e| PipeError::io(&path, &e))?;
    }
    Ok(done)
}

/// Exécute le pipeline : lit `assets`, écrit la copie optimisée dans `out` (créé ; vidé
/// seulement s'il vient d'un pipeline précédent).
///
/// # Errors
/// Racine introuvable, image illisible, écriture impossible, ou référence cassée par le
/// pipeline (vérification finale).
#[allow(clippy::too_many_lines)]
pub fn optimize(
    assets: &Path,
    out: &Path,
    options: &PipelineOptions,
) -> Result<PipelineReport, PipeError> {
    let all = list_files(assets)?;
    let usage = analyze(assets, &options.roots)?;
    let mut report = PipelineReport {
        files_before: all.len(),
        bytes_before: dir_bytes(assets, &all),
        missing: usage.missing.clone(),
        ..PipelineReport::default()
    };
    prepare_out(out)?;

    // 1. Copie (seulement les fichiers utilisés si demandé).
    let keep: Vec<&String> = if options.strip_unused {
        report.removed.clone_from(&usage.unused);
        report.steps.push(format!(
            "{} asset(s) inutilisé(s) exclu(s) ({} octets)",
            usage.unused.len(),
            usage.unused_bytes
        ));
        all.iter().filter(|f| usage.used.contains_key(*f)).collect()
    } else {
        all.iter().collect()
    };
    for rel in &keep {
        let (src, dst) = (assets.join(rel), out.join(rel));
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| PipeError::io(parent, &e))?;
        }
        std::fs::copy(&src, &dst).map_err(|e| PipeError::io(&src, &e))?;
    }

    // 1 bis. Fiches d'asset (phase 133) : liens par identifiant ou ancien chemin remplacés
    // par le chemin actuel, puis réglages d'import de chaque image.
    let links = crate::ids::settle_links(assets, out)?;
    if links > 0 {
        report
            .steps
            .push(format!("{links} lien(s) vers des assets déplacés suivis"));
    }
    let mut imports: BTreeMap<&str, ImportSettings> = BTreeMap::new();
    for rel in keep.iter().filter(|f| {
        let f = f.to_ascii_lowercase();
        [".png", ".hdr", ".glb"].iter().any(|e| f.ends_with(e))
    }) {
        if assets.join(se_core::meta_path(rel)).is_file() {
            let import = crate::ids::sheet_of(assets, rel)?.import;
            if !import.is_default() {
                imports.insert(rel, import);
            }
        }
    }
    for (rel, max) in imports.iter().filter_map(|(r, i)| Some((*r, i.max_size?))) {
        if !rel.to_ascii_lowercase().ends_with(".png") {
            continue;
        }
        if cut_in_pixels(out, rel)? {
            report.steps.push(format!(
                "« {rel} » gardée en pleine taille : une scène ou une animation y découpe des zones en pixels"
            ));
        } else if let Some((w, h)) = shrink_file(out, rel, max)? {
            report
                .steps
                .push(format!("« {rel} » réduite à {w}×{h} (max_size = {max})"));
        }
    }

    // 2. Atlas des petites images utilisées uniquement par des Sprite de scènes/prefabs.
    if options.atlas {
        let mut candidates: Vec<String> = keep
            .iter()
            .filter(|f| f.to_ascii_lowercase().ends_with(".png"))
            .filter(|f| all_refs(&usage, f, |k| k == RefKind::SpriteImage))
            // Une image réglée à part (compression, filtre, taille) garde son fichier.
            .filter(|f| !imports.contains_key(f.as_str()))
            .filter(|f| {
                png_size(&assets.join(f))
                    .is_ok_and(|(w, h)| w <= MAX_ATLAS_ITEM && h <= MAX_ATLAS_ITEM)
            })
            .map(|f| (*f).clone())
            .collect();
        candidates.sort();
        if candidates.len() >= 2 {
            let atlas = build_atlas_from_files(assets, &candidates)?;
            let image = format!("{ATLAS_DIR}/atlas_0.png");
            let dir = out.join(ATLAS_DIR);
            std::fs::create_dir_all(&dir).map_err(|e| PipeError::io(&dir, &e))?;
            std::fs::write(out.join(&image), crate::atlas::atlas_png(&atlas)?)
                .map_err(|e| PipeError::io(&dir, &e))?;
            let table = AtlasTable {
                version: 1,
                image: image.clone(),
                size: [atlas.width, atlas.height],
                regions: atlas.regions.clone(),
            };
            let table_path = dir.join("atlas_0.atlas.json");
            std::fs::write(
                &table_path,
                serde_json::to_string_pretty(&table).unwrap_or_default(),
            )
            .map_err(|e| PipeError::io(&table_path, &e))?;
            let mut rewritten = 0;
            edit_json(out, |v| {
                let n = rewrite_sprites(v, &image, &atlas.regions);
                rewritten += n;
                n > 0
            })?;
            for c in &candidates {
                let _ = std::fs::remove_file(out.join(c));
            }
            report.steps.push(format!(
                "atlas {}×{} : {} image(s) regroupée(s), {rewritten} sprite(s) réécrit(s)",
                atlas.width,
                atlas.height,
                candidates.len()
            ));
            report.atlas = Some(AtlasInfo {
                image,
                size: [atlas.width, atlas.height],
                images: candidates,
                sprites_rewritten: rewritten,
            });
        }
    }

    // 3. Textures KTX2 (images référencées seulement par des données JSON).
    let compress_of = |i: &ImportSettings| i.compress.clone().filter(|_| options.asset_compression);
    let compress_wanted = |i: &ImportSettings| compress_of(i).is_some_and(|c| c != "png");
    if options.textures != TextureMode::Png || imports.values().any(compress_wanted) {
        let cache = assets.join(TEXTURE_CACHE_DIR);
        let mode_of = |rel: &str| match imports.get(rel).and_then(compress_of) {
            Some(m) => TextureMode::parse(&m),
            None => Ok(options.textures),
        };
        let mut entries = BTreeSet::new();
        let atlas_image = report.atlas.as_ref().map(|a| a.image.clone());
        let mut candidates: Vec<String> = keep
            .iter()
            .filter(|f| f.to_ascii_lowercase().ends_with(".png") || is_hdr(f))
            .filter(|f| out.join(f).is_file())
            .filter(|f| {
                all_refs(&usage, f, |k| {
                    matches!(k, RefKind::SpriteImage | RefKind::Json)
                })
            })
            .map(|f| (*f).clone())
            .collect();
        candidates.extend(atlas_image);
        for rel in candidates {
            let import = imports.get(rel.as_str());
            let mode = mode_of(&rel)?;
            let linear = match import.and_then(|i| i.filter.as_deref()) {
                Some(f) => f == "linear",
                None => options.linear_filter,
            };
            // Une image HDR n'a pas de pixel art à protéger : convertie sauf mode « png ».
            let wanted = if is_hdr(&rel) {
                mode != TextureMode::Png
            } else {
                let (w, h) = png_size(&out.join(&rel))?;
                should_compress(mode, w, h, linear)
            };
            if !wanted {
                continue;
            }
            let role = usage_of(out, &rel)?;
            let (done, entry) = compress_file(out, &rel, Some(&cache), options.target, role)?;
            entries.extend(entry);
            edit_json(out, |v| replace_strings(v, &rel, &done.output))?;
            let _ = std::fs::remove_file(out.join(&rel));
            report.textures.push(done);
        }
        // Images des matières Patine : le jeu lit `color.ktx2` à la place de `color.png`.
        if options.asset_compression && options.textures != TextureMode::Png {
            for rel in patine_images(&keep) {
                let (w, h) = png_size(&out.join(&rel))?;
                if !should_compress(options.textures, w, h, true) {
                    continue;
                }
                let role = if rel.ends_with("/normal.png") {
                    TextureUsage::Normal
                } else {
                    TextureUsage::Color
                };
                let (done, entry) = compress_file(out, &rel, Some(&cache), options.target, role)?;
                entries.extend(entry);
                let _ = std::fs::remove_file(out.join(&rel));
                report.textures.push(done);
            }
        }
        // 3 bis. Textures de couleur des modèles : le fichier garde son nom, donc tout ce
        // qui le désigne (scène, script, ressource) reste valable.
        let models = keep
            .iter()
            .filter(|f| f.to_ascii_lowercase().ends_with(".glb"))
            .map(|f| Ok((f.as_str(), mode_of(f)?)))
            .collect::<Result<Vec<_>, PipeError>>()?;
        report.textures.extend(compress_models(
            out,
            &models,
            options,
            &cache,
            &mut entries,
        )?);
        purge_cache(&cache, &entries);
        if !report.textures.is_empty() {
            let vram: u64 = report
                .textures
                .iter()
                .map(|t| t.vram_before.saturating_sub(t.vram_after))
                .sum();
            let mut formats: BTreeMap<&str, u32> = BTreeMap::new();
            for t in &report.textures {
                *formats.entry(&t.format).or_default() += 1;
            }
            let formats: Vec<String> = formats
                .iter()
                .map(|(name, n)| format!("{n} en {name}"))
                .collect();
            report.steps.push(format!(
                "{} texture(s) compressée(s) pour {} : {} ({vram} octets de mémoire vidéo économisés)",
                report.textures.len(),
                options.target.name(),
                formats.join(", ")
            ));
        }
    }

    // 4. JSON compactés.
    if options.minify_json {
        let (mut count, mut saved) = (0, 0_u64);
        for rel in list_files(out)?.into_iter().filter(|f| is_data_json(f)) {
            let path = out.join(&rel);
            let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let compact = serde_json::to_string(&value).unwrap_or_else(|_| text.clone());
            if compact.len() < text.len() {
                saved += (text.len() - compact.len()) as u64;
                std::fs::write(&path, &compact).map_err(|e| PipeError::io(&path, &e))?;
                count += 1;
            }
        }
        report.minified = (count, saved);
        report
            .steps
            .push(format!("{count} JSON compacté(s) ({saved} octets gagnés)"));
    }

    // 5. Vérification : aucune nouvelle référence cassée.
    let after = analyze(out, &options.roots)?;
    let before: BTreeSet<&String> = usage.missing.iter().map(|(_, s)| s).collect();
    let broken: Vec<String> = after
        .missing
        .iter()
        .filter(|(_, s)| !before.contains(s))
        .map(|(f, s)| format!("{f} → {s}"))
        .collect();
    if !broken.is_empty() {
        return Err(PipeError::Invalid {
            what: "pipeline d'assets".to_owned(),
            reason: format!(
                "références cassées après optimisation : {}",
                broken.join(", ")
            ),
        });
    }
    let files_after: Vec<String> = list_files(out)?;
    report.files_after = files_after.len();
    report.bytes_after = dir_bytes(out, &files_after);
    Ok(report)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        crate::encode_png(w, h, &rgba.repeat((w * h) as usize)).unwrap()
    }

    #[test]
    fn a_package_that_grows_says_so() {
        let summary = |after| {
            let report = PipelineReport {
                bytes_before: 100,
                bytes_after: after,
                ..PipelineReport::default()
            };
            report.summary()
        };
        assert!(summary(199).ends_with("(+99 %)"), "{}", summary(199));
        assert!(summary(60).ends_with("(−40 %)"), "{}", summary(60));
    }

    #[test]
    fn full_pipeline_on_small_project() {
        let base = std::env::temp_dir().join(format!("se_pipe_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let assets = base.join("assets");
        let w = |rel: &str, bytes: &[u8]| {
            let p = assets.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        w(
            "scenes/main.sescene",
            br#"{"version": 1, "entities": [
            {"components": {"Sprite": {"image": "img/a.png", "size": [1, 1]}}},
            {"components": {"Sprite": {"image": "img/b.png", "size": [1, 1]}}},
            {"components": {"Sprite": {"image": "img/fond.png", "size": [10, 10]}}}
        ]}"#,
        );
        w("img/a.png", &png(8, 8, [255, 0, 0, 255]));
        w("img/b.png", &png(16, 4, [0, 255, 0, 255]));
        w("img/fond.png", &png(600, 64, [10, 20, 30, 255]));
        w("img/inutile.png", &png(64, 64, [1, 2, 3, 255]));
        let mut options = PipelineOptions::for_scene("scenes/main.sescene");
        options.textures = TextureMode::Compressed;
        let out = base.join("out");
        let report = optimize(&assets, &out, &options).unwrap();
        assert_eq!(report.removed.len(), 1);
        let atlas = report.atlas.as_ref().unwrap();
        assert_eq!(atlas.images, ["img/a.png", "img/b.png"]);
        // Atlas + grande image de fond convertis en KTX2.
        let outputs: Vec<&str> = report.textures.iter().map(|t| t.output.as_str()).collect();
        assert_eq!(outputs, ["img/fond.ktx2", "atlas/atlas_0.ktx2"]);
        let scene = std::fs::read_to_string(out.join("scenes/main.sescene")).unwrap();
        assert!(
            scene.contains("atlas/atlas_0.ktx2") && scene.contains("img/fond.ktx2"),
            "{scene}"
        );
        assert!(!scene.contains('\n'), "JSON compacté");
        let tex = se_render::ImageData::from_file(out.join("img/fond.ktx2")).unwrap();
        let px = tex.pixel(5, 5).unwrap();
        for (got, want) in px.iter().zip([10_u8, 20, 30, 255]) {
            assert!(got.abs_diff(want) <= 1, "{px:?}");
        }
        // Les sources ne bougent pas.
        assert!(assets.join("img/a.png").is_file());
        // Un dossier étranger n'est jamais vidé.
        let e = optimize(&assets, &assets, &options)
            .unwrap_err()
            .to_string();
        assert!(e.contains("refus"), "{e}");
    }
    #[test]
    fn sheets_drive_links_size_filter_and_compression() {
        let base = std::env::temp_dir().join(format!("se_opt_ids_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let assets = base.join("assets");
        let w = |rel: &str, bytes: &[u8]| {
            let p = assets.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        w("img/a.png", &png(64, 64, [255, 0, 0, 255]));
        w("img/b.png", &png(64, 32, [0, 255, 0, 255]));
        w("img/c.png", &png(16, 16, [0, 0, 255, 255]));
        crate::ids::plan_sync(&assets, false)
            .unwrap()
            .plan
            .apply()
            .unwrap();
        let id = crate::ids::sheet_of(&assets, "img/b.png").unwrap().id;
        // `a` déplacée à la main après coup, `b` désignée par identifiant.
        w(
            "scenes/main.sescene",
            format!(
                r#"[{{"Sprite": {{"image": "img/a.png"}}}}, {{"Sprite": {{"image": "id:{id}"}}}},
                {{"Sprite": {{"image": "img/c.png", "region": [0, 0, 8, 8]}}}}]"#
            )
            .as_bytes(),
        );
        std::fs::create_dir_all(assets.join("deco")).unwrap();
        std::fs::rename(assets.join("img/a.png"), assets.join("deco/a.png")).unwrap();
        for (rel, import) in [
            (
                "img/b.png",
                ImportSettings {
                    compress: Some("bc7".into()),
                    max_size: Some(16),
                    ..ImportSettings::default()
                },
            ),
            (
                "img/c.png",
                ImportSettings {
                    filter: Some("linear".into()),
                    max_size: Some(8),
                    ..ImportSettings::default()
                },
            ),
        ] {
            crate::ids::plan_settings(&assets, rel, import)
                .unwrap()
                .apply()
                .unwrap();
        }
        let out = base.join("out");
        let options = PipelineOptions::for_scene("scenes/main.sescene");
        let report = optimize(&assets, &out, &options).unwrap();
        let scene = std::fs::read_to_string(out.join("scenes/main.sescene")).unwrap();
        assert!(
            scene.contains("\"deco/a.png\"") && scene.contains("\"img/b.ktx2\""),
            "{scene}"
        );
        assert_eq!(report.textures.len(), 1, "seule b demande BC7");
        assert_eq!(report.textures[0].vram_after, 16 * 8, "b réduite à 16×8");
        assert_eq!(png_size(&out.join("img/c.png")).unwrap(), (16, 16));
        assert!(
            report.steps.iter().any(|s| s.contains("pleine taille")),
            "{:?}",
            report.steps
        );
        assert_eq!(
            se_core::asset_filter(&out, "img/c.png").as_deref(),
            Some("linear")
        );
        assert!(!out.join("img/b.png.semeta").exists());
        // Deuxième build : la texture vient du cache.
        let cache = assets.join(TEXTURE_CACHE_DIR);
        let entry = std::fs::read_dir(&cache)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let stamp = std::fs::metadata(&entry).unwrap().modified().unwrap();
        optimize(&assets, &out, &options).unwrap();
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
        assert_eq!(
            std::fs::metadata(&entry).unwrap().modified().unwrap(),
            stamp
        );
        // Images remplaçables par un mod : ni conversion, ni changement de nom.
        let moddable = PipelineOptions {
            textures: TextureMode::Png,
            asset_compression: false,
            ..options
        };
        assert!(
            optimize(&assets, &out, &moddable)
                .unwrap()
                .textures
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
