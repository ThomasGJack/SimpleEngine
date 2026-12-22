//! `se_populate` — remplir le monde (phase 28).
//!
//! - [`Kit`] : kit modulaire `.sekit` (JSON versionné) de pièces (murs, toits, arbres…)
//!   dont les modèles `.glb` sont générés par [`default_kit_models`] ([`GlbBuilder`]).
//! - Végétation : placement Poisson disk par règles (pente, altitude, distances) avec
//!   [`scatter`], pinceau d'ajout/retrait ([`brush_add`], [`brush_remove`]), espèces
//!   ([`Species`]) ; fichiers `.seinstances` ([`InstancesFile`]).
//! - Villes procédurales : [`City::generate`] (routes, îlots, parcelles, bâtiments du kit,
//!   parcs, places), converties en entités par [`City::entities`] (obstacles de navigation
//!   compris).
//! - Immeubles à étages (phase 137) : [`Tower`] (dalles, escalier, ascenseur, portes).
//! - Circulation (phase 65) : [`TrafficSim`] (voitures, feux, avions en circuit) et le
//!   système [`traffic_step`] ([`install_traffic`]).
//!
//! Tout se pose dans l'ECS via `Command` (voir les outils MCP `city_generate`,
//! `vegetation_scatter`, `vegetation_brush`).

mod city;
mod error;
mod glb;
mod kit;
mod tower;
mod traffic;
mod vegetation;

use se_ecs::{ComponentRegistry, EcsError};

pub use city::{
    Block, BlockKind, City, CityParams, CityPiece, Landmark, Prop, Rect, Road, SIDEWALK_HEIGHT,
    city_ground, placement_components,
};
pub use error::PopulateError;
pub use glb::{GlbBuilder, MeshPart};
pub use kit::{
    BuildingPlan, DEFAULT_KIT_DIR, KIT_EXTENSION, KIT_VERSION, Kit, KitPiece, PieceKind, Placement,
    Side, Style, assemble_building, default_kit, default_kit_models,
};
pub use tower::{Tower, TowerParams, TowerPart, TowerPartKind};
pub use traffic::{
    Aircraft, Axis, CAR_HEIGHT, CAR_LENGTH, CROSSWALK, Car, Flight, LIGHT_CYCLE, Light, Pedestrian,
    Pose, Street, TrafficCar, TrafficNetwork, TrafficParams, TrafficSim, TrafficStats,
    install_traffic, traffic_step,
};
pub use vegetation::{
    Brush, Exclusions, INSTANCES_EXTENSION, INSTANCES_VERSION, Instance, InstanceGroup,
    InstancesFile, ScatterRules, Species, Vegetation, brush_add, brush_remove, default_species,
    scatter,
};

/// Enregistre les composants de peuplement (`CityPiece`, `Landmark`, `Vegetation`) et
/// ceux de la navigation. Sans effet s'ils le sont déjà.
///
/// # Errors
/// Erreur du registre.
pub fn register_populate_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    se_nav::register_nav_components(registry)?;
    if !registry.contains("CityPiece") {
        registry.register::<CityPiece>("CityPiece")?;
    }
    if !registry.contains("Landmark") {
        registry.register::<Landmark>("Landmark")?;
    }
    if !registry.contains("Vegetation") {
        registry.register::<Vegetation>("Vegetation")?;
    }
    Ok(())
}
