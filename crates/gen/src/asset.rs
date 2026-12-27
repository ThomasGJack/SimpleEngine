//! De la demande au fichier : génération, retopologie, UV, LOD, squelette, écriture des
//! `.glb` et du manifeste `generated.json` (versionné) qui garde la trace de tout.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::pipeline::{LodSettings, auto_rig_humanoid, generate_lods, retopologize, unwrap_uvs};
use crate::{GenError, ModelProvider, StyleGuide, StyleScore, write_glb};

/// Version du manifeste `generated.json`.
pub const GENERATED_MANIFEST_VERSION: u32 = 1;

/// Nom de fichier du manifeste.
pub const MANIFEST_FILE: &str = "generated.json";

/// Demande de modèle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelRequest {
    /// Description (« un vieux puits en pierre »).
    pub prompt: String,
    /// Nom du fichier (sans extension) : lettres, chiffres, `_`, `-`.
    pub name: String,
    /// Graine (même graine = même modèle).
    #[serde(default)]
    pub seed: u64,
    /// Produire les niveaux de détail.
    #[serde(default = "yes")]
    pub lods: bool,
}

fn yes() -> bool {
    true
}

/// Un niveau de détail écrit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LodFile {
    /// Distance d'affichage (m).
    pub distance: f32,
    /// Fichier, relatif au dossier de sortie.
    pub file: String,
    /// Triangles.
    pub triangles: usize,
}

/// Fiche d'un modèle généré.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedModel {
    /// Nom.
    pub name: String,
    /// Description d'origine.
    pub prompt: String,
    /// Objet reconnu.
    pub object: String,
    /// Fournisseur.
    pub provider: String,
    /// Graine.
    pub seed: u64,
    /// Fichier `.glb` principal, relatif au dossier de sortie.
    pub file: String,
    /// Triangles du niveau 0.
    pub triangles: usize,
    /// Sommets soudés par la retopologie.
    pub welded: usize,
    /// Taille (largeur, hauteur, profondeur) en mètres.
    pub size: [f32; 3],
    /// Niveaux de détail.
    pub lods: Vec<LodFile>,
    /// Os du squelette (0 = pas de squelette).
    pub bones: usize,
    /// Respect du guide de style.
    pub style: StyleScore,
    /// Objet tiré de photos : d'où il vient et ce qui est mesuré.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<PhotoOrigin>,
}

/// Origine d'un objet tiré de photos (phase 216).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhotoOrigin {
    /// Noms des photos ; elles-mêmes ne sont pas copiées.
    pub photos: Vec<String>,
    /// Forme mesurée sur plusieurs photos ; `false` : devinée d'après une seule.
    pub measured: bool,
    /// Part de la surface qu'aucune photo ne montre (0 à 1).
    pub invented: f64,
    /// Matière, identifiant de la bibliothèque.
    pub material: String,
    /// Masse (kg).
    pub mass_kg: f64,
    /// Volume de matière (m³).
    pub volume_m3: f64,
    /// Modèles d'IA utilisés, avec leur licence.
    pub made_with: Vec<String>,
    /// Ce qu'il faut savoir : taille supposée, parties devinées, droits à vérifier.
    pub notes: Vec<String>,
}

/// Fichier audio ou texture généré.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedFile {
    /// Sorte (`texture`, `son`, `musique`, `voix`).
    pub kind: String,
    /// Nom.
    pub name: String,
    /// Description d'origine.
    pub prompt: String,
    /// Fichier, relatif au dossier de sortie.
    pub file: String,
    /// Fournisseur.
    pub provider: String,
}

/// Manifeste d'un dossier de contenu généré.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedManifest {
    /// Version du format.
    pub version: u32,
    /// Guide de style utilisé.
    pub style: String,
    /// Modèles.
    #[serde(default)]
    pub models: Vec<GeneratedModel>,
    /// Textures, sons, musiques, voix.
    #[serde(default)]
    pub files: Vec<GeneratedFile>,
}

impl GeneratedManifest {
    /// Lit le manifeste de `dir`, ou un manifeste vide.
    ///
    /// # Errors
    /// [`GenError`] si le fichier existe mais est invalide.
    pub fn load_or_new(dir: &Path, style: &StyleGuide) -> Result<Self, GenError> {
        let path = dir.join(MANIFEST_FILE);
        if !path.exists() {
            return Ok(Self {
                version: GENERATED_MANIFEST_VERSION,
                style: style.name.clone(),
                models: Vec::new(),
                files: Vec::new(),
            });
        }
        let text = std::fs::read_to_string(&path).map_err(|e| GenError::io(&path, &e))?;
        serde_json::from_str(&text).map_err(|e| GenError::format(&path, e))
    }

    /// Écrit le manifeste dans `dir`.
    ///
    /// # Errors
    /// [`GenError`] si l'écriture échoue.
    pub fn save(&self, dir: &Path) -> Result<(), GenError> {
        let path = dir.join(MANIFEST_FILE);
        let text = serde_json::to_string_pretty(self).map_err(|e| GenError::format(&path, e))?;
        std::fs::write(&path, text + "\n").map_err(|e| GenError::io(&path, &e))
    }

    /// Ajoute ou remplace la fiche d'un modèle.
    pub fn record_model(&mut self, model: GeneratedModel) {
        self.models.retain(|m| m.name != model.name);
        self.models.push(model);
    }

    /// Ajoute ou remplace un fichier.
    pub fn record_file(&mut self, file: GeneratedFile) {
        self.files.retain(|f| f.file != file.file);
        self.files.push(file);
    }
}

/// Vérifie un nom de fichier généré.
///
/// # Errors
/// [`GenError::Request`] si le nom est vide ou contient autre chose que lettres, chiffres,
/// `_` et `-`.
pub fn check_name(name: &str) -> Result<(), GenError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(GenError::Request(format!(
            "nom « {name} » refusé : lettres, chiffres, « _ » et « - » (64 au plus)"
        )))
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), GenError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| GenError::io(dir, &e))?;
    }
    std::fs::write(path, bytes).map_err(|e| GenError::io(path, &e))
}

/// Chaîne complète d'un modèle : fournisseur → retopologie → UV → squelette (personnages)
/// → LOD → `.glb` dans `out_dir` → fiche dans `generated.json`.
///
/// # Errors
/// [`GenError`] lisible à chaque étape.
pub fn generate_model_files(
    provider: &mut dyn ModelProvider,
    request: &ModelRequest,
    style: &StyleGuide,
    out_dir: &Path,
) -> Result<GeneratedModel, GenError> {
    check_name(&request.name)?;
    let provided = provider.text_to_model(&request.prompt, &request.name, style, request.seed)?;
    finish_model(provided, provider.name(), request, style, out_dir)
}

/// Comme [`generate_model_files`], depuis une image PNG.
///
/// # Errors
/// [`GenError`] lisible.
pub fn generate_model_from_image(
    provider: &mut dyn ModelProvider,
    png: &[u8],
    request: &ModelRequest,
    style: &StyleGuide,
    out_dir: &Path,
) -> Result<GeneratedModel, GenError> {
    check_name(&request.name)?;
    let provided = provider.image_to_model(png, &request.name, style)?;
    finish_model(provided, provider.name(), request, style, out_dir)
}

fn finish_model(
    provided: crate::ProvidedModel,
    provider: &str,
    request: &ModelRequest,
    style: &StyleGuide,
    out_dir: &Path,
) -> Result<GeneratedModel, GenError> {
    let mut model = provided.model;
    let mut welded = 0;
    for part in &mut model.parts {
        welded += retopologize(&mut part.mesh, 1e-4);
        unwrap_uvs(&mut part.mesh);
    }
    if provided.character {
        auto_rig_humanoid(&mut model);
    }
    let file = format!("{}.glb", request.name);
    write(&out_dir.join(&file), &write_glb(&model))?;
    let mut lods = Vec::new();
    if request.lods {
        for (i, lod) in generate_lods(&model, &LodSettings::default())
            .into_iter()
            .enumerate()
        {
            let f = format!("{}_lod{}.glb", request.name, i + 1);
            write(&out_dir.join(&f), &write_glb(&lod.model))?;
            lods.push(LodFile {
                distance: lod.distance,
                file: f,
                triangles: lod.model.triangle_count(),
            });
        }
    }
    let size = model.bounds().map_or([0.0; 3], |(lo, hi)| {
        [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]
    });
    let entry = GeneratedModel {
        name: request.name.clone(),
        prompt: request.prompt.clone(),
        object: provided.object,
        provider: provider.to_owned(),
        seed: request.seed,
        file,
        triangles: model.triangle_count(),
        welded,
        size,
        lods,
        bones: model.skeleton.as_ref().map_or(0, |s| s.bones.len()),
        style: style.score(&model),
        photo: None,
    };
    let mut manifest = GeneratedManifest::load_or_new(out_dir, style)?;
    manifest.record_model(entry.clone());
    manifest.save(out_dir)?;
    Ok(entry)
}

/// Écrit un fichier généré (texture, son…) et le note dans le manifeste.
///
/// # Errors
/// [`GenError`] lisible.
pub fn save_generated_file(
    out_dir: &Path,
    style: &StyleGuide,
    entry: GeneratedFile,
    bytes: &[u8],
) -> Result<GeneratedFile, GenError> {
    write(&out_dir.join(&entry.file), bytes)?;
    let mut manifest = GeneratedManifest::load_or_new(out_dir, style)?;
    manifest.record_file(entry.clone());
    manifest.save(out_dir)?;
    Ok(entry)
}
