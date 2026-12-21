//! `se_core` — cœur de SimpleEngine : boucle à pas fixe, temps, scènes.
//!
//! Phase 2 : [`Engine`] (monde `bevy_ecs` + logique à pas fixe), [`FixedClock`],
//! lecture/écriture des scènes `.sescene`, interpolation du rendu et mode headless.

mod animation;
mod engine;
mod error;
pub mod fs;
mod headless;
mod interpolation;
mod prefab;
mod scene;
mod time;

pub use animation::advance_animators;
pub use engine::{DEFAULT_TICK_RATE, Engine, FixedStep, PressedKeys, Tick, advance_environment};
pub use error::CoreError;
pub use fs::write_atomic;
pub use headless::{HeadlessOptions, HeadlessReport, run_headless};
pub use interpolation::{
    PreviousTransform, PreviousTransform3d, interpolated_transform, interpolated_transform3d,
    snapshot_previous_transforms,
};
pub use prefab::{
    PREFAB_EXTENSION, PREFAB_VERSION, Placement, PrefabEntity, PrefabFile, ResolvedEntity,
    load_prefab, merge_patch, place, resolve_prefab, resolve_prefab_file,
};
pub use scene::{
    SCENE_EXTENSION, SCENE_VERSION, SceneEntity, SceneFile, SceneOrder, load_scene, load_scene_str,
    save_scene, scene_entities, scene_to_string, world_to_scene,
};
pub use time::FixedClock;

/// Nom du moteur, utilisé dans les logs et les titres de fenêtre.
pub const ENGINE_NAME: &str = "SimpleEngine";

/// Version du moteur (celle du workspace Cargo).
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_identity_is_set() {
        assert_eq!(ENGINE_NAME, "SimpleEngine");
        assert!(!ENGINE_VERSION.is_empty());
    }
}
