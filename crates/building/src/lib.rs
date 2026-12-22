//! Monde modifiable par les joueurs (phase 29) : construction modulaire sur grille
//! (fondations, murs, sols, toits, escaliers, portes, fenêtres), meubles, creuser,
//! planter/récolter, abattre (PV → souche → repousse), propriétés (propriétaire,
//! colocataires, clés).
//!
//! Principes :
//! - **L'état vit dans l'ECS** : chaque objet est une entité avec un [`WorldObject`]
//!   (uid stable) et un composant de nature. [`WorldObjects`] n'est qu'un index reconstruit.
//! - **Serveur autoritaire** : un client, un bot ou une IA envoie une [`BuildRequest`] ;
//!   [`plan`] la valide (soutien, collisions, permissions, coûts) et la transforme en
//!   [`se_command::Command`] (annulable, journalisée).
//! - **Persistance** : [`take_changes`] donne les objets modifiés/supprimés depuis le
//!   dernier lot, [`load_objects`] les recrée au démarrage ([`snapshot`] pour comparer).
//! - **Déterminisme** : la croissance ne dépend que de [`BuildClock`] ([`tick`]).
//! - **Terrain** : creuser crée des [`GroundEdit`] rejoués sur n'importe quel
//!   [`GroundEditor`] ([`HeightGrid`] fourni ; `se_terrain` pourra l'implémenter).

pub mod catalog;
mod components;
mod error;
mod grid;
mod ground;
mod growth;
mod index;
mod objects;
mod request;
mod visual;

use bevy_ecs::world::World;
use se_command::Command;
use se_ecs::{ComponentRegistry, EcsError, SerializedComponents};

pub use components::{
    BuildClock, BuildPiece, BuildRules, COMPONENT_NAMES, Door, Furniture, GroundEdit, Key, Ledger,
    PieceKind, Plant, PlantStage, Property, Rights, Roommate, Tree, TreeState, WorldObject,
    register_building_components,
};
pub use error::BuildError;
pub use grid::{
    Axis, CELL_SIZE, Cell, Edge, FINE_STEP, FOUNDATION_HEIGHT, LEVEL_HEIGHT, MAX_LEVEL, Side, Slot,
    level_of, snap_angle, snap_fine, snap_to_cell, surface_height,
};
pub use ground::{GroundEditor, HeightGrid, dig_falloff, ground_edits, replay_ground_edits};
pub use growth::{advance_growth, stage_at};
pub use index::{FurnitureInfo, ObjectKind, PieceInfo, WorldObjects, slot_of, sync};
pub use objects::{
    LoadReport, META_KIND, META_UID, ObjectData, load_objects, mark_clean, meta_data, object_data,
    snapshot, take_changes,
};
pub use request::{
    Actor, BuildRequest, MAX_PROPERTY_CELLS, Outcome, PLANT_SPACING, Planned, TREE_PLANT_SPACING,
    TREE_SPACING, after_command, apply, furniture_footprint, plan,
};
pub use visual::{CUBE_MODEL, cube_glb, is_solid, piece_visual, refresh_visual, visual_of};

/// Version du format des objets persistés (champ `version` des données).
pub const BUILDING_DATA_VERSION: u32 = 1;

/// Installe le monde modifiable dans `world` : composants enregistrés, index, horloge,
/// règles (si absentes) et registre de matériaux ([`Ledger`], créé par une commande s'il
/// n'existe pas). Idempotent.
///
/// # Errors
/// [`EcsError`] si un autre composant porte déjà un nom du monde modifiable.
pub fn install(world: &mut World, registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    register_building_components(registry)?;
    if !world.contains_resource::<index::ChangeTracker>() {
        let tracker = index::ChangeTracker::new(world);
        world.insert_resource(tracker);
    }
    if !world.contains_resource::<WorldObjects>() {
        world.insert_resource(WorldObjects::default());
    }
    if !world.contains_resource::<BuildClock>() {
        world.insert_resource(BuildClock::default());
    }
    if !world.contains_resource::<BuildRules>() {
        world.insert_resource(BuildRules::default());
    }
    sync(world);
    let has_ledger = world
        .get_resource::<WorldObjects>()
        .is_some_and(|i| i.ledger.is_some());
    if !has_ledger {
        let uid = world
            .get_resource_mut::<WorldObjects>()
            .map_or(1, |mut i| i.allocate_uid());
        let mut components = SerializedComponents::new();
        components.insert("WorldObject".to_owned(), serde_json::json!({ "uid": uid }));
        components.insert(
            "Ledger".to_owned(),
            serde_json::to_value(Ledger::default()).unwrap_or(serde_json::Value::Null),
        );
        let command = Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        };
        // Le registre n'est utile qu'avec les coûts activés : un échec ne bloque pas.
        let _ = command.apply(world, registry);
        sync(world);
    }
    Ok(())
}

/// Indique si le monde modifiable est installé.
#[must_use]
pub fn is_installed(world: &World) -> bool {
    world.contains_resource::<WorldObjects>()
}

/// Un tick du monde modifiable (serveur, 20 Hz) : horloge, croissance, repousse, index.
/// Renvoie le nombre d'objets qui ont changé de stade.
pub fn tick(world: &mut World) -> usize {
    if !is_installed(world) {
        return 0;
    }
    let changed = advance_growth(world);
    sync(world);
    changed
}

/// Marque : le système [`tick`] est déjà dans la boucle à pas fixe du moteur.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Copy)]
struct TickSystemInstalled;

fn tick_system(world: &mut World) {
    tick(world);
}

/// Installe le monde modifiable dans un [`se_core::Engine`] ([`install`]) et ajoute
/// [`tick`] à sa boucle à pas fixe (croissance, repousse, index), une seule fois. C'est ce
/// qu'appellent le serveur et les outils MCP de construction.
///
/// # Errors
/// Voir [`install`].
pub fn install_engine(engine: &mut se_core::Engine) -> Result<(), EcsError> {
    install(&mut engine.world, &mut engine.registry)?;
    if !engine.world.contains_resource::<TickSystemInstalled>() {
        engine.world.insert_resource(TickSystemInstalled);
        engine.add_fixed_systems(tick_system);
    }
    Ok(())
}
