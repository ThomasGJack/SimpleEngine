//! Images calculées d'une matière : dossier à côté du fichier, copie en mémoire, et calcul en
//! arrière-plan pendant la partie.
//!
//! `matieres/mur.sepatine` a ses images dans `matieres/mur.patine/` : `color.png`, `normal.png`
//! (vert vers le haut), `surface.png` (occlusion, rugosité, métal), `emission.png`, `height.png`
//! (16 bits) et `patine.json`, la fiche.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use image::RgbaImage;
use se_ecs::{PatineSheet, is_patine_file, patine_folder};

use crate::PatineError;
use crate::document::Document;
use crate::gpu::Baker;
use crate::program::{Map, Program};

/// Matières calculées gardées en mémoire.
const KEPT: usize = 12;
/// La carte graphique est rendue après ce temps sans calcul.
const IDLE: Duration = Duration::from_secs(20);

/// Images d'une matière.
#[derive(Debug, Clone)]
pub struct Baked {
    /// Fiche.
    pub sheet: PatineSheet,
    /// Images par carte.
    pub maps: Arc<BTreeMap<Map, RgbaImage>>,
    /// Ce que le graphe demande et que SE ne calcule pas.
    pub warnings: Vec<String>,
}

static BAKER: Mutex<Option<Baker>> = Mutex::new(None);
static MEMORY: Mutex<Vec<Arc<Baked>>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lance `work` sur la carte graphique, ouverte au premier usage.
///
/// # Errors
/// Aucune carte graphique, ou erreur de `work`.
pub fn with_gpu<T>(
    work: impl FnOnce(&mut Baker) -> Result<T, PatineError>,
) -> Result<T, PatineError> {
    let mut slot = lock(&BAKER);
    if slot.is_none() {
        *slot = Some(open_gpu()?);
    }
    let Some(baker) = slot.as_mut() else {
        return Err(PatineError::Gpu("indisponible".to_owned()));
    };
    let result = work(baker);
    if matches!(result, Err(PatineError::Gpu(_))) {
        // Carte perdue ou mémoire pleine : repartir d'une carte neuve la prochaine fois.
        *slot = None;
    }
    result
}

fn open_gpu() -> Result<Baker, PatineError> {
    let mut wanted = wgpu::InstanceDescriptor::new_without_display_handle();
    if cfg!(windows) {
        // Voir `GpuContext::default_backends` : le pilote OpenGL d'AMD plante à la fermeture.
        wanted.backends = wgpu::Backends::VULKAN | wgpu::Backends::DX12;
    }
    let instance = wgpu::Instance::new(wanted.with_env());
    let gpu = |e: &dyn std::fmt::Display| PatineError::Gpu(e.to_string());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..wgpu::RequestAdapterOptions::default()
    }))
    .map_err(|e| {
        PatineError::Gpu(format!(
            "aucune carte graphique utilisable sur cette machine ({e}) ; calculer la matière dans l'éditeur, ses images PNG serviront partout"
        ))
    })?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("se_patine"),
        required_limits: adapter.limits(),
        ..wgpu::DeviceDescriptor::default()
    }))
    .map_err(|e| gpu(&e))?;
    Ok(Baker::new(&device, &queue))
}

/// Lit une image du projet citée par un graphe : seulement sous `assets`.
#[must_use]
pub fn project_image(assets: &Path, path: &str) -> Option<RgbaImage> {
    let path = path.trim_start_matches("res://").replace('\\', "/");
    if path.split('/').any(|p| p == "..") || Path::new(&path).is_absolute() || path.contains(':') {
        return None;
    }
    let image = image::open(assets.join(path)).ok()?;
    let big = image.width().max(image.height()) > 8192;
    (!big).then(|| image.to_rgba8())
}

/// Calcule les images d'une matière avec ces réglages.
///
/// # Errors
/// Graphe invalide, ou carte graphique indisponible.
pub fn bake(
    document: &Document,
    values: &BTreeMap<String, f32>,
    assets: &Path,
) -> Result<Arc<Baked>, PatineError> {
    let values = document.live_values(values);
    let hash = document.fingerprint(&values);
    if let Some(ready) = remembered(&hash) {
        // La taille réelle et la profondeur du creux ne changent pas les images.
        if !same_size(&ready.sheet, document) {
            let mut same = Baked::clone(&ready);
            same.sheet.meters = document.meters;
            same.sheet.depth = document.depth;
            return Ok(Arc::new(same));
        }
        return Ok(ready);
    }
    let graph = document.graph(&values)?;
    let program = Program::material(&graph)?;
    let mut warnings = program.warnings.clone();
    for path in program.images.values() {
        if project_image(assets, path).is_none() {
            warnings.push(format!(
                "image « {path} » introuvable dans les assets : remplacée par du noir"
            ));
        }
    }
    let mut maps = with_gpu(|baker| {
        baker.run(&program, document.resolution, &|path| {
            project_image(assets, path)
        })
    })?;
    if !program.transparent
        && let Some(color) = maps.get_mut(&Map::Color)
    {
        color.pixels_mut().for_each(|p| p.0[3] = 255);
    }
    if document.depth > 0.0 && !carve(&mut maps) {
        warnings.push(
            "creux sans effet : relier une hauteur à l'entrée « depth » du nœud Material (blanc : le fond)"
                .to_owned(),
        );
    }
    let id = graph.material().ok_or(PatineError::NoMaterial)?;
    #[allow(clippy::cast_possible_truncation)]
    let number = |name| graph.number(id, name, 1.0) as f32;
    let baked = Arc::new(Baked {
        sheet: PatineSheet {
            version: 1,
            hash,
            meters: document.meters,
            maps: maps.keys().map(|m| m.name().to_owned()).collect(),
            emission: number("emission_energy"),
            normal: number("normal"),
            transparent: program.transparent,
            depth: document.depth,
        },
        maps: Arc::new(maps),
        warnings,
    });
    let mut memory = lock(&MEMORY);
    if memory.len() >= KEPT {
        memory.remove(0);
    }
    memory.push(Arc::clone(&baked));
    Ok(baked)
}

fn same_size(sheet: &PatineSheet, document: &Document) -> bool {
    sheet.meters.to_bits() == document.meters.to_bits()
        && sheet.depth.to_bits() == document.depth.to_bits()
}

/// Range la hauteur dans l'alpha de la surface, étirée du plus creux (0) au plus haut (255) : le
/// haut du relief est ainsi au ras du maillage, là où les objets sont posés. `false` si la
/// matière n'a pas de hauteur.
fn carve(maps: &mut BTreeMap<Map, RgbaImage>) -> bool {
    let Some(height) = maps.get(&Map::Height) else {
        return false;
    };
    let heights: Vec<u16> = (height.pixels())
        .map(|p| u16::from_be_bytes([p.0[0], p.0[1]]))
        .collect();
    let mut sorted = heights.clone();
    sorted.sort_unstable();
    // Quelques pixels isolés ne fixent pas l'échelle.
    let rare = sorted.len() / 200;
    let (Some(low), Some(high)) = (sorted.get(rare), sorted.iter().rev().nth(rare)) else {
        return false;
    };
    let (low, span) = (f32::from(*low), f32::from(high - low));
    if span < 1.0 {
        return false;
    }
    let Some(surface) = maps.get_mut(&Map::Surface) else {
        return false;
    };
    for (pixel, h) in surface.pixels_mut().zip(heights) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let h = ((f32::from(h) - low) / span * 255.0).round() as u8;
        pixel.0[3] = h;
    }
    true
}

/// Images de cette empreinte encore en mémoire.
#[must_use]
pub fn remembered(hash: &str) -> Option<Arc<Baked>> {
    let mut memory = lock(&MEMORY);
    let at = memory.iter().position(|b| b.sheet.hash == hash)?;
    let found = memory.remove(at);
    memory.push(Arc::clone(&found));
    Some(found)
}

fn file_error(path: &Path, error: &dyn std::fmt::Display) -> PatineError {
    PatineError::File(format!("{} : {error}", path.display()))
}

/// Dossier des images d'un fichier de matière.
#[must_use]
pub fn folder(file: &Path) -> PathBuf {
    PathBuf::from(patine_folder(&file.to_string_lossy()))
}

/// Fiche du dossier d'images, s'il existe.
#[must_use]
pub fn sheet(folder: &Path) -> Option<PatineSheet> {
    let text = std::fs::read_to_string(folder.join(PatineSheet::FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Écrit les images dans `folder`. La fiche est écrite en dernier : un dossier à moitié écrit
/// n'est jamais pris pour complet.
///
/// # Errors
/// Écriture impossible.
pub fn write(folder: &Path, baked: &Baked) -> Result<(), PatineError> {
    std::fs::create_dir_all(folder).map_err(|e| file_error(folder, &e))?;
    let sheet_path = folder.join(PatineSheet::FILE);
    let _ = std::fs::remove_file(&sheet_path);
    for map in Map::ALL {
        let path = folder.join(format!("{}.png", map.name()));
        let Some(image) = baked.maps.get(&map) else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        let done = if map == Map::Height {
            let grey: image::ImageBuffer<image::Luma<u16>, Vec<u16>> =
                image::ImageBuffer::from_fn(image.width(), image.height(), |x, y| {
                    let p = image.get_pixel(x, y).0;
                    image::Luma([u16::from_be_bytes([p[0], p[1]])])
                });
            grey.save(&path)
        } else if (map == Map::Color && baked.sheet.transparent)
            || (map == Map::Surface && baked.sheet.depth > 0.0)
        {
            image.save(&path)
        } else {
            // Sans alpha inutile, le fichier est plus petit.
            image::DynamicImage::ImageRgba8(image.clone())
                .to_rgb8()
                .save(&path)
        };
        done.map_err(|e| file_error(&path, &e))?;
    }
    let text =
        serde_json::to_string_pretty(&baked.sheet).map_err(|e| file_error(&sheet_path, &e))?;
    se_core::write_atomic(&sheet_path, (text + "\n").as_bytes())
        .map_err(|e| file_error(&sheet_path, &e))
}

/// Lit une matière.
///
/// # Errors
/// Fichier absent ou invalide.
pub fn read(file: &Path) -> Result<Document, PatineError> {
    let text = std::fs::read_to_string(file).map_err(|e| file_error(file, &e))?;
    Document::read(&text).map_err(|e| file_error(file, &e))
}

/// Matières du projet, chemins relatifs aux assets, les 200 premières.
#[must_use]
pub fn list(assets: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if out.len() >= 200 {
                return;
            }
            if path.is_dir() && depth < 6 {
                walk(root, &path, depth + 1, out);
            } else if is_patine_file(&path.to_string_lossy())
                && let Ok(rel) = path.strip_prefix(root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(assets, assets, 0, &mut out);
    out.sort();
    out
}

/// Refait les images de `file` si elles ne correspondent plus. `true` si elles ont été refaites.
///
/// # Errors
/// Fichier invalide, carte graphique indisponible, écriture impossible.
pub fn refresh(file: &Path, assets: &Path) -> Result<bool, PatineError> {
    let document = read(file)?;
    let values = BTreeMap::new();
    let folder = folder(file);
    let hash = document.fingerprint(&values);
    if let Some(mut known) = sheet(&folder).filter(|s| s.hash == hash) {
        // La taille réelle et la profondeur du creux ne changent pas les images.
        if !same_size(&known, &document) {
            known.meters = document.meters;
            known.depth = document.depth;
            let path = folder.join(PatineSheet::FILE);
            let text = serde_json::to_string_pretty(&known).map_err(|e| file_error(&path, &e))?;
            se_core::write_atomic(&path, (text + "\n").as_bytes())
                .map_err(|e| file_error(&path, &e))?;
        }
        return Ok(false);
    }
    write(&folder, &*bake(&document, &values, assets)?)?;
    Ok(true)
}

/// Refait les images périmées de toutes les matières du projet, avant de l'exporter. Renvoie ce
/// qui n'a pas pu l'être.
#[must_use]
pub fn refresh_all(assets: &Path) -> Vec<String> {
    (list(assets).into_iter())
        .filter_map(|file| {
            let error = refresh(&assets.join(&file), assets).err()?;
            let known = sheet(&folder(&assets.join(&file))).is_some();
            let shown = if known {
                "ses anciennes images sont exportées"
            } else {
                "les objets qui la portent garderont leurs couleurs"
            };
            Some(format!(
                "matière « {file} » non calculée, {shown} : {error}"
            ))
        })
        .collect()
}

/// Calcul demandé pendant la partie.
struct Job {
    hash: String,
    document: Document,
    values: BTreeMap<String, f32>,
    assets: PathBuf,
}

#[derive(Default)]
struct Queue {
    jobs: Vec<Job>,
    running: bool,
    /// Empreintes demandées, et l'erreur de celles qui ont échoué.
    asked: HashSet<String>,
    failed: BTreeMap<String, String>,
}

static QUEUE: LazyLock<(Mutex<Queue>, Condvar)> = LazyLock::new(Default::default);
static DONE: AtomicU64 = AtomicU64::new(0);

/// Augmente à chaque calcul terminé en arrière-plan.
#[must_use]
pub fn finished() -> u64 {
    DONE.load(Ordering::Acquire)
}

/// Pourquoi le calcul en arrière-plan de cette empreinte a échoué.
#[must_use]
pub fn failure(hash: &str) -> Option<String> {
    lock(&QUEUE.0).failed.get(hash).cloned()
}

/// Demande un calcul en arrière-plan. Une demande déjà faite est ignorée.
pub fn request(document: &Document, values: &BTreeMap<String, f32>, assets: &Path) {
    let hash = document.fingerprint(values);
    let mut queue = lock(&QUEUE.0);
    if queue.failed.contains_key(&hash) || !queue.asked.insert(hash.clone()) {
        return;
    }
    // Un réglage qui défile laisse des demandes périmées : seules les plus récentes comptent.
    if queue.jobs.len() >= KEPT {
        let old = queue.jobs.remove(0);
        queue.asked.remove(&old.hash);
    }
    queue.jobs.push(Job {
        hash,
        document: document.clone(),
        values: values.clone(),
        assets: assets.to_owned(),
    });
    if !queue.running {
        queue.running = std::thread::Builder::new()
            .name("patine".to_owned())
            .spawn(work)
            .is_ok();
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(job) = queue.jobs.pop() {
        // Une page n'a pas d'autre fil : la matière est cuite tout de suite.
        drop(queue);
        finish(&job);
        return;
    }
    QUEUE.1.notify_one();
}

fn work() {
    se_threads::background();
    loop {
        let mut queue = lock(&QUEUE.0);
        while queue.jobs.is_empty() {
            let (back, wait) = QUEUE
                .1
                .wait_timeout(queue, IDLE)
                .unwrap_or_else(PoisonError::into_inner);
            queue = back;
            if wait.timed_out() && queue.jobs.is_empty() {
                queue.running = false;
                drop(queue);
                *lock(&BAKER) = None;
                return;
            }
        }
        let Some(job) = queue.jobs.pop() else {
            continue;
        };
        drop(queue);
        finish(&job);
    }
}

fn finish(job: &Job) {
    let result = bake(&job.document, &job.values, &job.assets);
    let mut queue = lock(&QUEUE.0);
    queue.asked.remove(&job.hash);
    if let Err(e) = result {
        queue.failed.insert(job.hash.clone(), e.to_string());
    }
    drop(queue);
    DONE.fetch_add(1, Ordering::Release);
}
