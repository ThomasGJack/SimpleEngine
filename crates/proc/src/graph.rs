//! Graphes Semis : une suite de nœuds (terrain, forêt, labyrinthe, donjon…) exécutés dans
//! l'ordre de leurs dépendances sur un monde partagé ([`ProcWorld`]).
//!
//! Chaque nœud reçoit une graine dérivée de la graine du graphe et de son identifiant : la
//! même graine redonne exactement le même monde ([`ProcWorld::fingerprint`]), et ajouter un
//! nœud ne change pas les autres. Les nœuds posent des repères nommés (`maze.entrance`,
//! `dungeon.entrance`, `village.center`, `coast`…) que les suivants peuvent viser (routes),
//! et des zones interdites (labyrinthe, village, routes) que la forêt évite.
//!
//! Format de fichier : `.seproc` (JSON, champ `version`).

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};
use se_ecs::SerializedComponents;
use se_nav::{FlatGround, Footprint, Ground, ObstacleShape};
use se_populate::{City, Instance, Kit, Species};
use se_terrain::{Brush, BrushKind, Cave, Falloff, Terrain, TerrainRecipe, recipe_from_text};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ProcError;
use crate::caves::{CaveNetworkParams, cave_network};
use crate::dungeon::{Dungeon, DungeonParams, generate_dungeon};
use crate::forest::{ForestParams, generate_forest};
use crate::level2d::{Level2d, Level2dKind, Level2dParams, generate_level2d};
use crate::maze::{Maze, MazeParams, generate_maze};
use crate::mesh::{DungeonDims, MazeDims, MazeStyle, dungeon_glb, maze_glb};
use crate::rivers::{
    RiversRoadsParams, river_path, river_sources, river_spline, road_path, road_spline,
};
use crate::rng::{ProcRng, sub_seed};
use crate::shape::{TerrainShapeParams, shape_recipe};
use crate::village::{VillageParams, village_city_params};

/// Version du format `.seproc`.
pub const GRAPH_VERSION: u32 = 1;
/// Extension des graphes Semis.
pub const GRAPH_EXTENSION: &str = "seproc";

/// Opération d'un nœud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcOp {
    /// Terrain (forme, recette ou texte).
    Terrain,
    /// Forêt.
    Forest,
    /// Labyrinthe.
    Maze,
    /// Donjon.
    Dungeon,
    /// Grottes (réseau 3D, ou carte 2D en `mode: "map"`).
    Caves,
    /// Rivières et routes.
    RiversRoads,
    /// Village.
    Village,
    /// Niveau 2D en tilemap.
    Level2d,
}

impl ProcOp {
    /// Toutes les opérations, pour les messages d'erreur.
    pub const ALL: &'static str =
        "terrain, forest, maze, dungeon, caves, rivers_roads, village, level_2d";

    /// Nom de l'outil MCP correspondant.
    #[must_use]
    pub fn tool(self) -> &'static str {
        match self {
            Self::Terrain => "proc_terrain",
            Self::Forest => "proc_forest",
            Self::Maze => "proc_maze",
            Self::Dungeon => "proc_dungeon",
            Self::Caves => "proc_caves",
            Self::RiversRoads => "proc_rivers_roads",
            Self::Village => "proc_village",
            Self::Level2d => "proc_level_2d",
        }
    }
}

/// Un nœud du graphe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcNode {
    /// Identifiant unique (sert aussi à dériver la graine du nœud).
    pub id: String,
    /// Opération.
    pub op: ProcOp,
    /// Nœuds à exécuter avant celui-ci (en plus de l'ordre de la liste).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
    /// Réglages de l'opération (voir chaque outil `proc_*`).
    #[serde(default)]
    pub params: Value,
    /// Graine imposée (sinon dérivée de la graine du graphe et de `id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Position dans l'éditeur visuel `[x, y]` (sans effet sur le résultat).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_pos: Option<[f32; 2]>,
}

fn d_version() -> u32 {
    GRAPH_VERSION
}
fn d_name() -> String {
    "semis".to_owned()
}

/// Graphe procédural complet (`.seproc`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcGraph {
    /// Version du format ([`GRAPH_VERSION`]).
    #[serde(default = "d_version")]
    pub version: u32,
    /// Nom.
    #[serde(default = "d_name")]
    pub name: String,
    /// Graine du graphe.
    #[serde(default)]
    pub seed: u64,
    /// Terrain de départ (`.seterrain` relatif aux assets), lu sans être modifié ; absent =
    /// le graphe part de rien (ou de son nœud « terrain »).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_terrain: Option<String>,
    /// Nœuds.
    pub nodes: Vec<ProcNode>,
}

impl ProcGraph {
    /// Lit un graphe JSON.
    ///
    /// # Errors
    /// JSON invalide ou version inconnue.
    pub fn from_json(text: &str) -> Result<Self, ProcError> {
        let g: Self = serde_json::from_str(text).map_err(|e| {
            ProcError::Invalid(format!(
                "graphe Semis invalide : {e} ; forme attendue {{\"version\": 1, \"seed\": 42, \"nodes\": [{{\"id\": \"ile\", \"op\": \"terrain\", \"params\": {{}}}}]}}, opérations : {}",
                ProcOp::ALL
            ))
        })?;
        g.validate()?;
        Ok(g)
    }

    /// JSON lisible.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Vérifie version, identifiants uniques et dépendances.
    ///
    /// # Errors
    /// Premier problème trouvé.
    pub fn validate(&self) -> Result<(), ProcError> {
        if self.version != GRAPH_VERSION {
            return Err(ProcError::Invalid(format!(
                "graphe version {} non prise en charge (attendue : {GRAPH_VERSION})",
                self.version
            )));
        }
        if self.nodes.is_empty() {
            return Err(ProcError::Invalid(format!(
                "graphe vide : ajoutez au moins un nœud (opérations : {})",
                ProcOp::ALL
            )));
        }
        let ids: Vec<&str> = self.nodes.iter().map(|n| n.id.as_str()).collect();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.id.trim().is_empty() {
                return Err(ProcError::Invalid(format!("nœud n° {i} : « id » vide")));
            }
            if ids[..i].contains(&n.id.as_str()) {
                return Err(ProcError::Invalid(format!(
                    "identifiant « {} » en double ; identifiants : {}",
                    n.id,
                    ids.join(", ")
                )));
            }
            for inp in &n.inputs {
                if !ids.contains(&inp.as_str()) {
                    return Err(ProcError::Invalid(format!(
                        "nœud « {} » : entrée « {inp} » introuvable ; nœuds existants : {}",
                        n.id,
                        ids.join(", ")
                    )));
                }
            }
        }
        self.order().map(|_| ())
    }

    /// Ordre d'exécution : ordre de la liste, sauf quand une entrée impose d'avancer un nœud.
    ///
    /// # Errors
    /// Cycle entre les entrées.
    pub fn order(&self) -> Result<Vec<usize>, ProcError> {
        let mut done = vec![false; self.nodes.len()];
        let mut out = Vec::new();
        while out.len() < self.nodes.len() {
            let next = (0..self.nodes.len()).find(|i| {
                !done[*i]
                    && self.nodes[*i].inputs.iter().all(|inp| {
                        self.nodes
                            .iter()
                            .position(|n| &n.id == inp)
                            .is_some_and(|j| done[j])
                    })
            });
            let Some(i) = next else {
                let stuck: Vec<&str> = (0..self.nodes.len())
                    .filter(|i| !done[*i])
                    .map(|i| self.nodes[i].id.as_str())
                    .collect();
                return Err(ProcError::Invalid(format!(
                    "cycle dans les entrées des nœuds : {}",
                    stuck.join(", ")
                )));
            };
            done[i] = true;
            out.push(i);
        }
        Ok(out)
    }
}

/// Plan d'une structure (pour l'aperçu et les rapports).
#[derive(Debug, Clone, PartialEq)]
pub enum StructurePlan {
    /// Labyrinthe.
    Maze(Box<Maze>, MazeDims),
    /// Donjon.
    Dungeon(Box<Dungeon>, DungeonDims),
}

/// Structure construite (labyrinthe, donjon) : un modèle `.glb` posé en `origin`.
#[derive(Debug, Clone, PartialEq)]
pub struct Structure {
    /// Nœud qui l'a créée.
    pub node: String,
    /// Coin nord-ouest (monde) du repère local du modèle.
    pub origin: Vec3,
    /// Modèle `.glb`.
    pub glb: Vec<u8>,
    /// Plan.
    pub plan: StructurePlan,
}

/// Repère posé par un nœud (entrée, sortie, clé, boss…).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Marker {
    /// Nœud qui l'a posé.
    pub node: String,
    /// Nom (`maze.entrance`, `dungeon.key0`…).
    pub name: String,
    /// Position (monde).
    pub position: [f32; 3],
}

/// Village construit : entités de la ville (déjà posées à la bonne altitude).
#[derive(Debug, Clone, PartialEq)]
pub struct VillageOut {
    /// Nœud.
    pub node: String,
    /// Entités sérialisées.
    pub entities: Vec<SerializedComponents>,
    /// Emprise `(min, max)`.
    pub bounds: (Vec2, Vec2),
    /// Empreintes des bâtiments `(centre, demi-taille)`.
    pub buildings: Vec<(Vec2, Vec2)>,
}

/// Niveau 2D construit.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelOut {
    /// Nœud.
    pub node: String,
    /// Niveau.
    pub level: Level2d,
    /// Taille d'une case (m).
    pub cell: f32,
}

/// Compte rendu d'un nœud.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NodeReport {
    /// Identifiant.
    pub id: String,
    /// Opération.
    pub op: ProcOp,
    /// Graine utilisée.
    pub seed: u64,
    /// Phrase de résumé.
    pub summary: String,
    /// Détails (positions, comptes, réglages compris).
    pub details: Value,
}

/// Monde produit par un graphe.
#[derive(Debug, Clone, Default)]
pub struct ProcWorld {
    /// Graine du graphe.
    pub seed: u64,
    /// Terrain (créé ou modifié par le graphe, ou donné au départ).
    pub terrain: Option<Terrain>,
    /// `true` si le terrain a été créé ou modifié.
    pub terrain_changed: bool,
    /// Plantes.
    pub plants: Vec<Instance>,
    /// Espèces des plantes.
    pub species: Vec<Species>,
    /// Labyrinthes et donjons.
    pub structures: Vec<Structure>,
    /// Villages.
    pub villages: Vec<VillageOut>,
    /// Niveaux 2D.
    pub levels: Vec<LevelOut>,
    /// Repères.
    pub markers: Vec<Marker>,
    /// Comptes rendus, dans l'ordre d'exécution.
    pub reports: Vec<NodeReport>,
    /// Zones interdites à la végétation (labyrinthes, villages, routes, entrées).
    pub exclusions: Vec<Footprint>,
    /// Tunnels ajoutés au terrain (pour l'aperçu).
    pub tunnels: Vec<Cave>,
    /// Torches (lumières ponctuelles) : nœud, position, couleur.
    pub lights: Vec<(String, Vec3, [f32; 3])>,
}

fn fnv(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= u64::from(*b);
        *h = h.wrapping_mul(0x0100_0000_01b3);
    }
}

impl ProcWorld {
    /// Empreinte du monde (hauteurs, plantes, modèles, repères, entités, niveaux) : deux
    /// mondes de même empreinte sont identiques.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        if let Some(t) = &self.terrain {
            for v in t.heights.data() {
                fnv(&mut h, &v.to_bits().to_le_bytes());
            }
            fnv(&mut h, format!("{:?}{:?}", t.splines, t.caves).as_bytes());
        }
        for p in &self.plants {
            fnv(&mut h, p.species.as_bytes());
            for v in p.position.to_array() {
                fnv(&mut h, &v.to_bits().to_le_bytes());
            }
            fnv(&mut h, &p.yaw_degrees.to_bits().to_le_bytes());
            fnv(&mut h, &p.scale.to_bits().to_le_bytes());
        }
        for s in &self.structures {
            fnv(&mut h, &s.glb);
            fnv(&mut h, format!("{:?}", s.origin).as_bytes());
        }
        for v in &self.villages {
            fnv(
                &mut h,
                serde_json::to_string(&v.entities)
                    .unwrap_or_default()
                    .as_bytes(),
            );
        }
        for l in &self.levels {
            fnv(&mut h, format!("{:?}", l.level.grid.cells).as_bytes());
        }
        fnv(
            &mut h,
            serde_json::to_string(&self.markers)
                .unwrap_or_default()
                .as_bytes(),
        );
        format!("{h:016x}")
    }

    /// Position d'un repère.
    #[must_use]
    pub fn marker(&self, name: &str) -> Option<Vec3> {
        self.markers
            .iter()
            .rev()
            .find(|m| m.name == name)
            .map(|m| Vec3::from(m.position))
    }

    fn mark(&mut self, node: &str, name: String, p: Vec3) {
        self.markers.push(Marker {
            node: node.to_owned(),
            name,
            position: p.to_array(),
        });
    }

    fn ground_height(&self, x: f32, z: f32) -> f32 {
        self.terrain.as_ref().map_or(0.0, |t| t.height_at(x, z))
    }

    fn excluded(&self, p: Vec2, margin: f32) -> bool {
        self.exclusions.iter().any(|f| f.contains(p, margin))
    }
}

/// Lit les réglages d'un nœud (objet JSON) dans le type `T`.
fn params<T: serde::de::DeserializeOwned>(node: &ProcNode, fields: &str) -> Result<T, ProcError> {
    let v = match &node.params {
        Value::Null => json!({}),
        v => v.clone(),
    };
    serde_json::from_value(v).map_err(|e| {
        ProcError::Invalid(format!(
            "nœud « {} » ({}) : réglages invalides ({e}) ; champs : {fields}",
            node.id,
            node.op.tool()
        ))
    })
}

/// Retire de `params` les clés de placement (`at`, `depth_below`…) avant la lecture typée.
fn split_params(node: &ProcNode, keys: &[&str]) -> (ProcNode, serde_json::Map<String, Value>) {
    let mut n = node.clone();
    let mut extra = serde_json::Map::new();
    if let Value::Object(m) = &mut n.params {
        for k in keys {
            if let Some(v) = m.remove(*k) {
                extra.insert((*k).to_owned(), v);
            }
        }
    }
    (n, extra)
}

fn f32_of(m: &serde_json::Map<String, Value>, k: &str, default: f32) -> f32 {
    m.get(k)
        .and_then(Value::as_f64)
        .map_or(default, |v| v as f32)
}

/// Aplani un rectangle du terrain à l'altitude `target` (bords adoucis).
fn flatten_rect(t: &mut Terrain, min: Vec2, max: Vec2, target: f32) {
    let radius = 10.0;
    let step = radius * 0.6;
    let brush = Brush {
        kind: BrushKind::Flatten {
            target: Some(target),
        },
        radius,
        strength: 1.0,
        falloff: Falloff::Smooth,
    };
    let (lo, hi) = (min - Vec2::splat(4.0), max + Vec2::splat(4.0));
    let mut z = lo.y;
    while z <= hi.y {
        let mut x = lo.x;
        while x <= hi.x {
            let _ = t.sculpt(&brush, x, z);
            x += step;
        }
        z += step;
    }
}

/// Endroit le plus plat (hors eau et zones interdites) pour une emprise `size`.
fn flat_spot(
    world: &ProcWorld,
    size: Vec2,
    rng: &mut ProcRng,
    prefer: Option<Vec2>,
) -> Result<Vec2, ProcError> {
    let Some(t) = &world.terrain else {
        return Ok(prefer.unwrap_or(Vec2::ZERO));
    };
    let origin = t.heights.origin();
    let tsize = t.heights.size();
    let half = size * 0.5 + Vec2::splat(6.0);
    let mut best: Option<(f32, Vec2)> = None;
    for k in 0..400 {
        let c = if k == 0
            && let Some(p) = prefer
        {
            p
        } else {
            origin + half + Vec2::new(rng.f32(), rng.f32()) * (tsize - half * 2.0)
        };
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for j in 0..=4 {
            for i in 0..=4 {
                let p = c - half + Vec2::new(i as f32, j as f32) * half * 0.5;
                let h = t.height_at(p.x, p.y);
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        if lo < t.water_level + 2.5 || world.excluded(c, half.max_element()) {
            continue;
        }
        let score = hi - lo + c.length() * 0.002;
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, c));
        }
    }
    best.map(|(_, c)| c).ok_or_else(|| {
        ProcError::Invalid(format!(
            "aucun endroit sec et libre de {:.0} × {:.0} m sur le terrain ; donnez « at » [x, z] ou réduisez la taille",
            size.x, size.y
        ))
    })
}

fn at_arg(
    extra: &serde_json::Map<String, Value>,
    node: &ProcNode,
) -> Result<Option<Vec2>, ProcError> {
    match extra.get("at") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s == "auto" => Ok(None),
        Some(v) => serde_json::from_value::<[f32; 2]>(v.clone())
            .map(|a| Some(Vec2::from(a)))
            .map_err(|_| {
                ProcError::Invalid(format!(
                    "nœud « {} » : « at » doit être [x, z] ou \"auto\" (reçu {v})",
                    node.id
                ))
            }),
    }
}

/// Exécute un graphe.
///
/// `terrain` : terrain de départ (ou `None`) ; `kit` : kit de modèles (forêts, villages).
///
/// # Errors
/// Graphe invalide ou nœud en erreur (le message nomme le nœud).
pub fn run_graph(
    graph: &ProcGraph,
    terrain: Option<Terrain>,
    kit: &Kit,
) -> Result<ProcWorld, ProcError> {
    graph.validate()?;
    let mut world = ProcWorld {
        seed: graph.seed,
        terrain,
        ..ProcWorld::default()
    };
    for i in graph.order()? {
        let node = &graph.nodes[i];
        let seed = node.seed.unwrap_or_else(|| sub_seed(graph.seed, &node.id));
        let (summary, details) = run_node(&mut world, node, seed, kit).map_err(|e| match e {
            ProcError::Invalid(m) if !m.contains(&format!("« {} »", node.id)) => {
                ProcError::Invalid(format!("nœud « {} » ({}) : {m}", node.id, node.op.tool()))
            }
            e => e,
        })?;
        world.reports.push(NodeReport {
            id: node.id.clone(),
            op: node.op,
            seed,
            summary,
            details,
        });
    }
    Ok(world)
}

fn need_terrain<'a>(
    world: &'a mut ProcWorld,
    node: &ProcNode,
) -> Result<&'a mut Terrain, ProcError> {
    world.terrain.as_mut().ok_or_else(|| {
        ProcError::Invalid(format!(
            "nœud « {} » ({}) : un terrain est nécessaire ; ajoutez un nœud « terrain » avant, ou donnez « terrain » (chemin .seterrain) à l'outil",
            node.id,
            node.op.tool()
        ))
    })
}

#[allow(clippy::too_many_lines)]
fn run_node(
    world: &mut ProcWorld,
    node: &ProcNode,
    seed: u64,
    kit: &Kit,
) -> Result<(String, Value), ProcError> {
    let mut rng = ProcRng::new(seed);
    match node.op {
        ProcOp::Terrain => {
            let (n, extra) = split_params(node, &["recipe", "description"]);
            let recipe: TerrainRecipe = if let Some(r) =
                extra.get("recipe").filter(|v| !v.is_null())
            {
                serde_json::from_value(r.clone())
                    .map_err(|e| ProcError::Invalid(format!("recette invalide : {e}")))?
            } else if let Some(Value::String(text)) = extra.get("description") {
                recipe_from_text(text).recipe
            } else {
                let p: TerrainShapeParams = params(
                    &n,
                    "kind (island, mountains, canyon, plains), size, resolution, height, mountain, lake, recipe, description",
                )?;
                shape_recipe(&p, seed)?
            };
            let t = recipe
                .generate()
                .map_err(|e| ProcError::Invalid(e.to_string()))?;
            let (lo, hi) = t.heights.min_max();
            let size = t.heights.size();
            let water = t.water_level;
            world.terrain = Some(t);
            world.terrain_changed = true;
            // Repère « coast » : premier point sec en partant du centre vers le sud.
            let mut p = Vec2::ZERO;
            let mut coast = None;
            while p.y < size.y * 0.5 - 4.0 {
                if world.ground_height(p.x, p.y + 4.0) < water + 1.0 {
                    coast = Some(p);
                    break;
                }
                p.y += 4.0;
            }
            if let Some(c) = coast {
                let h = world.ground_height(c.x, c.y);
                world.mark(&node.id, "coast".to_owned(), Vec3::new(c.x, h, c.y));
            }
            let peak = highest_point(world.terrain.as_ref());
            if let Some(p) = peak {
                world.mark(&node.id, "peak".to_owned(), p);
            }
            Ok((
                format!(
                    "terrain {:.0} × {:.0} m, altitudes {lo:.0} à {hi:.0} m, {} relief(s)",
                    size.x,
                    size.y,
                    recipe.features.len()
                ),
                json!({ "recipe": recipe, "water_level": water, "coast": coast.map(|c| c.to_array()), "peak": peak.as_ref().map(Vec3::to_array) }),
            ))
        }
        ProcOp::Forest => {
            let p: ForestParams = params(
                node,
                "min, max, essence (broadleaf, conifer, mixed), trees (phrases), density, clearings, clearing_radius, edge, shore, max_altitude",
            )?;
            let flat = FlatGround::new(0.0);
            let (bounds, water, snow) = match &world.terrain {
                Some(t) => (
                    (t.heights.origin(), t.heights.origin() + t.heights.size()),
                    t.water_level,
                    t.rules.snow_line,
                ),
                None => {
                    if p.min.is_none() || p.max.is_none() {
                        return Err(ProcError::Invalid(
                            "sans terrain, donnez la zone « min » [x, z] et « max » [x, z]"
                                .to_owned(),
                        ));
                    }
                    ((Vec2::ZERO, Vec2::ZERO), -1000.0, 10_000.0)
                }
            };
            let ground: &dyn Ground = match &world.terrain {
                Some(t) => t,
                None => &flat,
            };
            let forest = generate_forest(
                &p,
                kit,
                ground,
                &world.exclusions,
                bounds,
                water,
                snow,
                seed,
            )?;
            let mut by: BTreeMap<String, usize> = BTreeMap::new();
            for pl in &forest.plants {
                *by.entry(pl.species.clone()).or_default() += 1;
            }
            for (k, (c, r)) in forest.clearings.iter().enumerate() {
                let h = world.ground_height(c.x, c.y);
                world.mark(
                    &node.id,
                    format!("{}.clearing{k}", node.id),
                    Vec3::new(c.x, h, c.y),
                );
                let _ = r;
            }
            let n = forest.plants.len();
            for s in forest.species {
                if !world.species.iter().any(|o| o.name == s.name) {
                    world.species.push(s);
                }
            }
            world.plants.extend(forest.plants);
            Ok((
                format!(
                    "forêt de {n} plantes, {} clairière(s)",
                    forest.clearings.len()
                ),
                json!({ "plants": n, "by_species": by, "clearings": forest.clearings.iter().map(|(c, r)| json!({"center": c.to_array(), "radius": r})).collect::<Vec<_>>() }),
            ))
        }
        ProcOp::Maze => {
            let (n, extra) =
                split_params(node, &["at", "corridor", "wall", "wall_height", "style"]);
            let p: MazeParams = params(
                &n,
                "width, height, levels, difficulty, exits, at, corridor, wall, wall_height, style (hedge, stone)",
            )?;
            let style: MazeStyle = match extra.get("style") {
                Some(v) => serde_json::from_value(v.clone()).map_err(|_| {
                    ProcError::Invalid(format!("style {v} inconnu ; possibles : hedge, stone"))
                })?,
                None => MazeStyle::Hedge,
            };
            let dims = MazeDims {
                corridor: f32_of(&extra, "corridor", 3.0).clamp(1.0, 12.0),
                wall: f32_of(&extra, "wall", 0.8).clamp(0.2, 4.0),
                height: f32_of(&extra, "wall_height", 2.8).clamp(1.0, 12.0),
            };
            let maze = generate_maze(&p, rng.next_u64())?;
            let (fx, fz) = dims.footprint(&maze);
            let size = Vec2::new(fx, fz);
            let center = match at_arg(&extra, node)? {
                Some(c) => c,
                None => flat_spot(world, size, &mut rng, None)?,
            };
            let h0 = world.ground_height(center.x, center.y);
            if let Some(t) = world.terrain.as_mut() {
                flatten_rect(t, center - size * 0.5, center + size * 0.5, h0);
                world.terrain_changed = true;
            }
            let origin = Vec3::new(center.x - fx * 0.5, h0, center.y - fz * 0.5);
            let name = format!("labyrinthe {}", node.id);
            let glb = maze_glb(&maze, &dims, style, &name);
            let outward = |c: (usize, usize, usize)| -> Vec3 {
                let d = if c.0 == 0 {
                    Vec3::NEG_X
                } else if c.0 + 1 == maze.width {
                    Vec3::X
                } else if c.1 == 0 {
                    Vec3::NEG_Z
                } else {
                    Vec3::Z
                };
                d * (dims.corridor + dims.wall) * 1.5
            };
            let entrance = origin + dims.cell_center(maze.entrance) + outward(maze.entrance);
            world.mark(&node.id, format!("{}.entrance", node.id), entrance);
            if node.id != "maze" {
                world.mark(&node.id, "maze.entrance".to_owned(), entrance);
            }
            for (k, e) in maze.exits.iter().enumerate() {
                let p = origin + dims.cell_center(*e) + outward(*e);
                world.mark(&node.id, format!("{}.exit{k}", node.id), p);
            }
            world.mark(
                &node.id,
                format!("{}.center", node.id),
                Vec3::new(center.x, h0, center.y),
            );
            world
                .exclusions
                .push(Footprint::rect(center, size * 0.5 + Vec2::splat(2.0)));
            let details = json!({
                "center": center.to_array(), "ground": h0, "size_m": [fx, fz],
                "cells": [maze.width, maze.height, maze.levels],
                "entrance": entrance.to_array(), "exits": maze.exits.len(),
                "solution_cells": maze.solution.len(), "dead_ends": maze.dead_ends,
                "corridor": dims.corridor, "wall_height": dims.height,
            });
            let summary = format!(
                "labyrinthe {}×{}{} ({:.0} × {:.0} m) en [{:.0}, {:.0}], solution de {} cases, {} culs-de-sac",
                maze.width,
                maze.height,
                if maze.levels > 1 {
                    format!("×{} étages", maze.levels)
                } else {
                    String::new()
                },
                fx,
                fz,
                center.x,
                center.y,
                maze.solution.len(),
                maze.dead_ends
            );
            world.structures.push(Structure {
                node: node.id.clone(),
                origin,
                glb,
                plan: StructurePlan::Maze(Box::new(maze), dims),
            });
            Ok((summary, details))
        }
        ProcOp::Dungeon => {
            let (n, extra) =
                split_params(node, &["at", "depth_below", "tile", "wall", "floor_gap"]);
            let p: DungeonParams = params(
                &n,
                "width, depth, floors, rooms, room_min, room_max, keys, loops, at ([x, z], \"auto\" ou \"under_mountain\"), depth_below, tile, wall, floor_gap",
            )?;
            let dims = DungeonDims {
                tile: f32_of(&extra, "tile", 2.0).clamp(1.0, 6.0),
                wall: f32_of(&extra, "wall", 3.5).clamp(2.0, 10.0),
                floor_gap: f32_of(&extra, "floor_gap", 6.0).clamp(3.0, 20.0),
            };
            let d = generate_dungeon(&p, rng.next_u64())?;
            let size = Vec2::new(d.width as f32, d.depth as f32) * dims.tile;
            let under = matches!(extra.get("at"), Some(Value::String(s)) if s == "under_mountain");
            let center = if under {
                let peak = highest_point(world.terrain.as_ref()).ok_or_else(|| {
                    ProcError::Invalid(
                        "« under_mountain » demande un terrain avec une montagne".to_owned(),
                    )
                })?;
                Vec2::new(peak.x, peak.z)
            } else {
                match at_arg(&extra, node)? {
                    Some(c) => c,
                    None => flat_spot(world, size, &mut rng, None)?,
                }
            };
            let depth_below = f32_of(&extra, "depth_below", 12.0).max(dims.wall + 2.0);
            let origin_xz = center - size * 0.5;
            // Plus basse surface au-dessus de l'emprise : le donjon reste sous terre.
            let mut min_surface = f32::INFINITY;
            for j in 0..=8 {
                for i in 0..=8 {
                    let q = origin_xz + Vec2::new(i as f32, j as f32) / 8.0 * size;
                    min_surface = min_surface.min(world.ground_height(q.x, q.y));
                }
            }
            let y0 = if world.terrain.is_some() {
                min_surface - depth_below - dims.wall
            } else {
                0.0
            };
            let origin = Vec3::new(origin_xz.x, y0, origin_xz.y);
            let (ef, ex, ey) = d.entrance;
            let entrance = origin + dims.tile_center(ef, ex, ey);
            // Tunnel d'accès depuis la surface (en pente douce), quand il y a un terrain.
            let mut tunnel_info = Value::Null;
            let mut surface_entrance = entrance;
            if world.terrain.is_some() {
                let (cave, exit) = access_tunnel(world, entrance, size.max_element())?;
                if let Some(t) = world.terrain.as_mut() {
                    t.add_cave(cave.clone())
                        .map_err(|e| ProcError::Invalid(format!("tunnel d'accès : {e}")))?;
                }
                world.terrain_changed = true;
                world.exclusions.push(Footprint {
                    center: Vec2::new(exit.x, exit.z),
                    shape: ObstacleShape::Circle { radius: 10.0 },
                    yaw: 0.0,
                    vertical: None,
                });
                tunnel_info = json!({ "points": cave.points, "radius": cave.radius, "mouth": exit.to_array() });
                world.tunnels.push(cave);
                surface_entrance = exit;
            }
            world.mark(&node.id, format!("{}.entrance", node.id), surface_entrance);
            if node.id != "dungeon" {
                world.mark(&node.id, "dungeon.entrance".to_owned(), surface_entrance);
            }
            world.mark(&node.id, format!("{}.hall", node.id), entrance);
            for k in &d.keys {
                world.mark(
                    &node.id,
                    format!("{}.key{}", node.id, k.key),
                    origin + dims.tile_center(k.floor, k.x, k.y),
                );
            }
            for l in &d.locks {
                world.mark(
                    &node.id,
                    format!("{}.lock{}", node.id, l.key),
                    origin + dims.tile_center(l.floor, l.x, l.y),
                );
            }
            let boss = &d.rooms[d.boss_room];
            let (bx, by) = boss.center();
            let boss_pos = origin + dims.tile_center(boss.floor, bx, by);
            world.mark(&node.id, format!("{}.boss", node.id), boss_pos);
            // Torches : salle d'entrée, boss, clés (au plus 4 par donjon).
            let up = Vec3::Y * (dims.wall * 0.7);
            world
                .lights
                .push((node.id.clone(), entrance + up, [1.0, 0.75, 0.45]));
            world
                .lights
                .push((node.id.clone(), boss_pos + up, [1.0, 0.35, 0.25]));
            for k in d.keys.iter().take(2) {
                world.lights.push((
                    node.id.clone(),
                    origin + dims.tile_center(k.floor, k.x, k.y) + up,
                    [1.0, 0.85, 0.4],
                ));
            }
            let solved = d.solve();
            let details = json!({
                "center": center.to_array(), "top_y": y0 + dims.wall, "surface_min": min_surface,
                "size_m": size.to_array(), "floors": d.floors.len(), "rooms": d.rooms.len(),
                "keys": d.keys.len(), "keys_skipped": d.keys_skipped,
                "hall": entrance.to_array(), "boss": boss_pos.to_array(),
                "solvable": solved.is_some(), "key_order": solved,
                "tunnel": tunnel_info,
            });
            let summary = format!(
                "donjon de {} salle(s) sur {} étage(s), {} clé(s), {} en [{:.0}, {:.0}] (plafond à {:.0} m, surface à {:.0} m){}",
                d.rooms.len(),
                d.floors.len(),
                d.keys.len(),
                if under { "sous la montagne" } else { "posé" },
                center.x,
                center.y,
                y0 + dims.wall,
                min_surface,
                if world.terrain.is_some() {
                    ", tunnel d'accès depuis la surface"
                } else {
                    ""
                }
            );
            let name = format!("donjon {}", node.id);
            let glb = dungeon_glb(&d, &dims, &name);
            world.structures.push(Structure {
                node: node.id.clone(),
                origin,
                glb,
                plan: StructurePlan::Dungeon(Box::new(d), dims),
            });
            Ok((summary, details))
        }
        ProcOp::Caves => {
            let (n, extra) = split_params(node, &["mode", "width", "height", "difficulty", "cell"]);
            let mode = extra
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("network");
            match mode {
                "network" => {
                    let p: CaveNetworkParams = params(
                        &n,
                        "mode (network, map), count, branches, length, radius, depth, near",
                    )?;
                    let t = need_terrain(world, node)?;
                    let caves = cave_network(t, &p, seed)?;
                    let mut holes = 0;
                    for c in &caves {
                        holes += t
                            .add_cave(c.clone())
                            .map_err(|e| ProcError::Invalid(e.to_string()))?;
                    }
                    world.terrain_changed = true;
                    let mouths: Vec<[f32; 3]> = caves
                        .iter()
                        .take(p.count + p.count * p.branches)
                        .filter_map(|c| c.points.first().copied())
                        .collect();
                    for (k, c) in caves.iter().enumerate() {
                        if let Some(m) = c.points.first() {
                            world.mark(&node.id, format!("{}.mouth{k}", node.id), Vec3::from(*m));
                        }
                    }
                    let length: f32 = caves
                        .iter()
                        .map(|c| {
                            c.points
                                .windows(2)
                                .map(|w| Vec3::from(w[0]).distance(Vec3::from(w[1])))
                                .sum::<f32>()
                        })
                        .sum();
                    let count = caves.len();
                    world.tunnels.extend(caves);
                    Ok((
                        format!(
                            "réseau de {count} tunnel(s), {length:.0} m de galeries, {holes} échantillons percés"
                        ),
                        json!({ "tunnels": count, "length_m": length, "points": mouths }),
                    ))
                }
                "map" => {
                    let w = extra.get("width").and_then(Value::as_u64).unwrap_or(64) as usize;
                    let h = extra.get("height").and_then(Value::as_u64).unwrap_or(48) as usize;
                    let level = generate_level2d(
                        &Level2dParams {
                            kind: Level2dKind::Caves,
                            width: w,
                            height: h,
                            difficulty: f32_of(&extra, "difficulty", 0.5),
                        },
                        seed,
                    )?;
                    let floor = level.count(crate::level2d::Tile2d::Floor);
                    world.levels.push(LevelOut {
                        node: node.id.clone(),
                        level,
                        cell: f32_of(&extra, "cell", 1.0),
                    });
                    Ok((
                        format!("carte de grottes 2D {w} × {h}, {floor} cases ouvertes"),
                        json!({ "width": w, "height": h, "open": floor }),
                    ))
                }
                o => Err(ProcError::Invalid(format!(
                    "mode « {o} » inconnu ; possibles : network, map"
                ))),
            }
        }
        ProcOp::RiversRoads => {
            let p: RiversRoadsParams = params(
                node,
                "rivers, river_width, roads ([[x, z] ou nom de repère, …]), road_width",
            )?;
            let anchors: Vec<String> = world.markers.iter().map(|m| m.name.clone()).collect();
            let resolve = |world: &ProcWorld, v: &Value| -> Result<Vec2, ProcError> {
                match v {
                    Value::String(name) => world
                        .marker(name)
                        .map(|p| Vec2::new(p.x, p.z))
                        .ok_or_else(|| {
                            ProcError::Invalid(format!(
                                "repère « {name} » inconnu ; repères posés : {}",
                                if anchors.is_empty() {
                                    "(aucun)".to_owned()
                                } else {
                                    anchors.join(", ")
                                }
                            ))
                        }),
                    v => serde_json::from_value::<[f32; 2]>(v.clone())
                        .map(Vec2::from)
                        .map_err(|_| {
                            ProcError::Invalid(format!(
                                "point de route {v} : [x, z] ou nom de repère attendu"
                            ))
                        }),
                }
            };
            let mut road_lines = Vec::new();
            for road in &p.roads {
                if road.len() < 2 {
                    return Err(ProcError::Invalid(
                        "une route relie au moins 2 points".to_owned(),
                    ));
                }
                let pts: Vec<Vec2> = road
                    .iter()
                    .map(|v| resolve(world, v))
                    .collect::<Result<_, _>>()?;
                road_lines.push(pts);
            }
            let t = need_terrain(world, node)?;
            let mut rivers = Vec::new();
            for src in river_sources(t, p.rivers.min(8), seed) {
                let path = river_path(t, src, 12.0);
                if path.len() >= 6 {
                    let spline = river_spline(path.clone(), p.river_width);
                    if t.add_spline(spline).is_ok() {
                        rivers.push(path);
                    }
                }
            }
            let mut roads = Vec::new();
            for pts in &road_lines {
                let mut line: Vec<[f32; 2]> = Vec::new();
                for w in pts.windows(2) {
                    let seg = road_path(t, w[0], w[1], 8.0)?;
                    if line.is_empty() {
                        line.extend(seg);
                    } else {
                        line.extend(seg.into_iter().skip(1));
                    }
                }
                t.add_spline(road_spline(line.clone(), p.road_width))
                    .map_err(|e| ProcError::Invalid(format!("route : {e}")))?;
                roads.push(line);
            }
            world.terrain_changed = true;
            for line in &roads {
                for q in line {
                    world.exclusions.push(Footprint {
                        center: Vec2::from(*q),
                        shape: ObstacleShape::Circle {
                            radius: p.road_width,
                        },
                        yaw: 0.0,
                        vertical: None,
                    });
                }
            }
            Ok((
                format!("{} rivière(s), {} route(s)", rivers.len(), roads.len()),
                json!({ "rivers": rivers, "roads": roads }),
            ))
        }
        ProcOp::Village => {
            let p: VillageParams = params(
                node,
                "at, radius, density, floors, style (village, modern, mixed)",
            )?;
            let size = Vec2::splat(p.radius * 2.0);
            let center = match p.at {
                Some(c) => Vec2::from(c),
                None => flat_spot(world, size, &mut rng, None)?,
            };
            let h0 = world.ground_height(center.x, center.y);
            if let Some(t) = world.terrain.as_mut() {
                flatten_rect(t, center - size * 0.5, center + size * 0.5, h0);
                world.terrain_changed = true;
            }
            let cp = village_city_params(&p, center.to_array(), seed)?;
            let city = City::generate(&cp, kit)
                .map_err(|e| ProcError::Invalid(format!("village : {e}")))?;
            let mut entities = city
                .entities(kit)
                .map_err(|e| ProcError::Invalid(format!("village : {e}")))?;
            entities.retain(|e| !e.contains_key("DirectionalLight"));
            for e in &mut entities {
                if let Some(Value::Object(t)) = e.get_mut("Transform3d")
                    && let Some(Value::Array(tr)) = t.get_mut("translation")
                    && let Some(y) = tr.get(1).and_then(Value::as_f64)
                {
                    tr[1] = json!(y as f32 + h0);
                }
            }
            let buildings: Vec<(Vec2, Vec2)> = city
                .building_footprints(kit)
                .into_iter()
                .map(|f| {
                    let (lo, hi) = f.aabb(0.0);
                    ((lo + hi) * 0.5, (hi - lo) * 0.5)
                })
                .collect();
            world.mark(
                &node.id,
                format!("{}.center", node.id),
                Vec3::new(center.x, h0, center.y),
            );
            if node.id != "village" {
                world.mark(
                    &node.id,
                    "village.center".to_owned(),
                    Vec3::new(center.x, h0, center.y),
                );
            }
            world.exclusions.push(Footprint::rect(center, size * 0.5));
            let n = entities.len();
            let nb = buildings.len();
            world.villages.push(VillageOut {
                node: node.id.clone(),
                entities,
                bounds: (center - size * 0.5, center + size * 0.5),
                buildings,
            });
            Ok((
                format!(
                    "village de {nb} bâtiments en [{:.0}, {:.0}] ({n} entités)",
                    center.x, center.y
                ),
                json!({ "center": center.to_array(), "ground": h0, "buildings": nb, "entities": n, "summary": city.summary() }),
            ))
        }
        ProcOp::Level2d => {
            let (n, extra) = split_params(node, &["cell"]);
            let p: Level2dParams = params(
                &n,
                "kind (platformer, dungeon, maze, caves), width, height, difficulty, cell",
            )?;
            let level = generate_level2d(&p, seed)?;
            let cell = f32_of(&extra, "cell", 1.0).clamp(0.1, 16.0);
            let summary = format!(
                "niveau 2D {:?} de {} × {} cases, départ {:?}, arrivée {:?}",
                p.kind, p.width, p.height, level.start, level.goal
            );
            let details = json!({
                "kind": p.kind, "width": p.width, "height": p.height,
                "start": level.start, "goal": level.goal,
                "walls": level.count(crate::level2d::Tile2d::Wall),
                "keys": level.count(crate::level2d::Tile2d::Key),
            });
            world.levels.push(LevelOut {
                node: node.id.clone(),
                level,
                cell,
            });
            Ok((summary, details))
        }
    }
}

/// Point le plus haut d'un terrain.
#[must_use]
pub fn highest_point(t: Option<&Terrain>) -> Option<Vec3> {
    let t = t?;
    let map = &t.heights;
    let mut best = (f32::NEG_INFINITY, Vec2::ZERO);
    for j in (0..map.rows()).step_by(2) {
        for i in (0..map.cols()).step_by(2) {
            let h = map.get(i as isize, j as isize);
            if h > best.0 {
                best = (h, map.sample_pos(i, j));
            }
        }
    }
    Some(Vec3::new(best.1.x, best.0, best.1.y))
}

/// Tunnel en pente douce (≤ 18 %) de la surface jusqu'à `entrance` ; essaie 16 directions
/// et garde la plus courte. Renvoie le tunnel (de la bouche vers le fond) et la bouche.
fn access_tunnel(world: &ProcWorld, entrance: Vec3, reach: f32) -> Result<(Cave, Vec3), ProcError> {
    let grade = 0.18;
    let radius = 3.0;
    let start = entrance + Vec3::Y * 1.5;
    let mut best: Option<(f32, Vec2)> = None;
    for k in 0..16 {
        let dir = Vec2::from_angle(std::f32::consts::TAU * k as f32 / 16.0 + std::f32::consts::PI);
        let mut d = 4.0;
        while d < 1500.0 {
            let p = Vec2::new(start.x, start.z) + dir * d;
            let Some(t) = &world.terrain else { break };
            if !t.heights.contains(p.x, p.y) {
                break;
            }
            let y = start.y + d * grade;
            let surf = t.height_at(p.x, p.y);
            if surf <= y + 0.5 {
                if surf > t.water_level + 0.5 && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, dir));
                }
                break;
            }
            d += 2.0;
        }
    }
    let (dist, dir) = best.ok_or_else(|| {
        ProcError::Invalid(format!(
            "aucun accès en pente douce vers le donjon (profond de {:.0} m) dans un rayon de 1500 m ; réduisez « depth_below »",
            world.ground_height(entrance.x, entrance.z) - entrance.y
        ))
    })?;
    let _ = reach;
    let steps = (dist / 12.0).ceil().max(2.0) as usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for s in (0..=steps).rev() {
        let d = dist * s as f32 / steps as f32;
        let xz = Vec2::new(start.x, start.z) + dir * d;
        let mut y = start.y + d * grade;
        if s == steps {
            // Bouche : centre du tube à la surface pour percer le terrain.
            y = world.ground_height(xz.x, xz.y);
        }
        pts.push([xz.x, y, xz.y]);
    }
    let mouth = Vec3::from(pts[0]);
    Ok((
        Cave {
            points: pts,
            radius,
        },
        mouth,
    ))
}
