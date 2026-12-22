//! LOD de simulation (phase 99, Élan 2) : les entités loin des joueurs sont simulées
//! moins souvent.
//!
//! Une entité qui porte [`SimLod`] reçoit, selon sa distance au [`SimViewer`] le plus
//! proche, une période de simulation : 20 Hz près, 10 / 5 / 1 Hz plus loin, gel au-delà de
//! [`SimLodConfig::freeze`]. Les systèmes (navigation, animation, véhicules, mini vies…)
//! lisent [`SimLod::ticks`] : `0` = rien à faire ce tick, `n` = simuler `n` ticks d'un coup
//! (rattrapage du temps écoulé depuis le dernier passage).
//!
//! Déterministe : la période ne dépend que des positions et du numéro de tick, la phase
//! (décalage qui étale la charge) est tirée de l'entité au premier passage puis sauvegardée.
//! Sans [`SimLodConfig`] (ou `enabled = false`) ni [`SimViewer`], tout tourne à pleine
//! fréquence.

use std::collections::HashMap;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{QueryState, With};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::{World, WorldId};
use glam::Vec2;
use se_ecs::{Transform, Transform3d};
use serde::{Deserialize, Serialize};

use crate::Tick;

/// Marque une entité dont la position compte pour le LOD de simulation (joueur, caméra
/// d'observateur, zone toujours active). Position : `Transform3d` (x, z) ou `Transform` (x, y).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimViewer {}

/// Fréquence de simulation d'une entité, écrite par le moteur au début de chaque tick.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimLod {
    /// Décalage (en ticks) qui étale les passages des entités lointaines. `0` : tiré de
    /// l'entité au premier passage.
    pub phase: u32,
    /// Période en ticks (1 = chaque tick, 20 = 1 Hz à 20 Hz, 0 = gelée). Écrit par le moteur.
    #[serde(skip)]
    period: u32,
    /// Tick du dernier passage.
    #[serde(skip)]
    last_run: u64,
    /// Ticks à simuler ce tick (0 = attendre).
    #[serde(skip)]
    ticks: u32,
    /// Déjà vu par le moteur (sinon : premier passage, rien à rattraper).
    #[serde(skip)]
    assigned: bool,
}

impl SimLod {
    /// LOD avec un décalage choisi (par exemple l'`EntityId`, stable d'une partie à l'autre).
    #[must_use]
    pub fn with_phase(seed: u64) -> Self {
        Self {
            phase: phase_of(seed),
            ..Self::default()
        }
    }

    /// Nombre de ticks à simuler ce tick : `0` = rien à faire, `1` = pas normal, `n` = `n`
    /// ticks d'un coup (rattrapage). Avant le premier passage du moteur : `1`.
    #[must_use]
    pub fn ticks(&self) -> u32 {
        if self.assigned { self.ticks } else { 1 }
    }

    /// Période actuelle en ticks (1 = pleine fréquence, 0 = gelée).
    #[must_use]
    pub fn period(&self) -> u32 {
        if self.assigned { self.period } else { 1 }
    }

    /// Fréquence actuelle en Hz pour un tick de `tick_rate` Hz (0 = gelée).
    #[must_use]
    pub fn hz(&self, tick_rate: f32) -> f32 {
        match self.period() {
            0 => 0.0,
            p => tick_rate / p as f32,
        }
    }

    /// Pas de temps à simuler ce tick (`ticks() × dt`).
    #[must_use]
    pub fn dt(&self, dt: f32) -> f32 {
        self.ticks() as f32 * dt
    }
}

/// Ticks à simuler pour une entité sans LOD (`1`) ou avec.
#[must_use]
pub fn sim_ticks(lod: Option<&SimLod>) -> u32 {
    lod.map_or(1, SimLod::ticks)
}

/// Réglages du LOD de simulation (ressource ECS).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimLodConfig {
    /// LOD actif. Sinon : tout à pleine fréquence.
    pub enabled: bool,
    /// En deçà (m) : pleine fréquence (20 Hz).
    pub near: f32,
    /// En deçà : une fois sur 2 (10 Hz).
    pub mid: f32,
    /// En deçà : une fois sur 4 (5 Hz).
    pub far: f32,
    /// En deçà : une fois par seconde ; au-delà : gelée.
    pub freeze: f32,
    /// Période (ticks) au-delà de `far` et en deçà de `freeze` (20 = 1 Hz à 20 Hz).
    pub slow_period: u32,
    /// Les distances sont recalculées tous les `reassign_every` ticks.
    pub reassign_every: u32,
    /// Rattrapage maximal en ticks (au-delà, le temps est perdu).
    pub max_catch_up: u32,
    /// Sans aucun `SimViewer` : geler tout (`true`) ou tout simuler (`false`, défaut).
    pub freeze_without_viewers: bool,
    /// Taille (m) des cases de la grille de distances (erreur maximale ≈ diagonale).
    pub cell: f32,
}

impl Default for SimLodConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            near: 60.0,
            mid: 150.0,
            far: 300.0,
            freeze: 1000.0,
            slow_period: 20,
            reassign_every: 10,
            max_catch_up: 100,
            freeze_without_viewers: false,
            cell: 25.0,
        }
    }
}

impl SimLodConfig {
    /// Période (ticks) à la distance `d` du joueur le plus proche (0 = gelée).
    #[must_use]
    pub fn period_at(&self, d: f32) -> u32 {
        if d < self.near {
            1
        } else if d < self.mid {
            2
        } else if d < self.far {
            4
        } else if d < self.freeze {
            self.slow_period.max(1)
        } else {
            0
        }
    }
}

/// Compteurs du dernier tick (ressource ECS, pour `get_tick_profile` et les bancs).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SimLodStats {
    /// Entités avec `SimLod`.
    pub entities: u32,
    /// Entités simulées ce tick.
    pub simulated: u32,
    /// Entités gelées.
    pub frozen: u32,
    /// Répartition par période : 1, 2, 4, lente.
    pub by_period: [u32; 4],
    /// Joueurs (`SimViewer`).
    pub viewers: u32,
}

/// Mélangeur 64 bits (splitmix) : phase stable tirée d'une graine.
fn phase_of(seed: u64) -> u32 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    // Bits de poids fort (0 est réservé à « pas encore tiré »).
    match ((z ^ (z >> 31)) >> 32) as u32 {
        0 => 1,
        p => p,
    }
}

fn flat_position(t3: Option<&Transform3d>, t2: Option<&Transform>) -> Option<Vec2> {
    t3.map(|t| Vec2::new(t.translation.x, t.translation.z))
        .or_else(|| t2.map(|t| t.translation))
}

/// Distance minimale entre un point et une case de la grille.
fn cell_distance(viewer: Vec2, cell: (i32, i32), size: f32) -> f32 {
    let min = Vec2::new(cell.0 as f32, cell.1 as f32) * size;
    let max = min + Vec2::splat(size);
    viewer.clamp(min, max).distance(viewer)
}

type LodQuery = QueryState<(
    Entity,
    &'static mut SimLod,
    Option<&'static Transform3d>,
    Option<&'static Transform>,
    Option<&'static se_ecs::EntityId>,
)>;
type ViewerQuery =
    QueryState<(Option<&'static Transform3d>, Option<&'static Transform>), With<SimViewer>>;

/// Requêtes et tampons de [`update_sim_lod`] gardés d'un tick à l'autre (le moteur en
/// garde un : aucune allocation par tick une fois chaud, hors réaffectation des périodes).
#[derive(Default)]
pub struct SimLodCache {
    queries: Option<(WorldId, LodQuery, ViewerQuery)>,
    viewers: Vec<Vec2>,
    cells: Vec<(i32, i32)>,
    periods: HashMap<(i32, i32), u32>,
}

/// Étape intégrée au tick (avant les systèmes) : recalcule les périodes si besoin et
/// marque les entités à simuler ce tick. No-op sans entité `SimLod`.
pub fn update_sim_lod(world: &mut World) {
    SimLodCache::default().update(world);
}

impl SimLodCache {
    /// Comme [`update_sim_lod`], en réutilisant les requêtes et tampons.
    pub fn update(&mut self, world: &mut World) {
        let world_id = world.id();
        let (_, mut query, mut viewer_query) = match self.queries.take() {
            Some(q) if q.0 == world_id => q,
            _ => (world_id, world.query(), world.query_filtered()),
        };
        self.run(world, &mut query, &mut viewer_query);
        self.queries = Some((world_id, query, viewer_query));
    }

    fn run(&mut self, world: &mut World, query: &mut LodQuery, viewer_query: &mut ViewerQuery) {
        let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
        let config = world
            .get_resource::<SimLodConfig>()
            .copied()
            .unwrap_or(SimLodConfig {
                enabled: false,
                ..SimLodConfig::default()
            });
        // Rien à faire sans entité LOD (cas courant) : on ne lit même pas les joueurs.
        if query.iter(world).next().is_none() {
            return;
        }
        let reassign =
            config.enabled && tick.is_multiple_of(u64::from(config.reassign_every.max(1)));
        let viewers = &mut self.viewers;
        let periods = &mut self.periods;
        if reassign {
            viewers.clear();
            viewers.extend(
                viewer_query
                    .iter(world)
                    .filter_map(|(t3, t2)| flat_position(t3, t2)),
            );
            // Période par case occupée : distance de la case au joueur le plus proche
            // (minorée, donc jamais plus lente que la vraie distance ne le voudrait).
            let size = config.cell.max(1.0);
            let cells = &mut self.cells;
            cells.clear();
            cells.extend(
                query
                    .iter(world)
                    .filter_map(|(_, _, t3, t2, _)| flat_position(t3, t2))
                    .map(|p| ((p.x / size).floor() as i32, (p.y / size).floor() as i32)),
            );
            cells.sort_unstable();
            cells.dedup();
            let viewers_ref = &*viewers;
            let computed = crate::par_map(cells, 64, |_, &cell| {
                let d = viewers_ref
                    .iter()
                    .map(|v| cell_distance(*v, cell, size))
                    .fold(f32::INFINITY, f32::min);
                if d.is_finite() {
                    config.period_at(d)
                } else if config.freeze_without_viewers {
                    0
                } else {
                    1
                }
            });
            periods.clear();
            periods.extend(cells.iter().copied().zip(computed));
        }
        let size = config.cell.max(1.0);
        let mut stats = world
            .get_resource::<SimLodStats>()
            .copied()
            .unwrap_or_default();
        if reassign {
            stats.viewers = viewers.len() as u32;
        }
        stats.entities = 0;
        stats.simulated = 0;
        stats.frozen = 0;
        stats.by_period = [0; 4];
        for (entity, mut lod, t3, t2, id) in query.iter_mut(world) {
            let lod = &mut *lod;
            if !lod.assigned {
                lod.assigned = true;
                if lod.phase == 0 {
                    // Le numéro de scène reste le même d'une partie à l'autre.
                    lod.phase = phase_of(id.map_or(entity.to_bits(), |id| id.0));
                }
                lod.period = 1;
                lod.last_run = tick.saturating_sub(1);
            }
            if !config.enabled {
                lod.period = 1;
            } else if reassign {
                let period = flat_position(t3, t2).map_or(1, |p| {
                    let cell = ((p.x / size).floor() as i32, (p.y / size).floor() as i32);
                    periods.get(&cell).copied().unwrap_or(1)
                });
                if lod.period == 0 && period != 0 {
                    // Dégel : le temps passé gelé est perdu.
                    lod.last_run = tick.saturating_sub(1);
                }
                lod.period = period;
            }
            stats.entities += 1;
            lod.ticks = match lod.period {
                0 => {
                    stats.frozen += 1;
                    0
                }
                p => {
                    stats.by_period[match p {
                        1 => 0,
                        2 => 1,
                        3 | 4 => 2,
                        _ => 3,
                    }] += 1;
                    if (tick + u64::from(lod.phase)).is_multiple_of(u64::from(p)) {
                        let elapsed = tick.saturating_sub(lod.last_run).max(1);
                        lod.last_run = tick;
                        elapsed.min(u64::from(config.max_catch_up.max(1))) as u32
                    } else {
                        0
                    }
                }
            };
            if lod.ticks > 0 {
                stats.simulated += 1;
            }
        }
        match world.get_resource_mut::<SimLodStats>() {
            Some(mut current) => *current = stats,
            None => world.insert_resource(stats),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Engine;

    fn engine() -> Engine {
        let mut engine = Engine::new(20.0).unwrap();
        engine.world.insert_resource(SimLodConfig::default());
        engine
    }

    fn total_ticks(engine: &mut Engine, entity: Entity, n: u64) -> (u64, u32) {
        let mut sum = 0;
        let mut runs = 0;
        for _ in 0..n {
            engine.tick();
            let t = engine.world.get::<SimLod>(entity).unwrap().ticks();
            sum += u64::from(t);
            runs += u32::from(t > 0);
        }
        (sum, runs)
    }

    #[test]
    fn near_runs_every_tick_far_runs_rarely_but_catches_up() {
        let mut engine = engine();
        engine
            .world
            .spawn((SimViewer::default(), Transform3d::from_xyz(0.0, 0.0, 0.0)));
        let near = engine
            .world
            .spawn((SimLod::with_phase(1), Transform3d::from_xyz(10.0, 0.0, 0.0)))
            .id();
        let mid = engine
            .world
            .spawn((
                SimLod::with_phase(2),
                Transform3d::from_xyz(100.0, 0.0, 0.0),
            ))
            .id();
        let slow = engine
            .world
            .spawn((
                SimLod::with_phase(3),
                Transform3d::from_xyz(500.0, 0.0, 0.0),
            ))
            .id();
        let frozen = engine
            .world
            .spawn((
                SimLod::with_phase(4),
                Transform3d::from_xyz(5000.0, 0.0, 0.0),
            ))
            .id();
        engine.run_ticks(20);
        let (sum, runs) = total_ticks(&mut engine, near, 200);
        assert_eq!((sum, runs), (200, 200));
        let (sum, runs) = total_ticks(&mut engine, mid, 200);
        assert_eq!((sum, runs), (200, 100));
        let (sum, runs) = total_ticks(&mut engine, slow, 200);
        assert_eq!((sum, runs), (200, 10));
        let (sum, _) = total_ticks(&mut engine, frozen, 200);
        assert_eq!(sum, 0);
        let stats = *engine.world.resource::<SimLodStats>();
        assert_eq!((stats.entities, stats.frozen, stats.viewers), (4, 1, 1));
    }

    #[test]
    fn without_viewer_or_config_everything_runs() {
        let mut engine = Engine::new(20.0).unwrap();
        let e = engine
            .world
            .spawn((SimLod::default(), Transform3d::from_xyz(5000.0, 0.0, 0.0)))
            .id();
        assert_eq!(total_ticks(&mut engine, e, 30), (30, 30));
        engine.world.insert_resource(SimLodConfig::default());
        assert_eq!(total_ticks(&mut engine, e, 30), (30, 30));
    }

    #[test]
    fn thaw_does_not_catch_up_frozen_time_and_speedup_keeps_total() {
        let mut engine = engine();
        let viewer = engine
            .world
            .spawn((SimViewer::default(), Transform3d::from_xyz(0.0, 0.0, 0.0)))
            .id();
        let e = engine
            .world
            .spawn((
                SimLod::with_phase(9),
                Transform3d::from_xyz(2000.0, 0.0, 0.0),
            ))
            .id();
        engine.run_ticks(40);
        assert_eq!(engine.world.get::<SimLod>(e).unwrap().period(), 0);
        // Le joueur s'approche : l'entité repart sans rattraper le temps gelé.
        engine
            .world
            .get_mut::<Transform3d>(viewer)
            .unwrap()
            .translation
            .x = 1500.0;
        let (sum, _) = total_ticks(&mut engine, e, 100);
        assert!(sum <= 100, "{sum}");
        assert_eq!(engine.world.get::<SimLod>(e).unwrap().period(), 20);
        // Puis tout près : pleine fréquence, le temps simulé suit le temps réel.
        engine
            .world
            .get_mut::<Transform3d>(viewer)
            .unwrap()
            .translation
            .x = 1990.0;
        engine.run_ticks(10);
        let (sum, runs) = total_ticks(&mut engine, e, 50);
        assert_eq!((sum, runs), (50, 50));
    }
}
