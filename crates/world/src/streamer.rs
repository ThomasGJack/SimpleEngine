//! Le streamer : décide quelles cellules charger ou décharger autour des sources, confie la
//! lecture aux fils d'arrière-plan et applique le résultat sur le fil du moteur avec un
//! budget de temps par image (découpage temporel).
//!
//! Création directe (documentée) : les entités streamées sont créées et supprimées
//! directement dans le monde, **sans** passer par `CommandHistory` — charger une tuile n'est
//! pas une modification du monde et ne doit pas remplir l'historique d'annulation. Les
//! modifications faites par l'éditeur, l'IA ou les scripts (via `Command`) sur une entité
//! streamée sont conservées : au déchargement, l'état de chaque entité modifiée est gardé en
//! mémoire (et réécrit dans les fichiers par [`WorldStreamer::write_back`]).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::query::Without;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::Vec2;
use se_command::{EntityId, IdAllocator};
use se_ecs::ComponentRegistry;
use serde::Serialize;
use serde_json::Value;

use crate::WorldError;
use crate::components::{
    Dormant, InstanceId, InteriorId, MapId, SPACE_COMPONENTS, StreamingSource, TileMember, WorldId,
    WorldInstance, ground_position,
};
use crate::error::list;
use crate::format::{TileCoord, WorldFile};
use crate::loader::{
    CellKey, CellOverrides, LoadJob, ReadyPiece, TileContentLoader, WorkerPool, fingerprint,
};

/// Clé d'un espace streamé : (carte, instance).
pub type SpaceKey = (u32, u32);

/// Réglages du streaming.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StreamingConfig {
    /// Une tuile est chargée si elle est à moins de ce rayon d'une source (m).
    pub load_radius: f32,
    /// Hystérésis : une tuile chargée n'est déchargée qu'au-delà de `load_radius + unload_margin`.
    pub unload_margin: f32,
    /// Préchargement devant : on charge aussi autour de la position prévue dans ce délai (s).
    pub lookahead_secs: f32,
    /// Temps maximal passé à créer / supprimer des entités par appel à `update` (µs).
    pub frame_budget_us: u64,
    /// Nombre de fils de chargement.
    pub workers: usize,
    /// Chargements en cours au plus (priorité recalculée à chaque image pour les autres).
    pub max_in_flight: usize,
    /// Plafond d'entités streamées chargées (mémoire bornée).
    pub max_loaded_entities: usize,
}

impl Default for StreamingConfig {
    fn default() -> Self {
        Self {
            load_radius: 250.0,
            unload_margin: 100.0,
            lookahead_secs: 3.0,
            frame_budget_us: 1_500,
            workers: 2,
            max_in_flight: 6,
            max_loaded_entities: 60_000,
        }
    }
}

/// État d'une cellule, vu de l'extérieur (aperçu, `world_status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CellState {
    /// Pas de contenu à cet endroit (hors de la carte ou tuile vide).
    Empty,
    /// Non chargée.
    Unloaded,
    /// Lecture en arrière-plan.
    Loading,
    /// Lue, en cours de création sur le fil du moteur.
    Applying,
    /// Chargée.
    Loaded,
    /// En cours de déchargement.
    Unloading,
}

enum Status {
    Loading,
    Applying(VecDeque<ReadyPiece>),
    Loaded,
    Unloading,
}

struct Member {
    entity: Entity,
    world_id: Option<u64>,
    fingerprint: u64,
}

struct Cell {
    status: Status,
    generation: u64,
    members: Vec<Member>,
    /// Entités attendues (fichier), pour le plafond mémoire.
    expected: usize,
    /// Intérieur : quelqu'un est dedans (entités actives).
    active: bool,
}

struct MapInfo {
    file: WorldFile,
    dir: Arc<Path>,
    name: Arc<str>,
    path: PathBuf,
    tiles: HashMap<TileCoord, usize>,
}

struct SpaceState {
    map: Arc<MapInfo>,
    /// `EntityId = WorldId + offset`.
    offset: i64,
    template: Option<String>,
    cells: HashMap<CellKey, Cell>,
    overrides: HashMap<CellKey, CellOverrides>,
    /// Enfants enregistrés et supprimés avec leur parent, pas encore retirés de leur cellule
    /// (`WorldId` → cellule où ils sont enregistrés).
    carried: HashMap<u64, CellKey>,
}

/// Position au sol qui décide de la tuile : celle de l'ancêtre le plus haut (phase 110 : une
/// voiture et ses roues restent dans la même tuile).
fn family_position(world: &World, entity: Entity) -> Option<Vec2> {
    ground_position(world, se_ecs::root_of(world, entity))
}

/// Nombre d'ancêtres.
fn depth(world: &World, entity: Entity) -> usize {
    std::iter::successors(se_ecs::parent_of(world, entity), |e| {
        se_ecs::parent_of(world, *e)
    })
    .count()
}

/// Cite le parent par son `WorldId` dans des composants à enregistrer. Un parent qui n'est
/// pas dans la carte ne peut pas être cité : l'enfant est enregistré à sa place, sans lien.
fn parent_to_file(
    world: &World,
    entity: Entity,
    components: &mut se_ecs::SerializedComponents,
    offset: i64,
) {
    if !components.contains_key(se_ecs::PARENT) {
        return;
    }
    let id = se_ecs::parent_of(world, entity)
        .filter(|p| world.get::<WorldId>(*p).is_some())
        .and_then(|p| world.get::<EntityId>(p))
        .map(|id| (id.0 as i64 - offset).max(1) as u64);
    se_core::set_parent_id(components, id);
}

/// Source de streaming (joueur, caméra, source de test de l'IA).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Source {
    /// Nom unique (`entity:<id>` pour une entité `StreamingSource`).
    pub name: String,
    /// Carte.
    pub map: u32,
    /// Instance.
    pub instance: u32,
    /// Intérieur où se trouve la source (0 = dehors).
    pub interior: u32,
    /// Position au sol (m).
    pub position: Vec2,
    /// Vitesse estimée (m/s), sert au préchargement devant.
    pub velocity: Vec2,
    /// Multiplie le rayon de chargement.
    pub radius_scale: f32,
    /// Où revenir en sortant d'une instance : (carte, instance, position).
    #[serde(skip)]
    pub return_to: Option<(u32, u32, Vec2)>,
    #[serde(skip)]
    previous: Option<Vec2>,
    #[serde(skip)]
    from_entity: bool,
}

/// Mesures d'une image.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct FrameStats {
    /// Temps total de `update` sur le fil du moteur (µs).
    pub micros: u64,
    /// Entités créées.
    pub spawned: usize,
    /// Entités supprimées.
    pub despawned: usize,
}

/// État complet du streaming (outil `world_status`).
#[derive(Debug, Clone, Serialize)]
pub struct WorldStatus {
    /// Cartes connues.
    pub maps: Vec<MapSummary>,
    /// Espaces (carte + instance) ouverts.
    pub spaces: Vec<SpaceSummary>,
    /// Sources.
    pub sources: Vec<Source>,
    /// Entités streamées chargées.
    pub entities_loaded: usize,
    /// Plafond d'entités.
    pub max_loaded_entities: usize,
    /// Lectures en cours en arrière-plan.
    pub in_flight: usize,
    /// Images traitées.
    pub frames: u64,
    /// Temps de la dernière image (ms).
    pub last_frame_ms: f64,
    /// Pire temps d'image (ms).
    pub max_frame_ms: f64,
    /// 99e centile sur les 1200 dernières images (ms).
    pub p99_frame_ms: f64,
    /// Temps moyen de lecture d'une cellule en arrière-plan (ms).
    pub avg_background_ms: f64,
    /// Images où la tuile sous une source n'était pas encore chargée (« trous »).
    pub holes: u64,
    /// Fils de chargement actifs.
    pub workers: usize,
    /// Dernières erreurs.
    pub errors: Vec<String>,
    /// Réglages.
    pub config: StreamingConfig,
}

/// Résumé d'une carte.
#[derive(Debug, Clone, Serialize)]
pub struct MapSummary {
    /// ID.
    pub id: u32,
    /// Nom.
    pub name: String,
    /// Fichier `.seworld`.
    pub path: String,
    /// Côté d'une tuile (m).
    pub tile_size: f32,
    /// Taille (m).
    pub size_m: [f32; 2],
    /// Tuiles non vides.
    pub tiles: usize,
    /// Entités dans les fichiers.
    pub entities: u64,
    /// Intérieurs.
    pub interiors: Vec<String>,
    /// Modèles d'instance.
    pub instance_templates: Vec<String>,
    /// Instances ouvertes de cette carte (0 = monde ouvert).
    pub instances: Vec<u32>,
}

/// Résumé d'un espace.
#[derive(Debug, Clone, Serialize)]
pub struct SpaceSummary {
    /// Carte.
    pub map: u32,
    /// Nom de la carte.
    pub map_name: String,
    /// Instance.
    pub instance: u32,
    /// Modèle (instances).
    pub template: Option<String>,
    /// Tuiles chargées.
    pub tiles_loaded: usize,
    /// Tuiles en lecture.
    pub tiles_loading: usize,
    /// Tuiles en cours de création.
    pub tiles_applying: usize,
    /// Tuiles en cours de déchargement.
    pub tiles_unloading: usize,
    /// Intérieurs chargés (noms).
    pub interiors_loaded: Vec<String>,
    /// Entités chargées.
    pub entities: usize,
    /// Entités dont l'état modifié est gardé en mémoire.
    pub modified_entities: usize,
}

/// Le streamer de monde (ressource ECS).
#[derive(Resource)]
pub struct WorldStreamer {
    config: StreamingConfig,
    registry: Arc<ComponentRegistry>,
    pool: WorkerPool,
    loaders: Arc<[Arc<dyn TileContentLoader>]>,
    maps: BTreeMap<u32, Arc<MapInfo>>,
    spaces: BTreeMap<SpaceKey, SpaceState>,
    sources: BTreeMap<String, Source>,
    next_instance: u32,
    default_map: Option<u32>,
    generation: u64,
    in_flight: usize,
    loaded_entities: usize,
    frames: u64,
    frame_times: VecDeque<u64>,
    max_frame: u64,
    last: FrameStats,
    holes: u64,
    background_total_us: u64,
    background_count: u64,
    errors: VecDeque<String>,
    trails: BTreeMap<String, Vec<Vec2>>,
    /// Entités `WorldInstance` → instance créée (0 = échec, pas de nouvel essai).
    instance_handles: HashMap<Entity, u32>,
}

const FRAME_WINDOW: usize = 1200;
const MAX_ERRORS: usize = 20;
const TRAIL_STEP: f32 = 10.0;
const TRAIL_MAX: usize = 20_000;

/// Travail possible pendant l'application.
enum Work {
    Apply(SpaceKey, CellKey),
    Unload(SpaceKey, CellKey),
}

impl WorldStreamer {
    /// Nouveau streamer. `registry` doit contenir tous les composants des tuiles (cloné :
    /// les fils de chargement l'utilisent pour valider en arrière-plan).
    #[must_use]
    pub fn new(registry: &ComponentRegistry, config: StreamingConfig) -> Self {
        let registry = Arc::new(registry.clone());
        Self {
            pool: WorkerPool::new(config.workers, Arc::clone(&registry)),
            config,
            registry,
            loaders: Arc::from(Vec::new()),
            maps: BTreeMap::new(),
            spaces: BTreeMap::new(),
            sources: BTreeMap::new(),
            next_instance: 1,
            default_map: None,
            generation: 0,
            in_flight: 0,
            loaded_entities: 0,
            frames: 0,
            frame_times: VecDeque::with_capacity(FRAME_WINDOW),
            max_frame: 0,
            last: FrameStats::default(),
            holes: 0,
            background_total_us: 0,
            background_count: 0,
            errors: VecDeque::new(),
            trails: BTreeMap::new(),
            instance_handles: HashMap::new(),
        }
    }

    /// Réglages.
    #[must_use]
    pub fn config(&self) -> &StreamingConfig {
        &self.config
    }

    /// Change les réglages (sauf le nombre de fils, fixé à la création).
    pub fn set_config(&mut self, config: StreamingConfig) {
        self.config = config;
    }

    /// Ajoute un chargeur de contenu (terrain…). Appelé pour chaque tuile chargée ensuite.
    pub fn add_loader(&mut self, loader: Arc<dyn TileContentLoader>) {
        let mut loaders: Vec<_> = self.loaders.iter().cloned().collect();
        loaders.push(loader);
        self.loaders = Arc::from(loaders);
    }

    /// Noms des chargeurs de contenu ajoutés.
    #[must_use]
    pub fn loader_names(&self) -> Vec<String> {
        self.loaders.iter().map(|l| l.name().to_owned()).collect()
    }

    fn error(&mut self, message: String) {
        if self.errors.len() == MAX_ERRORS {
            self.errors.pop_front();
        }
        self.errors.push_back(message);
    }

    /// Carte par défaut (première ouverte) : celle des entités et sources sans `MapId`.
    #[must_use]
    pub fn default_map(&self) -> Option<u32> {
        self.spaces.keys().find(|k| k.1 == 0).map(|k| k.0)
    }

    fn resolve_map(&self, map: u32) -> u32 {
        if map == 0 {
            self.default_map.or_else(|| self.default_map()).unwrap_or(0)
        } else {
            map
        }
    }

    fn known_maps(&self) -> String {
        list(
            self.maps
                .values()
                .map(|m| format!("{} (ID {})", m.name, m.file.id)),
        )
    }

    fn load_map_info(path: &Path) -> Result<MapInfo, WorldError> {
        let file = WorldFile::load(path)?;
        let dir: Arc<Path> = Arc::from(path.parent().unwrap_or(Path::new(".")));
        let tiles = file
            .tiles
            .iter()
            .enumerate()
            .map(|(i, t)| (t.coord, i))
            .collect();
        Ok(MapInfo {
            name: Arc::from(file.name.as_str()),
            file,
            dir,
            path: path.to_owned(),
            tiles,
        })
    }

    fn register_map(&mut self, path: &Path) -> Result<Arc<MapInfo>, WorldError> {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        if let Some(existing) = self.maps.values().find(|m| m.path == canonical) {
            return Ok(Arc::clone(existing));
        }
        let mut info = Self::load_map_info(path)?;
        info.path = canonical;
        if let Some(other) = self.maps.get(&info.file.id) {
            return Err(WorldError::Conflict(format!(
                "la carte « {} » ({}) a l'ID {} déjà pris par « {} » ; changer « id » dans le .seworld ; cartes : {}",
                info.file.name,
                path.display(),
                info.file.id,
                other.name,
                self.known_maps()
            )));
        }
        let info = Arc::new(info);
        self.maps.insert(info.file.id, Arc::clone(&info));
        Ok(info)
    }

    /// Ouvre une carte (`.seworld`) en monde ouvert (instance 0). Renvoie son ID.
    /// Réserve sa plage de `WorldId` dans l'allocateur d'IDs du moteur.
    ///
    /// # Errors
    /// Fichier invalide, ID de carte déjà pris, plage d'IDs qui chevauche une carte ouverte.
    pub fn open_map(&mut self, world: &mut World, path: &Path) -> Result<u32, WorldError> {
        let info = self.register_map(path)?;
        let id = info.file.id;
        if self.spaces.contains_key(&(id, 0)) {
            return Ok(id);
        }
        let [first, last] = info.file.id_range;
        if last > 0 {
            for (key, space) in &self.spaces {
                let [a, b] = space.map.file.id_range;
                let (a, b) = (a as i64 + space.offset, b as i64 + space.offset);
                if b > 0 && (first as i64) <= b && a <= last as i64 {
                    return Err(WorldError::Conflict(format!(
                        "les WorldId {first}..={last} de « {} » chevauchent ceux de « {} » (instance {}) : {a}..={b} ; redécouper avec un autre first_id",
                        info.name, space.map.name, key.1
                    )));
                }
            }
            world
                .get_resource_or_insert_with(IdAllocator::default)
                .reserve(EntityId(last));
        }
        self.default_map.get_or_insert(id);
        self.spaces.insert(
            (id, 0),
            SpaceState {
                map: info,
                offset: 0,
                template: None,
                cells: HashMap::new(),
                overrides: HashMap::new(),
                carried: HashMap::new(),
            },
        );
        Ok(id)
    }

    /// Carte par nom ou par ID (texte).
    ///
    /// # Errors
    /// [`WorldError::UnknownMap`] avec la liste des cartes.
    pub fn map_id(&self, name_or_id: &str) -> Result<u32, WorldError> {
        self.maps
            .values()
            .find(|m| &*m.name == name_or_id || m.file.id.to_string() == name_or_id)
            .map(|m| m.file.id)
            .ok_or_else(|| WorldError::UnknownMap {
                name: name_or_id.to_owned(),
                known: self.known_maps(),
            })
    }

    /// Définition (`.seworld`) d'une carte.
    #[must_use]
    pub fn map_file(&self, map: u32) -> Option<&WorldFile> {
        self.maps.get(&map).map(|m| &m.file)
    }

    /// Fichier `.seworld` d'une carte.
    #[must_use]
    pub fn map_path(&self, map: u32) -> Option<&Path> {
        self.maps.get(&map).map(|m| m.path.as_path())
    }

    /// Relit le `.seworld` d'une carte ouverte (ex. après `world_add_interior`). Les
    /// cellules déjà chargées ne bougent pas.
    ///
    /// # Errors
    /// Carte inconnue ou fichier devenu invalide (l'ancienne définition reste en place).
    pub fn reload_map_file(&mut self, map: u32) -> Result<(), WorldError> {
        let old = self.maps.get(&map).ok_or_else(|| WorldError::UnknownMap {
            name: map.to_string(),
            known: self.known_maps(),
        })?;
        let mut info = Self::load_map_info(&old.path)?;
        info.path.clone_from(&old.path);
        if info.file.id != map {
            return Err(WorldError::Conflict(format!(
                "l'ID de la carte « {} » a changé ({map} → {}) : refermer et rouvrir",
                info.name, info.file.id
            )));
        }
        let info = Arc::new(info);
        for (key, space) in &mut self.spaces {
            if key.0 == map {
                space.map = Arc::clone(&info);
            }
        }
        self.maps.insert(map, info);
        Ok(())
    }

    /// Crée une instance (copie isolée) du modèle `template` déclaré par la carte `map`.
    /// Renvoie l'`InstanceId`. Ses entités reçoivent des IDs neufs ; son état est séparé.
    ///
    /// # Errors
    /// Carte ou modèle inconnu, `.seworld` du modèle invalide.
    pub fn create_instance(
        &mut self,
        world: &mut World,
        map: u32,
        template: &str,
    ) -> Result<u32, WorldError> {
        let parent = self.maps.get(&map).ok_or_else(|| WorldError::UnknownMap {
            name: map.to_string(),
            known: self.known_maps(),
        })?;
        let def = parent
            .file
            .instance_templates
            .iter()
            .find(|t| t.name == template)
            .ok_or_else(|| WorldError::UnknownTemplate {
                name: template.to_owned(),
                map: parent.file.name.clone(),
                known: list(parent.file.instance_templates.iter().map(|t| &t.name)),
            })?;
        let path = parent.dir.join(&def.world);
        let info = self.register_map(&path)?;
        let [first, last] = info.file.id_range;
        let alloc = world.get_resource_or_insert_with(IdAllocator::default);
        let mut alloc = alloc;
        let base = alloc.allocate();
        let len = last.saturating_sub(first);
        alloc.reserve(EntityId(base.0 + len));
        let offset = base.0 as i64 - first as i64;
        let instance = self.next_instance;
        self.next_instance += 1;
        self.spaces.insert(
            (info.file.id, instance),
            SpaceState {
                map: info,
                offset,
                template: Some(template.to_owned()),
                cells: HashMap::new(),
                overrides: HashMap::new(),
                carried: HashMap::new(),
            },
        );
        Ok(instance)
    }

    fn instance_key(&self, instance: u32) -> Result<SpaceKey, WorldError> {
        self.spaces
            .keys()
            .find(|k| k.1 == instance && instance != 0)
            .copied()
            .ok_or_else(|| WorldError::UnknownInstance {
                id: instance,
                known: list(self.spaces.keys().filter(|k| k.1 != 0).map(|k| k.1)),
            })
    }

    /// Instances ouvertes : (instance, carte, modèle).
    #[must_use]
    pub fn instances(&self) -> Vec<(u32, u32, String)> {
        self.spaces
            .iter()
            .filter(|(k, _)| k.1 != 0)
            .map(|(k, s)| (k.1, k.0, s.template.clone().unwrap_or_default()))
            .collect()
    }

    /// Détruit une instance : ses entités sont supprimées, son état oublié ; les sources qui
    /// s'y trouvaient reviennent à leur point de départ.
    ///
    /// # Errors
    /// Instance inconnue.
    pub fn destroy_instance(&mut self, world: &mut World, instance: u32) -> Result<(), WorldError> {
        let key = self.instance_key(instance)?;
        if let Some(space) = self.spaces.remove(&key) {
            for cell in space.cells.into_values() {
                for m in cell.members {
                    if world.get_entity(m.entity).is_ok() {
                        world.despawn(m.entity);
                    }
                    self.loaded_entities = self.loaded_entities.saturating_sub(1);
                }
            }
        }
        let names: Vec<String> = self
            .sources
            .values()
            .filter(|s| (s.map, s.instance) == key)
            .map(|s| s.name.clone())
            .collect();
        for name in names {
            let _ = self.exit_instance(&name);
        }
        Ok(())
    }

    /// Place (ou crée) la source `name` dans l'espace (`map`, `instance`) à `position`.
    /// La vitesse est estimée d'une image à l'autre ; `velocity` l'impose (ex. véhicule).
    ///
    /// # Errors
    /// Espace non ouvert.
    pub fn set_source(
        &mut self,
        name: &str,
        map: u32,
        instance: u32,
        position: Vec2,
        velocity: Option<Vec2>,
    ) -> Result<(), WorldError> {
        let map = self.resolve_map(map);
        if !self.spaces.contains_key(&(map, instance)) {
            return Err(WorldError::UnknownMap {
                name: format!("{map} (instance {instance})"),
                known: list(
                    self.spaces
                        .keys()
                        .map(|(m, i)| format!("{m} (instance {i})")),
                ),
            });
        }
        if !position.is_finite() {
            return Err(WorldError::Invalid(format!(
                "position {position} invalide pour la source « {name} »"
            )));
        }
        let source = self
            .sources
            .entry(name.to_owned())
            .or_insert_with(|| Source {
                name: name.to_owned(),
                map,
                instance,
                interior: 0,
                position,
                velocity: Vec2::ZERO,
                radius_scale: 1.0,
                return_to: None,
                previous: None,
                from_entity: false,
            });
        if (source.map, source.instance) != (map, instance) {
            source.interior = 0;
            source.previous = None;
        }
        source.map = map;
        source.instance = instance;
        source.position = position;
        if let Some(v) = velocity {
            source.velocity = v;
            source.previous = Some(position);
        }
        Ok(())
    }

    /// Retire une source.
    pub fn remove_source(&mut self, name: &str) -> bool {
        self.sources.remove(name).is_some()
    }

    /// Source `name`.
    #[must_use]
    pub fn source(&self, name: &str) -> Option<&Source> {
        self.sources.get(name)
    }

    fn source_mut(&mut self, name: &str) -> Result<&mut Source, WorldError> {
        let known = list(self.sources.keys());
        self.sources
            .get_mut(name)
            .ok_or_else(|| WorldError::UnknownSource {
                name: name.to_owned(),
                known,
            })
    }

    /// Fait entrer la source dans l'instance : elle arrive à l'entrée du modèle ; sa
    /// position actuelle est retenue pour la sortie.
    ///
    /// # Errors
    /// Source ou instance inconnue.
    pub fn enter_instance(&mut self, source: &str, instance: u32) -> Result<Vec2, WorldError> {
        let key = self.instance_key(instance)?;
        let entrance = {
            let space = &self.spaces[&key];
            let template = space.template.clone().unwrap_or_default();
            // L'entrée est déclarée par la carte qui a fourni le modèle.
            self.maps
                .values()
                .flat_map(|m| m.file.instance_templates.iter())
                .find(|t| t.name == template)
                .map_or(Vec2::ZERO, |t| Vec2::from(t.entrance))
        };
        let s = self.source_mut(source)?;
        if s.instance == 0 {
            s.return_to = Some((s.map, s.instance, s.position));
        }
        s.map = key.0;
        s.instance = key.1;
        s.interior = 0;
        s.position = entrance;
        s.previous = None;
        s.velocity = Vec2::ZERO;
        Ok(entrance)
    }

    /// Fait sortir la source de son instance (retour au point d'entrée).
    ///
    /// # Errors
    /// Source inconnue ou pas dans une instance.
    pub fn exit_instance(&mut self, source: &str) -> Result<(), WorldError> {
        let s = self.source_mut(source)?;
        let Some((map, instance, position)) = s.return_to.take() else {
            return Err(WorldError::Invalid(format!(
                "la source « {source} » n'est pas dans une instance (carte {}, instance {})",
                s.map, s.instance
            )));
        };
        s.map = map;
        s.instance = instance;
        s.interior = 0;
        s.position = position;
        s.previous = None;
        s.velocity = Vec2::ZERO;
        Ok(())
    }

    /// Fait entrer la source dans l'intérieur `name` de sa carte. Renvoie `Ok(Some(spawn))`
    /// si l'intérieur est prêt (aucun chargement visible), `Ok(None)` s'il n'est pas encore
    /// chargé (sa lecture passe alors en tête de file).
    ///
    /// # Errors
    /// Source ou intérieur inconnu.
    pub fn enter_interior(
        &mut self,
        world: &mut World,
        source: &str,
        name: &str,
    ) -> Result<Option<[f32; 3]>, WorldError> {
        let key = {
            let s = self.source_mut(source)?;
            (s.map, s.instance)
        };
        let space = self
            .spaces
            .get(&key)
            .ok_or_else(|| WorldError::UnknownMap {
                name: key.0.to_string(),
                known: String::new(),
            })?;
        let def = space.map.file.interior(name)?.clone();
        let ready = matches!(
            space
                .cells
                .get(&CellKey::Interior(def.id))
                .map(|c| &c.status),
            Some(Status::Loaded)
        );
        if !ready {
            return Ok(None);
        }
        let s = self.source_mut(source)?;
        s.interior = def.id;
        s.return_to = s.return_to.or(Some((key.0, key.1, s.position)));
        s.position = Vec2::new(def.spawn[0], def.spawn[2]);
        s.previous = None;
        s.velocity = Vec2::ZERO;
        self.refresh_interior_activity(world);
        Ok(Some(def.spawn))
    }

    /// Fait sortir la source de son intérieur (retour devant la porte).
    ///
    /// # Errors
    /// Source inconnue ou pas dans un intérieur.
    pub fn exit_interior(&mut self, world: &mut World, source: &str) -> Result<(), WorldError> {
        let door = {
            let s = self
                .sources
                .get(source)
                .ok_or_else(|| WorldError::UnknownSource {
                    name: source.to_owned(),
                    known: list(self.sources.keys()),
                })?;
            if s.interior == 0 {
                return Err(WorldError::Invalid(format!(
                    "la source « {source} » n'est dans aucun intérieur"
                )));
            }
            self.spaces
                .get(&(s.map, s.instance))
                .and_then(|sp| sp.map.file.interiors.iter().find(|i| i.id == s.interior))
                .map_or(s.position, |i| Vec2::from(i.door))
        };
        let s = self.source_mut(source)?;
        s.interior = 0;
        if s.instance == 0 {
            s.return_to = None;
        }
        s.position = door;
        s.previous = None;
        self.refresh_interior_activity(world);
        Ok(())
    }

    /// Synchronise les instances demandées par des entités [`WorldInstance`] : crée celles
    /// qui manquent (et pose leur `InstanceId` sur l'entité), détruit celles dont l'entité a
    /// disparu (ex. annulation de sa création). Appelé par [`Self::update`] ; appelable
    /// directement pour connaître tout de suite l'ID d'une instance.
    pub fn sync_instances(&mut self, world: &mut World) {
        let mut query = world.query::<(Entity, &WorldInstance)>();
        let found: Vec<(Entity, WorldInstance)> =
            query.iter(world).map(|(e, w)| (e, w.clone())).collect();
        let alive: std::collections::HashSet<Entity> = found.iter().map(|(e, _)| *e).collect();
        let gone: Vec<(Entity, u32)> = self
            .instance_handles
            .iter()
            .filter(|(e, _)| !alive.contains(e))
            .map(|(e, i)| (*e, *i))
            .collect();
        for (entity, instance) in gone {
            self.instance_handles.remove(&entity);
            if instance != 0 {
                let _ = self.destroy_instance(world, instance);
            }
        }
        for (entity, handle) in found {
            if self.instance_handles.contains_key(&entity) {
                continue;
            }
            let map = self.resolve_map(handle.map);
            match self.create_instance(world, map, &handle.template) {
                Ok(instance) => {
                    self.instance_handles.insert(entity, instance);
                    world.entity_mut(entity).insert(InstanceId(instance));
                }
                Err(e) => {
                    self.instance_handles.insert(entity, 0);
                    self.error(format!("instance « {} » : {e}", handle.template));
                }
            }
        }
    }

    /// Lit les entités `StreamingSource` (joueurs, caméra) et met à jour leurs sources.
    fn sync_entity_sources(&mut self, world: &mut World) {
        let mut query = world.query::<(
            Entity,
            &StreamingSource,
            Option<&EntityId>,
            Option<&MapId>,
            Option<&InstanceId>,
            Option<&InteriorId>,
        )>();
        let found: Vec<_> = query
            .iter(world)
            .map(|(e, s, id, m, i, r)| {
                (
                    e,
                    *s,
                    id.map_or_else(
                        || format!("entity:#{}", e.index_u32()),
                        |id| format!("entity:{id}"),
                    ),
                    m.map_or(0, |m| m.0),
                    i.map_or(0, |i| i.0),
                    r.map_or(0, |r| r.0),
                )
            })
            .collect();
        let mut alive = std::collections::BTreeSet::new();
        for (entity, spec, name, map, instance, interior) in found {
            let Some(position) = ground_position(world, entity) else {
                continue;
            };
            alive.insert(name.clone());
            let map = self.resolve_map(map);
            let source = self.sources.entry(name.clone()).or_insert_with(|| Source {
                name,
                map,
                instance,
                interior,
                position,
                velocity: Vec2::ZERO,
                radius_scale: 1.0,
                return_to: None,
                previous: None,
                from_entity: true,
            });
            source.map = map;
            source.instance = instance;
            source.interior = interior;
            source.position = position;
            source.radius_scale = if spec.radius_scale > 0.0 {
                spec.radius_scale
            } else {
                1.0
            };
        }
        self.sources
            .retain(|name, s| !s.from_entity || alive.contains(name));
    }

    fn estimate_velocities(&mut self, dt: f32) {
        for s in self.sources.values_mut() {
            if let Some(prev) = s.previous
                && dt > 0.0
            {
                let raw = (s.position - prev) / dt;
                // Téléportation : pas de vitesse.
                s.velocity = if raw.length() > 500.0 {
                    Vec2::ZERO
                } else {
                    s.velocity.lerp(raw, 0.3)
                };
            }
            s.previous = Some(s.position);
            let trail = self.trails.entry(s.name.clone()).or_default();
            if trail
                .last()
                .is_none_or(|p| p.distance(s.position) >= TRAIL_STEP)
                && trail.len() < TRAIL_MAX
            {
                trail.push(s.position);
            }
        }
    }

    /// Entités créées en jeu avec `WorldId(0)` : rattachées à la tuile sous elles.
    fn adopt(&mut self, world: &mut World) {
        let mut query = world.query_filtered::<(Entity, &WorldId), Without<TileMember>>();
        let candidates: Vec<Entity> = query
            .iter(world)
            .filter(|(_, w)| w.0 == 0)
            .map(|(e, _)| e)
            .collect();
        // Enfants d'abord : rejoindre une cellule non chargée supprime l'entité, et un parent
        // emporterait ses enfants avant qu'ils soient enregistrés.
        let mut candidates = candidates;
        candidates.sort_by_key(|e| std::cmp::Reverse(depth(world, *e)));
        for entity in candidates {
            let space = crate::components::Space::of(world, entity);
            let key = (self.resolve_map(space.map), space.instance);
            let Some(state) = self.spaces.get_mut(&key) else {
                continue;
            };
            let cell = if space.interior != 0 {
                CellKey::Interior(space.interior)
            } else {
                match family_position(world, entity) {
                    Some(p) => CellKey::Tile(TileCoord::containing(p, state.map.file.tile_size)),
                    None => continue,
                }
            };
            let entity_id = match world.get::<EntityId>(entity) {
                Some(id) => *id,
                None => {
                    let id = world
                        .get_resource_or_insert_with(IdAllocator::default)
                        .allocate();
                    world.entity_mut(entity).insert(id);
                    id
                }
            };
            let wid = (entity_id.0 as i64 - state.offset).max(1) as u64;
            world.entity_mut(entity).insert(WorldId(wid));
            match state.cells.get_mut(&cell) {
                Some(c) if !matches!(c.status, Status::Unloading) => {
                    world
                        .entity_mut(entity)
                        .insert((TileMember { persistent: true }, MapId(key.0)));
                    c.members.push(Member {
                        entity,
                        world_id: Some(wid),
                        fingerprint: 0,
                    });
                    self.loaded_entities += 1;
                }
                _ => {
                    // Cellule non chargée : l'entité rejoint ses données et quitte le monde.
                    if let Ok(mut components) = self.registry.serialize_entity(world, entity) {
                        parent_to_file(world, entity, &mut components, state.offset);
                        for name in SPACE_COMPONENTS {
                            components.remove(name);
                        }
                        state
                            .overrides
                            .entry(cell)
                            .or_default()
                            .insert(wid, Some(components));
                        world.despawn(entity);
                    }
                }
            }
        }
    }

    fn collect_results(&mut self) {
        for result in self.pool.drain() {
            self.in_flight = self.in_flight.saturating_sub(1);
            self.background_total_us += result.micros;
            self.background_count += 1;
            let Some(space) = self.spaces.get_mut(&result.space) else {
                continue;
            };
            let Some(cell) = space.cells.get_mut(&result.cell) else {
                continue;
            };
            if cell.generation != result.generation || !matches!(cell.status, Status::Loading) {
                continue;
            }
            match result.pieces {
                Ok(pieces) => {
                    cell.expected = pieces.len();
                    cell.status = Status::Applying(pieces.into());
                }
                Err(e) => {
                    // Cellule illisible : considérée chargée (vide) pour ne pas boucler.
                    cell.status = Status::Loaded;
                    let message =
                        format!("carte {} instance {} : {e}", result.space.0, result.space.1);
                    self.error(message);
                }
            }
        }
    }

    /// Calcule les cellules voulues (avec priorité) et lance lectures et déchargements.
    fn plan(&mut self) {
        let radius = self.config.load_radius;
        let margin = self.config.unload_margin;
        let lookahead = self.config.lookahead_secs;
        // Sources par espace.
        let mut by_space: BTreeMap<SpaceKey, Vec<&Source>> = BTreeMap::new();
        for s in self.sources.values() {
            by_space.entry((s.map, s.instance)).or_default().push(s);
        }
        let mut wanted: Vec<(f32, SpaceKey, CellKey, Option<String>, usize)> = Vec::new();
        let mut holes = 0;
        let over_cap =
            self.loaded_entities + self.pending_entities() > self.config.max_loaded_entities;
        for (key, space) in &mut self.spaces {
            let sources = by_space.get(key).map_or(&[][..], Vec::as_slice);
            let ts = space.map.file.tile_size;
            let map_radius = space.map.file.load_radius.unwrap_or(radius);
            // Points d'intérêt : position actuelle et position prévue de chaque source dehors.
            let mut points: Vec<(Vec2, Vec2, f32)> = Vec::new();
            for s in sources.iter().filter(|s| s.interior == 0) {
                let r = map_radius * s.radius_scale;
                points.push((s.position, s.velocity, r));
                if s.velocity.length_squared() > 0.25 {
                    points.push((s.position + s.velocity * lookahead, s.velocity, r));
                }
                let under = TileCoord::containing(s.position, ts);
                if space.map.tiles.contains_key(&under)
                    && !matches!(
                        space.cells.get(&CellKey::Tile(under)).map(|c| &c.status),
                        Some(Status::Loaded)
                    )
                {
                    holes += 1;
                }
            }
            // Priorité d'une tuile : distance à la source la plus proche, moins un bonus si
            // elle est devant (sens du déplacement).
            let priority = |c: TileCoord| -> f32 {
                points
                    .iter()
                    .map(|(p, v, _)| {
                        let d = c.distance_to(*p, ts);
                        let to = c.center(ts) - *p;
                        let ahead = if v.length_squared() > 0.25 && to.length_squared() > 1.0 {
                            v.normalize().dot(to.normalize())
                        } else {
                            0.0
                        };
                        d - ahead * ts * 0.5
                    })
                    .fold(f32::INFINITY, f32::min)
            };
            // Tuiles voulues.
            for (p, _, r) in &points {
                let min = TileCoord::containing(*p - Vec2::splat(*r), ts);
                let max = TileCoord::containing(*p + Vec2::splat(*r), ts);
                for x in min.x..=max.x {
                    for z in min.z..=max.z {
                        let c = TileCoord::new(x, z);
                        if c.distance_to(*p, ts) > *r {
                            continue;
                        }
                        let Some(&index) = space.map.tiles.get(&c) else {
                            continue;
                        };
                        if space.cells.contains_key(&CellKey::Tile(c)) {
                            continue;
                        }
                        let entry = &space.map.file.tiles[index];
                        wanted.push((
                            priority(c),
                            *key,
                            CellKey::Tile(c),
                            Some(entry.file.clone()),
                            entry.entities as usize,
                        ));
                    }
                }
            }
            // Intérieurs voulus : source dehors près de la porte, ou source dedans.
            for def in &space.map.file.interiors {
                let door = Vec2::from(def.door);
                let near = sources.iter().any(|s| {
                    s.interior == def.id
                        || (s.interior == 0 && s.position.distance(door) <= def.preload_radius)
                });
                if near && !space.cells.contains_key(&CellKey::Interior(def.id)) {
                    let d = sources
                        .iter()
                        .map(|s| s.position.distance(door))
                        .fold(f32::INFINITY, f32::min);
                    // Les intérieurs passent avant les tuiles à distance égale (petits).
                    wanted.push((
                        d - ts,
                        *key,
                        CellKey::Interior(def.id),
                        Some(def.file.clone()),
                        def.entities as usize,
                    ));
                }
            }
            // Cellules à décharger : hors du rayon + marge (hystérésis) de tous les points.
            let mut to_unload = Vec::new();
            for (cell_key, cell) in &space.cells {
                if matches!(cell.status, Status::Unloading) {
                    continue;
                }
                let keep = match cell_key {
                    CellKey::Tile(c) => {
                        let extra = if over_cap { 0.0 } else { margin };
                        points
                            .iter()
                            .any(|(p, _, r)| c.distance_to(*p, ts) <= r + extra)
                    }
                    CellKey::Interior(id) => space.map.file.interiors.iter().any(|def| {
                        def.id == *id
                            && sources.iter().any(|s| {
                                s.interior == *id
                                    || (s.interior == 0
                                        && s.position.distance(Vec2::from(def.door))
                                            <= def.preload_radius + margin * 0.25)
                            })
                    }),
                };
                if !keep {
                    to_unload.push(*cell_key);
                }
            }
            for cell_key in to_unload {
                let Some(cell) = space.cells.get_mut(&cell_key) else {
                    continue;
                };
                match &cell.status {
                    // Lecture annulée : son résultat sera ignoré (génération).
                    Status::Loading => {
                        space.cells.remove(&cell_key);
                    }
                    _ => {
                        if cell.members.is_empty() {
                            space.cells.remove(&cell_key);
                        } else {
                            cell.status = Status::Unloading;
                        }
                    }
                }
            }
        }
        self.holes += holes;
        // Une lecture annulée occupe encore son fil : elle reste comptée dans `in_flight`
        // jusqu'à son retour (résultat ignoré grâce à la génération).
        // Lance les lectures, plus prioritaires d'abord, dans la limite des fils et de la mémoire.
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        wanted.dedup_by(|a, b| a.1 == b.1 && a.2 == b.2);
        let mut projected = self.loaded_entities + self.pending_entities();
        for (_, key, cell_key, file, expected) in wanted {
            if self.in_flight >= self.config.max_in_flight {
                break;
            }
            if projected + expected > self.config.max_loaded_entities {
                break;
            }
            let Some(space) = self.spaces.get_mut(&key) else {
                continue;
            };
            if space.cells.contains_key(&cell_key) {
                continue;
            }
            self.generation += 1;
            let job = LoadJob {
                space: key,
                cell: cell_key,
                generation: self.generation,
                map_name: Arc::clone(&space.map.name),
                map_dir: Arc::clone(&space.map.dir),
                tile_size: space.map.file.tile_size,
                file,
                overrides: space.overrides.get(&cell_key).cloned(),
                loaders: Arc::clone(&self.loaders),
            };
            if let Err(e) = self.pool.submit(job) {
                self.error(e);
                break;
            }
            space.cells.insert(
                cell_key,
                Cell {
                    status: Status::Loading,
                    generation: self.generation,
                    members: Vec::new(),
                    expected,
                    active: false,
                },
            );
            self.in_flight += 1;
            projected += expected;
        }
    }

    fn pending_entities(&self) -> usize {
        self.spaces
            .values()
            .flat_map(|s| s.cells.values())
            .map(|c| match &c.status {
                Status::Loading => c.expected,
                Status::Applying(q) => q.len(),
                _ => 0,
            })
            .sum()
    }

    fn occupied_interiors(&self) -> std::collections::BTreeSet<(u32, u32, u32)> {
        self.sources
            .values()
            .filter(|s| s.interior != 0)
            .map(|s| (s.map, s.instance, s.interior))
            .collect()
    }

    fn refresh_interior_activity(&mut self, world: &mut World) {
        let occupied = self.occupied_interiors();
        for (key, space) in &mut self.spaces {
            for (cell_key, cell) in &mut space.cells {
                let CellKey::Interior(id) = cell_key else {
                    continue;
                };
                let active = occupied.contains(&(key.0, key.1, *id));
                if active == cell.active {
                    continue;
                }
                cell.active = active;
                for m in &cell.members {
                    if let Ok(mut e) = world.get_entity_mut(m.entity) {
                        if active {
                            e.remove::<Dormant>();
                        } else {
                            e.insert(Dormant);
                        }
                    }
                }
            }
        }
    }

    fn next_work(&self) -> Option<Work> {
        // Priorité : cellule la plus proche d'une source de son espace.
        let mut best: Option<(f32, Work)> = None;
        for (key, space) in &self.spaces {
            let ts = space.map.file.tile_size;
            for (cell_key, cell) in &space.cells {
                let is_apply = matches!(cell.status, Status::Applying(_));
                let is_unload = matches!(cell.status, Status::Unloading);
                if !is_apply && !is_unload {
                    continue;
                }
                let d = self
                    .sources
                    .values()
                    .filter(|s| (s.map, s.instance) == *key)
                    .map(|s| match cell_key {
                        CellKey::Tile(c) => c.distance_to(s.position, ts),
                        CellKey::Interior(_) => 0.0,
                    })
                    .fold(f32::INFINITY, f32::min);
                // Créer passe avant supprimer, sauf au-delà du plafond mémoire.
                let over = self.loaded_entities > self.config.max_loaded_entities;
                let score = if is_apply {
                    if over { d + 1.0e6 } else { d }
                } else if over {
                    -1.0
                } else {
                    1.0e7 - d
                };
                if best.as_ref().is_none_or(|(b, _)| score < *b) {
                    let work = if is_apply {
                        Work::Apply(*key, *cell_key)
                    } else {
                        Work::Unload(*key, *cell_key)
                    };
                    best = Some((score, work));
                }
            }
        }
        best.map(|(_, w)| w)
    }

    /// Applique le travail en attente jusqu'à `deadline` (au moins une pièce par appel).
    fn apply(&mut self, world: &mut World, deadline: Instant, stats: &mut FrameStats) {
        let occupied = self.occupied_interiors();
        let mut first = true;
        while first || Instant::now() < deadline {
            let Some(work) = self.next_work() else {
                break;
            };
            match work {
                Work::Apply(key, cell_key) => {
                    let active = matches!(cell_key, CellKey::Interior(id) if occupied.contains(&(key.0, key.1, id)));
                    self.apply_cell(world, key, cell_key, active, deadline, first, stats);
                }
                Work::Unload(key, cell_key) => {
                    self.unload_cell(world, key, cell_key, deadline, first, stats);
                }
            }
            first = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_cell(
        &mut self,
        world: &mut World,
        key: SpaceKey,
        cell_key: CellKey,
        active: bool,
        deadline: Instant,
        force_one: bool,
        stats: &mut FrameStats,
    ) {
        let registry = Arc::clone(&self.registry);
        let mut errors = Vec::new();
        let Some(space) = self.spaces.get_mut(&key) else {
            return;
        };
        let offset = space.offset;
        let Some(cell) = space.cells.get_mut(&cell_key) else {
            return;
        };
        let Status::Applying(queue) = &mut cell.status else {
            return;
        };
        let mut done_one = !force_one;
        loop {
            if done_one && Instant::now() >= deadline {
                break;
            }
            let Some(piece) = queue.pop_front() else {
                break;
            };
            done_one = true;
            match piece {
                ReadyPiece::Entity {
                    world_id,
                    components,
                    fingerprint,
                } => {
                    let mut e = world.spawn((
                        TileMember {
                            persistent: world_id.is_some(),
                        },
                        MapId(key.0),
                    ));
                    if key.1 != 0 {
                        e.insert(InstanceId(key.1));
                    }
                    if let CellKey::Interior(id) = cell_key {
                        e.insert(InteriorId(id));
                        if !active {
                            e.insert(Dormant);
                        }
                    }
                    if let Some(wid) = world_id {
                        e.insert(EntityId((wid as i64 + offset).max(1) as u64));
                    }
                    let entity = e.id();
                    let mut failed = None;
                    let mut components = components;
                    if let Some(parent) = se_core::parent_id(&components) {
                        // Dans une tuile, le parent est cité par son `WorldId`.
                        let id = (parent as i64 + offset).max(1) as u64;
                        se_core::set_parent_id(&mut components, Some(id));
                    }
                    for (name, value) in components {
                        if let Err(err) = registry.insert(&mut e, &name, value) {
                            failed = Some(format!("{cell_key}, composant « {name} » : {err}"));
                            break;
                        }
                    }
                    if let Some(f) = failed {
                        e.despawn();
                        errors.push(f);
                        continue;
                    }
                    cell.members.push(Member {
                        entity,
                        world_id,
                        fingerprint,
                    });
                    stats.spawned += 1;
                    self.loaded_entities += 1;
                }
                ReadyPiece::Custom(custom) => match custom.spawn(world) {
                    Ok(entities) => {
                        for entity in entities {
                            if let Ok(mut e) = world.get_entity_mut(entity) {
                                e.insert((TileMember { persistent: false }, MapId(key.0)));
                                if key.1 != 0 {
                                    e.insert(InstanceId(key.1));
                                }
                            }
                            cell.members.push(Member {
                                entity,
                                world_id: None,
                                fingerprint: 0,
                            });
                            stats.spawned += 1;
                            self.loaded_entities += 1;
                        }
                    }
                    Err(e) => errors.push(format!("{cell_key} : {e}")),
                },
            }
        }
        if queue.is_empty() {
            cell.status = Status::Loaded;
            cell.active = active;
        }
        for e in errors {
            self.error(format!("carte {} instance {} : {e}", key.0, key.1));
        }
    }

    fn unload_cell(
        &mut self,
        world: &mut World,
        key: SpaceKey,
        cell_key: CellKey,
        deadline: Instant,
        force_one: bool,
        stats: &mut FrameStats,
    ) {
        let registry = Arc::clone(&self.registry);
        let Some(space) = self.spaces.get_mut(&key) else {
            return;
        };
        let ts = space.map.file.tile_size;
        let mut done_one = !force_one;
        loop {
            if done_one && Instant::now() >= deadline {
                break;
            }
            let Some(cell) = space.cells.get_mut(&cell_key) else {
                return;
            };
            let Some(member) = cell.members.pop() else {
                space.cells.remove(&cell_key);
                return;
            };
            done_one = true;
            let exists = world.get_entity(member.entity).is_ok();
            let Some(wid) = member.world_id else {
                if exists {
                    world.despawn(member.entity);
                    stats.despawned += 1;
                }
                self.loaded_entities = self.loaded_entities.saturating_sub(1);
                continue;
            };
            if !exists && let Some(target) = space.carried.remove(&wid) {
                // Partie avec son parent, déjà enregistrée dans la cellule `target`.
                if target != cell_key {
                    space
                        .overrides
                        .entry(cell_key)
                        .or_default()
                        .insert(wid, None);
                }
                self.loaded_entities = self.loaded_entities.saturating_sub(1);
                continue;
            }
            if !exists {
                // Supprimée pendant que la tuile était chargée : le reste.
                space
                    .overrides
                    .entry(cell_key)
                    .or_default()
                    .insert(wid, None);
                self.loaded_entities = self.loaded_entities.saturating_sub(1);
                continue;
            }
            // L'entité a pu changer de tuile en se déplaçant.
            let target = match cell_key {
                CellKey::Interior(_) => cell_key,
                CellKey::Tile(_) => family_position(world, member.entity)
                    .map_or(cell_key, |p| CellKey::Tile(TileCoord::containing(p, ts))),
            };
            if target != cell_key
                && let Some(other) = space.cells.get_mut(&target)
                && !matches!(other.status, Status::Unloading)
            {
                other.members.push(member);
                space
                    .overrides
                    .entry(cell_key)
                    .or_default()
                    .insert(wid, None);
                space.overrides.entry(target).or_default().remove(&wid);
                continue;
            }
            match registry.serialize_entity(world, member.entity) {
                Ok(mut components) => {
                    parent_to_file(world, member.entity, &mut components, space.offset);
                    for name in SPACE_COMPONENTS {
                        components.remove(name);
                    }
                    components.insert("WorldId".to_owned(), Value::from(wid));
                    let moved = target != cell_key;
                    if moved || fingerprint(&components) != member.fingerprint {
                        space
                            .overrides
                            .entry(target)
                            .or_default()
                            .insert(wid, Some(components));
                        if moved {
                            space
                                .overrides
                                .entry(cell_key)
                                .or_default()
                                .insert(wid, None);
                        }
                    }
                }
                Err(e) => {
                    let message = format!("entité {wid} non sauvegardée au déchargement : {e}");
                    if self.errors.len() == MAX_ERRORS {
                        self.errors.pop_front();
                    }
                    self.errors.push_back(message);
                }
            }
            // Ses enfants partent avec elle : enregistrés d'abord, avec leur lien.
            for child in se_ecs::descendants_of(world, member.entity) {
                let Some(WorldId(child_id)) = world.get::<WorldId>(child).copied() else {
                    continue;
                };
                if child_id == 0 || world.get::<TileMember>(child).is_none_or(|m| !m.persistent) {
                    continue;
                }
                if let Ok(mut components) = registry.serialize_entity(world, child) {
                    parent_to_file(world, child, &mut components, space.offset);
                    for name in SPACE_COMPONENTS {
                        components.remove(name);
                    }
                    components.insert("WorldId".to_owned(), Value::from(child_id));
                    space
                        .overrides
                        .entry(target)
                        .or_default()
                        .insert(child_id, Some(components));
                    space.carried.insert(child_id, target);
                }
            }
            world.despawn(member.entity);
            stats.despawned += 1;
            self.loaded_entities = self.loaded_entities.saturating_sub(1);
        }
    }

    /// Une image de streaming : sources, adoption, résultats des fils, planification puis
    /// application dans le budget de temps. `dt` = durée de l'image (s), pour estimer la
    /// vitesse des sources.
    pub fn update(&mut self, world: &mut World, dt: f32) -> FrameStats {
        let start = Instant::now();
        let deadline = start + Duration::from_micros(self.config.frame_budget_us);
        let mut stats = FrameStats::default();
        self.sync_instances(world);
        self.sync_entity_sources(world);
        self.estimate_velocities(dt);
        self.adopt(world);
        self.collect_results();
        self.plan();
        self.apply(world, deadline, &mut stats);
        self.refresh_interior_activity(world);
        stats.micros = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.frames += 1;
        if self.frame_times.len() == FRAME_WINDOW {
            self.frame_times.pop_front();
        }
        self.frame_times.push_back(stats.micros);
        self.max_frame = self.max_frame.max(stats.micros);
        self.last = stats;
        stats
    }

    /// Charge sans limite de temps jusqu'à ce que plus rien ne soit en attente autour des
    /// sources (écran de chargement initial, outils de l'IA, tests), au plus `timeout`.
    /// Renvoie `true` si tout est prêt.
    pub fn flush(&mut self, world: &mut World, timeout: Duration) -> bool {
        let saved = self.config.frame_budget_us;
        // Un chargement assumé (écran de chargement) ne compte ni comme « trou » ni dans les
        // temps d'image du jeu.
        let (holes, max_frame, times) = (self.holes, self.max_frame, self.frame_times.clone());
        self.config.frame_budget_us = 1_000_000;
        let start = Instant::now();
        let mut ready = false;
        while start.elapsed() < timeout {
            self.update(world, 0.0);
            if self.is_settled() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        self.config.frame_budget_us = saved;
        self.holes = holes;
        self.max_frame = max_frame;
        self.frame_times = times;
        ready
    }

    /// `true` si aucune lecture ni application n'est en attente, et qu'aucune tuile voulue
    /// ne reste à demander.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        let busy = self
            .spaces
            .values()
            .flat_map(|s| s.cells.values())
            .any(|c| {
                matches!(
                    c.status,
                    Status::Loading | Status::Applying(_) | Status::Unloading
                )
            });
        !busy && self.missing_around_sources() == 0
    }

    fn missing_around_sources(&self) -> usize {
        let mut missing = 0;
        for s in self.sources.values() {
            let Some(space) = self.spaces.get(&(s.map, s.instance)) else {
                continue;
            };
            if s.interior != 0 {
                continue;
            }
            let ts = space.map.file.tile_size;
            let r = space
                .map
                .file
                .load_radius
                .unwrap_or(self.config.load_radius)
                * s.radius_scale;
            let min = TileCoord::containing(s.position - Vec2::splat(r), ts);
            let max = TileCoord::containing(s.position + Vec2::splat(r), ts);
            for x in min.x..=max.x {
                for z in min.z..=max.z {
                    let c = TileCoord::new(x, z);
                    if c.distance_to(s.position, ts) <= r
                        && space.map.tiles.contains_key(&c)
                        && !space.cells.contains_key(&CellKey::Tile(c))
                    {
                        missing += 1;
                    }
                }
            }
        }
        missing
    }

    /// État d'une cellule.
    #[must_use]
    pub fn cell_state(&self, map: u32, instance: u32, cell: CellKey) -> CellState {
        let Some(space) = self.spaces.get(&(map, instance)) else {
            return CellState::Empty;
        };
        match space.cells.get(&cell).map(|c| &c.status) {
            Some(Status::Loading) => CellState::Loading,
            Some(Status::Applying(_)) => CellState::Applying,
            Some(Status::Loaded) => CellState::Loaded,
            Some(Status::Unloading) => CellState::Unloading,
            None => match cell {
                CellKey::Tile(c) if !space.map.tiles.contains_key(&c) => CellState::Empty,
                _ => CellState::Unloaded,
            },
        }
    }

    /// `true` si la cellule a des modifications gardées en mémoire.
    #[must_use]
    pub fn is_modified(&self, map: u32, instance: u32, cell: CellKey) -> bool {
        self.spaces
            .get(&(map, instance))
            .and_then(|s| s.overrides.get(&cell))
            .is_some_and(|o| !o.is_empty())
    }

    /// Entités streamées actuellement chargées.
    #[must_use]
    pub fn loaded_entities(&self) -> usize {
        self.loaded_entities
    }

    /// Trajectoires enregistrées des sources (un point tous les 10 m).
    #[must_use]
    pub fn trail(&self, source: &str) -> &[Vec2] {
        self.trails.get(source).map_or(&[], Vec::as_slice)
    }

    /// Mesures de la dernière image.
    #[must_use]
    pub fn last_frame(&self) -> FrameStats {
        self.last
    }

    /// Nombre d'images où une source était sur une tuile pas encore chargée.
    #[must_use]
    pub fn holes(&self) -> u64 {
        self.holes
    }

    /// Dernières erreurs (lecture de tuile, composant invalide…).
    #[must_use]
    pub fn errors(&self) -> Vec<String> {
        self.errors.iter().cloned().collect()
    }

    /// Résumé complet.
    #[must_use]
    pub fn status(&self) -> WorldStatus {
        let mut sorted: Vec<u64> = self.frame_times.iter().copied().collect();
        sorted.sort_unstable();
        let p99 = if sorted.is_empty() {
            0
        } else {
            sorted[((sorted.len() as f64 * 0.99).ceil() as usize).clamp(1, sorted.len()) - 1]
        };
        let maps = self
            .maps
            .values()
            .map(|m| MapSummary {
                id: m.file.id,
                name: m.name.to_string(),
                path: m.path.display().to_string(),
                tile_size: m.file.tile_size,
                size_m: m.file.size_m().to_array(),
                tiles: m.file.tiles.len(),
                entities: m.file.tiles.iter().map(|t| u64::from(t.entities)).sum(),
                interiors: m.file.interiors.iter().map(|i| i.name.clone()).collect(),
                instance_templates: m
                    .file
                    .instance_templates
                    .iter()
                    .map(|t| t.name.clone())
                    .collect(),
                instances: self
                    .spaces
                    .keys()
                    .filter(|k| k.0 == m.file.id)
                    .map(|k| k.1)
                    .collect(),
            })
            .collect();
        let spaces = self
            .spaces
            .iter()
            .map(|(key, s)| {
                let count = |f: fn(&Status) -> bool| {
                    s.cells
                        .iter()
                        .filter(|(k, c)| matches!(k, CellKey::Tile(_)) && f(&c.status))
                        .count()
                };
                SpaceSummary {
                    map: key.0,
                    map_name: s.map.name.to_string(),
                    instance: key.1,
                    template: s.template.clone(),
                    tiles_loaded: count(|st| matches!(st, Status::Loaded)),
                    tiles_loading: count(|st| matches!(st, Status::Loading)),
                    tiles_applying: count(|st| matches!(st, Status::Applying(_))),
                    tiles_unloading: count(|st| matches!(st, Status::Unloading)),
                    interiors_loaded: s
                        .cells
                        .iter()
                        .filter_map(|(k, c)| match (k, &c.status) {
                            (CellKey::Interior(id), Status::Loaded) => s
                                .map
                                .file
                                .interiors
                                .iter()
                                .find(|i| i.id == *id)
                                .map(|i| i.name.clone()),
                            _ => None,
                        })
                        .collect(),
                    entities: s.cells.values().map(|c| c.members.len()).sum(),
                    modified_entities: s.overrides.values().map(BTreeMap::len).sum(),
                }
            })
            .collect();
        WorldStatus {
            maps,
            spaces,
            sources: self.sources.values().cloned().collect(),
            entities_loaded: self.loaded_entities,
            max_loaded_entities: self.config.max_loaded_entities,
            in_flight: self.in_flight,
            frames: self.frames,
            last_frame_ms: self.last.micros as f64 / 1000.0,
            max_frame_ms: self.max_frame as f64 / 1000.0,
            p99_frame_ms: p99 as f64 / 1000.0,
            avg_background_ms: if self.background_count == 0 {
                0.0
            } else {
                self.background_total_us as f64 / self.background_count as f64 / 1000.0
            },
            holes: self.holes,
            workers: self.pool.worker_count(),
            errors: self.errors(),
            config: self.config.clone(),
        }
    }

    /// Remet à zéro les mesures de temps (avant une mesure).
    pub fn reset_stats(&mut self) {
        self.frame_times.clear();
        self.max_frame = 0;
        self.holes = 0;
        self.frames = 0;
    }

    /// Réécrit dans les fichiers de tuile les modifications gardées en mémoire (monde
    /// ouvert uniquement : l'état d'une instance est jetable). Les cellules chargées sont
    /// d'abord photographiées. Renvoie le nombre de fichiers réécrits.
    ///
    /// # Errors
    /// Lecture ou écriture de tuile impossible.
    pub fn write_back(&mut self, world: &mut World) -> Result<usize, WorldError> {
        // Photographie des cellules chargées : même logique qu'un déchargement, sans supprimer.
        let registry = Arc::clone(&self.registry);
        for (key, space) in &mut self.spaces {
            if key.1 != 0 {
                continue;
            }
            for (cell_key, cell) in &mut space.cells {
                for m in &mut cell.members {
                    let Some(wid) = m.world_id else { continue };
                    if world.get_entity(m.entity).is_err() {
                        space
                            .overrides
                            .entry(*cell_key)
                            .or_default()
                            .insert(wid, None);
                        continue;
                    }
                    if let Ok(mut components) = registry.serialize_entity(world, m.entity) {
                        parent_to_file(world, m.entity, &mut components, space.offset);
                        for name in SPACE_COMPONENTS {
                            components.remove(name);
                        }
                        components.insert("WorldId".to_owned(), Value::from(wid));
                        let fp = fingerprint(&components);
                        if fp != m.fingerprint {
                            space
                                .overrides
                                .entry(*cell_key)
                                .or_default()
                                .insert(wid, Some(components));
                            m.fingerprint = fp;
                        }
                    }
                }
            }
        }
        let mut written = 0;
        let mut new_files: Vec<(u32, CellKey, String, usize)> = Vec::new();
        for (key, space) in &mut self.spaces {
            if key.1 != 0 {
                continue;
            }
            for (cell_key, overrides) in space.overrides.drain() {
                if overrides.is_empty() {
                    continue;
                }
                let file = match cell_key {
                    CellKey::Tile(c) => space
                        .map
                        .tiles
                        .get(&c)
                        .map_or_else(|| c.file_name(), |&i| space.map.file.tiles[i].file.clone()),
                    CellKey::Interior(id) => {
                        match space.map.file.interiors.iter().find(|i| i.id == id) {
                            Some(i) => i.file.clone(),
                            None => continue,
                        }
                    }
                };
                let path = space.map.dir.join(&file);
                let mut scene = match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        crate::format::parse_tile_scene(&text, &path.display().to_string())?
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => se_core::SceneFile {
                        version: se_core::SCENE_VERSION,
                        entities: Vec::new(),
                    },
                    Err(source) => {
                        return Err(WorldError::Io {
                            action: "de lire",
                            path,
                            source,
                        });
                    }
                };
                let mut seen = std::collections::BTreeSet::new();
                scene.entities.retain_mut(|e| {
                    let Some(id) = e.components.get("WorldId").and_then(Value::as_u64) else {
                        return true;
                    };
                    seen.insert(id);
                    match overrides.get(&id) {
                        None => true,
                        Some(None) => false,
                        Some(Some(c)) => {
                            e.components.clone_from(c);
                            true
                        }
                    }
                });
                for (id, state) in &overrides {
                    if let Some(c) = state
                        && !seen.contains(id)
                    {
                        scene.entities.push(se_core::SceneEntity {
                            id: None,
                            components: c.clone(),
                        });
                    }
                }
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                se_core::write_atomic(&path, crate::format::tile_scene_text(&scene)).map_err(
                    |source| WorldError::Io {
                        action: "d'écrire",
                        path: path.clone(),
                        source,
                    },
                )?;
                written += 1;
                new_files.push((key.0, cell_key, file, scene.entities.len()));
            }
        }
        // Met à jour la liste des tuiles du .seworld (tuiles nouvelles, nombre d'entités).
        let mut touched = std::collections::BTreeSet::new();
        for (map, cell_key, file, count) in new_files {
            let Some(info) = self.maps.get(&map) else {
                continue;
            };
            let mut wf = info.file.clone();
            match cell_key {
                CellKey::Tile(c) => match wf.tiles.iter_mut().find(|t| t.coord == c) {
                    Some(t) => t.entities = u32::try_from(count).unwrap_or(u32::MAX),
                    None => {
                        wf.tiles.push(crate::format::TileEntry {
                            coord: c,
                            file,
                            entities: u32::try_from(count).unwrap_or(u32::MAX),
                        });
                        wf.extent.min =
                            TileCoord::new(wf.extent.min.x.min(c.x), wf.extent.min.z.min(c.z));
                        wf.extent.max =
                            TileCoord::new(wf.extent.max.x.max(c.x), wf.extent.max.z.max(c.z));
                    }
                },
                CellKey::Interior(id) => {
                    if let Some(i) = wf.interiors.iter_mut().find(|i| i.id == id) {
                        i.entities = u32::try_from(count).unwrap_or(u32::MAX);
                    }
                }
            }
            se_core::write_atomic(&info.path, wf.to_json()).map_err(|source| WorldError::Io {
                action: "d'écrire",
                path: info.path.clone(),
                source,
            })?;
            touched.insert(map);
        }
        for map in touched {
            self.reload_map_file(map)?;
        }
        Ok(written)
    }
}

/// Système exclusif à ajouter au pas fixe (`Engine::add_fixed_systems`) : une image de
/// streaming par tick, durée = `FixedStep`. Sans `WorldStreamer` dans le monde : rien.
pub fn stream_world(world: &mut World) {
    let dt = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| s.0);
    if world.contains_resource::<WorldStreamer>() {
        world.resource_scope(|world, mut streamer: bevy_ecs::world::Mut<WorldStreamer>| {
            streamer.update(world, dt);
        });
    }
}

/// Position au sol d'une entité, pour les appelants qui déplacent une source à la main.
#[must_use]
pub fn entity_ground_position(world: &World, entity: Entity) -> Option<Vec2> {
    ground_position(world, entity)
}

#[cfg(test)]
mod tests {
    #[test]
    fn streamer_is_send_sync() {
        fn check<T: Send + Sync>() {}
        check::<super::WorldStreamer>();
    }
}
