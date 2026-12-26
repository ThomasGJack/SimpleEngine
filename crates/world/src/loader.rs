//! Chargement asynchrone : fils d'arrière-plan qui lisent, désérialisent et valident le
//! contenu des cellules (tuiles, intérieurs). Le fil du moteur ne fait ensuite que créer les
//! entités, avec un budget de temps par image (voir `streamer`).
//!
//! Point d'extension : [`TileContentLoader`]. Le contenu de base d'une tuile = ses entités
//! (fragment `.sescene`) ; un autre système (ex. le terrain de la phase 26) ajoute son propre
//! chargeur qui produit des [`TilePiece`] pour la même tuile, dans le même fil d'arrière-plan.

use std::collections::{BTreeMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use glam::Vec2;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, SerializedComponents};
use serde_json::Value;

use crate::format::{TileCoord, parse_tile_scene};

/// Cellule streamée d'un espace : une tuile de la grille ou un intérieur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CellKey {
    /// Tuile de la grille.
    Tile(TileCoord),
    /// Intérieur (ID de l'intérieur dans la carte).
    Interior(u32),
}

impl std::fmt::Display for CellKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tile(c) => write!(f, "tuile {c}"),
            Self::Interior(id) => write!(f, "intérieur {id}"),
        }
    }
}

/// Ce qu'un chargeur sait de la cellule à charger (lu dans un fil d'arrière-plan).
#[derive(Debug, Clone)]
pub struct TileLoadRequest<'a> {
    /// Nom de la carte.
    pub map_name: &'a str,
    /// ID de la carte.
    pub map_id: u32,
    /// Instance (0 = monde ouvert).
    pub instance: u32,
    /// Cellule.
    pub cell: CellKey,
    /// Côté d'une tuile (m).
    pub tile_size: f32,
    /// Coins de la tuile au sol (`None` pour un intérieur).
    pub bounds: Option<(Vec2, Vec2)>,
    /// Dossier du `.seworld` (les chemins des fichiers y sont relatifs).
    pub map_dir: &'a Path,
}

/// Morceau de contenu prêt à être appliqué sur le fil du moteur.
pub enum TilePiece {
    /// Entité décrite par ses composants (noms du registre). Avec un `WorldId` non nul, elle
    /// est persistante : son état modifié est conservé au déchargement. Sans `WorldId`, elle
    /// est régénérable : simplement supprimée au déchargement.
    Entity(SerializedComponents),
    /// Contenu sur mesure (ex. morceau de terrain avec son maillage déjà calculé).
    Custom(Box<dyn CustomPiece>),
}

impl std::fmt::Debug for TilePiece {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Entity(c) => f.debug_tuple("Entity").field(c).finish(),
            Self::Custom(_) => f.write_str("Custom(..)"),
        }
    }
}

/// Contenu sur mesure d'une tuile, préparé en arrière-plan, appliqué sur le fil du moteur.
pub trait CustomPiece: Send + Sync {
    /// Crée les entités dans le monde et les renvoie : le streamer les supprimera au
    /// déchargement de la tuile (contenu régénérable, jamais sauvegardé). Doit être court
    /// (le gros du travail se fait dans [`TileContentLoader::load`]).
    ///
    /// # Errors
    /// Message lisible ; la tuile est quand même considérée chargée.
    fn spawn(self: Box<Self>, world: &mut World) -> Result<Vec<Entity>, String>;
}

/// Source de contenu d'une tuile, appelée dans un fil d'arrière-plan à chaque chargement.
///
/// Le chargeur d'entités `.sescene` est intégré ; ce trait sert à brancher d'autres
/// contenus (terrain, végétation procédurale…) sans que `se_world` en dépende.
pub trait TileContentLoader: Send + Sync + 'static {
    /// Nom court (journal, `world_status`).
    fn name(&self) -> &str;
    /// Prépare le contenu de la cellule (lecture disque, génération, maillage…).
    ///
    /// # Errors
    /// Message lisible ; il apparaît dans les erreurs du streamer et `world_status`.
    fn load(&self, request: &TileLoadRequest<'_>) -> Result<Vec<TilePiece>, String>;
}

/// Pièce validée en arrière-plan.
pub(crate) enum ReadyPiece {
    /// Entité aux composants canoniques (re-sérialisés après validation).
    Entity {
        /// `WorldId` (ID du modèle de carte) ; `None` = régénérable.
        world_id: Option<u64>,
        components: SerializedComponents,
        /// Empreinte des composants : détecte une modification au déchargement.
        fingerprint: u64,
    },
    Custom(Box<dyn CustomPiece>),
}

/// Modifications d'une cellule par rapport à son fichier : `WorldId` → nouvel état
/// (`None` = supprimée ou partie ailleurs). Une entité absente du fichier est ajoutée.
pub(crate) type CellOverrides = BTreeMap<u64, Option<SerializedComponents>>;

/// Travail confié à un fil de chargement.
pub(crate) struct LoadJob {
    pub space: (u32, u32),
    pub cell: CellKey,
    pub generation: u64,
    pub map_name: Arc<str>,
    pub map_dir: Arc<Path>,
    pub tile_size: f32,
    /// Fichier `.sescene` de la cellule (relatif à `map_dir`), s'il y en a un.
    pub file: Option<String>,
    pub overrides: Option<CellOverrides>,
    pub loaders: Arc<[Arc<dyn TileContentLoader>]>,
}

/// Résultat d'un chargement.
pub(crate) struct LoadResult {
    pub space: (u32, u32),
    pub cell: CellKey,
    pub generation: u64,
    pub pieces: Result<Vec<ReadyPiece>, String>,
    /// Temps passé en arrière-plan (µs).
    pub micros: u64,
}

/// Empreinte de composants (ordre trié : `SerializedComponents` est un `BTreeMap`).
pub(crate) fn fingerprint(components: &SerializedComponents) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (name, value) in components {
        if crate::components::SPACE_COMPONENTS.contains(&name.as_str()) {
            continue;
        }
        name.hash(&mut hasher);
        value.to_string().hash(&mut hasher);
    }
    hasher.finish()
}

/// Valide les composants dans un monde jetable et renvoie leur forme canonique (telle que
/// le moteur la sérialiserait) : l'empreinte est alors comparable au déchargement.
fn canonicalize(
    scratch: &mut World,
    registry: &ComponentRegistry,
    components: SerializedComponents,
) -> Result<SerializedComponents, String> {
    let mut entity = scratch.spawn_empty();
    let id = entity.id();
    for (name, value) in components {
        if let Err(e) = registry.insert(&mut entity, &name, value) {
            entity.despawn();
            return Err(e.to_string());
        }
    }
    let out = registry
        .serialize_entity(scratch, id)
        .map_err(|e| e.to_string());
    scratch.despawn(id);
    let mut out = out?;
    for name in crate::components::SPACE_COMPONENTS {
        out.remove(name);
    }
    Ok(out)
}

fn run_job(
    job: &LoadJob,
    registry: &ComponentRegistry,
    scratch: &mut World,
) -> Result<Vec<ReadyPiece>, String> {
    let mut raw: Vec<TilePiece> = Vec::new();
    if let Some(file) = &job.file {
        let path: PathBuf = job.map_dir.join(file);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("impossible de lire « {} » : {e}", path.display()))?;
        let scene =
            parse_tile_scene(&text, &path.display().to_string()).map_err(|e| e.to_string())?;
        raw.extend(
            scene
                .entities
                .into_iter()
                .map(|e| TilePiece::Entity(e.components)),
        );
    }
    // Modifications conservées : remplacent, suppriment ou ajoutent des entités.
    if let Some(overrides) = &job.overrides {
        let mut seen = std::collections::BTreeSet::new();
        raw.retain_mut(|piece| {
            let TilePiece::Entity(components) = piece else {
                return true;
            };
            let Some(id) = components.get("WorldId").and_then(Value::as_u64) else {
                return true;
            };
            seen.insert(id);
            match overrides.get(&id) {
                None => true,
                Some(None) => false,
                Some(Some(replacement)) => {
                    components.clone_from(replacement);
                    true
                }
            }
        });
        for (id, state) in overrides {
            if let Some(components) = state
                && !seen.contains(id)
            {
                raw.push(TilePiece::Entity(components.clone()));
            }
        }
    }
    let (bounds, tile_size) = match job.cell {
        CellKey::Tile(c) => (Some(c.bounds(job.tile_size)), job.tile_size),
        CellKey::Interior(_) => (None, job.tile_size),
    };
    let request = TileLoadRequest {
        map_name: &job.map_name,
        map_id: job.space.0,
        instance: job.space.1,
        cell: job.cell,
        tile_size,
        bounds,
        map_dir: &job.map_dir,
    };
    for loader in job.loaders.iter() {
        let pieces = loader
            .load(&request)
            .map_err(|e| format!("chargeur « {} », {} : {e}", loader.name(), job.cell))?;
        raw.extend(pieces);
    }
    let mut ready = Vec::with_capacity(raw.len());
    for (index, piece) in raw.into_iter().enumerate() {
        if index % YIELD_EVERY == YIELD_EVERY - 1 {
            std::thread::yield_now();
        }
        match piece {
            TilePiece::Custom(custom) => ready.push(ReadyPiece::Custom(custom)),
            TilePiece::Entity(components) => {
                let components = canonicalize(scratch, registry, components).map_err(|e| {
                    format!(
                        "{} de la carte « {} », entité n° {index} : {e}",
                        job.cell, job.map_name
                    )
                })?;
                let world_id = components
                    .get("WorldId")
                    .and_then(Value::as_u64)
                    .filter(|id| *id != 0);
                ready.push(ReadyPiece::Entity {
                    world_id,
                    fingerprint: fingerprint(&components),
                    components,
                });
            }
        }
    }
    Ok(ready)
}

/// Intervalle de sondage des fils de chargement quand la file est vide.
const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(2);

/// Un fil de chargement cède son cœur toutes les `YIELD_EVERY` entités validées : s'il
/// partage le cœur du fil moteur, celui-ci reprend la main en quelques dizaines de µs.
const YIELD_EVERY: usize = 16;

/// Fils de chargement.
pub(crate) struct WorkerPool {
    jobs: Option<Sender<LoadJob>>,
    results: Mutex<Receiver<LoadResult>>,
    handles: Vec<JoinHandle<()>>,
    /// Tuiles à lire sur place, dans une page web qui n'a qu'un fil.
    here: Mutex<VecDeque<LoadJob>>,
    registry: Arc<ComponentRegistry>,
}

impl WorkerPool {
    pub(crate) fn new(workers: usize, registry: Arc<ComponentRegistry>) -> Self {
        let (job_tx, job_rx) = std::sync::mpsc::channel::<LoadJob>();
        let (result_tx, result_rx) = std::sync::mpsc::channel::<LoadResult>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let handles = (0..workers.max(1))
            .filter_map(|i| {
                let job_rx = Arc::clone(&job_rx);
                let result_tx = result_tx.clone();
                let registry = Arc::clone(&registry);
                std::thread::Builder::new()
                    .name(format!("se_world-load-{i}"))
                    .spawn(move || {
                        let mut scratch = World::new();
                        loop {
                            // Attente par sondage (et non `recv` bloquant) : le fil du
                            // moteur ne réveille jamais un fil de chargement en lui confiant
                            // une tâche. Un réveil direct place souvent le fil réveillé sur
                            // le cœur du moteur, qui perd alors la main le temps de lire une
                            // tuile (saccade de plusieurs ms mesurée).
                            let job = {
                                let rx = job_rx.lock().unwrap_or_else(PoisonError::into_inner);
                                rx.try_recv()
                            };
                            let job = match job {
                                Ok(job) => job,
                                Err(TryRecvError::Empty) => {
                                    std::thread::sleep(POLL_INTERVAL);
                                    continue;
                                }
                                Err(TryRecvError::Disconnected) => break,
                            };
                            if result_tx
                                .send(load(&job, &registry, &mut scratch))
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .ok()
            })
            .collect();
        Self {
            jobs: Some(job_tx),
            results: Mutex::new(result_rx),
            handles,
            here: Mutex::default(),
            registry,
        }
    }

    /// Nombre de fils réellement démarrés.
    pub(crate) fn worker_count(&self) -> usize {
        self.handles.len()
    }

    pub(crate) fn submit(&self, job: LoadJob) -> Result<(), String> {
        match &self.jobs {
            Some(tx) if !self.handles.is_empty() => tx
                .send(job)
                .map_err(|_| "fils de chargement arrêtés".to_owned()),
            // Une page n'a qu'un fil : une tuile est lue à chaque [`Self::drain`].
            _ if cfg!(target_arch = "wasm32") => {
                let mut here = self.here.lock().unwrap_or_else(PoisonError::into_inner);
                here.push_back(job);
                Ok(())
            }
            _ => Err("aucun fil de chargement n'a pu démarrer".to_owned()),
        }
    }

    /// Résultats disponibles, sans attendre.
    pub(crate) fn drain(&self) -> Vec<LoadResult> {
        let rx = self.results.lock().unwrap_or_else(PoisonError::into_inner);
        let mut out = Vec::new();
        while let Ok(r) = rx.try_recv() {
            out.push(r);
        }
        let mut here = self.here.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(job) = here.pop_front() {
            out.push(load(&job, &self.registry, &mut World::new()));
        }
        out
    }
}

fn load(job: &LoadJob, registry: &ComponentRegistry, scratch: &mut World) -> LoadResult {
    let start = Instant::now();
    let pieces = run_job(job, registry, scratch);
    LoadResult {
        space: job.space,
        cell: job.cell,
        generation: job.generation,
        pieces,
        micros: u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX),
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        self.jobs = None;
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}
