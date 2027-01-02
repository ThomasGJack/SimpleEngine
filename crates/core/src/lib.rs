//! `se_core` — cœur de SimpleEngine : boucle à pas fixe, temps, scènes.
//!
//! Phase 2 : [`Engine`] (monde ECS + logique à pas fixe), [`FixedClock`],
//! lecture/écriture des scènes `.sescene`, interpolation du rendu et mode headless.

mod animation;
mod asset_ids;
pub mod beside;
pub mod blades;
mod cell_map;
mod ecs_bench;
mod effects;
mod engine;
mod error;
mod faults;
pub mod fs;
pub mod glb_objects;
mod headless;
mod interpolation;
mod memory;
mod migrate;
mod missing;
mod ordering;
mod par;
mod prefab;
mod profile;
mod scene;
mod session;
mod sim_lod;
mod time;

pub use animation::advance_animators;
pub use asset_ids::{
    ASSET_ID_PREFIX, ASSET_INDEX_FILE, AssetChange, AssetIndex, AssetMeta, AssetScan, ImportOutput,
    ImportRecord, ImportSettings, IndexEntry, META_EXTENSION, META_VERSION, ScannedAsset,
    asset_filter, asset_path, content_hash, declared_asset, forget_asset_index, is_asset_id,
    is_tracked, meta_path, register_asset_root, scan_assets,
};
pub use cell_map::{CellHasher, CellMap};
pub use ecs_bench::{EcsBenchLine, ecs_bench, ecs_bench_here};
pub use effects::effect_time;
pub use engine::{
    DEFAULT_TICK_RATE, Engine, FixedStep, GamePaused, GameSpeed, KnownComponents, MousePoint,
    PauseWhen, PressedKeys, SystemStatus, Tick, advance_environment,
};
pub use error::CoreError;
pub use faults::{SystemFault, SystemFaults, non_send_scope};
pub use fs::{read_text, write_atomic};
pub use headless::{HeadlessOptions, HeadlessReport, run_headless};
pub use interpolation::{
    PreviousTransform, PreviousTransform3d, ShownPose, interpolated_transform,
    interpolated_transform3d, show_at, show_now, snapshot_previous_transforms,
};
pub use memory::{
    AllocCounters, AllocProbe, ComponentMemory, MemoryReport, alloc_counters,
    alloc_probe_installed, memory_report, set_alloc_probe,
};
pub use migrate::{
    ApplyStep, FileKind, MigrationStep, Upgrade, for_each_component, upgrade, upgrade_text,
};
pub use missing::{MissingAssets, missing_asset_message, similar_assets};
pub use ordering::{ParallelSystems, TickPlan};
#[cfg(not(target_arch = "wasm32"))]
pub use par::start_workers;
pub use par::{
    chosen_worker_threads, par_aside, par_beside, par_fill, par_for_each_mut, par_join, par_map,
    par_map_with_help, set_beside_threads, set_worker_threads, worker_threads,
};
pub use prefab::{
    PART_REF, PREFAB_EXTENSION, PREFAB_VERSION, Placement, PrefabEntity, PrefabFile, PrefabSetting,
    ResolvedEntity, load_prefab, merge_patch, place, prefab_files, prefab_settings, resolve_prefab,
    resolve_prefab_file, resolve_with,
};
pub use profile::{PROFILE_WINDOW, StageStats, TickProfile, TickProfileReport, short_system_name};
pub use scene::{
    Derived, SCENE_EXTENSION, SCENE_VERSION, SceneEntity, SceneFile, SceneLoads, SceneOrder,
    load_scene, load_scene_keeping, load_scene_str, load_scene_str_keeping, load_scene_with_ids,
    parent_id, resolve_scene_ids, resolve_scene_links, restore_scene_str, save_scene,
    scene_entities, scene_entities_with, scene_of_entities, scene_to_string, scene_with_ids,
    set_parent_id, sprites_in_order, world_snapshot, world_to_scene,
};
pub use session::{
    DEFAULT_SESSION_TICKS, Divergence, Fingerprint, RecordingStatus, ReplayOptions,
    SESSION_EXTENSION, SESSION_VERSION, Session, SessionChange, SessionEntity, SessionHooks,
    SessionReport, SessionTick, StartPoint, world_fingerprint,
};
pub use sim_lod::{
    SimLod, SimLodCache, SimLodConfig, SimLodStats, SimViewer, sim_ticks, update_sim_lod,
};
pub use time::FixedClock;

/// Nom du moteur, utilisé dans les logs et les titres de fenêtre.
pub const ENGINE_NAME: &str = "SimpleEngine";

/// Version du moteur (celle du workspace Cargo).
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Fichiers d'un jeu qu'un navigateur peut télécharger : images, modèles 3D, terrains, sons,
/// écrans et polices. Les scripts et les réglages du serveur n'en font pas partie.
pub const WEB_ASSET_EXTENSIONS: [&str; 9] = [
    "png",
    "glb",
    "setree",
    "seterrain",
    "serelief",
    "ogg",
    "wav",
    "seui",
    "ttf",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_identity_is_set() {
        assert_eq!(ENGINE_NAME, "SimpleEngine");
        assert!(!ENGINE_VERSION.is_empty());
    }
}
