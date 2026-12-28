//! Le sol usé par l'eau ou creusé par les engins, vu par la navigation : une berge qui s'en va
//! ferme son passage, un banc qui sort de l'eau en ouvre un.

use std::sync::Arc;

use glam::Vec2;
use se_ecs::prelude::{QueryState, Resource};
use se_ecs::world::World;
use se_terrain::TerrainWear;

use crate::agent::NavWorld;
use crate::ground::Ground;

/// Ticks entre deux regards sur l'usure.
const EVERY: u32 = 40;
/// Changement du sol qui ne change aucun chemin (m).
const CRUMB: f32 = 0.1;

/// Un terrain et ce que le jeu lui a fait.
struct Worn {
    base: Arc<dyn Ground>,
    wear: TerrainWear,
}

impl Ground for Worn {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.base.height(x, z) + self.wear.at(x, z)
    }

    fn is_blocked(&self, x: f32, z: f32) -> bool {
        self.base.is_blocked_raised(x, z, self.wear.at(x, z))
    }

    fn follows_wear(&self) -> bool {
        true
    }
}

/// Ce que la navigation sait de l'usure.
#[derive(Resource, Default)]
pub(crate) struct WornNav {
    clock: u32,
    /// Gardée d'un regard à l'autre : la créer alloue, même sans terrain usé.
    query: Option<QueryState<&'static TerrainWear>>,
    /// Terrain de l'auteur, et version du navmesh qui en est né.
    base: Option<Arc<dyn Ground>>,
    seen: TerrainWear,
    /// Révision de l'usure au dernier regard.
    revision: u64,
}

/// Relit le sol là où il a changé, tuile par tuile.
pub(crate) fn sync_wear(world: &mut World) {
    let mut state = world.remove_resource::<WornNav>().unwrap_or_default();
    state.clock += 1;
    if state.clock.is_multiple_of(EVERY) {
        look(world, &mut state);
    }
    world.insert_resource(state);
}

fn look(world: &mut World, state: &mut WornNav) {
    let query = (state.query).get_or_insert_with(|| world.query::<&TerrainWear>());
    // Une copie ne coûte que des pointeurs : les carreaux sont partagés.
    let worn = (query.iter(world).find(|w| !w.is_empty()))
        .filter(|w| w.revision() != state.revision)
        .cloned();
    let Some(worn) = worn else { return };
    let Some(mut nav) = world.get_resource_mut::<NavWorld>() else {
        return;
    };
    let ground = nav.mesh.ground();
    if !ground.follows_wear() {
        return;
    }
    if state.base.is_none() || state.seen.is_empty() {
        state.base = Some(ground.clone());
        state.seen = TerrainWear::new(worn.spacing(), worn.origin());
    }
    let Some(base) = state.base.clone() else {
        return;
    };
    let mut changed: Vec<(Vec2, Vec2)> = Vec::new();
    for (key, tile) in worn.tiles() {
        let known = state.seen.tile(key).map(|t| &t.rise);
        let moved = (tile.rise.iter().enumerate())
            .any(|(i, rise)| (rise - known.map_or(0.0, |k| k[i])).abs() > CRUMB);
        if moved {
            state.seen.set_tile(key, tile.rise);
            changed.push(worn.bounds(key));
        }
    }
    state.revision = worn.revision();
    if changed.is_empty() {
        return;
    }
    let ground: Arc<dyn Ground> = Arc::new(Worn {
        base,
        wear: state.seen.clone(),
    });
    let nav = &mut *nav;
    let mut dirty = std::collections::BTreeSet::new();
    for mesh in nav.meshes_mut() {
        dirty.extend(mesh.change_ground(ground.clone(), &changed));
    }
    nav.dirty_tiles.extend(dirty);
}
