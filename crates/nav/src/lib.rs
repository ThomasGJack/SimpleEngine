//! `se_nav` — navigation des PNJ (phase 28).
//!
//! - [`Ground`] : le sol vu par la navigation (hauteur, pente, zones interdites) ;
//!   [`FlatGround`], [`HeightGrid`] en attendant le terrain (`se_terrain`).
//! - [`NavMesh`] : navmesh automatique (cellules → rectangles convexes → portails), A* +
//!   entonnoir, reconstruction locale par tuile quand un obstacle change.
//! - [`FlowField`] / [`FlowCache`] : champs de directions partagés par destination (foules).
//! - Composants [`NavAgent`], [`NavWander`], [`NavObstacle`] et systèmes à pas fixe
//!   ([`install_nav`], [`build_nav_world`]) : 500 PNJ à 20 Hz, déterministe.
//! - Phase 137 : étages lus dans les solides du décor ([`NavSolid`]), échelles et sauts
//!   ([`NavLink`]), portes ([`NavDoor`]), ascenseurs ([`NavElevator`]), tailles d'agent
//!   ([`AgentSize`]).
//! - Phase 139 : évitement anticipé, files d'attente ([`NavQueue`]), groupes ([`NavGroup`]) et
//!   abris au combat ([`NavCover`]).

mod agent;
mod avoid;
mod cover;
mod error;
mod flow;
mod ground;
mod hier;
mod levels;
mod links;
mod mesh;
mod press;
mod rng;
mod shape;
mod social;
mod worn;

pub use agent::{
    AgentSize, CrowdBodies, CrowdBody, CrowdSettings, CrowdStats, EXTERNAL_OBSTACLE_BIT,
    LooseSolids, NavAgent, NavCrowd, NavGroundSource, NavMode, NavObstacle, NavPath, NavState,
    NavWander, NavWorld, PATH_UNIT_M, build_nav_world, build_nav_world_sizes, collect_obstacles,
    crowd_gaps, install_nav, nav_step_agents, nav_sync_obstacles, register_nav_components,
};
pub use cover::{CoverSpot, CoverState, NavCover, find_cover, nav_step_cover};
pub use error::NavError;
pub use flow::{FlowCache, FlowField};
pub use ground::{FlatGround, Ground, HeightGrid};
pub use hier::{DEFAULT_CORRIDOR_CACHE, NavHierarchy, PathCacheStats};
pub use levels::{NavPoint, NavSolid};
pub use links::{
    CrossPhase, DoorMotion, ElevatorPhase, LinkMask, MAX_CABIN, NavAbilities, NavCrossing, NavDoor,
    NavElevator, NavLink, NavLinkDef, NavLinkKind, NavSurface, collect_links, collect_solids,
    jump_flight, jump_position, ladder_position,
};
pub use mesh::{CLIMB_COST, CellRect, NavConfig, NavMesh, NavRoute, NavStats, PolyId, RouteLink};
pub use press::{
    ExitState, NavAlarm, NavExit, NavPress, PressDoor, PressLevel, PressMap, PressSpot,
    PressStance, PressState, PressWorld, nav_step_press, press_door, press_overlap, press_walls,
};
pub use rng::Rng;
pub use shape::{Footprint, ObstacleShape};
pub use social::{
    NavGroup, NavQueue, NavQueueTicket, leave_queue, nav_step_groups, nav_step_queues, queue_places,
};
