//! Objets habillés d'une matière Patine (phase 172).
//!
//! Un objet habillé est un modèle à part, nommé par [`PREFIX`] suivi de ce qui le décrit : modèle
//! de départ, images, taille. Il suit ainsi le même chemin que les autres modèles (chargement en
//! parallèle, mémoire vidéo, niveaux de détail). Les images sont partagées entre tous les objets
//! d'une même matière.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use glam::Vec3;
use se_ecs::{Patine, PatinePlacement, PatineSheet};
use se_patine::document::Document;
use se_patine::files;
use se_render::{ImageData, ModelData, RenderError, SurfaceImages, SurfacePlacement};
use serde::{Deserialize, Serialize};

/// Début du nom d'un modèle habillé.
pub(crate) const PREFIX: &str = "@patine:";
/// Les fichiers de matière sont relus à cet intervalle.
const LOOK_EVERY: Duration = Duration::from_millis(400);

/// Description d'un modèle habillé.
#[derive(Serialize, Deserialize)]
struct Dressed {
    model: String,
    hash: String,
    folder: PathBuf,
    meters: f32,
    /// Vrai creux, en part du côté de l'image.
    #[serde(default)]
    relief: f32,
    scale: [f32; 3],
    by_model: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    part: String,
}

struct Known {
    modified: Option<SystemTime>,
    path: PathBuf,
    document: Result<Document, String>,
    /// Fiche du dossier d'images, et sa date.
    sheet: Option<PatineSheet>,
    sheet_modified: Option<SystemTime>,
    /// Empreintes déjà calculées, par réglages.
    prints: HashMap<String, String>,
}

/// Matières de la scène.
#[derive(Default)]
pub(crate) struct Patines {
    files: HashMap<String, Known>,
    looked: Option<Instant>,
    /// Calculs terminés à la dernière image.
    finished: u64,
    /// Dernières images montrées, par fichier et réglages demandés.
    shown: HashMap<String, String>,
    sizes: HashMap<(String, String), HashSet<[i32; 3]>>,
    /// Empreintes impossibles à calculer ici.
    failed: HashSet<String>,
    problems: Vec<(String, PathBuf, String)>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn full_path(assets: &Path, file: &str) -> PathBuf {
    se_core::asset_path(assets, file)
}

impl Patines {
    /// `true` si une matière affichée a changé : la liste des modèles est à refaire.
    pub(crate) fn changed(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        let finished = files::finished();
        let mut changed = std::mem::replace(&mut self.finished, finished) != finished;
        if self.looked.is_none_or(|t| t.elapsed() >= LOOK_EVERY) {
            self.looked = Some(Instant::now());
            let before = self.files.len();
            self.files.retain(|_, known| {
                modified(&known.path) == known.modified
                    && modified(&files::folder(&known.path).join(PatineSheet::FILE))
                        == known.sheet_modified
            });
            changed |= self.files.len() != before;
        }
        changed
    }

    /// `true` si `file` est une matière lisible.
    pub(crate) fn readable(&self, file: &str) -> bool {
        self.files.get(file).is_some_and(|k| k.document.is_ok())
    }

    /// Problèmes nouveaux : fichier, chemin complet, message.
    pub(crate) fn problems(&mut self) -> Vec<(String, PathBuf, String)> {
        std::mem::take(&mut self.problems)
    }

    /// Nom du modèle `model` habillé de `patine`, ou `None` si la matière ne peut pas être
    /// montrée (l'objet garde alors ses couleurs).
    pub(crate) fn dressed(
        &mut self,
        assets: &Path,
        model: &str,
        patine: &Patine,
        scale: Vec3,
    ) -> Option<String> {
        if !self.files.contains_key(&patine.file) {
            let path = full_path(assets, &patine.file);
            let folder = files::folder(&path);
            let known = Known {
                modified: modified(&path),
                document: files::read(&path).map_err(|e| e.to_string()),
                sheet: files::sheet(&folder),
                sheet_modified: modified(&folder.join(PatineSheet::FILE)),
                prints: HashMap::new(),
                path,
            };
            if let Err(e) = &known.document {
                self.problems
                    .push((patine.file.clone(), known.path.clone(), e.clone()));
            }
            self.files.insert(patine.file.clone(), known);
        }
        let known = self.files.get_mut(&patine.file)?;
        // Un jeu exporté peut ne garder que les images.
        let document = match &known.document {
            Ok(document) => Some(document),
            Err(_) if known.sheet.is_some() => None,
            Err(_) => return None,
        };
        let baked = known.sheet.as_ref().map(|s| s.hash.as_str());
        let hash = match document {
            None => baked?.to_owned(),
            Some(document) => {
                let values = document.live_values(&patine.values);
                let slot = format!("{}\n{values:?}", patine.file);
                let wanted = known
                    .prints
                    .entry(slot.clone())
                    .or_insert_with(|| document.fingerprint(&values))
                    .clone();
                if baked == Some(&wanted) || files::remembered(&wanted).is_some() {
                    self.shown.insert(patine.file.clone(), wanted.clone());
                    self.shown.insert(slot, wanted.clone());
                    wanted
                } else if let Some(old) = (self.shown.get(&slot))
                    .or_else(|| self.shown.get(&patine.file))
                    .cloned()
                    .or_else(|| baked.map(str::to_owned))
                    .filter(|_| files::failure(&wanted).is_none())
                {
                    // Les images précédentes restent affichées pendant le calcul.
                    files::request(document, &values, assets);
                    old
                } else if self.failed.contains(&wanted) {
                    baked?.to_owned()
                } else {
                    // Rien à montrer en attendant : calculées tout de suite.
                    match files::bake(document, &values, assets) {
                        Ok(_) => {
                            self.shown.insert(patine.file.clone(), wanted.clone());
                            wanted
                        }
                        Err(e) => {
                            let path = known.path.clone();
                            self.failed.insert(wanted);
                            self.problems
                                .push((patine.file.clone(), path, e.to_string()));
                            baked?.to_owned()
                        }
                    }
                }
            }
        };
        let meters = if patine.meters > 0.0 {
            patine.meters
        } else {
            document.map_or_else(
                || known.sheet.as_ref().map_or(2.0, |s| s.meters),
                |d| d.meters,
            )
        };
        let relief = document.map_or_else(
            || known.sheet.as_ref().map_or(0.0, PatineSheet::relief),
            |d| d.depth / d.meters,
        );
        let by_model = patine.placement == PatinePlacement::Model;
        let scale = if by_model {
            Vec3::ONE
        } else {
            let sizes = self
                .sizes
                .entry((model.to_owned(), patine.file.clone()))
                .or_default();
            se_look::patine_scale(scale, sizes)
        };
        let dressed = Dressed {
            model: if model.starts_with('@') {
                model.to_owned()
            } else {
                full_path(assets, model).to_string_lossy().into_owned()
            },
            hash,
            folder: files::folder(&known.path),
            meters,
            relief,
            scale: scale.into(),
            by_model,
            part: patine.part.clone(),
        };
        serde_json::to_string(&dressed)
            .ok()
            .map(|text| format!("{PREFIX}{text}"))
    }
}

type Images = Arc<SurfaceImages>;
static IMAGES: Mutex<Vec<(String, Images)>> = Mutex::new(Vec::new());
/// Matières dont les images restent prêtes à habiller un modèle de plus.
const KEPT: usize = 16;

fn picture(image: &image::RgbaImage) -> Result<ImageData, RenderError> {
    ImageData::from_rgba(image.width(), image.height(), image.as_raw().clone())
}

fn images(hash: &str, folder: &Path) -> Result<Images, RenderError> {
    let mut known = IMAGES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(at) = known.iter().position(|(h, _)| h == hash) {
        let found = known.remove(at);
        let images = Arc::clone(&found.1);
        known.push(found);
        return Ok(images);
    }
    let look = if let Some(baked) = files::remembered(hash) {
        se_look::patine_images(&baked.sheet, |name| {
            let found = baked.maps.iter().find(|(m, _)| m.name() == name);
            found.map(|(_, image)| picture(image)).transpose()
        })?
    } else {
        let sheet = files::sheet(folder).ok_or_else(|| RenderError::Model {
            origin: folder.display().to_string(),
            message: format!("fiche {} absente ou illisible", PatineSheet::FILE),
        })?;
        se_look::patine_images(&sheet, |name| {
            // Un build remplace les PNG par des textures compressées.
            let compressed = folder.join(format!("{name}.ktx2"));
            let path = if compressed.is_file() {
                compressed
            } else {
                folder.join(format!("{name}.png"))
            };
            ImageData::from_file(path).map(Some)
        })?
    };
    let look = Arc::new(look);
    if known.len() >= KEPT {
        known.remove(0);
    }
    known.push((hash.to_owned(), Arc::clone(&look)));
    Ok(look)
}

/// Charge un modèle habillé (`name` commence par [`PREFIX`]).
pub(crate) fn load(name: &str) -> Result<ModelData, RenderError> {
    let error = |message: String| RenderError::Model {
        origin: "matière Patine".to_owned(),
        message,
    };
    let text = name.strip_prefix(PREFIX).unwrap_or(name);
    let dressed: Dressed = serde_json::from_str(text).map_err(|e| error(e.to_string()))?;
    let mut model = crate::view3d::load_model_data(Path::new(&dressed.model))?;
    let look = SurfaceImages {
        relief: dressed.relief,
        ..SurfaceImages::clone(&*images(&dressed.hash, &dressed.folder)?)
    };
    let placement = if dressed.by_model {
        SurfacePlacement::Model
    } else {
        SurfacePlacement::Meters {
            meters: dressed.meters,
            scale: dressed.scale.into(),
        }
    };
    model
        .dress(&look, placement, &dressed.part)
        .map_err(error)?;
    Ok(model)
}

/// Calcule à l'avance les images d'un objet, pour que la prochaine image dessinée les montre.
///
/// # Errors
/// Fichier invalide ou carte graphique indisponible.
pub fn prepare(
    assets: &Path,
    file: &str,
    values: &BTreeMap<String, f32>,
) -> Result<(), se_patine::PatineError> {
    let document = files::read(&full_path(assets, file))?;
    files::bake(&document, values, assets).map(|_| ())
}
