//! `se_nav` — navigation des PNJ (phase 28).
//!
//! - [`Ground`] : le sol vu par la navigation (hauteur, pente, zones interdites) ;
//!   [`FlatGround`], [`HeightGrid`] en attendant le terrain (`se_terrain`).
//! - [`NavMesh`] : navmesh automatique (cellules → rectangles convexes → portails), A* +
//!   entonnoir, reconstruction locale par tuile quand un obstacle change.
//! - [`FlowField`] / [`FlowCache`] : champs de directions partagés par destination (foules).
//! - Composants [`NavAgent`], [`NavWander`], [`NavObstacle`] et systèmes à pas fixe
//!   ([`install_nav`], [`build_nav_world`]) : 500 PNJ à 20 Hz, déterministe.

mod agent;
mod error;
mod flow;
mod ground;
mod hier;
mod mesh;
mod rng;
mod shape;

pub use agent::{
    CrowdSettings, CrowdStats, EXTERNAL_OBSTACLE_BIT, NavAgent, NavGroundSource, NavMode,
    NavObstacle, NavPath, NavState, NavWander, NavWorld, build_nav_world, collect_obstacles,
    install_nav, nav_step_agents, nav_sync_obstacles, register_nav_components,
};
pub use error::NavError;
pub use flow::{FlowCache, FlowField};
pub use ground::{FlatGround, Ground, HeightGrid};
pub use hier::{DEFAULT_CORRIDOR_CACHE, NavHierarchy, PathCacheStats};
pub use mesh::{CellRect, NavConfig, NavMesh, NavRoute, NavStats, PolyId};
pub use rng::Rng;
pub use shape::{Footprint, ObstacleShape};
