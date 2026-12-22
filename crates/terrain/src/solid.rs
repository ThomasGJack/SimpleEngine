//! Terrain solide (phase 114) : chaque entité `Terrain` a son sol dans le monde physique
//! commun, avec les mêmes triangles que le maillage affiché.
//!
//! - `.seterrain` : une grille de hauteurs par morceau, percée aux entrées de grottes, et le
//!   tube de chaque grotte ;
//! - `.serelief` : le maillage volumique par colonnes. Un grand relief n'est solide
//!   qu'autour de ce qui bouge.
//!
//! Le fichier fait foi : il est relu quand il change (éditeur, MCP). Sans disque (navigateur),
//! l'appelant télécharge les fichiers demandés ([`TerrainSolids::wanted`]) et les donne.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::{Mut, World};
use glam::Vec3;
use se_ecs::Transform3d;
use se_physics::{
    BodyKind, CollisionLayer, Physics3d, RigidBody3d, StaticCollider3d, StaticShape3d,
};

use crate::mesh::TerrainMesh;
use crate::relief::RELIEF_EXTENSION;
use crate::{Relief, Terrain, TerrainComponent, TerrainError, TerrainFile, relief_column_mesh};

/// Cases par côté d'un morceau de grille.
const CELLS: usize = 64;
/// Ticks entre deux vérifications de la date des fichiers (1 s à 20 Hz).
const POLL_TICKS: u32 = 20;
/// Jusqu'à ce nombre de colonnes, un relief est solide en entier.
const WHOLE_RELIEF: u32 = 64;
/// Rayon solide autour de chaque corps mobile dans un grand relief (m).
const AROUND: f32 = 64.0;
/// Une colonne n'est retirée qu'au-delà de ce rayon (m).
const KEEP: f32 = 96.0;
/// Premier morceau réservé aux grottes.
const CAVE_KEY: u64 = 1 << 40;

#[derive(Debug, Clone)]
enum Source {
    Heights(Arc<Terrain>),
    Relief(Arc<Relief>),
}

#[derive(Debug)]
struct Loaded {
    path: String,
    modified: Option<SystemTime>,
    source: Option<Source>,
    /// Colonnes de relief déjà traitées (certaines sont vides).
    columns: BTreeSet<u64>,
}

/// Fichiers donnés par l'appelant, pour un client sans disque.
#[derive(Debug, Default)]
struct Delivered {
    /// Reçus : contenu, ou raison de l'échec.
    files: BTreeMap<String, Result<Vec<u8>, String>>,
    /// Demandés, pas encore reçus.
    asked: BTreeSet<String>,
    /// Demandes que l'appelant n'a pas encore lues.
    wanted: Vec<String>,
    /// Quelque chose est arrivé depuis le dernier essai.
    fresh: bool,
}

impl Delivered {
    /// Contenu de `path` ; `None` s'il n'est pas encore là (il est alors demandé).
    fn get(&mut self, path: &str) -> Option<Result<&[u8], String>> {
        if !self.files.contains_key(path) {
            if self.asked.insert(path.to_owned()) {
                self.wanted.push(path.to_owned());
            }
            return None;
        }
        self.files
            .get(path)
            .map(|f| f.as_deref().map_err(Clone::clone))
    }

    /// Lit le terrain `path` si tous ses fichiers sont là.
    fn load(&mut self, path: &str) -> Option<Result<Source, String>> {
        let wrong = |e: &dyn std::fmt::Display| format!("terrain solide « {path} » : {e}");
        if !is_inside(path) {
            return Some(Err(wrong(&"chemin hors du dossier d'assets")));
        }
        let json = match self.get(path)? {
            Ok(bytes) => match std::str::from_utf8(bytes) {
                Ok(json) => json.to_owned(),
                Err(e) => return Some(Err(wrong(&e))),
            },
            Err(e) => return Some(Err(wrong(&e))),
        };
        if !is_relief(Path::new(path)) {
            return Some(match self.heights(&json, path)? {
                Ok(t) => Ok(Source::Heights(Arc::new(t))),
                Err(e) => Err(wrong(&e)),
            });
        }
        let mut relief = match Relief::from_json(&json, path) {
            Ok(relief) => relief,
            Err(e) => return Some(Err(wrong(&e))),
        };
        if let crate::ReliefBase::Terrain { path: base } = &relief.base {
            let base = beside(path, base);
            let json = match self.get(&base)? {
                Ok(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                Err(e) => return Some(Err(wrong(&e))),
            };
            match self.heights(&json, &base)? {
                Ok(terrain) => relief.attach_heightmap(terrain.heights),
                Err(e) => return Some(Err(wrong(&e))),
            }
        }
        Some(Ok(Source::Relief(Arc::new(relief))))
    }

    /// Terrain à grille de hauteurs décrit par `json`, avec ses images.
    fn heights(&mut self, json: &str, path: &str) -> Option<Result<Terrain, String>> {
        let file: TerrainFile = match serde_json::from_str(json) {
            Ok(file) => file,
            Err(e) => return Some(Err(e.to_string())),
        };
        let names = [&file.heights, &file.holes]
            .into_iter()
            .chain(&file.weights);
        let mut ready = true;
        for name in names {
            // Toutes les images sont demandées d'un coup.
            ready &= self.get(&beside(path, name)).is_some();
        }
        if !ready {
            return None;
        }
        let read = |name: &str| match self.get(&beside(path, name)) {
            Some(Ok(bytes)) => Ok(bytes.to_vec()),
            Some(Err(e)) => Err(TerrainError::format(name, e)),
            None => Err(TerrainError::format(name, "fichier pas encore reçu")),
        };
        Some(Terrain::from_files(json, path, read).map_err(|e| e.to_string()))
    }
}

/// Chemin relatif sans `..`, sans disque ni adresse : le serveur nomme ces fichiers.
fn is_inside(path: &str) -> bool {
    !path.contains([':', '\\'])
        && Path::new(path)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Chemin du fichier `name` posé à côté de `path`.
fn beside(path: &str, name: &str) -> String {
    match path.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{name}"),
        None => name.to_owned(),
    }
}

/// Terrains chargés pour la physique (ressource ECS, reconstruite depuis les fichiers).
#[derive(Resource, Debug, Default)]
pub struct TerrainSolids {
    root: PathBuf,
    /// À la place de `root`, pour un client sans disque.
    delivered: Option<Delivered>,
    loaded: BTreeMap<Entity, Loaded>,
    /// Point autour duquel un grand relief est solide, en plus des corps mobiles.
    focus: Option<Vec3>,
    tick: u32,
    errors: Vec<String>,
}

impl TerrainSolids {
    /// Terrains lus sous le dossier d'assets `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            ..Self::default()
        }
    }

    /// Terrains d'un client sans disque : il lit [`Self::wanted`] et répond par
    /// [`Self::give`].
    #[must_use]
    pub fn delivered() -> Self {
        Self {
            delivered: Some(Delivered::default()),
            ..Self::default()
        }
    }

    /// Garde solide le relief autour de `at` (joueur d'un client sans corps physique).
    pub fn set_focus(&mut self, at: Option<Vec3>) {
        self.focus = at;
    }

    /// Fichiers à télécharger depuis le dernier appel (relatifs au dossier d'assets).
    pub fn wanted(&mut self) -> Vec<String> {
        self.delivered
            .as_mut()
            .map(|d| std::mem::take(&mut d.wanted))
            .unwrap_or_default()
    }

    /// Donne le fichier demandé `path`, ou la raison pour laquelle il manque.
    pub fn give(&mut self, path: &str, content: Result<Vec<u8>, String>) {
        if let Some(d) = &mut self.delivered
            && d.asked.contains(path)
        {
            d.files.insert(path.to_owned(), content);
            d.fresh = true;
        }
    }

    /// Fichiers illisibles ou formes refusées, en clair.
    #[must_use]
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// Surface de l'eau en `(x, z)`, si un terrain y a de l'eau.
    #[must_use]
    pub fn water_at(&self, x: f32, z: f32) -> Option<f32> {
        self.loaded.values().find_map(|l| match l.source.as_ref()? {
            Source::Heights(t) if t.heights.contains(x, z) => t.water_surface_at(x, z),
            Source::Heights(_) => None,
            Source::Relief(r) => r.water_level,
        })
    }

    /// Hauteur du sol sous le point `(x, y, z)`, si un terrain passe là.
    #[must_use]
    pub fn ground_below(&self, x: f32, y: f32, z: f32) -> Option<f32> {
        self.loaded.values().find_map(|l| match l.source.as_ref()? {
            Source::Heights(t) => t.heights.contains(x, z).then(|| t.height_at(x, z)),
            Source::Relief(r) => r.ground_below(x, y, z),
        })
    }

    /// Couche dominante (`grass`, `road`…) du terrain sous (x, z), `None` sans terrain.
    #[must_use]
    pub fn layer_at(&self, x: f32, z: f32) -> Option<String> {
        self.loaded.values().find_map(|l| match l.source.as_ref()? {
            Source::Heights(t) if t.heights.contains(x, z) => {
                Some(t.layers.dominant_at(&t.heights, x, z).to_owned())
            }
            _ => None,
        })
    }

    /// Met le décor solide de `physics` d'accord avec les entités `Terrain` de `world`.
    pub fn update(&mut self, world: &mut World, physics: &mut Physics3d) {
        let wanted: BTreeMap<Entity, String> = world
            .query::<(Entity, &TerrainComponent)>()
            .iter(world)
            .map(|(e, t)| (e, t.path.clone()))
            .collect();
        if wanted.is_empty() && self.loaded.is_empty() {
            return;
        }
        self.loaded.retain(|entity, l| {
            let keep = wanted.get(entity) == Some(&l.path);
            if !keep {
                physics.remove_statics(*entity);
            }
            keep
        });
        let poll = match &mut self.delivered {
            Some(d) => std::mem::take(&mut d.fresh),
            None => self.tick.is_multiple_of(POLL_TICKS),
        };
        self.tick = self.tick.wrapping_add(1);
        for (entity, path) in &wanted {
            if poll || !self.loaded.contains_key(entity) {
                self.reload(*entity, path, physics);
            }
        }
        let mut movers: Option<Vec<Vec3>> = None;
        let focus = self.focus;
        for (entity, loaded) in &mut self.loaded {
            let Some(Source::Relief(relief)) = &loaded.source else {
                continue;
            };
            let movers = movers.get_or_insert_with(|| {
                world
                    .query::<(&Transform3d, &RigidBody3d)>()
                    .iter(world)
                    .filter(|(_, b)| b.kind != BodyKind::Fixed)
                    .map(|(t, _)| t.translation)
                    .chain(focus)
                    .collect()
            });
            stream_relief(
                *entity,
                relief,
                &mut loaded.columns,
                movers,
                physics,
                &mut self.errors,
            );
        }
    }

    fn reload(&mut self, entity: Entity, path: &str, physics: &mut Physics3d) {
        let file = self.root.join(path);
        let modified = match self.delivered {
            Some(_) => None,
            None => std::fs::metadata(&file).and_then(|m| m.modified()).ok(),
        };
        if self
            .loaded
            .get(&entity)
            .is_some_and(|l| l.source.is_some() && l.modified == modified)
        {
            return;
        }
        let read = match &mut self.delivered {
            Some(d) => d.load(path),
            None => Some(load(&file)),
        };
        let source = match read {
            Some(Ok(source)) => source,
            failed => {
                // Fichier absent ou en cours d'écriture : l'ancien sol reste, on réessaiera.
                if let Some(Err(e)) = failed
                    && !self.errors.contains(&e)
                {
                    self.errors.push(e);
                }
                self.loaded.entry(entity).or_insert_with(|| Loaded {
                    path: path.to_owned(),
                    modified: None,
                    source: None,
                    columns: BTreeSet::new(),
                });
                return;
            }
        };
        self.errors.clear();
        physics.remove_statics(entity);
        if let Source::Heights(terrain) = &source {
            for (key, collider) in terrain_colliders(terrain) {
                if let Err(e) = physics.insert_static(entity, key, &collider) {
                    self.errors.push(format!("terrain « {path} » : {e}"));
                }
            }
        }
        self.loaded.insert(
            entity,
            Loaded {
                path: path.to_owned(),
                modified,
                source: Some(source),
                columns: BTreeSet::new(),
            },
        );
    }
}

fn is_relief(file: &Path) -> bool {
    file.extension().and_then(|e| e.to_str()) == Some(RELIEF_EXTENSION)
}

fn load(file: &Path) -> Result<Source, String> {
    if is_relief(file) {
        Relief::load(file).map(|r| Source::Relief(Arc::new(r)))
    } else {
        Terrain::load(file).map(|t| Source::Heights(Arc::new(t)))
    }
    .map_err(|e| format!("terrain solide « {} » : {e}", file.display()))
}

/// Formes solides d'un terrain à grille de hauteurs, avec leur clé.
#[must_use]
pub fn terrain_colliders(terrain: &Terrain) -> Vec<(u64, StaticCollider3d)> {
    let h = &terrain.heights;
    let (cols, rows) = (h.cols(), h.rows());
    let mut out = Vec::new();
    for (row, j0) in (0..rows.saturating_sub(1)).step_by(CELLS).enumerate() {
        for (column, i0) in (0..cols.saturating_sub(1)).step_by(CELLS).enumerate() {
            let i1 = (i0 + CELLS).min(cols - 1);
            let j1 = (j0 + CELLS).min(rows - 1);
            let mut heights = Vec::with_capacity((i1 - i0 + 1) * (j1 - j0 + 1));
            for j in j0..=j1 {
                heights.extend((i0..=i1).map(|i| h.get(i as isize, j as isize)));
            }
            // Case percée seulement si ses quatre coins sont dans le trou, comme à l'affichage.
            let hole = |i: usize, j: usize| terrain.holes[j * cols + i];
            let mut holes = Vec::with_capacity((i1 - i0) * (j1 - j0));
            for j in j0..j1 {
                holes.extend(
                    (i0..i1).map(|i| {
                        hole(i, j) && hole(i + 1, j) && hole(i, j + 1) && hole(i + 1, j + 1)
                    }),
                );
            }
            let (min, max) = (h.sample_pos(i0, j0), h.sample_pos(i1, j1));
            let center = (min + max) * 0.5;
            out.push((
                ((row as u64) << 20) | column as u64,
                StaticCollider3d::new(
                    StaticShape3d::Heightfield {
                        heights,
                        columns: i1 - i0 + 1,
                        rows: j1 - j0 + 1,
                        size: (max - min).to_array(),
                        holes,
                    },
                    Vec3::new(center.x, 0.0, center.y),
                    CollisionLayer::Terrain,
                ),
            ));
        }
    }
    for (k, cave) in terrain.caves.iter().enumerate() {
        if let Some(collider) = mesh_collider(&cave.tube_mesh(12)) {
            out.push((CAVE_KEY + k as u64, collider));
        }
    }
    out
}

fn mesh_collider(mesh: &TerrainMesh) -> Option<StaticCollider3d> {
    let triangles: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    (!triangles.is_empty()).then(|| {
        StaticCollider3d::new(
            StaticShape3d::TriMesh {
                vertices: mesh.positions.clone(),
                triangles,
            },
            Vec3::ZERO,
            CollisionLayer::Terrain,
        )
    })
}

/// Pose les colonnes de relief proches des corps mobiles et retire les lointaines.
fn stream_relief(
    entity: Entity,
    relief: &Relief,
    done: &mut BTreeSet<u64>,
    movers: &[Vec3],
    physics: &mut Physics3d,
    errors: &mut Vec<String>,
) {
    let [nx, _, nz] = relief.chunk_grid();
    let size = relief.chunk_size();
    let whole = nx * nz <= WHOLE_RELIEF;
    if whole && done.len() as u32 == nx * nz {
        return;
    }
    let min = relief.min();
    let near = |key: u64, radius: f32| {
        let (x, z) = ((key & 0xffff_ffff) as f32, (key >> 32) as f32);
        let (x0, z0) = (min.x + x * size, min.z + z * size);
        movers.iter().any(|p| {
            let dx = (x0 - p.x).max(p.x - x0 - size).max(0.0);
            let dz = (z0 - p.z).max(p.z - z0 - size).max(0.0);
            dx * dx + dz * dz <= radius * radius
        })
    };
    let mut wanted = BTreeSet::new();
    if whole {
        wanted.extend((0..nz).flat_map(|z| (0..nx).map(move |x| column_key(x, z))));
    } else {
        done.retain(|key| {
            let keep = near(*key, KEEP);
            if !keep {
                physics.remove_static(entity, *key);
            }
            keep
        });
        for p in movers {
            let cell = |v: f32, n: u32| ((v / size).floor().max(0.0) as u32).min(n - 1);
            let (x0, x1) = (
                cell(p.x - AROUND - min.x, nx),
                cell(p.x + AROUND - min.x, nx),
            );
            let (z0, z1) = (
                cell(p.z - AROUND - min.z, nz),
                cell(p.z + AROUND - min.z, nz),
            );
            wanted.extend((z0..=z1).flat_map(|z| (x0..=x1).map(move |x| column_key(x, z))));
        }
        wanted.retain(|key| near(*key, AROUND));
    }
    let missing: Vec<u64> = wanted.difference(done).copied().collect();
    let meshes = se_core::par_map(&missing, 1, |_, key| {
        relief_column_mesh(relief, (*key & 0xffff_ffff) as u32, (*key >> 32) as u32)
    });
    for (key, mesh) in missing.into_iter().zip(meshes) {
        done.insert(key);
        if let Some(collider) = mesh_collider(&mesh)
            && let Err(e) = physics.insert_static(entity, key, &collider)
        {
            errors.push(format!("relief « {} » : {e}", relief.name));
        }
    }
}

fn column_key(x: u32, z: u32) -> u64 {
    (u64::from(z) << 32) | u64::from(x)
}

/// Système exclusif : garde le sol solide d'accord avec les entités `Terrain`. Sans effet
/// sans [`TerrainSolids`] ou sans [`Physics3d`].
pub fn terrain_solids_system(world: &mut World) {
    if !world.contains_resource::<TerrainSolids>() || !world.contains_resource::<Physics3d>() {
        return;
    }
    world.resource_scope(|world, mut solids: Mut<TerrainSolids>| {
        world.resource_scope(|world, mut physics: Mut<Physics3d>| {
            solids.update(world, &mut physics);
        });
    });
}

/// Rend le terrain solide dans `engine` : composant `Terrain`, sol lu dans `root` (dossier
/// d'assets), tenu à jour à chaque tick. À appeler avant d'installer la physique, pour que le
/// sol du tick soit en place quand elle avance. Sans effet s'il l'est déjà.
///
/// # Errors
/// Nom « Terrain » pris par un autre composant.
pub fn install_terrain_solids(
    engine: &mut se_core::Engine,
    root: impl Into<PathBuf>,
) -> Result<(), se_ecs::EcsError> {
    crate::register_terrain_components(&mut engine.registry)?;
    if !engine.world.contains_resource::<TerrainSolids>() {
        engine.world.insert_resource(TerrainSolids::new(root));
        engine.add_fixed_systems(terrain_solids_system);
    }
    Ok(())
}
