//! Agents de navigation (PNJ) dans l'ECS : composants, ressource [`NavWorld`] et systèmes
//! à pas fixe (20 Hz), déterministes (agents traités par `EntityId` croissant).
//!
//! L'état vit dans l'ECS : destination, mode, compteurs dans [`NavAgent`], tirage aléatoire
//! dans [`NavWander`], obstacles dans [`NavObstacle`]. Le navmesh, les chemins
//! ([`NavPath`]) et les flow fields sont des caches recalculables.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use bevy_ecs::prelude::{Component, Entity, Resource, World};
use bevy_ecs::query::{Changed, Or, QueryState, With, Without};
use bevy_ecs::schedule::IntoScheduleConfigs;
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::{Engine, FixedStep, SimLod};
use se_ecs::{ComponentRegistry, EcsError, Transform3d};
use serde::{Deserialize, Serialize};

use crate::{
    FlatGround, FlowCache, Footprint, Ground, NavConfig, NavError, NavMesh, NavStats,
    ObstacleShape, Rng,
};

/// Les clés d'obstacles ajoutés hors ECS (API Rust) ont ce bit : la synchronisation avec
/// les entités [`NavObstacle`] ne les touche pas.
pub const EXTERNAL_OBSTACLE_BIT: u64 = 1 << 63;

/// Façon de suivre la destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NavMode {
    /// Chemin A* individuel + entonnoir.
    #[default]
    Path,
    /// Flow field partagé par la destination (foules vers un même lieu).
    Flow,
}

/// État d'un agent (lecture seule pour les scripts et l'IA).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NavState {
    /// Pas de destination.
    #[default]
    Idle,
    /// En route.
    Moving,
    /// Attend son chemin ou son flow field (budget du tick épuisé).
    Waiting,
    /// Destination atteinte (la destination est remise à `null`).
    Arrived,
    /// Destination injoignable.
    Unreachable,
}

/// PNJ qui se déplace sur le navmesh. Avec un `Transform3d` (position) et un `EntityId`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavAgent {
    /// Où aller (`null` : rester sur place).
    pub destination: Option<Vec3>,
    /// Vitesse de marche (m/s).
    pub speed: f32,
    /// Chemin A* ou flow field.
    pub mode: NavMode,
    /// Distance à laquelle la destination est atteinte (m).
    pub arrive_radius: f32,
    /// Poids de la séparation entre agents (0 = aucune).
    pub separation: f32,
    /// État courant (écrit par le moteur).
    pub state: NavState,
    /// Destinations atteintes depuis la création (écrit par le moteur).
    pub arrivals: u32,
    /// Ticks consécutifs sans avancer (écrit par le moteur).
    pub stuck_ticks: u32,
}

impl Default for NavAgent {
    fn default() -> Self {
        Self {
            destination: None,
            speed: 1.4,
            mode: NavMode::Path,
            arrive_radius: 1.0,
            separation: 1.0,
            state: NavState::Idle,
            arrivals: 0,
            stuck_ticks: 0,
        }
    }
}

/// Choisit une nouvelle destination à chaque arrivée : parmi `targets`, ou un point
/// marchable au hasard à moins de `radius` m si `targets` est vide.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavWander {
    /// Lieux possibles (places, carrefours…).
    pub targets: Vec<Vec3>,
    /// Rayon de promenade sans `targets` (m).
    pub radius: f32,
    /// Avec `targets` : ne choisir que parmi les `nearest` cibles les plus proches
    /// (0 = toutes).
    pub nearest: u32,
    /// État du tirage aléatoire (déterministe, sauvegardé avec la scène).
    pub rng: Rng,
}

impl Default for NavWander {
    fn default() -> Self {
        Self {
            targets: Vec::new(),
            radius: 40.0,
            nearest: 0,
            rng: Rng::new(1),
        }
    }
}

/// Obstacle pour le navmesh (bâtiment, rocher, construction de joueur), centré sur le
/// `Transform3d` de l'entité (lacet et échelle X/Z appliqués). L'ajouter, le déplacer ou
/// le retirer reconstruit les tuiles touchées au tick suivant.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavObstacle {
    /// Forme au sol.
    pub shape: ObstacleShape,
}

impl NavObstacle {
    /// Empreinte dans le monde, placée par `transform`.
    #[must_use]
    pub fn footprint(&self, transform: &Transform3d) -> Footprint {
        let s = transform.scale;
        let shape = match self.shape {
            ObstacleShape::Box { half_extents } => ObstacleShape::Box {
                half_extents: [half_extents[0] * s.x.abs(), half_extents[1] * s.z.abs()],
            },
            ObstacleShape::Circle { radius } => ObstacleShape::Circle {
                radius: radius * s.x.abs().max(s.z.abs()),
            },
        };
        Footprint {
            center: Vec2::new(transform.translation.x, transform.translation.z),
            shape,
            yaw: transform.rotation.y.to_radians(),
        }
    }
}

/// Chemin courant d'un agent (cache, non sauvegardé : recalculé si besoin).
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct NavPath {
    /// Points de passage (plan XZ).
    pub points: Vec<Vec2>,
    /// Prochain point visé.
    pub next: usize,
    /// Tuiles traversées (invalide le chemin si l'une est reconstruite).
    pub tiles: Vec<u32>,
    /// Destination pour laquelle le chemin a été calculé.
    pub goal: Option<Vec2>,
    /// Version du navmesh d'un échec (ne pas réessayer avant qu'il change).
    pub failed_version: Option<u64>,
}

/// Sol fourni par l'application (terrain) pour la construction du navmesh. Sans cette
/// ressource : sol plat à y = 0.
#[derive(Resource, Clone)]
pub struct NavGroundSource(pub Arc<dyn Ground>);

/// Réglages de la foule.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrowdSettings {
    /// Chemins A* calculés au plus par tick (les autres agents attendent).
    pub repath_budget: u32,
    /// Flow fields calculés au plus par tick.
    pub flow_budget: u32,
    /// Flow fields gardés en cache.
    pub flow_cache: usize,
    /// Ticks sans avancer avant de recalculer le chemin et de contourner.
    pub stuck_repath_ticks: u32,
    /// Ticks sans avancer avant d'abandonner la destination (promeneurs : nouvelle cible).
    pub give_up_ticks: u32,
}

impl Default for CrowdSettings {
    fn default() -> Self {
        Self {
            repath_budget: 48,
            flow_budget: 1,
            flow_cache: 64,
            stuck_repath_ticks: 30,
            give_up_ticks: 200,
        }
    }
}

/// Mesures de la foule (dernier tick et cumuls).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct CrowdStats {
    /// Agents.
    pub agents: usize,
    /// Agents en route.
    pub moving: usize,
    /// Agents en attente (budget).
    pub waiting: usize,
    /// Agents dont la destination est injoignable.
    pub unreachable: usize,
    /// Arrivées cumulées.
    pub arrivals: u64,
    /// Chemins A* calculés (cumul).
    pub paths_computed: u64,
    /// Chemins invalidés par une modification du navmesh (cumul).
    pub paths_invalidated: u64,
    /// Destinations abandonnées après un blocage prolongé (cumul).
    pub gave_up: u64,
    /// Durée du dernier tick de foule (ms, mesure non déterministe, affichage seulement).
    pub last_step_ms: f32,
}

/// Navigation du monde : navmesh, flow fields, réglages et mesures (ressource ECS).
#[derive(Resource)]
pub struct NavWorld {
    /// Le navmesh.
    pub mesh: NavMesh,
    /// Flow fields en cache.
    pub flows: FlowCache,
    /// Réglages.
    pub settings: CrowdSettings,
    /// Mesures.
    pub stats: CrowdStats,
    /// Tuiles reconstruites depuis le dernier pas des agents.
    pub dirty_tiles: BTreeSet<u32>,
}

impl NavWorld {
    /// Enveloppe un navmesh.
    #[must_use]
    pub fn new(mesh: NavMesh, settings: CrowdSettings) -> Self {
        Self {
            mesh,
            flows: FlowCache::new(settings.flow_cache),
            settings,
            stats: CrowdStats::default(),
            dirty_tiles: BTreeSet::new(),
        }
    }
}

/// Obstacles des entités [`NavObstacle`] (clé = `EntityId`).
pub fn collect_obstacles(world: &mut World) -> Vec<(u64, Footprint)> {
    let mut query = world.query::<(&EntityId, &NavObstacle, Option<&Transform3d>)>();
    let mut out: Vec<(u64, Footprint)> = query
        .iter(world)
        .map(|(id, o, t)| (id.0, o.footprint(t.unwrap_or(&Transform3d::IDENTITY))))
        .collect();
    out.sort_by_key(|(k, _)| *k);
    out
}

/// Construit le navmesh depuis le monde (sol [`NavGroundSource`] ou plat, entités
/// [`NavObstacle`]) et l'installe comme ressource [`NavWorld`] (remplace l'ancien).
///
/// # Errors
/// Configuration invalide.
pub fn build_nav_world(
    world: &mut World,
    config: NavConfig,
    settings: CrowdSettings,
) -> Result<NavStats, NavError> {
    let ground: Arc<dyn Ground> = world.get_resource::<NavGroundSource>().map_or_else(
        || Arc::new(FlatGround::new(0.0)) as Arc<dyn Ground>,
        |g| g.0.clone(),
    );
    let obstacles = collect_obstacles(world);
    let mesh = NavMesh::build(config, ground, obstacles)?;
    let stats = mesh.stats();
    // Les chemins des agents existants sont à refaire.
    let mut query = world.query::<&mut NavPath>();
    for mut path in query.iter_mut(world) {
        *path = NavPath::default();
    }
    world.insert_resource(NavWorld::new(mesh, settings));
    Ok(stats)
}

/// Enregistre `NavAgent`, `NavWander` et `NavObstacle` (ignore ceux déjà enregistrés).
///
/// # Errors
/// Erreur du registre.
pub fn register_nav_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("NavAgent") {
        registry.register::<NavAgent>("NavAgent")?;
    }
    if !registry.contains("NavWander") {
        registry.register::<NavWander>("NavWander")?;
    }
    if !registry.contains("NavObstacle") {
        registry.register::<NavObstacle>("NavObstacle")?;
    }
    Ok(())
}

/// Marque : systèmes de navigation déjà ajoutés au moteur.
#[derive(Resource)]
struct NavInstalled;

/// Installe la navigation : composants + systèmes à pas fixe (obstacles puis agents).
/// Sans effet la seconde fois. Le navmesh se construit ensuite avec [`build_nav_world`].
///
/// # Errors
/// Erreur du registre.
pub fn install_nav(engine: &mut Engine) -> Result<(), EcsError> {
    register_nav_components(&mut engine.registry)?;
    if engine.world.get_resource::<NavInstalled>().is_none() {
        engine.world.insert_resource(NavInstalled);
        engine.add_fixed_systems((nav_sync_obstacles, nav_step_agents).chain());
    }
    Ok(())
}

/// Système : répercute les obstacles ajoutés, déplacés ou supprimés sur le navmesh
/// (reconstruction locale par tuile).
///
/// Phase 98 : la liste complète n'est relue que si un obstacle a été ajouté, retiré, déplacé
/// ou modifié depuis le tick précédent (détection de changement de l'ECS) ; sinon le système
/// ne coûte qu'un comptage.
pub fn nav_sync_obstacles(world: &mut World) {
    if world.get_resource::<NavWorld>().is_none() {
        return;
    }
    let world_id = world.id();
    if world
        .get_resource::<ObstacleSync>()
        .is_none_or(|s| s.world != world_id)
    {
        let count = world.query_filtered();
        let changed = world.query_filtered();
        world.insert_resource(ObstacleSync {
            world: world_id,
            last: None,
            count,
            changed,
        });
    }
    world.resource_scope::<ObstacleSync, _>(|world, mut sync| {
        let sync = &mut *sync;
        let count = sync.count.iter(world).count();
        let unchanged = sync.last.is_some_and(|(tick, last_count)| {
            last_count == count
                && world
                    .last_change_tick_scope(tick, |world| sync.changed.iter(world).next().is_none())
        });
        if !unchanged {
            sync_obstacles(world);
        }
        let tick = world.increment_change_tick();
        sync.last = Some((tick, count));
    });
}

/// Obstacle ajouté, déplacé ou modifié.
type ObstacleChanged = (
    With<NavObstacle>,
    Or<(
        Changed<NavObstacle>,
        Changed<Transform3d>,
        Changed<EntityId>,
    )>,
);

/// État de [`nav_sync_obstacles`] : tick ECS et nombre d'obstacles au dernier passage, et
/// requêtes gardées (phase 101 : aucune allocation par tick une fois chaud).
#[derive(Resource)]
struct ObstacleSync {
    world: bevy_ecs::world::WorldId,
    last: Option<(bevy_ecs::change_detection::Tick, usize)>,
    count: QueryState<(), (With<EntityId>, With<NavObstacle>)>,
    changed: QueryState<(), ObstacleChanged>,
}

fn sync_obstacles(world: &mut World) {
    let current = collect_obstacles(world);
    let Some(mut nav) = world.get_resource_mut::<NavWorld>() else {
        return;
    };
    let mut changes: Vec<(u64, Option<Footprint>)> = Vec::new();
    for (key, f) in &current {
        if nav.mesh.obstacles().get(key) != Some(f) {
            changes.push((*key, Some(*f)));
        }
    }
    let keys: BTreeSet<u64> = current.iter().map(|(k, _)| *k).collect();
    for key in nav.mesh.obstacles().keys() {
        if key & EXTERNAL_OBSTACLE_BIT == 0 && !keys.contains(key) {
            changes.push((*key, None));
        }
    }
    if changes.is_empty() {
        return;
    }
    let dirty = nav.mesh.update_obstacles(changes);
    nav.dirty_tiles.extend(dirty);
}

struct Snap {
    entity: Entity,
    id: u64,
    pos: Vec2,
    /// Ticks à simuler ce tick (LOD de simulation, phase 99) : 0 = attendre.
    ticks: u32,
}

/// Grille de hachage spatial triée (déterministe) pour la séparation.
#[derive(Default)]
struct Neighbors {
    cell: f32,
    keys: Vec<(u64, usize)>,
}

impl Neighbors {
    fn key(cell: f32, p: Vec2) -> (i32, i32) {
        ((p.x / cell).floor() as i32, (p.y / cell).floor() as i32)
    }

    fn pack((x, z): (i32, i32)) -> u64 {
        (u64::from(x as u32) << 32) | u64::from(z as u32)
    }

    /// Reconstruit la grille dans le même tampon (aucune allocation une fois chaud).
    fn rebuild(&mut self, cell: f32, snaps: &[Snap]) {
        self.cell = cell;
        self.keys.clear();
        self.keys.extend(
            snaps
                .iter()
                .enumerate()
                .map(|(i, s)| (Self::pack(Self::key(cell, s.pos)), i)),
        );
        self.keys.sort_unstable();
    }

    fn for_each(&self, p: Vec2, mut f: impl FnMut(usize)) {
        let (cx, cz) = Self::key(self.cell, p);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let k = Self::pack((cx + dx, cz + dz));
                let start = self.keys.partition_point(|(key, _)| *key < k);
                for &(key, i) in &self.keys[start..] {
                    if key != k {
                        break;
                    }
                    f(i);
                }
            }
        }
    }
}

fn pick_destination(mesh: &NavMesh, wander: &mut NavWander, pos: Vec2) -> Option<Vec3> {
    let p = if wander.targets.is_empty() {
        let mut found = None;
        for _ in 0..4 {
            if let Some(p) = mesh.random_point(&mut wander.rng, pos, wander.radius)
                && p.distance(pos) > wander.radius * 0.3
            {
                found = Some(p);
                break;
            }
        }
        found?
    } else {
        // Une cible différente de celle où l'on est, parmi les plus proches.
        let mut order: Vec<(f32, usize)> = wander
            .targets
            .iter()
            .enumerate()
            .map(|(i, t)| (Vec2::new(t.x, t.z).distance(pos), i))
            .filter(|(d, _)| *d >= 3.0)
            .collect();
        if order.is_empty() {
            return None;
        }
        if wander.nearest > 0 {
            order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            order.truncate(wander.nearest as usize);
        }
        let t = wander.targets[order[wander.rng.below(order.len())].1];
        Vec2::new(t.x, t.z)
    };
    Some(Vec3::new(p.x, mesh.height(p), p.y))
}

/// Déplacement prévu d'un agent (passe 4).
struct Step {
    index: usize,
    dir: Vec2,
    speed: f32,
    separation: f32,
    /// Pas de temps de l'agent (`dt × ticks` avec le LOD de simulation).
    dt: f32,
    /// Position déjà calculée (rattrapage d'un agent lointain).
    caught_up: Option<Vec2>,
}

/// Rattrapage d'un agent lointain (LOD de simulation) : avance de `distance` m le long de
/// son chemin, point par point (les segments du chemin sont marchables), et s'arrête à
/// l'entrée du rayon d'arrivée comme le ferait l'agent à pleine fréquence.
fn follow_path(path: &mut NavPath, from: Vec2, distance: f32, arrive_radius: f32) -> Vec2 {
    let Some(&goal) = path.points.last() else {
        return from;
    };
    let stop = (arrive_radius * 0.95).max(0.0);
    let mut p = from;
    let mut left = distance;
    while left > 0.0 && path.next < path.points.len() {
        let target = path.points[path.next];
        let last = path.next + 1 == path.points.len();
        // Sur le dernier segment, on s'arrête dans le rayon d'arrivée.
        let reach = if last {
            (p.distance(goal) - stop).max(0.0)
        } else {
            p.distance(target)
        };
        if reach <= left {
            p = if last {
                p + (target - p).normalize_or_zero() * reach
            } else {
                target
            };
            left -= reach;
            if last {
                break;
            }
            path.next += 1;
        } else {
            p += (target - p).normalize_or_zero() * left;
            left = 0.0;
        }
    }
    p
}

/// Ce que le tick prévoit pour un agent après la phase de décision.
enum Plan {
    /// Rien à faire ce tick (pas de destination, en attente, injoignable).
    Skip,
    /// Avance ce tick ; `goal` = but final recalé sur le navmesh.
    Move { goal: Vec2 },
}

/// Résultat du déplacement d'un agent (calculé en parallèle, appliqué dans l'ordre).
#[derive(Clone, Copy, Default)]
struct Moved {
    new: Vec2,
    moved: f32,
}

/// Déplacement d'un agent : séparation (positions du début du tick), vitesse bornée,
/// glissement le long des murs. Fonction pure : appelable depuis plusieurs fils.
#[allow(clippy::too_many_arguments)]
fn step_agent(
    mesh: &NavMesh,
    grid: &Neighbors,
    snaps: &[Snap],
    i: usize,
    dir: Vec2,
    speed: f32,
    separation: f32,
    contact: f32,
    dt: f32,
) -> Moved {
    let snap = &snaps[i];
    let pos = snap.pos;
    let mut push = Vec2::ZERO;
    grid.for_each(pos, |j| {
        if j == i {
            return;
        }
        let d = pos - snaps[j].pos;
        let dist = d.length();
        if dist < contact {
            let away = if dist > 1e-4 {
                d / dist
            } else if snap.id < snaps[j].id {
                Vec2::X
            } else {
                -Vec2::X
            };
            push += away * (contact - dist) / contact;
        }
    });
    let speed = speed.max(0.0);
    let mut vel = dir * speed + push * speed * separation;
    if vel.length() > speed * 1.3 {
        vel = vel.normalize_or_zero() * speed * 1.3;
    }
    let step = vel * dt;
    let new = if mesh.is_walkable(pos) {
        let candidates = [
            pos + step,
            Vec2::new(pos.x + step.x, pos.y),
            Vec2::new(pos.x, pos.y + step.y),
        ];
        candidates
            .into_iter()
            .find(|c| mesh.is_walkable(*c))
            .unwrap_or(pos)
    } else {
        // Un obstacle est apparu sur l'agent : il en sort par le plus court.
        mesh.nearest_walkable(pos, 8.0).map_or(pos, |out| {
            pos + (out - pos).clamp_length_max(speed * dt * 2.0)
        })
    };
    Moved {
        new,
        moved: new.distance(pos),
    }
}

type MissingPathQuery = QueryState<Entity, (With<NavAgent>, Without<NavPath>)>;
type SnapQuery = QueryState<
    (
        Entity,
        &'static EntityId,
        &'static Transform3d,
        Option<&'static SimLod>,
    ),
    With<NavAgent>,
>;
type AgentQuery = QueryState<(
    &'static mut NavAgent,
    &'static mut Transform3d,
    &'static mut NavPath,
    Option<&'static mut NavWander>,
)>;

/// Tampons et requêtes de [`nav_step_agents`], gardés d'un tick à l'autre (phase 101 : aucune
/// allocation par tick une fois chaud, hors chemins A* nouvellement calculés).
#[derive(Resource, Default)]
struct NavScratch {
    world: Option<bevy_ecs::world::WorldId>,
    missing: Option<MissingPathQuery>,
    snap_query: Option<SnapQuery>,
    agents: Option<AgentQuery>,
    snaps: Vec<Snap>,
    grid: Neighbors,
    dests: Vec<Option<Vec2>>,
    requests: Vec<(usize, Vec2, Vec2)>,
    plans: Vec<Plan>,
    moves: Vec<Step>,
    results: Vec<Moved>,
}

impl NavScratch {
    /// Requêtes (re)créées pour ce monde si besoin.
    fn prepare(&mut self, world: &mut World) {
        if self.world != Some(world.id()) {
            self.world = Some(world.id());
            self.missing = Some(world.query_filtered());
            self.snap_query = Some(world.query_filtered());
            self.agents = Some(world.query());
        }
    }
}

/// Système : déplace les agents d'un tick (chemins, flow fields, séparation, glissement
/// le long des obstacles, arrivées, détection de blocage).
///
/// Phase 98 : le tick se fait en cinq passes. Les décisions (budget de chemins, tirages,
/// flow fields) restent séquentielles, dans l'ordre des `EntityId` ; les calculs coûteux
/// et indépendants (A* des agents servis, déplacements) passent sur tous les cœurs
/// ([`se_core::par_map`]) puis sont appliqués dans l'ordre. Résultat identique, au bit
/// près, quel que soit le nombre de fils.
#[allow(clippy::too_many_lines)]
pub fn nav_step_agents(world: &mut World) {
    if world.get_resource::<NavWorld>().is_none() {
        return;
    }
    let started = Instant::now();
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    world.get_resource_or_insert_with(NavScratch::default);
    world.resource_scope::<NavScratch, _>(|world, mut scratch| {
        step_agents(world, &mut scratch, started, dt);
    });
}

#[allow(clippy::too_many_lines)]
fn step_agents(world: &mut World, scratch: &mut NavScratch, started: Instant, dt: f32) {
    scratch.prepare(world);
    let NavScratch {
        missing,
        snap_query,
        agents,
        snaps,
        grid,
        dests,
        requests,
        plans,
        moves,
        results,
        ..
    } = scratch;
    let (Some(missing), Some(snap_query), Some(query)) =
        (missing.as_mut(), snap_query.as_mut(), agents.as_mut())
    else {
        return;
    };
    // Chaque agent a son cache de chemin (liste vide : aucune allocation).
    let missing: Vec<Entity> = missing.iter(world).collect();
    for e in missing {
        world.entity_mut(e).insert(NavPath::default());
    }
    snaps.clear();
    snaps.extend(snap_query.iter(world).map(|(entity, id, t, lod)| Snap {
        entity,
        id: id.0,
        pos: Vec2::new(t.translation.x, t.translation.z),
        ticks: se_core::sim_ticks(lod),
    }));
    // Tri sans tampon ; l'entité départage deux `EntityId` en double.
    snaps.sort_unstable_by_key(|s| (s.id, s.entity.to_bits()));
    let snaps = &*snaps;
    world.resource_scope::<NavWorld, _>(|world, mut nav| {
        let nav = &mut *nav;
        let radius = nav.mesh.config().agent_radius;
        let contact = radius * 2.0 + 0.2;
        grid.rebuild(contact.max(1.0), snaps);
        let grid = &*grid;
        let mut repath_budget = nav.settings.repath_budget;
        let mut flow_budget = nav.settings.flow_budget;
        let settings = nav.settings;
        let mut stats = CrowdStats {
            arrivals: nav.stats.arrivals,
            paths_computed: nav.stats.paths_computed,
            paths_invalidated: nav.stats.paths_invalidated,
            gave_up: nav.stats.gave_up,
            agents: snaps.len(),
            ..CrowdStats::default()
        };

        // Passe 1 (séquentielle) : destinations, invalidations, attribution du budget A*.
        // `dests[i]` = destination du tick ; `requests` = agents servis (index, départ, but).
        dests.clear();
        dests.resize(snaps.len(), None);
        requests.clear();
        for (i, snap) in snaps.iter().enumerate() {
            if snap.ticks == 0 {
                // LOD : pas son tour ce tick (il rattrapera le temps à son prochain passage).
                continue;
            }
            let Ok((mut agent, _, mut path, mut wander)) = query.get_mut(world, snap.entity) else {
                continue;
            };
            let pos = snap.pos;
            let mesh = &nav.mesh;
            if agent.destination.is_none()
                && let Some(w) = wander.as_deref_mut()
            {
                agent.destination = pick_destination(mesh, w, pos);
            }
            let Some(dest3) = agent.destination else {
                if agent.state != NavState::Arrived {
                    agent.state = NavState::Idle;
                }
                continue;
            };
            let dest = Vec2::new(dest3.x, dest3.z);
            dests[i] = Some(dest);
            // Chemin invalidé par une reconstruction de tuiles ?
            if !path.tiles.is_empty() && path.tiles.iter().any(|t| nav.dirty_tiles.contains(t)) {
                path.points.clear();
                path.tiles.clear();
                stats.paths_invalidated += 1;
            }
            if agent.mode == NavMode::Path {
                let stale = path.goal != Some(dest)
                    || (path.points.is_empty() && path.failed_version != Some(mesh.version()));
                if stale {
                    if repath_budget == 0 {
                        agent.state = NavState::Waiting;
                    } else {
                        repath_budget -= 1;
                        stats.paths_computed += 1;
                        path.goal = Some(dest);
                        requests.push((i, pos, dest));
                    }
                }
            }
        }

        // Passe 2 (parallèle) : A* des agents servis. Le navmesh ne change pas pendant le tick.
        let mesh = &nav.mesh;
        // Aucun chemin à calculer : liste vide, aucune allocation.
        let routes = se_core::par_map(requests, 4, |_, &(_, from, to)| mesh.find_path(from, to));
        for (&(i, _, _), route) in requests.iter().zip(routes) {
            let Ok((mut agent, _, mut path, _)) = query.get_mut(world, snaps[i].entity) else {
                continue;
            };
            match route {
                Ok(route) => {
                    path.tiles = route.tiles();
                    path.points = route.points;
                    path.next = 1;
                    path.failed_version = None;
                    agent.state = NavState::Moving;
                }
                Err(_) => {
                    path.points.clear();
                    path.tiles.clear();
                    path.failed_version = Some(mesh.version());
                    agent.state = NavState::Unreachable;
                }
            }
        }

        // Passe 3 (séquentielle) : direction de chaque agent (suivi de chemin, flow fields).
        plans.clear();
        moves.clear();
        for (i, snap) in snaps.iter().enumerate() {
            let Some(dest) = dests[i] else {
                plans.push(Plan::Skip);
                continue;
            };
            let Ok((mut agent, _, mut path, mut wander)) = query.get_mut(world, snap.entity) else {
                plans.push(Plan::Skip);
                continue;
            };
            let pos = snap.pos;
            let agent_dt = dt * snap.ticks as f32;
            let mut dir = None;
            // Rattrapage (LOD) : position calculée d'un bloc, sans séparation.
            let mut caught_up = None;
            // But recalé sur le navmesh (une place dont le centre est une fontaine).
            let mut goal = dest;
            match agent.mode {
                NavMode::Path => {
                    if !path.points.is_empty() {
                        // Point suivant seulement s'il est en vue : un coin frôlé ne
                        // fait pas viser le point d'après à travers un obstacle (phase 102).
                        while path.next + 1 < path.points.len()
                            && path.points[path.next].distance(pos) < 0.3
                            && mesh.segment_walkable(pos, path.points[path.next + 1])
                        {
                            path.next += 1;
                        }
                        if let Some(last) = path.points.last() {
                            goal = *last;
                        }
                        if let Some(target) = path.points.get(path.next) {
                            dir = Some((*target - pos).normalize_or_zero());
                            agent.state = NavState::Moving;
                            if snap.ticks > 1 {
                                caught_up = Some(follow_path(
                                    &mut path,
                                    pos,
                                    agent.speed.max(0.0) * agent_dt,
                                    agent.arrive_radius,
                                ));
                            }
                        }
                    }
                }
                NavMode::Flow => match nav.flows.get(&nav.mesh, dest, &mut flow_budget) {
                    Ok(Some(field)) => match field.direction(pos) {
                        Some(d) => {
                            goal = field.goal();
                            dir = Some(d);
                            agent.state = NavState::Moving;
                            if snap.ticks > 1 {
                                let step = agent.speed.max(0.0) * dt;
                                let mut p = pos;
                                for _ in 0..snap.ticks {
                                    let Some(d) = field.direction(p) else { break };
                                    let next = p + d * step;
                                    if p.distance(goal) <= agent.arrive_radius
                                        || !nav.mesh.is_walkable(next)
                                    {
                                        break;
                                    }
                                    p = next;
                                }
                                caught_up = Some(p);
                            }
                        }
                        None => agent.state = NavState::Unreachable,
                    },
                    Ok(None) => agent.state = NavState::Waiting,
                    Err(_) => agent.state = NavState::Unreachable,
                },
            }
            if agent.state == NavState::Unreachable {
                stats.unreachable += 1;
                if let Some(w) = wander.as_deref_mut() {
                    // Promeneur : on tente ailleurs au prochain tick.
                    agent.destination = pick_destination(&nav.mesh, w, pos);
                }
                plans.push(Plan::Skip);
                continue;
            }
            let Some(mut dir) = dir else {
                stats.waiting += 1;
                plans.push(Plan::Skip);
                continue;
            };
            // Bloqué : contourner par le côté (alterne toutes les `stuck_repath_ticks`).
            if agent.stuck_ticks > settings.stuck_repath_ticks {
                let side = if (agent.stuck_ticks / settings.stuck_repath_ticks.max(1)
                    + snap.id as u32)
                    .is_multiple_of(2)
                {
                    1.0
                } else {
                    -1.0
                };
                dir = (dir + dir.perp() * side).normalize_or_zero();
            }
            moves.push(Step {
                index: i,
                dir,
                speed: agent.speed,
                separation: agent.separation,
                dt: agent_dt,
                caught_up,
            });
            plans.push(Plan::Move { goal });
        }

        // Passe 4 (parallèle) : séparation et glissement, d'après les positions du début du tick.
        let mesh = &nav.mesh;
        results.clear();
        results.resize(moves.len(), Moved::default());
        se_core::par_fill(moves, results, 256, |_, m| match m.caught_up {
            Some(new) => Moved {
                new,
                moved: new.distance(snaps[m.index].pos),
            },
            None => step_agent(
                mesh,
                grid,
                snaps,
                m.index,
                m.dir,
                m.speed,
                m.separation,
                contact,
                m.dt,
            ),
        });

        // Passe 5 (séquentielle) : application, blocages, arrivées (tirages dans l'ordre).
        let mut next_result = results.iter().copied();
        for (i, snap) in snaps.iter().enumerate() {
            let Plan::Move { goal, .. } = plans[i] else {
                continue;
            };
            let Some(Moved { new, moved }) = next_result.next() else {
                break;
            };
            let Ok((mut agent, mut transform, mut path, mut wander)) =
                query.get_mut(world, snap.entity)
            else {
                continue;
            };
            let pos = snap.pos;
            let speed = agent.speed.max(0.0);
            if moved < speed * dt * snap.ticks as f32 * 0.25 {
                agent.stuck_ticks += 1;
            } else {
                agent.stuck_ticks = 0;
            }
            if agent.stuck_ticks > 0 && agent.stuck_ticks % settings.stuck_repath_ticks.max(1) == 0
            {
                // Recalcul du chemin depuis la position actuelle.
                path.points.clear();
                path.goal = None;
            }
            transform.translation = Vec3::new(new.x, mesh.height(new), new.y);
            if moved > 1e-4 {
                let v = new - pos;
                transform.rotation.y = (-v.x).atan2(-v.y).to_degrees();
            }
            let remaining = new.distance(goal);
            // Arrivée, y compris « dans la foule » : bloqué tout près du but.
            let crowded = agent.stuck_ticks > settings.stuck_repath_ticks
                && remaining < agent.arrive_radius * 4.0 + contact;
            if remaining <= agent.arrive_radius || crowded {
                agent.arrivals += 1;
                stats.arrivals += 1;
                agent.stuck_ticks = 0;
                agent.destination = None;
                agent.state = NavState::Arrived;
                path.points.clear();
                path.goal = None;
                if let Some(w) = wander.as_deref_mut() {
                    agent.destination = pick_destination(mesh, w, new);
                    if agent.destination.is_some() {
                        agent.state = NavState::Moving;
                    }
                }
            } else if agent.stuck_ticks >= settings.give_up_ticks {
                stats.gave_up += 1;
                agent.stuck_ticks = 0;
                path.points.clear();
                path.goal = None;
                if let Some(w) = wander.as_deref_mut() {
                    agent.destination = pick_destination(mesh, w, new);
                }
            }
            if agent.state == NavState::Moving {
                stats.moving += 1;
            }
        }
        nav.dirty_tiles.clear();
        stats.last_step_ms = started.elapsed().as_secs_f32() * 1000.0;
        nav.stats = stats;
    });
}
