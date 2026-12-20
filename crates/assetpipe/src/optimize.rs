//! Pipeline complet appliqué au build : copie des seuls assets utilisés, atlas, textures
//! KTX2/BC7, JSON compacté, puis vérification qu'aucune référence n'a été cassée.
//!
//! Les sources du projet ne sont jamais modifiées : tout se passe dans une copie (`out`).

use std::collections::BTreeSet;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::PipeError;
use crate::atlas::{AtlasTable, MAX_ATLAS_ITEM, build_atlas_from_files, rewrite_sprites};
use crate::refs::{RefKind, UnusedAsset, UsageReport, analyze, list_files};
use crate::textures::{CompressedTexture, TextureMode, compress_file, png_size, should_compress};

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
    /// Filtre 2D du projet = `linear` (le pixel art reste en PNG en mode `auto`).
    pub linear_filter: bool,
    /// Réécrit les JSON de données sans espaces.
    pub minify_json: bool,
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
            linear_filter: false,
            minify_json: true,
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
    /// Textures converties en KTX2 BC7.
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
        format!(
            "assets : {} fichiers / {} octets → {} fichiers / {} octets (−{:.0} %)",
            self.files_before,
            self.bytes_before,
            self.files_after,
            self.bytes_after,
            self.reduction_percent()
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

    // 2. Atlas des petites images utilisées uniquement par des Sprite de scènes/prefabs.
    if options.atlas {
        let mut candidates: Vec<String> = keep
            .iter()
            .filter(|f| f.to_ascii_lowercase().ends_with(".png"))
            .filter(|f| all_refs(&usage, f, |k| k == RefKind::SpriteImage))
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

    // 3. Textures KTX2 BC7 (images référencées seulement par des données JSON).
    if options.textures != TextureMode::Png {
        let atlas_image = report.atlas.as_ref().map(|a| a.image.clone());
        let mut candidates: Vec<String> = keep
            .iter()
            .filter(|f| f.to_ascii_lowercase().ends_with(".png"))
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
            let (w, h) = png_size(&out.join(&rel))?;
            if !should_compress(options.textures, w, h, options.linear_filter) {
                continue;
            }
            let done = compress_file(out, &rel)?;
            edit_json(out, |v| replace_strings(v, &rel, &done.output))?;
            let _ = std::fs::remove_file(out.join(&rel));
            report.textures.push(done);
        }
        if !report.textures.is_empty() {
            let vram: u64 = report
                .textures
                .iter()
                .map(|t| t.vram_before - t.vram_after)
                .sum();
            report.steps.push(format!(
                "{} texture(s) en KTX2 BC7 + zstd ({vram} octets de mémoire vidéo économisés)",
                report.textures.len()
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
        options.textures = TextureMode::Bc7;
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
}
