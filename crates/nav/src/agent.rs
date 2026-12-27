//! Agents de navigation (PNJ) dans l'ECS : composants, ressource [`NavWorld`] et systèmes
//! à pas fixe (20 Hz), déterministes (agents traités par `EntityId` croissant).
//!
//! L'état vit dans l'ECS : destination, mode, compteurs dans [`NavAgent`], tirage aléatoire
//! dans [`NavWander`], obstacles dans [`NavObstacle`]. Le navmesh, les chemins
//! ([`NavPath`]) et les flow fields sont des caches recalculables.
//!
//! Phase 137 : un agent marche à l'étage de sa hauteur (`Transform3d`), traverse échelles,
//! sauts et ascenseurs ([`NavAgent::crossing`]), ouvre les portes devant lui, et suit le
//! navmesh de sa taille ([`AgentSize`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use web_time::Instant;

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::{Engine, FixedStep, SimLod};
use se_ecs::change_detection::Mut;
use se_ecs::prelude::{
    Component, DetectChanges, Entity, Query, Ref, RemovedComponents, ResMut, Resource, World,
};
use se_ecs::query::{Changed, Has, Or, QueryState, With, Without};
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::schedule::common_conditions::any_with_component;
use se_ecs::{
    ComponentRegistry, EcsError, Gesture, GestureKind, HandTarget, MoveLock, Reach, Transform3d,
};
use se_physics::{BodyKind, Collider3d, RigidBody3d};
use serde::{Deserialize, Serialize};

use crate::avoid::{Currents, Nearest, Neighbor, avoid, separate};
use crate::cover::{NavCover, nav_step_cover};
use crate::levels::NavSolid;
use crate::links::{
    CrossPhase, DoorMotion, ElevatorPhase, LinkMask, MAX_CABIN, NavAbilities, NavCrossing, NavDoor,
    NavElevator, NavLink, NavLinkDef, NavLinkKind, NavSurface, WALK_SPEED, collect_links,
    collect_solids,
};
use crate::mesh::CLIMB_COST;
use crate::press::{NavAlarm, NavExit, NavPress, PressMap, PressWorld, nav_step_press};
use crate::social::{NavGroup, NavQueue, NavQueueTicket, nav_step_groups, nav_step_queues};
use crate::{
    FlatGround, FlowCache, FlowField, Footprint, Ground, NavConfig, NavError, NavMesh, NavRoute,
    NavStats, ObstacleShape, Rng, RouteLink,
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
    /// Grimpe à une échelle, ou attend qu'elle se libère.
    Climbing,
    /// En plein saut.
    Jumping,
    /// Traverse une eau à la nage.
    Swimming,
    /// Attend l'ascenseur.
    Queuing,
    /// Dans l'ascenseur (ou en train d'y entrer, d'en sortir).
    Riding,
    /// Attend qu'une porte s'ouvre.
    Opening,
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
    /// Taille de l'agent (nom d'une [`AgentSize`] du navmesh ; vide : taille par défaut).
    pub size: String,
    /// Passages que l'agent sait emprunter.
    pub abilities: NavAbilities,
    /// Passage en cours de traversée (écrit par le moteur).
    pub crossing: Option<NavCrossing>,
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
            size: String::new(),
            abilities: NavAbilities::default(),
            crossing: None,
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
    /// Hauteur au-dessus de l'entité (m, avant l'échelle) : l'obstacle ne gêne que son
    /// étage. 0 : il bloque tous les étages.
    #[serde(default)]
    pub height: f32,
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
            vertical: (self.height > 0.0).then(|| {
                let y = transform.translation.y;
                [y, y + self.height * s.y.abs()]
            }),
        }
    }
}

/// Chemin courant d'un agent (cache, non sauvegardé : recalculé si besoin).
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct NavPath {
    /// Points de passage (plan XZ).
    pub points: Vec<Vec2>,
    /// Hauteur du sol à chaque point.
    pub heights: Vec<f32>,
    /// Passages restants (échelles, sauts, ascenseurs).
    pub links: Vec<RouteLink>,
    /// Prochain point visé.
    pub next: usize,
    /// Tuiles traversées (invalide le chemin si l'une est reconstruite).
    pub tiles: Vec<u32>,
    /// Destination pour laquelle le chemin a été calculé.
    pub goal: Option<Vec3>,
    /// Version du navmesh d'un échec (ne pas réessayer avant qu'il change).
    pub failed_version: Option<u64>,
    /// Vitesse au dernier tick (m/s) : les autres anticipent d'après elle.
    pub velocity: Vec2,
    /// Plus courte distance restante atteinte (m), et ticks écoulés sans la réduire.
    pub best_left: f32,
    /// File suivie (m, à droite du chemin).
    pub lane: f32,
    /// Seul au milieu d'une foule qui va en sens inverse.
    pub swept: bool,
    pub stale_ticks: u32,
    /// Ticks écoulés depuis le dernier vrai progrès, détours compris.
    pub held_ticks: u32,
}

impl NavPath {
    /// Suit les progrès vers le but : quelqu'un qui tourne en rond devant une foule arrêtée
    /// bouge sans avancer.
    fn track(&mut self, pos: Vec2, ticks: u32) {
        self.held_ticks = self.held_ticks.saturating_add(ticks);
        // Une mesure tous les quatre ticks suffit.
        if self.best_left > 0.0 && !self.stale_ticks.is_multiple_of(4) {
            self.stale_ticks += ticks;
            return;
        }
        let Some(ahead) = self.points.get(self.next..).filter(|p| !p.is_empty()) else {
            return;
        };
        let left =
            pos.distance(ahead[0]) + ahead.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
        // Après un long moment, on repart de la distance actuelle (détour, porte fermée).
        if self.best_left <= 0.0 || left < self.best_left - 0.25 {
            self.held_ticks = 0;
        }
        if self.best_left <= 0.0
            || left < self.best_left - 0.25
            || self.stale_ticks > INSIST_TICKS * 3
        {
            self.best_left = left;
            self.stale_ticks = 0;
        } else {
            self.stale_ticks += ticks;
        }
    }

    /// Ne progresse plus : il insiste, et ceux qui sont arrêtés devant lui s'écartent.
    fn insists(&self) -> bool {
        self.stale_ticks > INSIST_TICKS
    }

    /// À la verticale du prochain point, mais à un autre étage : la foule l'a poussé hors de sa
    /// volée d'escalier, et son chemin ne vaut plus rien.
    fn other_floor(&self, pos: Vec2, y: f32) -> bool {
        match (self.points.get(self.next), self.heights.get(self.next)) {
            (Some(p), Some(h)) => p.distance(pos) < POINT_REACH && (h - y).abs() > FLOOR_GAP,
            _ => false,
        }
    }

    fn clear(&mut self) {
        self.points.clear();
        self.heights.clear();
        self.links.clear();
        self.tiles.clear();
        self.next = 0;
    }

    fn follow(&mut self, route: NavRoute) {
        self.tiles = route.tiles();
        self.points = route.points;
        self.heights = route.heights;
        self.links = route.links;
        self.next = 1;
        self.failed_version = None;
    }
}

/// Taille d'agent : chaque taille a son navmesh (une créature de 2 m de large ne passe pas
/// par une porte).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentSize {
    /// Nom, repris dans [`NavAgent::size`].
    pub name: String,
    /// Rayon (m).
    pub radius: f32,
    /// Hauteur (m).
    pub height: f32,
    /// Plus haute marche franchie (m).
    pub max_step: f32,
    /// Pente maximale (degrés).
    pub max_slope_degrees: f32,
}

impl Default for AgentSize {
    fn default() -> Self {
        let c = NavConfig::default();
        Self {
            name: String::new(),
            radius: c.agent_radius,
            height: c.agent_height,
            max_step: c.max_step,
            max_slope_degrees: c.max_slope_degrees,
        }
    }
}

/// Sol fourni par l'application (terrain) pour la construction du navmesh. Sans cette
/// ressource : sol plat à y = 0.
#[derive(Resource, Clone)]
pub struct NavGroundSource(pub Arc<dyn Ground>);

/// Un point du chemin est passé à moins de cette distance (m, à plat).
const POINT_REACH: f32 = 0.3;

/// Écart de hauteur (m) au-delà duquel on n'est pas au même étage.
const FLOOR_GAP: f32 = 1.2;

/// Longueur (m, à vol d'oiseau) qui coûte une unité de plus du budget de chemins : une ville
/// entière qui part travailler étale ses longs trajets sur plusieurs ticks.
pub const PATH_UNIT_M: f32 = 60.0;

/// Part du budget de chemins prise par un trajet.
fn path_cost(from: Vec2, to: Vec2) -> u32 {
    1 + (from.distance(to) / PATH_UNIT_M) as u32
}

/// Réglages de la foule.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrowdSettings {
    /// Chemins A* calculés au plus par tick (les autres agents attendent). Un long trajet
    /// compte pour plusieurs : une unité, plus une par tranche de [`PATH_UNIT_M`] mètres.
    pub repath_budget: u32,
    /// Flow fields calculés au plus par tick.
    pub flow_budget: u32,
    /// Flow fields gardés en cache.
    pub flow_cache: usize,
    /// Ticks sans avancer avant de recalculer le chemin et de contourner.
    pub stuck_repath_ticks: u32,
    /// Ticks sans avancer avant d'abandonner la destination (promeneurs : nouvelle cible).
    pub give_up_ticks: u32,
    /// Évitement anticipé : les PNJ s'écartent avant de se toucher, forment des files qui se
    /// croisent et ne se chevauchent pas. `false` : simple poussée au contact.
    pub avoidance: bool,
    /// Secondes d'avance prises pour éviter quelqu'un.
    pub horizon: f32,
    /// Rayon du corps d'un PNJ de taille par défaut (m) : deux centres restent à deux rayons.
    pub body_radius: f32,
    /// Côté tenu face à quelqu'un qui arrive : 1 à droite, −1 à gauche, 0 sans préférence.
    pub keep_side: f32,
}

impl Default for CrowdSettings {
    fn default() -> Self {
        Self {
            repath_budget: 48,
            flow_budget: 1,
            flow_cache: 64,
            stuck_repath_ticks: 30,
            give_up_ticks: 200,
            avoidance: true,
            horizon: 2.0,
            body_radius: 0.25,
            keep_side: 1.0,
        }
    }
}

/// Façon de s'éviter, enregistrée avec la scène : une seule entité la porte et elle remplace
/// les valeurs de [`CrowdSettings`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavCrowd {
    /// Voir [`CrowdSettings::avoidance`].
    pub avoidance: bool,
    /// Voir [`CrowdSettings::horizon`].
    pub horizon: f32,
    /// Voir [`CrowdSettings::body_radius`].
    pub body_radius: f32,
    /// Voir [`CrowdSettings::keep_side`].
    pub keep_side: f32,
}

impl Default for NavCrowd {
    fn default() -> Self {
        let s = CrowdSettings::default();
        Self {
            avoidance: s.avoidance,
            horizon: s.horizon,
            body_radius: s.body_radius,
            keep_side: s.keep_side,
        }
    }
}

/// Écart entre les corps de la foule : plus petite distance entre deux centres (m ; `None`
/// s'il y a moins de deux PNJ proches) et paires qui se chevauchent de plus de 5 cm. Ceux qui
/// traversent une échelle ou un ascenseur ne comptent pas.
#[must_use]
pub fn crowd_gaps(world: &mut World) -> (Option<f32>, usize) {
    let body = world
        .get_resource::<NavWorld>()
        .map_or(0.25, |n| n.settings.body_radius);
    let mut all: Vec<Vec3> = world
        .query::<(&NavAgent, &Transform3d)>()
        .iter(world)
        .filter(|(a, _)| a.crossing.is_none() && a.size.is_empty())
        .map(|(_, t)| t.translation)
        .collect();
    all.sort_by(|a, b| a.x.total_cmp(&b.x));
    let reach = (body * 2.0).max(1.0);
    let (mut min, mut overlaps) = (None, 0);
    for (i, a) in all.iter().enumerate() {
        for b in all[i + 1..].iter().take_while(|b| b.x - a.x < reach) {
            if (a.y - b.y).abs() > 1.5 {
                continue;
            }
            let d = Vec2::new(a.x - b.x, a.z - b.z).length();
            if d < reach && min.is_none_or(|m| d < m) {
                min = Some(d);
            }
            overlaps += usize::from(d < body * 2.0 - 0.05);
        }
    }
    (min, overlaps)
}

/// Système : applique le [`NavCrowd`] de la scène ; retiré (annulation), tout revient à
/// l'origine.
fn nav_read_style(
    styles: Query<Ref<NavCrowd>>,
    mut removed: RemovedComponents<NavCrowd>,
    nav: Option<ResMut<NavWorld>>,
) {
    let gone = removed.read().count() > 0;
    let Some(mut nav) = nav else { return };
    let style = match styles.iter().next() {
        Some(style) if style.is_changed() || nav.is_added() => *style,
        None if gone => NavCrowd::default(),
        _ => return,
    };
    let s = &mut nav.settings;
    s.avoidance = style.avoidance;
    s.horizon = style.horizon;
    s.body_radius = style.body_radius;
    s.keep_side = style.keep_side;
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
    /// Navmesh des autres tailles d'agent (même grille que [`Self::mesh`]).
    pub sizes: Vec<(AgentSize, NavMesh)>,
}

fn mesh_in<'a>(
    mesh: &'a NavMesh,
    sizes: &'a [(AgentSize, NavMesh)],
    size: &str,
) -> Option<&'a NavMesh> {
    if size.is_empty() {
        return Some(mesh);
    }
    sizes.iter().find(|(s, _)| s.name == size).map(|(_, m)| m)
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
            sizes: Vec::new(),
        }
    }

    /// Navmesh d'une taille d'agent (vide : taille par défaut).
    #[must_use]
    pub fn mesh_for(&self, size: &str) -> Option<&NavMesh> {
        mesh_in(&self.mesh, &self.sizes, size)
    }

    pub(crate) fn meshes_mut(&mut self) -> impl Iterator<Item = &mut NavMesh> {
        std::iter::once(&mut self.mesh).chain(self.sizes.iter_mut().map(|(_, m)| m))
    }
}

/// Solides qui ne sont pas des entités : débris d'un mur brisé, éléments tombés (phase 160).
/// Le navmesh les suit comme le décor, et ils survivent à sa reconstruction.
#[derive(Resource, Default)]
pub struct LooseSolids {
    all: BTreeMap<u64, NavSolid>,
    changed: BTreeSet<u64>,
}

impl LooseSolids {
    /// Pose, déplace (`Some`) ou retire (`None`) un solide. La clé reçoit
    /// [`EXTERNAL_OBSTACLE_BIT`], pour ne pas se confondre avec une entité.
    pub fn set(&mut self, key: u64, solid: Option<NavSolid>) {
        let key = key | EXTERNAL_OBSTACLE_BIT;
        let old = match solid {
            Some(s) => self.all.insert(key, s),
            None => self.all.remove(&key),
        };
        if old != solid {
            self.changed.insert(key);
        }
    }

    /// Nombre de solides posés.
    #[must_use]
    pub fn len(&self) -> usize {
        self.all.len()
    }

    /// `true` si aucun solide n'est posé.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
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
    build_nav_world_sizes(world, config, &[], settings)
}

/// Comme [`build_nav_world`], avec d'autres tailles d'agent : un navmesh de plus par taille.
/// Les solides ([`collect_solids`]) donnent les étages, les entités [`NavLink`] et
/// [`NavElevator`] les passages.
///
/// # Errors
/// Configuration invalide, taille sans nom ou en double.
pub fn build_nav_world_sizes(
    world: &mut World,
    config: NavConfig,
    sizes: &[AgentSize],
    settings: CrowdSettings,
) -> Result<NavStats, NavError> {
    for (i, size) in sizes.iter().enumerate() {
        if size.name.is_empty() || sizes[..i].iter().any(|s| s.name == size.name) {
            return Err(NavError::InvalidConfig(format!(
                "taille d'agent « {} » : un nom unique et non vide est attendu",
                size.name
            )));
        }
    }
    let ground: Arc<dyn Ground> = world.get_resource::<NavGroundSource>().map_or_else(
        || Arc::new(FlatGround::new(0.0)) as Arc<dyn Ground>,
        |g| g.0.clone(),
    );
    let obstacles = collect_obstacles(world);
    let mut solids = collect_solids(world);
    if let Some(mut loose) = world.get_resource_mut::<LooseSolids>() {
        loose.changed.clear();
        solids.extend(loose.all.iter().map(|(key, s)| (*key, *s)));
    }
    let links = collect_links(world);
    let build = |config: NavConfig| {
        NavMesh::build_with_levels(
            config,
            ground.clone(),
            obstacles.iter().copied(),
            solids.iter().copied(),
            links.iter().copied(),
        )
    };
    let mesh = build(config)?;
    let sizes = sizes
        .iter()
        .map(|s| {
            let mesh = build(NavConfig {
                agent_radius: s.radius,
                agent_height: s.height,
                max_step: s.max_step,
                max_slope_degrees: s.max_slope_degrees,
                ..config
            })?;
            Ok((s.clone(), mesh))
        })
        .collect::<Result<Vec<_>, NavError>>()?;
    let stats = mesh.stats();
    // Les chemins des agents existants sont à refaire.
    let mut query = world.query::<&mut NavPath>();
    for mut path in query.iter_mut(world) {
        *path = NavPath::default();
    }
    let mut nav = NavWorld::new(mesh, settings);
    nav.sizes = sizes;
    world.insert_resource(nav);
    Ok(stats)
}

/// Enregistre les composants de navigation (`NavAgent`, `NavWander`, `NavObstacle`,
/// `NavSurface`, `NavLink`, `NavDoor`, `NavElevator`, `NavQueue`, `NavQueueTicket`,
/// `NavGroup`, `NavCover`, `NavCrowd`, `NavPress`, `NavExit`, `NavAlarm` ; ignore ceux déjà enregistrés).
///
/// # Errors
/// Erreur du registre.
pub fn register_nav_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("NavAgent") {
        registry.register::<NavAgent>("NavAgent")?;
        registry.link_entities("NavAgent", |v, map| {
            se_ecs::link_id_or_zero(v.pointer_mut("/crossing/link"), map);
        });
    }
    if !registry.contains("NavWander") {
        registry.register::<NavWander>("NavWander")?;
    }
    if !registry.contains("NavObstacle") {
        registry.register::<NavObstacle>("NavObstacle")?;
    }
    if !registry.contains("NavSurface") {
        registry.register::<NavSurface>("NavSurface")?;
    }
    if !registry.contains("NavLink") {
        registry.register::<NavLink>("NavLink")?;
    }
    if !registry.contains("NavDoor") {
        registry.register::<NavDoor>("NavDoor")?;
    }
    if !registry.contains("NavElevator") {
        registry.register::<NavElevator>("NavElevator")?;
    }
    if !registry.contains("NavCrowd") {
        registry.register::<NavCrowd>("NavCrowd")?;
    }
    if !registry.contains("NavQueue") {
        registry.register::<NavQueue>("NavQueue")?;
    }
    if !registry.contains("NavQueueTicket") {
        registry.register::<NavQueueTicket>("NavQueueTicket")?;
        registry.link_entities("NavQueueTicket", |v, map| {
            se_ecs::link_id_or_zero(v.get_mut("queue"), map);
        });
    }
    if !registry.contains("NavGroup") {
        registry.register::<NavGroup>("NavGroup")?;
        registry.link_entities("NavGroup", |v, map| {
            se_ecs::link_id_or_zero(v.get_mut("leader"), map);
        });
    }
    if !registry.contains("NavPress") {
        registry.register::<NavPress>("NavPress")?;
        registry.link_entities("NavPress", |v, map| {
            for one in ["exit", "helping"] {
                se_ecs::link_id_or_zero(v.get_mut(one), map);
            }
            for list in ["knows", "blocked"] {
                for id in se_ecs::each(v.get_mut(list)) {
                    se_ecs::link_id_or_zero(Some(id), map);
                }
            }
        });
    }
    if !registry.contains("NavExit") {
        registry.register::<NavExit>("NavExit")?;
    }
    if !registry.contains("NavAlarm") {
        registry.register::<NavAlarm>("NavAlarm")?;
    }
    if !registry.contains("NavCover") {
        registry.register::<NavCover>("NavCover")?;
        registry.link_entities("NavCover", |v, map| {
            for t in se_ecs::each(v.get_mut("threats")) {
                se_ecs::link_id_or_zero(Some(t), map);
            }
        });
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
        // Partie rejouable (phase 111) : flow fields et suivi des obstacles se refont depuis l'ECS.
        engine
            .world
            .get_resource_or_insert_with(se_core::SessionHooks::default)
            .reset("nav", |world, _| {
                world.remove_resource::<ObstacleSync>();
                world.remove_resource::<PressWorld>();
                world.remove_resource::<PressMap>();
                if let Some(mut nav) = world.get_resource_mut::<NavWorld>() {
                    nav.flows = FlowCache::new(nav.settings.flow_cache);
                    nav.dirty_tiles.clear();
                }
            });
        engine.add_fixed_systems(
            (
                nav_read_style,
                nav_sync_obstacles,
                nav_step_queues,
                nav_step_groups,
                nav_step_cover,
                nav_step_press.run_if(any_with_component::<NavPress>),
                nav_step_agents,
            )
                .chain(),
        );
    }
    Ok(())
}

/// Système : répercute les obstacles, les solides et les passages ajoutés, déplacés ou
/// supprimés sur le navmesh (reconstruction locale par tuile).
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
        let solids = world.query_filtered();
        let solids_changed = world.query_filtered();
        let links = world.query_filtered();
        world.insert_resource(ObstacleSync {
            world: world_id,
            last: None,
            count,
            changed,
            last_solids: 0,
            solids,
            solids_changed,
            links,
        });
    }
    world.resource_scope::<ObstacleSync, _>(|world, mut sync| {
        let sync = &mut *sync;
        let count = sync.count.iter(world).count();
        // Ni un corps dynamique qui bouge ni une porte qui s'ouvre ne font relire le décor.
        let solid = |(body, door): (Option<&RigidBody3d>, Option<&NavDoor>)| match door {
            Some(door) => door.locked,
            None => body.is_none_or(|b| b.kind == BodyKind::Fixed),
        };
        let solids = sync.solids.iter(world).filter(|p| solid(*p)).count();
        let solids_unchanged = sync.last.is_some_and(|(tick, _)| {
            sync.last_solids == solids
                && world.last_change_tick_scope(tick, |world| {
                    !sync.solids_changed.iter(world).any(solid)
                })
        });
        if !solids_unchanged {
            sync_solids(world);
        }
        sync_loose(world);
        crate::worn::sync_wear(world);
        sync.last_solids = solids;
        if sync.links.iter(world).next().is_some()
            || !world.resource::<NavWorld>().mesh.links().is_empty()
        {
            sync_links(world);
        }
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

/// Entités qui portent un passage (échelle, saut, ascenseur).
type AnyLink = Or<(With<NavLink>, With<NavElevator>)>;

/// État de [`nav_sync_obstacles`] : tick ECS et nombre d'obstacles au dernier passage, et
/// requêtes gardées (phase 101 : aucune allocation par tick une fois chaud).
#[derive(Resource)]
struct ObstacleSync {
    world: se_ecs::world::WorldId,
    last: Option<(se_ecs::change_detection::Tick, usize)>,
    count: QueryState<(), (With<EntityId>, With<NavObstacle>)>,
    changed: QueryState<(), ObstacleChanged>,
    last_solids: usize,
    solids: QueryState<SolidParts, SolidFilter>,
    solids_changed: QueryState<SolidParts, (SolidFilter, SolidChanged)>,
    links: QueryState<(), AnyLink>,
}

type SolidParts = (Option<&'static RigidBody3d>, Option<&'static NavDoor>);
/// Entités lues par [`collect_solids`].
type SolidFilter = (
    With<EntityId>,
    Without<NavObstacle>,
    Without<NavElevator>,
    Without<NavAgent>,
    Or<(With<NavSurface>, With<Collider3d>, With<NavDoor>)>,
);
type SolidChanged = Or<(
    Changed<NavSurface>,
    Changed<Collider3d>,
    Changed<Transform3d>,
    Changed<RigidBody3d>,
    Changed<NavDoor>,
    Changed<EntityId>,
)>;

fn sync_solids(world: &mut World) {
    let current = collect_solids(world);
    let Some(mut nav) = world.get_resource_mut::<NavWorld>() else {
        return;
    };
    let nav = &mut *nav;
    let known = nav.mesh.solids();
    let mut changes: Vec<(u64, Option<NavSolid>)> = current
        .iter()
        .filter(|(key, s)| known.get(key) != Some(s))
        .map(|(key, s)| (*key, Some(*s)))
        .collect();
    let keys: BTreeSet<u64> = current.iter().map(|(k, _)| *k).collect();
    changes.extend(
        known
            .keys()
            .filter(|k| **k & EXTERNAL_OBSTACLE_BIT == 0 && !keys.contains(k))
            .map(|k| (*k, None)),
    );
    if changes.is_empty() {
        return;
    }
    let mut dirty = BTreeSet::new();
    for mesh in nav.meshes_mut() {
        dirty.extend(mesh.update_solids(changes.iter().copied()));
    }
    nav.dirty_tiles.extend(dirty);
}

fn sync_loose(world: &mut World) {
    let changes: Vec<(u64, Option<NavSolid>)> = match world.get_resource_mut::<LooseSolids>() {
        Some(mut loose) if !loose.changed.is_empty() => std::mem::take(&mut loose.changed)
            .into_iter()
            .map(|key| (key, loose.all.get(&key).copied()))
            .collect(),
        _ => return,
    };
    let Some(mut nav) = world.get_resource_mut::<NavWorld>() else {
        return;
    };
    let nav = &mut *nav;
    let mut dirty = BTreeSet::new();
    for mesh in nav.meshes_mut() {
        dirty.extend(mesh.update_solids(changes.iter().copied()));
    }
    nav.dirty_tiles.extend(dirty);
}

fn sync_links(world: &mut World) {
    let links = collect_links(world);
    let Some(mut nav) = world.get_resource_mut::<NavWorld>() else {
        return;
    };
    if nav.mesh.links() == links {
        return;
    }
    let nav = &mut *nav;
    let mut dirty = BTreeSet::new();
    for mesh in nav.meshes_mut() {
        dirty.extend(mesh.set_links(&links));
    }
    nav.dirty_tiles.extend(dirty);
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
    let nav = &mut *nav;
    let mut dirty = BTreeSet::new();
    for mesh in nav.meshes_mut() {
        dirty.extend(mesh.update_obstacles(changes.iter().copied()));
    }
    nav.dirty_tiles.extend(dirty);
}

#[derive(Clone, Copy)]
struct Snap {
    entity: Entity,
    id: u64,
    pos: Vec2,
    y: f32,
    /// Traverse un passage : ne pousse personne et n'est poussé par personne.
    crossing: bool,
    /// Ticks à simuler ce tick (LOD de simulation, phase 99) : 0 = attendre.
    ticks: u32,
    /// Vitesse au tick précédent (m/s).
    velocity: Vec2,
    /// Rayon du corps (m).
    radius: f32,
    /// Coincé : direction dans laquelle il voudrait passer.
    blocked: Option<Vec2>,
    /// Tourne en rond : il va droit vers les gens à l'arrêt au lieu de les contourner.
    insists: bool,
    /// File gardée (rien : il est temps d'en choisir une).
    lane: Option<f32>,
}

impl Snap {
    /// Corps immobile, sans taille.
    fn new(entity: Entity, id: u64) -> Self {
        Self {
            entity,
            id,
            pos: Vec2::ZERO,
            y: 0.0,
            crossing: false,
            ticks: 0,
            velocity: Vec2::ZERO,
            radius: 0.0,
            blocked: None,
            insists: false,
            lane: None,
        }
    }
}

/// Corps que la foule contourne sans le diriger : joueur, animal, robot… Écrits par
/// l'application avant [`nav_step_agents`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrowdBody {
    /// Identifiant (départage deux corps au même endroit).
    pub id: u64,
    /// Position au sol (m).
    pub position: Vec3,
    /// Vitesse dans le plan XZ (m/s).
    pub velocity: Vec2,
    /// Rayon (m).
    pub radius: f32,
}

/// Corps à contourner ce tick (ressource).
#[derive(Resource, Debug, Clone, Default)]
pub struct CrowdBodies(pub Vec<CrowdBody>);

/// Ce qu'un agent regarde chez ses voisins, recopié dans l'ordre des cases : un tour des
/// alentours lit la mémoire à la suite au lieu de sauter d'un agent à l'autre.
#[derive(Clone, Copy)]
struct Near {
    id: u64,
    pos: Vec2,
    velocity: Vec2,
    y: f32,
    radius: f32,
    ticks: u32,
    crossing: bool,
}

impl Near {
    fn new(snap: &Snap) -> Self {
        Self {
            id: snap.id,
            pos: snap.pos,
            velocity: snap.velocity,
            y: snap.y,
            radius: snap.radius,
            ticks: snap.ticks,
            crossing: snap.crossing,
        }
    }
}

/// Foule rangée par cases (déterministe), pour trouver les voisins de chacun.
#[derive(Default)]
struct Neighbors {
    cell: f32,
    /// Case et rang de chacun, triés.
    keys: Vec<(u64, u32)>,
    /// Tampon du tri.
    spare: Vec<(u64, u32)>,
    /// Même ordre que `keys`. Vide quand peu d'agents bougent ce tick : recopier toute la foule
    /// coûterait plus que de lire quelques voisins un par un.
    near: Vec<Near>,
    /// Première colonne occupée, et début de chaque colonne dans `keys` (vide quand la foule
    /// est trop étalée).
    first_column: u32,
    columns: Vec<u32>,
}

impl Neighbors {
    fn key(cell: f32, p: Vec2) -> (i32, i32) {
        ((p.x / cell).floor() as i32, (p.y / cell).floor() as i32)
    }

    fn pack((x, z): (i32, i32)) -> u64 {
        // Bit de signe inversé : les clés d'une colonne se suivent, zéro compris.
        let up = |v: i32| u64::from(v as u32 ^ 0x8000_0000);
        (up(x) << 32) | up(z)
    }

    /// Reconstruit la grille dans les mêmes tampons (aucune allocation une fois chaud).
    fn rebuild(&mut self, cell: f32, snaps: &[Snap]) {
        self.cell = cell;
        self.keys.clear();
        self.keys.extend(
            snaps
                .iter()
                .enumerate()
                .map(|(i, s)| (Self::pack(Self::key(cell, s.pos)), i as u32)),
        );
        sort_by_cell(&mut self.keys, &mut self.spare);
        self.near.clear();
        let looking = snaps.iter().filter(|s| s.ticks == 1).count();
        if looking * 3 >= snaps.len() {
            let sorted = self.keys.iter();
            self.near
                .extend(sorted.map(|&(_, i)| Near::new(&snaps[i as usize])));
        }
        self.index_columns();
    }

    fn index_columns(&mut self) {
        self.columns.clear();
        let column = |key: u64| (key >> 32) as u32;
        let (Some(first), Some(last)) = (self.keys.first(), self.keys.last()) else {
            return;
        };
        self.first_column = column(first.0);
        let wide = (column(last.0) - self.first_column) as usize + 1;
        if wide > self.keys.len() * 2 + 1024 {
            return;
        }
        // `columns[c]..columns[c + 1]` : la colonne `c`.
        for (at, &(key, _)) in self.keys.iter().enumerate() {
            let c = (column(key) - self.first_column) as usize;
            while self.columns.len() <= c {
                self.columns.push(at as u32);
            }
        }
        self.columns.push(self.keys.len() as u32);
    }

    /// Où chercher la colonne qui contient la case `key`.
    fn column(&self, key: u64) -> std::ops::Range<usize> {
        if self.columns.is_empty() {
            return 0..self.keys.len();
        }
        let c = ((key >> 32) as u32)
            .checked_sub(self.first_column)
            .map(|c| c as usize)
            .filter(|c| c + 1 < self.columns.len());
        c.map_or(0..0, |c| {
            self.columns[c] as usize..self.columns[c + 1] as usize
        })
    }

    /// Voisins de `snaps[index]`, lui compris, dans l'ordre des cases.
    fn for_each(&self, snaps: &[Snap], index: usize, mut f: impl FnMut(usize, &Near)) {
        let (cx, cz) = Self::key(self.cell, snaps[index].pos);
        // Trois colonnes de trois cases voisines dans la liste triée.
        for x in cx.saturating_sub(1)..=cx.saturating_add(1) {
            let first = Self::pack((x, cz.saturating_sub(1)));
            let last = Self::pack((x, cz.saturating_add(1)));
            let column = self.column(first);
            let start =
                column.start + self.keys[column.clone()].partition_point(|(key, _)| *key < first);
            let there = self.keys[start..column.end]
                .iter()
                .take_while(|(key, _)| *key <= last);
            if self.near.is_empty() {
                for &(_, i) in there {
                    f(i as usize, &Near::new(&snaps[i as usize]));
                }
            } else {
                for ((_, i), near) in there.zip(&self.near[start..]) {
                    f(*i as usize, near);
                }
            }
        }
    }
}

/// Nombre de bits triés à la fois.
const DIGIT: u32 = 11;

/// Range par case puis par rang, comme `sort_unstable`. Une foule tient dans un rectangle de
/// cases : deux ou trois passes de comptage suffisent, sans comparaison.
fn sort_by_cell(keys: &mut Vec<(u64, u32)>, spare: &mut Vec<(u64, u32)>) {
    let (mut low, mut high) = ([u32::MAX; 2], [0u32; 2]);
    for &(key, _) in keys.iter() {
        for (axis, v) in [(key >> 32) as u32, key as u32].into_iter().enumerate() {
            low[axis] = low[axis].min(v);
            high[axis] = high[axis].max(v);
        }
    }
    let size = |axis: usize| u64::from(high[axis].saturating_sub(low[axis])) + 1;
    let (wide, deep) = (size(0), size(1));
    let bits = match wide.checked_mul(deep) {
        Some(cells) if keys.len() > 256 => u64::BITS - (cells - 1).leading_zeros(),
        _ => u64::BITS,
    };
    if bits > DIGIT * 3 {
        keys.sort_unstable();
        return;
    }
    // Rang de la case dans le rectangle : même ordre que les clés.
    let rank = |key: u64| {
        ((key >> 32) - u64::from(low[0])) * deep + (key & 0xFFFF_FFFF) - u64::from(low[1])
    };
    let mut shift = 0;
    while shift < bits {
        let digit = |key: u64| (rank(key) >> shift) as usize & ((1 << DIGIT) - 1);
        let mut starts = [0u32; 1 << DIGIT];
        for &(key, _) in keys.iter() {
            starts[digit(key)] += 1;
        }
        let mut sum = 0;
        for start in &mut starts {
            sum += std::mem::replace(start, sum);
        }
        spare.clear();
        spare.resize(keys.len(), (0, 0));
        for &item in keys.iter() {
            let start = &mut starts[digit(item.0)];
            spare[*start as usize] = item;
            *start += 1;
        }
        std::mem::swap(keys, spare);
        shift += DIGIT;
    }
}

fn pick_destination(mesh: &NavMesh, wander: &mut NavWander, pos: Vec2, y: f32) -> Option<Vec3> {
    if mesh.has_levels() {
        return pick_level_destination(mesh, wander, Vec3::new(pos.x, y, pos.y));
    }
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

/// Destination d'un promeneur sur une carte à étages : l'étage de la cible compte.
fn pick_level_destination(mesh: &NavMesh, wander: &mut NavWander, pos: Vec3) -> Option<Vec3> {
    if wander.targets.is_empty() {
        for _ in 0..20 {
            let a = wander.rng.range(0.0, std::f32::consts::TAU);
            let d = wander.radius * wander.rng.next_f32().sqrt();
            let p = Vec2::new(pos.x + a.cos() * d, pos.z + a.sin() * d);
            let floors = mesh.floors(p);
            if floors.is_empty() {
                continue;
            }
            let to = Vec3::new(p.x, floors[wander.rng.below(floors.len())], p.y);
            if to.distance(pos) > wander.radius * 0.3 {
                return Some(to);
            }
        }
        return None;
    }
    let mut order: Vec<(f32, usize)> = wander
        .targets
        .iter()
        .enumerate()
        .map(|(i, t)| (t.distance(pos), i))
        .filter(|(d, _)| *d >= 3.0)
        .collect();
    if order.is_empty() {
        return None;
    }
    if wander.nearest > 0 {
        order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        order.truncate(wander.nearest as usize);
    }
    Some(wander.targets[order[wander.rng.below(order.len())].1])
}

/// Déplacement prévu d'un agent.
#[derive(Clone, Copy)]
struct Step {
    dir: Vec2,
    speed: f32,
    separation: f32,
    /// Pas de temps de l'agent (`dt × ticks` avec le LOD de simulation).
    dt: f32,
    /// Position déjà calculée (rattrapage d'un agent lointain, passage traversé) ; hauteur
    /// connue sur une carte à étages.
    caught_up: Option<(Vec2, Option<f32>)>,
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

/// Rattrapage d'un agent lointain sur une carte à étages : suit son chemin par petits pas à
/// l'étage où il est, et s'arrête à l'entrée d'un passage ou devant un vide.
fn follow_levels(
    mesh: &NavMesh,
    path: &mut NavPath,
    from: Vec2,
    y: f32,
    distance: f32,
    arrive_radius: f32,
) -> (Vec2, f32) {
    let (mut p, mut y) = (from, y);
    let mut left = distance;
    let stride = mesh.config().cell_size * 0.5;
    while left > 1e-4 {
        let Some(target) = path.points.get(path.next).copied() else {
            break;
        };
        let last = path.next + 1 == path.points.len();
        let gate = path.links.first().is_some_and(|l| l.at == path.next);
        let reach = p.distance(target)
            - if last {
                (arrive_radius * 0.95).max(0.0)
            } else {
                0.0
            };
        if reach <= 1e-3 {
            if last || gate || path.other_floor(p, y) {
                break;
            }
            path.next += 1;
            continue;
        }
        let step = reach.min(left).min(stride);
        let to = p + (target - p).normalize_or_zero() * step;
        let Some(h) = mesh.walk(y, to) else { break };
        left -= step + (h - y).abs() * CLIMB_COST;
        (p, y) = (to, h);
    }
    (p, y)
}

/// Ce que le tick prévoit pour un agent après la phase de décision.
#[derive(Clone, Copy)]
enum Plan {
    /// Rien à faire ce tick (pas de destination, en attente, injoignable).
    Skip,
    /// Avance ce tick ; `goal` = but final recalé sur le navmesh.
    Move { goal: Vec2, step: Step },
    /// Avance sans pouvoir arriver ni être bloqué : attente devant une porte ou un ascenseur,
    /// passage traversé.
    Hold { step: Step },
}

/// Résultat du déplacement d'un agent.
#[derive(Clone, Copy, Default)]
struct Moved {
    new: Vec2,
    /// Hauteur, sur une carte à étages ou dans un passage.
    y: Option<f32>,
    moved: f32,
    /// Personne à portée : rien à écarter ce tick.
    alone: bool,
    /// File choisie (m, à droite du chemin).
    lane: f32,
    /// Seul au milieu d'une foule qui va en sens inverse.
    swept: bool,
    /// Attend son tour dans une foule ([`Jam`]).
    waits: bool,
    /// Ce que l'arrondi de `new` a retiré au pas, loin du centre du monde ([`left_over`]).
    rest: Vec2,
}

/// Part du pas `step` que l'arrondi de `new` a perdue, axe par axe. À 100 km du centre, `new` va
/// de 8 mm en 8 mm : sans ce reste, un PNJ lent n'avancerait jamais. Nul près du centre, et sur
/// un axe où un mur a changé le pas.
fn left_over(pos: Vec2, step: Vec2, new: Vec2) -> Vec2 {
    let whole = pos + step;
    let axis = |pos: f32, step: f32, whole: f32, new: f32| {
        if new == whole && new.abs() >= se_ecs::FINE_FROM {
            step - (new - pos)
        } else {
            0.0
        }
    };
    Vec2::new(
        axis(pos.x, step.x, whole.x, new.x),
        axis(pos.y, step.y, whole.y, new.y),
    )
}

/// Distance à laquelle un PNJ en voit un autre venir (m).
const VIEW_M: f32 = 3.5;
/// Passes d'écartement par tick.
const SEPARATE_PASSES: usize = 4;

/// Ticks sans avancer avant que ceux qui gênent s'écartent.
const POLITE_TICKS: u32 = 10;

/// Distance (m) libre entre deux corps en deçà de laquelle celui qui est debout dans le passage
/// s'écarte.
const REACH: f32 = 1.2;

/// Ticks entre deux choix de file.
const LANE_TICKS: u64 = 4;

/// Ticks sans se rapprocher du but avant d'insister (3 s).
const INSIST_TICKS: u32 = 60;

/// Contourne par le côté, qui alterne tous les `period` ticks.
fn sidestep(dir: Vec2, stuck: u32, period: u32, id: u64) -> Vec2 {
    let side = if (stuck / period.max(1) + id as u32).is_multiple_of(2) {
        1.0
    } else {
        -1.0
    };
    (dir + dir.perp() * side).normalize_or_zero()
}

/// Ce qui arrête quelqu'un au milieu d'une foule.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Jam {
    /// Rien de tel : un mur, une porte, des gens à l'arrêt.
    None,
    /// Celui de devant va du même côté, et avance ou est coincé lui aussi : il attend son tour.
    Queue,
    /// Seul face à plusieurs personnes coincées qui viennent en sens inverse : il les laisse
    /// passer.
    Against,
}

/// Ce qui arrête `i`, qui voudrait aller vers `dir`.
fn held_by(grid: &Neighbors, snaps: &[Snap], i: usize, dir: Vec2) -> Jam {
    let me = &snaps[i];
    let (mut same, mut against) = (0, 0);
    grid.for_each(snaps, i, |j, _| {
        let other = &snaps[j];
        let offset = other.pos - me.pos;
        let near = me.radius + other.radius + REACH;
        let ahead = offset.dot(dir) > 0.5 * offset.length();
        if j == i || (other.y - me.y).abs() > 1.5 || offset.length_squared() > near * near || !ahead
        {
            return;
        }
        let to = other.blocked.map_or(0.0, |w| w.dot(dir));
        same += u32::from(to > 0.5 || other.velocity.dot(dir) > 0.2);
        against += u32::from(to < -0.5);
    });
    match (same, against) {
        (0, 2..) => Jam::Against,
        (0, _) => Jam::None,
        _ => Jam::Queue,
    }
}

/// Pas de côté d'un agent à l'arrêt qui barre la route à quelqu'un de coincé.
fn step_aside(grid: &Neighbors, snaps: &[Snap], i: usize) -> Option<Vec2> {
    let me = &snaps[i];
    let mut found: Option<(f32, u64, Vec2)> = None;
    grid.for_each(snaps, i, |j, _| {
        let other = &snaps[j];
        let Some(way) = other.blocked.filter(|_| j != i) else {
            return;
        };
        let offset = me.pos - other.pos;
        let dist = offset.length();
        let near = me.radius + other.radius;
        // Collé à lui, ou plus loin mais dans le passage qu'il lui faut.
        let in_way = dist < near + REACH && offset.dot(way.perp()).abs() < near + 0.1;
        if (dist > near + 0.3 && !in_way) || offset.dot(way) < 0.0 || (other.y - me.y).abs() > 1.5 {
            return;
        }
        let lateral = offset.dot(way.perp());
        let side = if lateral.abs() > 0.05 {
            lateral.signum()
        } else if me.id.is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
        if found.is_none_or(|(d, id, _)| (dist, other.id) < (d, id)) {
            found = Some((dist, other.id, way.perp() * side));
        }
    });
    found.map(|(.., dir)| dir)
}

/// Vitesse d'un agent qui anticipe (phase 139) : suit son chemin, tient son côté face à ceux
/// qui arrivent et évite les collisions à venir.
fn foresee(
    settings: &CrowdSettings,
    mesh: &NavMesh,
    (view, currents): (&Neighbors, &Currents),
    snaps: &[Snap],
    yields: &[bool],
    (index, m): (usize, &Step),
) -> (Vec2, f32, bool) {
    let levels = mesh.has_levels();
    let me = &snaps[index];
    let speed = m.speed.max(0.0);
    let mut near = Nearest::default();
    let mut against = 0;
    let mut allies = 0;
    view.for_each(snaps, index, |j, other| {
        if j == index || other.crossing || (levels && (other.y - me.y).abs() > 1.5) {
            return;
        }
        // Ceux qui sont arrêtés s'écarteront : inutile de les contourner encore.
        if me.insists && !yields[j] && other.ticks > 0 && other.velocity == Vec2::ZERO {
            return;
        }
        let offset = other.pos - me.pos;
        let dist = offset.length();
        if dist > view.cell {
            return;
        }
        let along = other.velocity.dot(m.dir);
        against += u32::from(along < -0.3);
        allies += u32::from(along > 0.3);
        near.push(
            other.id,
            Neighbor {
                offset,
                velocity: other.velocity,
                radius: me.radius + other.radius + 0.02,
                share: if yields[j] { 0.5 } else { 1.0 },
            },
        );
    });
    let open = |p: Vec2| {
        if levels {
            mesh.walk(me.y, p).is_some()
        } else {
            mesh.is_walkable(p)
        }
    };
    // Contre un coin de mur, ou quand il insiste : il suit son chemin sans changer de file.
    let lane = if me.insists || !open(me.pos + m.dir * 0.2) {
        0.0
    } else if let Some(lane) = me.lane {
        lane
    } else {
        currents.lane(me.pos, me.y, m.dir, me.velocity, settings.keep_side, open)
    };
    let wanted = (m.dir * 2.0 + m.dir.perp() * lane).normalize_or_zero();
    let velocity = avoid(
        me.velocity,
        wanted * speed,
        speed * 1.15,
        &near,
        settings.horizon.max(0.1),
        m.dt,
    );
    let swept = against >= 3 && allies == 0;
    (velocity, lane, swept)
}

/// Avance de `step` depuis la position de l'agent, en glissant le long des murs.
fn walk_to(mesh: &NavMesh, snap: &Snap, step: Vec2, reach: f32) -> Moved {
    let pos = snap.pos;
    let candidates = [
        pos + step,
        Vec2::new(pos.x + step.x, pos.y),
        Vec2::new(pos.x, pos.y + step.y),
    ];
    let done = |new: Vec2, y| Moved {
        waits: false,
        new,
        y,
        moved: new.distance(pos),
        alone: false,
        lane: 0.0,
        swept: false,
        rest: left_over(pos, step, new),
    };
    if mesh.has_levels() {
        if mesh.walk(snap.y, pos).is_some() {
            return candidates
                .into_iter()
                .find_map(|c| mesh.walk(snap.y, c).map(|y| done(c, Some(y))))
                .unwrap_or_else(|| done(pos, Some(snap.y)));
        }
        let from = Vec3::new(pos.x, snap.y, pos.y);
        return mesh
            .locate(from, 8.0)
            .map_or(done(pos, Some(snap.y)), |out| {
                let p = from + (out.world() - from).clamp_length_max(reach * 2.0);
                done(Vec2::new(p.x, p.z), Some(p.y))
            });
    }
    if mesh.is_walkable(pos) {
        let new = candidates.into_iter().find(|c| mesh.is_walkable(*c));
        done(new.unwrap_or(pos), None)
    } else {
        let out = mesh.nearest_walkable(pos, 8.0);
        done(
            out.map_or(pos, |out| pos + (out - pos).clamp_length_max(reach * 2.0)),
            None,
        )
    }
}

/// Pose l'agent en `new`, avec le reste de son pas ajouté à celui des ticks précédents. Le reste
/// ne fait jamais entrer dans un mur.
fn put(transform: &mut Transform3d, mesh: &NavMesh, new: Vec2, y: f32, rest: Vec2) {
    let kept = transform.position() - transform.translation.as_dvec3();
    transform.translation = Vec3::new(new.x, y, new.y);
    let left = Vec2::new(kept.x as f32, kept.z as f32) + rest;
    if left == Vec2::ZERO {
        return;
    }
    let exact = transform.translation.as_dvec3() + Vec3::new(left.x, 0.0, left.y).as_dvec3();
    let rounded = Vec2::new(exact.x as f32, exact.z as f32);
    let free = rounded == new
        || if mesh.has_levels() {
            mesh.walk(y, rounded).is_some()
        } else {
            mesh.is_walkable(rounded)
        };
    if free {
        transform.set_position(exact);
    }
}

/// Une passe d'écartement pour l'agent `index`, d'après les positions `spots`.
fn push_apart(
    mesh: &NavMesh,
    grid: &Neighbors,
    snaps: &[Snap],
    spots: &[Vec2],
    yields: &[bool],
    index: usize,
    now: Moved,
) -> Moved {
    let levels = mesh.has_levels();
    let me = &snaps[index];
    let mut push = Vec2::ZERO;
    let mut alone = true;
    grid.for_each(snaps, index, |j, other| {
        if j == index || other.crossing || (levels && (other.y - me.y).abs() > 1.5) {
            return;
        }
        // Marge : ce que deux corps peuvent encore se rapprocher pendant les passes suivantes.
        alone &= now.new.distance_squared(spots[j]) > (me.radius + other.radius + 0.4).powi(2);
        push += separate(
            now.new,
            spots[j],
            me.radius + other.radius,
            if yields[j] { 0.5 } else { 1.0 },
            me.id < other.id,
        );
    });
    if push == Vec2::ZERO {
        return Moved { alone, ..now };
    }
    // Des gens déposés au même endroit (un ascenseur) s'écartent en quelques ticks, sans bond.
    let limit = me.radius.max(now.moved);
    let push = push.clamp_length_max(me.radius);
    let push = me.pos + (now.new + push - me.pos).clamp_length_max(limit) - now.new;
    let candidates = [
        now.new + push,
        Vec2::new(now.new.x + push.x, now.new.y),
        Vec2::new(now.new.x, now.new.y + push.y),
    ];
    let found = if levels {
        let y = now.y.unwrap_or(me.y);
        candidates
            .into_iter()
            .find_map(|c| mesh.walk(y, c).map(|y| (c, Some(y))))
    } else {
        candidates
            .into_iter()
            .find(|c| mesh.is_walkable(*c))
            .map(|c| (c, None))
    };
    found.map_or(now, |(new, y)| Moved {
        new,
        y,
        moved: new.distance(me.pos),
        alone: false,
        lane: now.lane,
        swept: now.swept,
        waits: now.waits,
        rest: now.rest,
    })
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
    let levels = mesh.has_levels();
    let mut push = Vec2::ZERO;
    grid.for_each(snaps, i, |j, other| {
        if j == i || other.crossing || (levels && (other.y - snap.y).abs() > 1.5) {
            return;
        }
        let d = pos - other.pos;
        let dist = d.length();
        if dist < contact {
            let away = if dist > 1e-4 {
                d / dist
            } else if snap.id < other.id {
                Vec2::X
            } else {
                -Vec2::X
            };
            // À l'intérieur, l'un des deux passe d'abord : face à face devant une porte étroite,
            // une poussée symétrique les bloquerait.
            let yields = if levels && snap.id < other.id {
                0.25
            } else {
                1.0
            };
            push += away * (contact - dist) / contact * yields;
        }
    });
    let speed = speed.max(0.0);
    let mut vel = dir * speed + push * speed * separation;
    if vel.length() > speed * 1.3 {
        vel = vel.normalize_or_zero() * speed * 1.3;
    }
    let step = vel * dt;
    let candidates = [
        pos + step,
        Vec2::new(pos.x + step.x, pos.y),
        Vec2::new(pos.x, pos.y + step.y),
    ];
    if levels {
        // Contre un mur, on glisse à pleine allure le long de lui : deux PNJ de part et
        // d'autre d'une porte étroite ne se bloquent pas en se repoussant.
        let reach = step.length();
        let along = vel.normalize_or_zero();
        let slide = |v: f32| v.signum() * reach * (v.abs() * 4.0).min(1.0);
        let candidates = [
            pos + step,
            Vec2::new(pos.x + slide(along.x), pos.y),
            Vec2::new(pos.x, pos.y + slide(along.y)),
        ];
        let (new, y) = if mesh.walk(snap.y, pos).is_some() {
            candidates
                .into_iter()
                .find_map(|c| mesh.walk(snap.y, c).map(|y| (c, y)))
                .unwrap_or((pos, snap.y))
        } else {
            // Un solide est apparu sur l'agent, ou il est tombé hors du navmesh.
            mesh.locate(Vec3::new(pos.x, snap.y, pos.y), 8.0)
                .map_or((pos, snap.y), |out| {
                    let from = Vec3::new(pos.x, snap.y, pos.y);
                    let p = from + (out.world() - from).clamp_length_max(speed * dt * 2.0);
                    (Vec2::new(p.x, p.z), p.y)
                })
        };
        return Moved {
            waits: false,
            new,
            y: Some(y),
            moved: new.distance(pos),
            alone: false,
            lane: 0.0,
            swept: false,
            rest: left_over(pos, step, new),
        };
    }
    let new = if mesh.is_walkable(pos) {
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
        waits: false,
        new,
        y: None,
        moved: new.distance(pos),
        alone: false,
        lane: 0.0,
        swept: false,
        rest: left_over(pos, step, new),
    }
}

/// Cabine vue par les agents pendant un tick.
struct Lift {
    key: u64,
    elevator: NavElevator,
    transform: Transform3d,
    /// Places prises.
    used: u64,
    /// Un passager sort : personne n'entre.
    leaving: bool,
    /// PNJ qui comptent sur cet ascenseur.
    load: u32,
}

impl Lift {
    fn open_at(&self, stop: u16) -> bool {
        self.elevator.phase == ElevatorPhase::Open && self.elevator.stop == u32::from(stop)
    }

    fn free_slot(&self) -> Option<u32> {
        (0..self.elevator.capacity.clamp(1, MAX_CABIN)).find(|s| self.used & (1 << s) == 0)
    }

    /// Attente ajoutée par la foule qui compte déjà sur cet ascenseur (m de marche).
    fn crowding(&self) -> f32 {
        let trips = self.load / self.elevator.capacity.clamp(1, MAX_CABIN);
        trips as f32 * self.elevator.cycle_seconds() * WALK_SPEED
    }
}

/// Porte vue par les agents pendant un tick (triées par x).
struct DoorView {
    entity: Entity,
    center: Vec3,
    /// `(sin, cos)` du lacet fermé.
    yaw: (f32, f32),
    half: Vec3,
    open: f32,
    wanted: bool,
    /// Battante : ouverte à la main, quand le PNJ est contre elle.
    by_hand: bool,
    /// Côté du premier PNJ qui la demande.
    side: f32,
}

/// Distance à laquelle un PNJ demande l'ouverture d'une porte (m).
const DOOR_SENSE: f32 = 1.6;
/// Distance à laquelle il prépare ses mains : l'une vers la poignée, l'autre écarte ce qu'elle
/// tient (m).
const DOOR_REACH: f32 = 1.35;
/// Marge devant une porte coulissante, puis devant une porte battante, à bout de bras (m).
const DOOR_GAP: f32 = 0.35;
const HANDLE_GAP: f32 = 0.08;
/// Où pousse une main opposée à la poignée, en part de la distance entre le milieu de la porte et la poignée.
const PUSH_INSET: f32 = 0.25;
/// Main qui tient un objet pendant que l'autre ouvre, dans le repère du personnage (m).
/// À portée d'un bras tendu quand le bassin monte sur la jambe d'appui.
const ASIDE: Vec3 = Vec3::new(0.3, 0.8, 0.16);

impl DoorView {
    /// Position de `p` dans le repère de la porte : le long du battant, puis en travers.
    fn local(&self, p: Vec2) -> Vec2 {
        let d = p - Vec2::new(self.center.x, self.center.z);
        let (s, c) = self.yaw;
        Vec2::new(d.x * c - d.y * s, d.x * s + d.y * c)
    }

    /// Position de `p` en travers du battant, et `true` s'il est contre la porte.
    fn close(&self, p: Vec2, radius: f32) -> (f32, bool) {
        let across = self.local(p).y;
        let gap = if self.by_hand { HANDLE_GAP } else { DOOR_GAP };
        (across, across.abs() < self.half.z + radius + gap)
    }

    /// L'agent en `p`, qui avance vers `dir`, va passer par cette porte.
    fn ahead(&self, p: Vec2, y: f32, dir: Vec2) -> bool {
        if y > self.center.y + self.half.y || y + 1.8 < self.center.y - self.half.y {
            return false;
        }
        let a = self.local(p);
        let b = self.local(p + dir * DOOR_SENSE);
        // Traverse le plan de la porte, dans sa largeur.
        if a.y * b.y > 0.0 {
            return false;
        }
        let t = a.y / (a.y - b.y).abs().max(1e-4) * (a.y - b.y).signum();
        let x = a.x + (b.x - a.x) * t.clamp(0.0, 1.0);
        x.abs() <= self.half.x + 0.3
    }
}

/// Portes et ascenseurs du tick : lus avant les agents, avancés après eux.
#[derive(Default)]
struct Passages {
    lifts: Vec<Lift>,
    doors: Vec<DoorView>,
    /// Échelles occupées : passage, départ, temps écoulé.
    ladders: Vec<(u64, Vec3, f32)>,
    /// PNJ devant une porte : agent, porte, côté.
    hands: Vec<(Entity, Entity, f32)>,
    /// Un PNJ grimpe ou nage.
    acting: bool,
    /// PNJ dont le corps montre une escalade ou une nage.
    shown: Vec<Entity>,
}

type ElevatorQuery = QueryState<(
    Entity,
    &'static EntityId,
    &'static mut Transform3d,
    &'static mut NavElevator,
)>;
type DoorQuery =
    QueryState<(Entity, &'static mut Transform3d, &'static mut NavDoor), Without<NavAgent>>;

impl Passages {
    fn read(&mut self, world: &mut World, elevators: &mut ElevatorQuery, doors: &mut DoorQuery) {
        self.lifts.clear();
        self.ladders.clear();
        self.doors.clear();
        self.hands.clear();
        self.acting = false;
        for (_, id, t, e) in elevators.iter_mut(world) {
            self.lifts.push(Lift {
                key: id.0,
                elevator: e.clone(),
                transform: *t,
                used: 0,
                leaving: false,
                load: 0,
            });
        }
        self.lifts.sort_by_key(|l| l.key);
        for (entity, t, door) in doors.iter_mut(world) {
            if door.locked {
                continue;
            }
            let rest = door.rest.unwrap_or([
                t.translation.x,
                t.translation.y,
                t.translation.z,
                t.rotation.y,
            ]);
            self.doors.push(DoorView {
                entity,
                center: Vec3::new(rest[0], rest[1], rest[2]),
                yaw: rest[3].to_radians().sin_cos(),
                half: door.half_extents,
                open: door.open,
                wanted: false,
                by_hand: door.motion == DoorMotion::Swing,
                side: 0.0,
            });
        }
        self.doors.sort_by(|a, b| {
            a.center
                .x
                .total_cmp(&b.center.x)
                .then(a.entity.cmp(&b.entity))
        });
    }

    fn lift(&mut self, key: u64) -> Option<&mut Lift> {
        let i = self.lifts.binary_search_by_key(&key, |l| l.key).ok()?;
        self.lifts.get_mut(i)
    }

    /// Compte ce que fait un agent au début du tick.
    fn count(&mut self, agent: &NavAgent, path: &NavPath) {
        if let Some(c) = &agent.crossing {
            self.acting |= !matches!(c.kind, NavLinkKind::Elevator | NavLinkKind::Jump);
            match c.kind {
                NavLinkKind::Elevator => {
                    if let Some(lift) = self.lift(c.link) {
                        lift.load += 1;
                        match c.phase {
                            CrossPhase::Board | CrossPhase::Enter | CrossPhase::Ride => {
                                lift.used |= 1 << c.slot.min(MAX_CABIN - 1);
                            }
                            CrossPhase::Leave => lift.leaving = true,
                            _ => {}
                        }
                    }
                    return;
                }
                NavLinkKind::Ladder | NavLinkKind::Climb => {
                    self.ladders.push((c.link, c.from, c.elapsed));
                }
                NavLinkKind::Jump | NavLinkKind::Swim => {}
            }
        }
        for l in &path.links {
            if l.link.kind == NavLinkKind::Elevator
                && let Some(lift) = self.lift(l.link.key)
            {
                lift.load += 1;
            }
        }
    }

    /// Une échelle se prend si tous ses occupants vont dans le même sens, à bonne distance.
    fn ladder_free(&self, link: &NavLinkDef) -> bool {
        self.ladders
            .iter()
            .filter(|(key, _, _)| *key == link.key)
            // Sur une longue paroi, chacun sa voie.
            .filter(|(_, from, _)| {
                link.kind == NavLinkKind::Ladder
                    || from.with_y(0.0).distance(link.from.with_y(0.0)) < 2.5
            })
            .all(|(_, from, elapsed)| from.distance(link.from) < 0.5 && *elapsed > 2.0)
    }

    /// Portes fermées ou ouvertes à portée de `p`, dans l'ordre.
    fn doors_near(&self, p: Vec2) -> std::ops::Range<usize> {
        let first = self.doors.partition_point(|d| d.center.x < p.x - 4.0);
        let len = self.doors[first..].partition_point(|d| d.center.x <= p.x + 4.0);
        first..first + len
    }

    /// Ce que l'agent trouve devant lui : [`None`] sans porte sur son passage, sinon `true` si
    /// une porte fermée l'arrête.
    fn door_ahead(&self, p: Vec2, y: f32, dir: Vec2, radius: f32) -> Option<bool> {
        self.doors[self.doors_near(p)]
            .iter()
            .filter(|door| door.ahead(p, y, dir))
            .map(|door| door.open < 0.8 && door.close(p, radius).1)
            .reduce(|a, b| a | b)
    }

    /// Demande les portes sur le passage d'un agent, et note la main qu'il tend. À appeler dans
    /// l'ordre des agents : le premier choisit le sens d'ouverture.
    fn knock(&mut self, who: Entity, p: Vec2, y: f32, dir: Vec2, radius: f32) {
        let near = self.doors_near(p);
        for door in &mut self.doors[near] {
            if !door.ahead(p, y, dir) {
                continue;
            }
            let (across, close) = door.close(p, radius);
            if close || !door.by_hand || door.open > 0.0 {
                door.wanted = true;
                if door.side == 0.0 {
                    door.side = across.signum();
                }
            }
            if across.abs() < DOOR_REACH {
                self.hands.push((who, door.entity, across.signum()));
            }
        }
    }

    /// Avance un agent dans son passage. Renvoie sa position, ou `None` s'il continue à
    /// pied (il attend l'ascenseur), et `true` quand le passage est fini.
    fn cross(
        &mut self,
        c: &mut NavCrossing,
        at: Vec3,
        speed: f32,
        dt: f32,
    ) -> (Option<Vec3>, bool) {
        if c.kind != NavLinkKind::Elevator {
            if c.phase == CrossPhase::Board {
                // Les derniers pas jusqu'au pied de l'échelle ou au bord du vide.
                let p = at + (c.from - at).clamp_length_max(speed.max(0.1) * dt);
                if p.distance(c.from) < 1e-3 {
                    c.phase = CrossPhase::Cross;
                    c.elapsed = 0.0;
                }
                return (Some(p), false);
            }
            let (p, done) = c.advance(dt);
            return (Some(p), done);
        }
        let Some(lift) = self.lift(c.link) else {
            // Ascenseur supprimé : on reprend à pied d'où l'on est.
            return (Some(at), true);
        };
        c.elapsed += dt;
        let step = speed.max(0.1) * dt;
        let floor = lift.transform.translation.y + lift.elevator.floor_offset;
        let toward = |target: Vec3, y: f32| {
            let d = Vec2::new(target.x - at.x, target.z - at.z);
            let m = d.clamp_length_max(step);
            (Vec3::new(at.x + m.x, y, at.z + m.y), d.length() <= step)
        };
        let next = |c: &mut NavCrossing, phase| {
            c.phase = phase;
            c.elapsed = 0.0;
        };
        match c.phase {
            CrossPhase::Queue | CrossPhase::Cross => {
                if lift.open_at(c.stops[0])
                    && !lift.leaving
                    && let Some(slot) = lift.free_slot()
                {
                    lift.used |= 1 << slot;
                    c.slot = slot;
                    next(c, CrossPhase::Board);
                }
                (None, false)
            }
            CrossPhase::Board => {
                let (p, done) = toward(c.from, at.y);
                if done {
                    next(c, CrossPhase::Enter);
                }
                (Some(p), false)
            }
            CrossPhase::Enter => {
                let place = lift.elevator.place(&lift.transform, c.slot);
                let (p, done) = toward(Vec3::new(place.x, floor, place.y), floor);
                if done {
                    next(c, CrossPhase::Ride);
                }
                (Some(p), false)
            }
            CrossPhase::Ride => {
                let place = lift.elevator.place(&lift.transform, c.slot);
                if lift.open_at(c.stops[1]) {
                    next(c, CrossPhase::Leave);
                    lift.leaving = true;
                }
                (Some(Vec3::new(place.x, floor, place.y)), false)
            }
            CrossPhase::Leave => {
                let (p, done) = toward(c.to, c.to.y);
                (Some(p), done)
            }
        }
    }

    /// Phase 202 : le corps grimpe ou nage pour de bon, mains et pieds sur leurs prises.
    fn show_gestures(&mut self, world: &mut World) {
        if !self.acting && self.shown.is_empty() {
            return;
        }
        let mut agents = world.query::<(Entity, &NavAgent)>();
        let now: Vec<(Entity, Gesture)> = agents
            .iter(world)
            .filter_map(|(e, a)| {
                let (kind, facing) = a.crossing.as_ref()?.gesture();
                (kind != GestureKind::None).then(|| {
                    let normal = if kind == GestureKind::Crawl {
                        Vec3::ZERO
                    } else {
                        -facing
                    };
                    let gesture = Gesture {
                        kind,
                        normal,
                        ..Gesture::default()
                    };
                    (e, gesture)
                })
            })
            .collect();
        for e in std::mem::take(&mut self.shown) {
            if !now.iter().any(|(n, _)| *n == e)
                && let Ok(mut e) = world.get_entity_mut(e)
            {
                e.remove::<Gesture>();
            }
        }
        for (e, gesture) in now {
            self.shown.push(e);
            if world.get::<Gesture>(e) != Some(&gesture) {
                world.entity_mut(e).insert(gesture);
            }
        }
    }

    /// Phase 127 : la main du côté de la poignée se pose dessus, puis lâche une fois la porte
    /// passée. Les gestes demandés par le jeu ne sont pas touchés.
    fn reach_handles(&self, world: &mut World) {
        if self.doors.is_empty() {
            return;
        }
        let mut query = world.query_filtered::<(Entity, &Reach), With<NavAgent>>();
        let done: Vec<Entity> = query
            .iter(world)
            .filter(|(e, r)| r.auto && !self.hands.iter().any(|h| h.0 == *e))
            .map(|(e, _)| e)
            .collect();
        for e in done {
            world.entity_mut(e).remove::<Reach>();
        }
        if self.hands.is_empty() {
            return;
        }
        // Mains qui tiennent déjà un objet : porteur, main droite.
        let mut query = world.query::<(&se_ecs::Parent, &se_ecs::BoneSocket)>();
        let held: Vec<(EntityId, bool)> = query
            .iter(world)
            .filter_map(|(p, s)| match s.bone.as_str() {
                "main_droite" => Some((p.id, true)),
                "main_gauche" => Some((p.id, false)),
                _ => None,
            })
            .collect();
        for (who, door, side) in &self.hands {
            let before = world.get::<Reach>(*who).copied();
            if before.is_some_and(|r| !r.auto) || world.get::<se_ecs::Model3d>(*who).is_none() {
                continue;
            }
            let (Some(id), Some(leaf), Some(t), Some(at)) = (
                se_ecs::ensure_id(world, *door),
                world.get::<NavDoor>(*door),
                world.get::<Transform3d>(*door),
                world.get::<Transform3d>(*who),
            ) else {
                continue;
            };
            let (mut point, normal) = leaf.handle(*side);
            // Une main déjà prise (épée, lampe…) laisse faire l'autre.
            let busy = |right: bool| {
                world
                    .get::<EntityId>(*who)
                    .is_some_and(|id| held.contains(&(*id, right)))
            };
            let free = (busy(true) != busy(false)).then(|| busy(false));
            let scale = t.scale.max(Vec3::splat(1e-3));
            // Même main jusqu'au bout, choisie au premier geste : la main libre, sinon la plus
            // proche.
            let right = free
                .or(before.map(|r| r.right.is_some()))
                .unwrap_or_else(|| {
                    let handle = t.matrix().transform_point3(point / scale) - at.translation;
                    handle.dot(at.quat() * Vec3::X) >= 0.0
                });
            // La main libre est à l'opposé de la poignée : elle pousse le battant à plat,
            // plus près du corps.
            if free.is_some() && leaf.motion == DoorMotion::Swing && right != (*side > 0.0) {
                point.x *= PUSH_INSET;
            }
            let hand = HandTarget {
                target: Some(id.0),
                point: point / scale,
                normal: Some(normal),
                turn: None,
            };
            // Celle qui tient un objet s'écarte le long du corps, pour ne pas le passer à
            // travers la porte.
            let aside = free.and_then(|_| {
                let x = if right { -ASIDE.x } else { ASIDE.x };
                Some(HandTarget {
                    target: Some(world.get::<EntityId>(*who)?.0),
                    point: ASIDE.with_x(x),
                    normal: None,
                    turn: None,
                })
            });
            let reach = Reach {
                right: if right { Some(hand) } else { aside },
                left: if right { aside } else { Some(hand) },
                auto: true,
            };
            if before != Some(reach) {
                world.entity_mut(*who).insert(reach);
            }
        }
    }

    /// Avance portes et cabines d'après ce que font les agents à la fin du tick.
    fn step(
        &mut self,
        world: &mut World,
        elevators: &mut ElevatorQuery,
        doors: &mut DoorQuery,
        snaps: &[Snap],
        dt: f32,
    ) {
        for view in &self.doors {
            if let Ok((_, mut t, mut door)) = doors.get_mut(world, view.entity) {
                // Porte au repos et sans demande : rien à écrire (détection de changement).
                if view.wanted
                    || door.request
                    || door.latched
                    || door.open > 0.0
                    || door.hold > 0.0
                    || door.grip > 0.0
                {
                    if door.open == 0.0 && view.side != 0.0 {
                        door.side = view.side;
                    }
                    door.step(&mut t, view.wanted, dt);
                }
            }
        }
        self.reach_handles(world);
        self.show_gestures(world);
        if self.lifts.is_empty() {
            return;
        }
        struct Demand {
            riders: u32,
            exits: u128,
            calls: u128,
            busy: bool,
            boarded: u32,
        }
        let mut demands: Vec<Demand> = self
            .lifts
            .iter()
            .map(|_| Demand {
                riders: 0,
                exits: 0,
                calls: 0,
                busy: false,
                boarded: 0,
            })
            .collect();
        for snap in snaps {
            let Some(agent) = world.get::<NavAgent>(snap.entity) else {
                continue;
            };
            let Some(c) = agent.crossing.filter(|c| c.kind == NavLinkKind::Elevator) else {
                continue;
            };
            let Ok(i) = self.lifts.binary_search_by_key(&c.link, |l| l.key) else {
                continue;
            };
            let d = &mut demands[i];
            let bit = |s: u16| 1u128 << s.min(127);
            match c.phase {
                CrossPhase::Queue | CrossPhase::Cross => d.calls |= bit(c.stops[0]),
                CrossPhase::Board | CrossPhase::Enter => {
                    d.riders += 1;
                    d.busy = true;
                    d.exits |= bit(c.stops[1]);
                }
                CrossPhase::Ride => {
                    d.riders += 1;
                    d.exits |= bit(c.stops[1]);
                    d.boarded += u32::from(c.elapsed == 0.0);
                }
                CrossPhase::Leave => d.busy = true,
            }
        }
        for (_, id, mut t, mut elevator) in elevators.iter_mut(world) {
            let Ok(i) = self.lifts.binary_search_by_key(&id.0, |l| l.key) else {
                continue;
            };
            let d = &demands[i];
            let full = d.riders >= elevator.capacity.clamp(1, MAX_CABIN);
            let wanted = d.exits | if full { 0 } else { d.calls };
            elevator.carried += d.boarded;
            elevator.step(&mut t, wanted, d.busy, dt);
        }
    }
}

/// Chemin à calculer (passe 2).
struct Request {
    index: usize,
    from: Vec3,
    to: Vec3,
    allowed: LinkMask,
}

/// Premier ascenseur emprunté par un chemin.
fn lift_of(route: &NavRoute) -> Option<u64> {
    route
        .links
        .iter()
        .find(|l| l.link.kind == NavLinkKind::Elevator)
        .map(|l| l.link.key)
}

/// L'agent suit un flow field : mode « flow », taille par défaut, et départ comme arrivée
/// au niveau du sol naturel (les flow fields ne connaissent pas les étages).
fn follows_flow(agent: &NavAgent, mesh: &NavMesh, at: Vec3, dest: Vec3) -> bool {
    let natural = |p: Vec3| (mesh.height(Vec2::new(p.x, p.z)) - p.y).abs() < 0.5;
    agent.mode == NavMode::Flow
        && agent.size.is_empty()
        && (!mesh.has_levels() || (natural(at) && natural(dest)))
}

type MissingPathQuery = QueryState<Entity, (With<NavAgent>, Without<NavPath>)>;
type AgentQuery = QueryState<(
    Entity,
    &'static EntityId,
    &'static mut NavAgent,
    &'static mut Transform3d,
    &'static mut NavPath,
    Option<&'static mut NavWander>,
    Option<&'static SimLod>,
    // Tenu par une animation, ou mené par la foule serrée.
    (Has<MoveLock>, Has<NavPress>),
)>;

/// Un agent pendant le tick : ses composants, et ce que chaque passe laisse à la suivante.
///
/// Tous les agents sont rangés dans un tableau trié par `EntityId` : chaque passe parallèle
/// n'écrit que dans sa ligne, donc le résultat ne dépend pas du nombre de fils.
struct Row<'w> {
    snap: Snap,
    agent: Mut<'w, NavAgent>,
    transform: Mut<'w, Transform3d>,
    path: Mut<'w, NavPath>,
    wander: Option<Mut<'w, NavWander>>,
    /// Navmesh de sa taille ([`None`] : taille que `nav_build` n'a pas construite).
    mesh: Option<&'w NavMesh>,
    /// Destination du tick.
    dest: Option<Vec2>,
    /// Flow field à suivre.
    flow: FlowAnswer,
    plan: Plan,
    /// Où le mène son déplacement, avant puis après l'écartement.
    moved: Moved,
    /// Direction prise devant une porte : à demander dans l'ordre des agents.
    door: Option<Vec2>,
    marks: Marks,
}

/// Réponse du cache de flow fields.
#[derive(Default)]
enum FlowAnswer {
    /// Suit un chemin, pas un flow field.
    #[default]
    None,
    Field(Arc<FlowField>),
    /// Budget épuisé ce tick.
    Later,
    Unreachable,
}

/// Ce qu'une passe parallèle signale à la partie séquentielle qui la suit.
#[derive(Clone, Copy, Default)]
struct Marks {
    /// Emprunte (ou va emprunter) un passage : à compter.
    passage: bool,
    /// Demande un chemin.
    route: bool,
    /// Décision qui dépend des autres agents (ascenseur, échelle) : à prendre dans l'ordre.
    shared: bool,
    invalidated: bool,
    /// Destinations injoignables rencontrées pendant ce tick.
    unreachable: u8,
    waiting: bool,
    /// Écarté par un voisin pendant la dernière passe.
    pushed: bool,
    moving: bool,
    arrived: bool,
    gave_up: bool,
}

/// Rend le tampon des lignes, vidé, pour un autre emprunt du monde : l'allocation est gardée
/// d'un tick à l'autre (collecte en place de la bibliothèque standard).
fn recycle<'b>(mut rows: Vec<Row<'_>>) -> Vec<Row<'b>> {
    rows.clear();
    rows.into_iter().map_while(|_| None).collect()
}

/// Agents traités d'un bloc par un fil : en dessous, un seul fil va plus vite.
const AGENT_CHUNK: usize = 128;

/// La foule au début du tick, telle que chaque agent la voit : les agents dans l'ordre des
/// lignes, puis les corps qu'ils contournent sans les diriger.
#[derive(Default)]
struct Crowd {
    /// Corps écrits par l'application ([`CrowdBodies`]).
    outside: Vec<Snap>,
    snaps: Vec<Snap>,
    grid: Neighbors,
    /// Même grille, à plus grandes cases : voisins vus d'avance.
    view: Neighbors,
    /// Sens de marche de la foule, par case.
    currents: Currents,
    /// Agents qui évitent ce tick (même ordre que `snaps`).
    yields: Vec<bool>,
    /// Positions de tous pendant l'écartement (même ordre que `snaps`).
    spots: Vec<Vec2>,
}

/// Tampons et requêtes de [`nav_step_agents`], gardés d'un tick à l'autre (phase 101 : aucune
/// allocation par tick une fois chaud, hors chemins A* nouvellement calculés).
#[derive(Resource, Default)]
struct NavScratch {
    world: Option<se_ecs::world::WorldId>,
    missing: Option<MissingPathQuery>,
    agents: Option<AgentQuery>,
    rows: Vec<Row<'static>>,
    crowd: Crowd,
    requests: Vec<Request>,
    passages: Passages,
    elevators: Option<ElevatorQuery>,
    doors: Option<DoorQuery>,
}

impl NavScratch {
    /// Requêtes (re)créées pour ce monde si besoin.
    fn prepare(&mut self, world: &mut World) {
        if self.world != Some(world.id()) {
            self.world = Some(world.id());
            self.missing = Some(world.query_filtered());
            self.agents = Some(world.query());
            self.elevators = Some(world.query());
            self.doors = Some(world.query_filtered());
        }
    }
}

/// Système : déplace les agents d'un tick (chemins, flow fields, séparation, glissement
/// le long des obstacles, arrivées, détection de blocage).
///
/// Phase 112 : chaque passe traite les agents sur tous les cœurs, chacun n'écrivant que dans
/// sa ligne ([`Row`]). Ce qui dépend des autres (budget de chemins, cache de flow fields,
/// places d'ascenseur, sens d'une échelle) se décide entre deux passes, dans l'ordre des
/// `EntityId`. Résultat identique, au bit près, quel que soit le nombre de fils.
pub fn nav_step_agents(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    if world.get_resource::<NavWorld>().is_none() {
        step_doors_alone(world, dt);
        return;
    }
    let started = Instant::now();
    world.get_resource_or_insert_with(NavScratch::default);
    world.resource_scope::<NavScratch, _>(|world, mut scratch| {
        step_agents(world, &mut scratch, started, dt);
    });
}

/// Portes d'une scène sans navmesh (phase 141) : elles s'ouvrent à la demande des joueurs.
fn step_doors_alone(world: &mut World, dt: f32) {
    let mut doors = world.query::<(&mut Transform3d, &mut NavDoor)>();
    for (mut t, mut door) in doors.iter_mut(world) {
        if door.request || door.latched && door.open < 1.0 || door.open > 0.0 || door.hold > 0.0 {
            door.step(&mut t, false, dt);
        }
    }
}

fn step_agents(world: &mut World, scratch: &mut NavScratch, started: Instant, dt: f32) {
    scratch.prepare(world);
    let NavScratch {
        missing,
        agents,
        rows: kept_rows,
        crowd,
        requests,
        passages,
        elevators,
        doors,
        ..
    } = scratch;
    let (Some(missing), Some(query), Some(elevators), Some(doors)) = (
        missing.as_mut(),
        agents.as_mut(),
        elevators.as_mut(),
        doors.as_mut(),
    ) else {
        return;
    };
    // Chaque agent a son cache de chemin (liste vide : aucune allocation).
    let missing: Vec<Entity> = missing.iter(world).collect();
    for e in missing {
        world.entity_mut(e).insert(NavPath::default());
    }
    crowd.outside.clear();
    if let Some(bodies) = world.get_resource::<CrowdBodies>() {
        crowd.outside.extend(bodies.0.iter().map(|b| Snap {
            pos: Vec2::new(b.position.x, b.position.z),
            y: b.position.y,
            velocity: b.velocity,
            radius: b.radius,
            ..Snap::new(Entity::PLACEHOLDER, b.id)
        }));
        crowd.outside.sort_by_key(|b| b.id);
    }
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    passages.read(world, elevators, doors);
    world.resource_scope::<NavWorld, _>(|world, mut nav| {
        let nav = &mut *nav;
        let mut rows = recycle(std::mem::take(kept_rows));
        rows.extend(query.iter_mut(world).map(
            |(entity, id, agent, transform, path, wander, lod, held)| Row {
                snap: Snap {
                    pos: Vec2::new(transform.translation.x, transform.translation.z),
                    y: transform.translation.y,
                    // Tenu par une animation qui le déplace (phase 125) : il reprendra sa
                    // route après.
                    ticks: if held.0 || held.1 {
                        0
                    } else {
                        se_core::sim_ticks(lod)
                    },
                    ..Snap::new(entity, id.0)
                },
                agent,
                transform,
                path,
                wander,
                mesh: None,
                dest: None,
                flow: FlowAnswer::None,
                plan: Plan::Skip,
                moved: Moved::default(),
                door: None,
                marks: Marks::default(),
            },
        ));
        // Tri sans tampon ; l'entité départage deux `EntityId` en double.
        rows.sort_unstable_by_key(|r| (r.snap.id, r.snap.entity.to_bits()));
        let stats = move_crowd(nav, &mut rows, crowd, requests, passages, (tick, dt));
        *kept_rows = recycle(rows);
        nav.stats = stats;
        passages.step(world, elevators, doors, &crowd.snaps, dt);
        nav.dirty_tiles.clear();
        nav.stats.last_step_ms = started.elapsed().as_secs_f32() * 1000.0;
    });
}

/// Passes du tick de foule, sur les lignes déjà triées.
fn move_crowd<'w>(
    nav: &'w mut NavWorld,
    rows: &mut [Row<'w>],
    crowd: &mut Crowd,
    requests: &mut Vec<Request>,
    passages: &mut Passages,
    (tick, dt): (u64, f32),
) -> CrowdStats {
    let NavWorld {
        mesh: main,
        sizes,
        flows,
        settings,
        stats: last,
        dirty_tiles,
        ..
    } = nav;
    let (main, sizes, settings, dirty_tiles) = (&*main, &*sizes, *settings, &*dirty_tiles);
    let mut stats = CrowdStats {
        arrivals: last.arrivals,
        paths_computed: last.paths_computed,
        paths_invalidated: last.paths_invalidated,
        gave_up: last.gave_up,
        agents: rows.len(),
        ..CrowdStats::default()
    };

    // Destinations et chemins périmés. Qui est dans un passage passe après : l'ascenseur
    // compte ses passagers et sa file avant que quelqu'un change d'avis.
    se_core::par_for_each_mut(rows, AGENT_CHUNK, |_, row| {
        row.mesh = mesh_in(main, sizes, &row.agent.size);
        let radius = sizes
            .iter()
            .find(|(size, _)| size.name == row.agent.size)
            .map_or(settings.body_radius, |(size, _)| size.radius * 0.8);
        row.look(radius, tick);
        row.marks.passage = row.agent.crossing.is_some() || !row.path.links.is_empty();
        if !row.marks.passage {
            row.aim(dirty_tiles);
        }
    });
    for row in rows.iter_mut().filter(|r| r.marks.passage) {
        passages.count(&row.agent, &row.path);
        row.aim(dirty_tiles);
    }
    let Crowd {
        outside,
        snaps,
        grid,
        view,
        currents,
        yields,
        spots,
    } = crowd;
    snaps.clear();
    snaps.extend(rows.iter().map(|r| r.snap));
    snaps.extend_from_slice(outside);
    let snaps = &*snaps;
    let widest = snaps
        .iter()
        .fold(settings.body_radius, |r, s| r.max(s.radius));
    let around = Around {
        main,
        settings: &settings,
        radius: main.config().agent_radius,
        dt,
    };

    // Les grilles de voisins ne lisent que l'état du début du tick : elles se rangent pendant
    // que les agents choisissent leur direction.
    let cell = (around.radius * 2.0 + 0.2).max(1.0).max(widest * 2.0 + 0.4);
    se_core::par_join(
        || {
            se_core::par_join(
                || grid.rebuild(cell, snaps),
                || {
                    if settings.avoidance {
                        view.rebuild(VIEW_M.max(widest * 2.0 + 1.0), snaps);
                        let walking = snaps.iter().filter(|s| !s.crossing);
                        currents.rebuild(walking.map(|s| (s.pos, s.y, s.velocity)));
                    }
                },
            )
        },
        || head_off(rows, &around, flows, requests, passages, &mut stats),
    );
    let grid = &*grid;

    // À l'arrêt devant quelqu'un de coincé : un pas de côté pour le laisser passer.
    if settings.avoidance && snaps.iter().any(|s| s.blocked.is_some()) {
        se_core::par_for_each_mut(rows, AGENT_CHUNK, |i, row| {
            let still = row.dest.is_none() && row.snap.ticks == 1 && !row.snap.crossing;
            if still && let Some(dir) = step_aside(grid, snaps, i) {
                row.plan = Plan::Hold {
                    step: Step {
                        dir,
                        speed: row.agent.speed.min(1.0),
                        separation: row.agent.separation,
                        dt,
                        caught_up: None,
                    },
                };
            }
        });
        let standing: Vec<bool> = rows.iter().map(|r| r.dest.is_none()).collect();
        se_core::par_for_each_mut(rows, AGENT_CHUNK, |i, row| {
            let (stuck, period) = (row.agent.stuck_ticks, settings.stuck_repath_ticks);
            let Plan::Move { step, .. } = &mut row.plan else {
                return;
            };
            if stuck <= period {
                return;
            }
            // Arrêté par des gens debout : ils s'écartent, il garde son cap pour qu'ils sachent
            // par où. Arrêté par des marcheurs : il se glisse sur le côté.
            let me = &snaps[i];
            let mut held = false;
            grid.for_each(snaps, i, |j, other| {
                let offset = other.pos - me.pos;
                held |= j != i
                    && standing.get(j).copied().unwrap_or(false)
                    && offset.dot(step.dir) > 0.0
                    && offset.length() < me.radius + other.radius + REACH
                    && (other.y - me.y).abs() <= 1.5;
            });
            if !held {
                step.dir = sidestep(step.dir, stuck, period, me.id);
            }
        });
        // Debout sur le chemin de quelqu'un qui s'écarte : il s'écarte avec lui.
        {
            let aside: Vec<Vec2> = (rows.iter())
                .map(|r| match &r.plan {
                    Plan::Hold { step } if r.dest.is_none() => step.dir,
                    _ => Vec2::ZERO,
                })
                .collect();
            se_core::par_for_each_mut(rows, AGENT_CHUNK, |i, row| {
                if row.dest.is_some()
                    || row.snap.ticks != 1
                    || row.snap.crossing
                    || aside[i] != Vec2::ZERO
                {
                    return;
                }
                let me = &snaps[i];
                let mut dir = Vec2::ZERO;
                grid.for_each(snaps, i, |j, other| {
                    // Au-delà des agents, `snaps` porte les joueurs : eux ne s'écartent pas.
                    let Some(aside) = aside.get(j).copied().filter(|a| *a != Vec2::ZERO) else {
                        return;
                    };
                    let offset = me.pos - other.pos;
                    if (other.y - me.y).abs() <= 1.5
                        && offset.length() < me.radius + other.radius + 0.15
                        && offset.dot(aside) > 0.5 * offset.length()
                    {
                        dir += aside;
                    }
                });
                if let Some(dir) = dir.try_normalize() {
                    row.plan = Plan::Hold {
                        step: Step {
                            dir,
                            speed: row.agent.speed.min(1.0),
                            separation: row.agent.separation,
                            dt,
                            caught_up: None,
                        },
                    };
                }
            });
        }
    }
    yields.clear();
    if settings.avoidance {
        yields.extend(rows.iter().map(Row::yields));
    }
    yields.resize(snaps.len(), false);

    // Déplacement voulu, d'après l'état du début du tick.
    let sight = Sight {
        snaps,
        grid,
        view,
        currents,
        yields,
    };
    se_core::par_for_each_mut(rows, AGENT_CHUNK, |i, row| {
        row.moved = row.advance(&around, &sight, i);
    });

    // Écartement : les corps qui se touchent encore se partagent ce qui manque.
    if yields.contains(&true) {
        spots.clear();
        spots.extend(snaps.iter().map(|s| s.pos));
        for _ in 0..SEPARATE_PASSES {
            se_core::par_fill(rows, spots, AGENT_CHUNK * 4, |_, row| row.moved.new);
            let spots = &*spots;
            se_core::par_for_each_mut(rows, AGENT_CHUNK, |i, row| {
                row.marks.pushed = false;
                if !yields[i] || row.moved.alone {
                    return;
                }
                let mesh = row.mesh.unwrap_or(main);
                let moved = push_apart(mesh, grid, snaps, spots, yields, i, row.moved);
                row.marks.pushed = moved.new != row.moved.new;
                row.moved = moved;
            });
            if !rows.iter().any(|r| r.marks.pushed) {
                break;
            }
        }
    }

    // Application, blocages et arrivées.
    se_core::par_for_each_mut(rows, AGENT_CHUNK, |_, row| row.settle(&around));
    for row in rows.iter() {
        let m = row.marks;
        stats.unreachable += usize::from(m.unreachable);
        stats.waiting += usize::from(m.waiting);
        stats.moving += usize::from(m.moving);
        stats.arrivals += u64::from(m.arrived);
        stats.gave_up += u64::from(m.gave_up);
    }
    stats
}

/// Chemins, flow fields et direction de chaque agent.
fn head_off(
    rows: &mut [Row<'_>],
    around: &Around<'_>,
    flows: &mut FlowCache,
    requests: &mut Vec<Request>,
    passages: &mut Passages,
    stats: &mut CrowdStats,
) {
    let (main, settings) = (around.main, around.settings);
    // Budget A*, attribué dans l'ordre.
    requests.clear();
    let mut repath_budget = settings.repath_budget;
    for (index, row) in rows.iter_mut().enumerate() {
        stats.paths_invalidated += u64::from(row.marks.invalidated);
        if !row.marks.route {
            continue;
        }
        let (Some(dest), Some(to)) = (row.dest, row.agent.destination) else {
            continue;
        };
        if repath_budget == 0 {
            row.agent.state = NavState::Waiting;
            continue;
        }
        let pos = row.snap.pos;
        repath_budget = repath_budget.saturating_sub(path_cost(pos, dest));
        stats.paths_computed += 1;
        row.path.goal = Some(to);
        requests.push(Request {
            index,
            from: Vec3::new(pos.x, row.snap.y, pos.y),
            to,
            allowed: row.agent.abilities.mask(),
        });
    }

    // A* des agents servis. Le navmesh ne change pas pendant le tick.
    // Aucun chemin à calculer : liste vide, aucune allocation.
    let routes = {
        let rows = &*rows;
        se_core::par_map(requests, 1, |_, r| {
            let mesh = rows[r.index].mesh.unwrap_or(main);
            let find = |allowed| {
                if mesh.has_levels() || !mesh.links().is_empty() {
                    mesh.find_path_3d(r.from, r.to, allowed)
                } else {
                    mesh.find_path(Vec2::new(r.from.x, r.from.z), Vec2::new(r.to.x, r.to.z))
                }
            };
            let route = find(r.allowed);
            // Par l'ascenseur : le trajet sans lui, à comparer selon l'affluence.
            let other = match &route {
                Ok(route) if lift_of(route).is_some() => {
                    find(r.allowed.without(NavLinkKind::Elevator)).ok()
                }
                _ => None,
            };
            (route, other)
        })
    };
    for (request, (route, other)) in requests.iter().zip(routes) {
        let row = &mut rows[request.index];
        match route {
            Ok(route) => {
                let crowding = lift_of(&route)
                    .and_then(|key| passages.lift(key))
                    .map_or(0.0, |lift| lift.crowding());
                let route = match other {
                    Some(other) if other.cost < route.cost + crowding => other,
                    _ => route,
                };
                if let Some(lift) = lift_of(&route).and_then(|key| passages.lift(key)) {
                    lift.load += 1;
                }
                row.path.follow(route);
                row.agent.state = NavState::Moving;
            }
            Err(_) => {
                row.path.clear();
                row.path.failed_version = Some(row.mesh.unwrap_or(main).version());
                row.agent.state = NavState::Unreachable;
            }
        }
    }

    // Flow fields : le cache et son budget sont communs, chaque agent reçoit le sien.
    let mut flow_budget = settings.flow_budget;
    for row in rows.iter_mut() {
        if row.agent.mode != NavMode::Flow || row.agent.crossing.is_some() {
            continue;
        }
        let (Some(dest), Some(mesh)) = (row.dest, row.mesh) else {
            continue;
        };
        let at = Vec3::new(row.snap.pos.x, row.snap.y, row.snap.pos.y);
        if follows_flow(
            &row.agent,
            mesh,
            at,
            row.agent.destination.unwrap_or_default(),
        ) {
            row.flow = match flows.get(main, dest, &mut flow_budget) {
                Ok(Some(field)) => FlowAnswer::Field(field),
                Ok(None) => FlowAnswer::Later,
                Err(_) => FlowAnswer::Unreachable,
            };
        }
    }

    // Direction de chaque agent ; ascenseurs et échelles ensuite, dans l'ordre.
    {
        let passages = &*passages;
        se_core::par_for_each_mut(rows, AGENT_CHUNK, |_, row| {
            if let (Some(dest), Some(mesh)) = (row.dest, row.mesh) {
                row.plan = row.steer(around, mesh, dest, passages);
            }
        });
    }
    for row in rows.iter() {
        if let Some(dir) = row.door {
            let Snap { entity, pos, y, .. } = row.snap;
            passages.knock(entity, pos, y, dir, around.radius);
        }
    }
    for row in rows.iter_mut().filter(|r| r.marks.shared) {
        row.plan = row.take_passage(passages, around.dt);
    }
}

/// La foule du début du tick, prête à être lue par tous les fils.
struct Sight<'a> {
    snaps: &'a [Snap],
    grid: &'a Neighbors,
    view: &'a Neighbors,
    currents: &'a Currents,
    yields: &'a [bool],
}

/// Ce qui est commun à tous les agents pendant une passe.
struct Around<'a> {
    main: &'a NavMesh,
    settings: &'a CrowdSettings,
    /// Rayon de l'agent par défaut.
    radius: f32,
    dt: f32,
}

impl Row<'_> {
    /// Relit ce que l'agent montre aux autres : son allure, sa taille, et s'il est gêné.
    fn look(&mut self, radius: f32, tick: u64) {
        let (agent, path, snap) = (&*self.agent, &*self.path, &mut self.snap);
        let way = path
            .points
            .get(path.next)
            .map(|p| (*p - snap.pos).normalize_or_zero());
        snap.radius = radius;
        snap.velocity = path.velocity;
        snap.crossing = agent.crossing.is_some_and(|c| c.phase != CrossPhase::Queue);
        snap.blocked = way.filter(|_| agent.stuck_ticks > POLITE_TICKS || path.insists());
        snap.insists = agent.destination.is_some() && path.insists();
        // Une décision tous les quatre ticks (0,2 s), chacun son tour. Celui qui est freiné
        // cherche tout de suite.
        let slowed = path.velocity.length() < agent.speed * 0.6;
        snap.lane = (!slowed && !(snap.id + tick).is_multiple_of(LANE_TICKS)).then_some(path.lane);
        // Emporté par la foule d'en face, il ne se laisse plus porter : aux yeux de tous (et
        // aux siens) il s'arrête, donc on le contourne et il recule moins vite que les autres.
        if path.swept
            && let Some(way) = way
        {
            snap.velocity -= way * snap.velocity.dot(way).min(0.0);
        }
    }

    /// Évite les autres ce tick : en route, ou en train de faire un pas de côté.
    fn yields(&self) -> bool {
        let step = match &self.plan {
            Plan::Move { step, .. } => step,
            Plan::Hold { step } if self.dest.is_none() => step,
            _ => return false,
        };
        step.caught_up.is_none() && step.separation > 0.0
    }

    /// Choisit la destination du tick et dit si un chemin est à calculer.
    fn aim(&mut self, dirty_tiles: &BTreeSet<u32>) {
        if self.snap.ticks == 0 {
            // LOD : pas son tour ce tick (il rattrapera le temps à son prochain passage).
            return;
        }
        let (pos, y) = (self.snap.pos, self.snap.y);
        let (agent, path) = (&mut self.agent, &mut self.path);
        let Some(mesh) = self.mesh else {
            agent.state = NavState::Unreachable;
            self.marks.unreachable += 1;
            return;
        };
        if agent.destination.is_none()
            && let Some(w) = self.wander.as_deref_mut()
        {
            agent.destination = pick_destination(mesh, w, pos, y);
        }
        if agent.crossing.is_some_and(|c| {
            c.phase == CrossPhase::Queue && agent.destination != path.goal && path.goal.is_some()
        }) {
            // Nouvelle destination : on quitte la file.
            agent.crossing = None;
        }
        if agent.crossing.is_some() && agent.destination.is_none() {
            // On finit toujours le passage commencé.
            self.dest = Some(pos);
            return;
        }
        let Some(dest) = agent.destination else {
            if agent.state != NavState::Arrived {
                agent.state = NavState::Idle;
            }
            return;
        };
        self.dest = Some(Vec2::new(dest.x, dest.z));
        // Chemin invalidé par une reconstruction de tuiles ?
        if !path.tiles.is_empty() && path.tiles.iter().any(|t| dirty_tiles.contains(t)) {
            path.clear();
            self.marks.invalidated = true;
        }
        if agent.crossing.is_some() {
            return;
        }
        self.marks.route = !follows_flow(agent, mesh, Vec3::new(pos.x, y, pos.y), dest)
            && (path.goal != Some(dest)
                || (path.points.is_empty() && path.failed_version != Some(mesh.version())));
    }

    /// Direction de l'agent (suivi de chemin, flow field) d'après ce qu'il est seul à changer.
    /// Un passage partagé avec d'autres agents est laissé à [`Row::take_passage`].
    fn steer(
        &mut self,
        around: &Around<'_>,
        mesh: &NavMesh,
        dest: Vec2,
        passages: &Passages,
    ) -> Plan {
        let snap = self.snap;
        let pos = snap.pos;
        let dt = around.dt;
        let settings = around.settings;
        let (agent, path) = (&mut self.agent, &mut self.path);
        let agent_dt = dt * snap.ticks as f32;
        let levels = mesh.has_levels();
        if agent.crossing.is_some() {
            self.marks.shared = true;
            return Plan::Skip;
        }
        let mut dir = None;
        // Rattrapage (LOD) : position calculée d'un bloc, sans séparation.
        let mut caught_up = None;
        // But recalé sur le navmesh (une place dont le centre est une fontaine).
        let mut goal = dest;
        match &self.flow {
            FlowAnswer::None => {
                if !path.points.is_empty() {
                    if levels && path.other_floor(pos, snap.y) {
                        path.clear();
                        path.goal = None;
                        agent.state = NavState::Waiting;
                        self.marks.waiting = true;
                        return Plan::Skip;
                    }
                    // Point suivant seulement s'il est en vue : un coin frôlé ne
                    // fait pas viser le point d'après à travers un obstacle (phase 102).
                    let gate = path.links.first().map(|l| l.at);
                    while path.next + 1 < path.points.len()
                        && gate != Some(path.next)
                        && path.points[path.next].distance(pos) < POINT_REACH
                        && !(levels && path.other_floor(pos, snap.y))
                        && if levels {
                            mesh.walkable_from(pos, snap.y, path.points[path.next + 1])
                        } else {
                            mesh.segment_walkable(pos, path.points[path.next + 1])
                        }
                    {
                        path.next += 1;
                    }
                    // Au pied d'un passage : on l'emprunte, ou on attend son tour.
                    if let Some(link) = path.links.first().copied()
                        && link.at == path.next
                    {
                        let near = path.points[link.at].distance(pos);
                        let lift = link.link.kind == NavLinkKind::Elevator;
                        let reach = if lift { 4.0 } else { 0.35 };
                        let same = (snap.y - link.link.from.y).abs() < 1.0;
                        if near < reach
                            && same
                            && (near < 0.5
                                || !levels
                                || mesh.walkable_from(pos, snap.y, path.points[link.at]))
                        {
                            if matches!(link.link.kind, NavLinkKind::Ladder | NavLinkKind::Climb) {
                                self.marks.shared = true;
                            } else {
                                agent.crossing = Some(NavCrossing::begin(&link.link));
                                agent.stuck_ticks = 0;
                            }
                            return Plan::Skip;
                        }
                    }
                    if let Some(last) = path.points.last() {
                        goal = *last;
                    }
                    if let Some(target) = path.points.get(path.next) {
                        dir = Some((*target - pos).normalize_or_zero());
                        agent.state = NavState::Moving;
                        if snap.ticks > 1 {
                            let distance = agent.speed.max(0.0) * agent_dt;
                            caught_up = Some(if levels || !path.links.is_empty() {
                                let (p, y) = follow_levels(
                                    mesh,
                                    path,
                                    pos,
                                    snap.y,
                                    distance,
                                    agent.arrive_radius,
                                );
                                (p, Some(y))
                            } else {
                                (follow_path(path, pos, distance, agent.arrive_radius), None)
                            });
                        }
                    }
                }
            }
            FlowAnswer::Field(field) => match field.direction(pos) {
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
                                || !around.main.is_walkable(next)
                            {
                                break;
                            }
                            p = next;
                        }
                        caught_up = Some((p, None));
                    }
                }
                None => agent.state = NavState::Unreachable,
            },
            FlowAnswer::Later => agent.state = NavState::Waiting,
            FlowAnswer::Unreachable => agent.state = NavState::Unreachable,
        }
        if agent.state == NavState::Unreachable {
            self.marks.unreachable += 1;
            if let Some(w) = self.wander.as_deref_mut() {
                // Promeneur : on tente ailleurs au prochain tick.
                agent.destination = pick_destination(mesh, w, pos, snap.y);
            }
            return Plan::Skip;
        }
        let Some(mut dir) = dir else {
            self.marks.waiting = true;
            return Plan::Skip;
        };
        // Porte fermée devant : on attend qu'elle s'efface.
        if snap.ticks == 1
            && let Some(blocked) = passages.door_ahead(pos, snap.y, dir, around.radius)
        {
            self.door = Some(dir);
            if blocked {
                agent.state = NavState::Opening;
                return Plan::Skip;
            }
        }
        // Bloqué : contourner par le côté. Une foule qui anticipe regarde d'abord qui l'arrête.
        if agent.stuck_ticks > settings.stuck_repath_ticks && !settings.avoidance {
            dir = sidestep(dir, agent.stuck_ticks, settings.stuck_repath_ticks, snap.id);
        }
        // Escalier, rampe : même ralentissement que dans le coût des chemins.
        let mut speed = agent.speed;
        if levels
            && caught_up.is_none()
            && let Some(ahead) = mesh.walk(snap.y, pos + dir * 0.3)
        {
            let slope = (ahead - snap.y).abs() / 0.3;
            speed /= 1.0 + CLIMB_COST * slope.min(1.0);
        }
        Plan::Move {
            goal,
            step: Step {
                dir,
                speed,
                separation: agent.separation,
                dt: agent_dt,
                caught_up,
            },
        }
    }

    /// Avance dans un passage, ou prend l'échelle si elle est libre (dans l'ordre des agents).
    fn take_passage(&mut self, passages: &mut Passages, dt: f32) -> Plan {
        let snap = self.snap;
        let pos = snap.pos;
        let (agent, path) = (&mut self.agent, &mut self.path);
        let Some(mut crossing) = agent.crossing else {
            let Some(link) = path.links.first() else {
                return Plan::Skip;
            };
            agent.stuck_ticks = 0;
            if passages.ladder_free(&link.link) {
                passages.ladders.push((link.link.key, link.link.from, 0.0));
                agent.crossing = Some(NavCrossing::begin(&link.link));
            } else {
                agent.state = NavState::Climbing;
            }
            return Plan::Skip;
        };
        let agent_dt = dt * snap.ticks as f32;
        let at = Vec3::new(pos.x, snap.y, pos.y);
        let (moved, done) = passages.cross(&mut crossing, at, agent.speed, agent_dt);
        agent.state = match crossing.kind {
            NavLinkKind::Ladder | NavLinkKind::Climb => NavState::Climbing,
            NavLinkKind::Swim => NavState::Swimming,
            NavLinkKind::Jump => NavState::Jumping,
            NavLinkKind::Elevator if crossing.phase == CrossPhase::Queue => NavState::Queuing,
            NavLinkKind::Elevator => NavState::Riding,
        };
        agent.crossing = (!done).then_some(crossing);
        if done {
            // Le chemin reprend au point d'après ; le point d'arrivée est atteint.
            if let Some(link) = path.links.first().copied()
                && link.link.key == crossing.link
            {
                path.links.remove(0);
                path.next = link.at + 2;
            } else {
                path.clear();
            }
            agent.state = NavState::Moving;
        }
        // En file : on avance vers la porte sans pousser.
        let gate = Vec2::new(crossing.from.x, crossing.from.z);
        let gap = pos.distance(gate) - 0.6;
        Plan::Hold {
            step: Step {
                dir: (gate - pos).normalize_or_zero(),
                speed: if gap > 0.0 {
                    agent.speed.max(0.0).min(gap / agent_dt.max(1e-3))
                } else {
                    0.0
                },
                separation: agent.separation,
                dt: agent_dt,
                caught_up: moved.map(|p| (Vec2::new(p.x, p.z), Some(p.y))),
            },
        }
    }

    /// Où l'agent veut aller ce tick, d'après la foule du début du tick.
    fn advance(&self, around: &Around<'_>, sight: &Sight<'_>, index: usize) -> Moved {
        let snap = self.snap;
        let still = Moved {
            new: snap.pos,
            ..Moved::default()
        };
        let (Plan::Hold { step } | Plan::Move { step, .. }) = &self.plan else {
            return still;
        };
        let Some(mesh) = self.mesh else {
            return still;
        };
        if let Some((new, y)) = step.caught_up {
            return Moved {
                new,
                y,
                moved: new.distance(snap.pos),
                ..still
            };
        }
        if sight.yields[index] {
            let (mut velocity, lane, swept) = foresee(
                around.settings,
                mesh,
                (sight.view, sight.currents),
                sight.snaps,
                sight.yields,
                (index, step),
            );
            let jam = if self.path.held_ticks > INSIST_TICKS {
                let way = snap.blocked.unwrap_or(step.dir);
                held_by(sight.grid, sight.snaps, index, way)
            } else {
                Jam::None
            };
            if jam == Jam::Against
                && let Some(aside) = step_aside(sight.grid, sight.snaps, index)
            {
                velocity = aside * step.speed * 0.5;
            }
            return Moved {
                lane,
                swept,
                waits: jam != Jam::None,
                ..walk_to(mesh, &snap, velocity * step.dt, step.speed * step.dt)
            };
        }
        step_agent(
            mesh,
            sight.grid,
            sight.snaps,
            index,
            step.dir,
            step.speed,
            step.separation,
            around.radius + mesh.config().agent_radius + 0.2,
            step.dt,
        )
    }

    /// Applique le déplacement, puis constate l'arrivée ou le blocage.
    fn settle(&mut self, around: &Around<'_>) {
        let snap = self.snap;
        let pos = snap.pos;
        let settings = around.settings;
        let (agent, transform, path) = (&mut self.agent, &mut self.transform, &mut self.path);
        let goal = match self.plan {
            Plan::Skip => {
                // À l'arrêt (sauf si le LOD ne fait que sauter son tour).
                if snap.ticks > 0 && path.velocity != Vec2::ZERO {
                    path.velocity = Vec2::ZERO;
                }
                return;
            }
            Plan::Hold { .. } => None,
            Plan::Move { goal, .. } => Some(goal),
        };
        let Some(mesh) = self.mesh else { return };
        let Moved {
            new,
            y,
            moved,
            lane,
            swept,
            waits,
            rest,
            ..
        } = self.moved;
        // Le pas réel, sans l'arrondi des positions loin du centre.
        let v = new - pos + rest;
        let moved = if rest == Vec2::ZERO {
            moved
        } else {
            v.length()
        };
        path.lane = lane;
        path.swept = swept;
        path.velocity = v / (around.dt * snap.ticks.max(1) as f32);
        let Some(goal) = goal else {
            put(transform, mesh, new, y.unwrap_or(snap.y), rest);
            // Vers l'avant, ou face au passage pour qui grimpe droit.
            let mut v = v;
            if let Some(c) = agent.crossing
                && v.length_squared() < 1e-6
            {
                let (_, facing) = c.gesture();
                v = Vec2::new(facing.x, facing.z);
            }
            if v.length_squared() > 1e-6 {
                transform.rotation.y = (-v.x).atan2(-v.y).to_degrees();
            }
            self.marks.moving = true;
            return;
        };
        let speed = agent.speed.max(0.0);
        // Sur un escalier, on avance moins vite sans être bloqué.
        let slow = if mesh.has_levels() { 0.1 } else { 0.25 };
        if moved < speed * around.dt * snap.ticks as f32 * slow {
            agent.stuck_ticks += 1;
        } else {
            agent.stuck_ticks = 0;
        }
        path.track(new, snap.ticks);
        // Attendre son tour n'est pas être coincé. Un promeneur, lui, change d'idée.
        if waits && self.wander.is_none() {
            path.held_ticks = path.held_ticks.min(INSIST_TICKS + 1);
        }
        if agent.stuck_ticks > 0
            && agent
                .stuck_ticks
                .is_multiple_of(settings.stuck_repath_ticks.max(1))
        {
            // Recalcul du chemin depuis la position actuelle.
            path.clear();
            path.goal = None;
        }
        let height = y.unwrap_or_else(|| mesh.height(new));
        put(transform, mesh, new, height, rest);
        if moved > 1e-4 {
            transform.rotation.y = (-v.x).atan2(-v.y).to_degrees();
        }
        let mut remaining = new.distance(goal);
        // Un chemin effacé pour être recalculé ne dit plus la hauteur : reste la destination.
        let end = path.heights.last().copied().or_else(|| {
            let d = agent.destination.filter(|_| mesh.has_levels())?;
            Some(d.y)
        });
        if let Some(y) = y
            && let Some(end) = end
            && (end - y).abs() > FLOOR_GAP
        {
            // À la verticale du but, mais pas au bon étage.
            remaining = f32::INFINITY;
        }
        // Arrivée, y compris « dans la foule » : bloqué tout près du but.
        let crowded = (agent.stuck_ticks > settings.stuck_repath_ticks || path.insists())
            && remaining < agent.arrive_radius * 4.0 + (around.radius * 2.0 + 0.2);
        if remaining <= agent.arrive_radius || crowded {
            agent.arrivals += 1;
            self.marks.arrived = true;
            agent.stuck_ticks = 0;
            agent.destination = None;
            agent.state = NavState::Arrived;
            path.best_left = 0.0;
            path.stale_ticks = 0;
            path.held_ticks = 0;
            path.clear();
            path.goal = None;
            if let Some(w) = self.wander.as_deref_mut() {
                agent.destination = pick_destination(mesh, w, new, transform.translation.y);
                if agent.destination.is_some() {
                    agent.state = NavState::Moving;
                }
            }
        } else if agent.stuck_ticks >= settings.give_up_ticks
            && path.held_ticks >= settings.give_up_ticks
        {
            self.marks.gave_up = true;
            agent.stuck_ticks = 0;
            path.held_ticks = 0;
            path.clear();
            path.goal = None;
            if let Some(w) = self.wander.as_deref_mut() {
                agent.destination = pick_destination(mesh, w, new, transform.translation.y);
            }
        }
        self.marks.moving = agent.state == NavState::Moving;
    }
}
