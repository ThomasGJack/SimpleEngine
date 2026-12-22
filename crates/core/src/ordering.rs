//! Phase 112 : systèmes sans conflit exécutés en parallèle, toujours avec le même résultat.
//!
//! `bevy_ecs` connaît les composants et ressources que chaque système lit et écrit. Deux
//! systèmes qui ne se gênent pas peuvent tourner en même temps ; son exécuteur parallèle
//! laisse en revanche libre l'ordre de deux systèmes qui se gênent. `FixedOrder` ferme cette
//! porte : à la construction de l'ordonnancement, chaque paire en conflit reçoit un ordre,
//! celui des ajouts (sauf contrainte explicite). Il reste deux libertés, sans effet sur le
//! résultat : quel fil lance quoi, et quand.
//!
//! Les commandes (`Commands`) sont appliquées dans l'ordre des systèmes, avant que commence tout
//! système ajouté après celui qui les émet. Deux systèmes qui en émettent ne tournent donc
//! jamais ensemble : sinon les entités qu'ils créent se partageraient les numéros selon le fil
//! le plus rapide.
//!
//! Un système exclusif (`&mut World`) est en conflit avec tous les autres : il tourne seul.

use std::collections::{HashMap, HashSet};

use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::graph::{DiGraph, Direction};
use bevy_ecs::schedule::{
    FlattenedDependencies, NodeId, ScheduleBuildError, ScheduleBuildPass, ScheduleGraph, SystemKey,
    SystemSetKey,
};
use bevy_ecs::system::System;
use bevy_ecs::world::World;

use crate::profile::short_system_name;

/// Nom, dans `bevy_ecs`, des points où les commandes sont appliquées.
pub(crate) const SYNC_POINT: &str = "apply_deferred";

/// Quand lancer en même temps les systèmes sans conflit. Ne change jamais le résultat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParallelSystems {
    /// Dès que le gain attendu dépasse le coût de la répartition (défaut).
    #[default]
    Auto,
    /// Dès que deux systèmes le permettent.
    Always,
    /// Jamais : un système après l'autre.
    Never,
}

/// Plan du tick (ressource ECS) : les systèmes d'une même vague peuvent tourner ensemble.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct TickPlan {
    /// Noms courts des systèmes de chaque vague, dans l'ordre d'exécution.
    pub waves: Vec<Vec<String>>,
    /// Les systèmes sans conflit tournent en ce moment en parallèle.
    pub parallel: bool,
}

impl TickPlan {
    /// Au moins deux systèmes peuvent tourner en même temps.
    #[must_use]
    pub fn has_parallel_work(&self) -> bool {
        self.waves.iter().any(|w| w.len() > 1)
    }
}

/// Première passe de construction, avant celle de `bevy_ecs` qui pose les points où les
/// commandes sont appliquées : donne un ordre à chaque paire de systèmes en conflit.
#[derive(Debug)]
pub(crate) struct FixedOrder;

/// `a`, ajouté avant `b`, doit être fini quand `b` commence.
fn ordered(graph: &ScheduleGraph, a: SystemKey, b: SystemKey) -> bool {
    let (Some(sa), Some(sb)) = (graph.systems.get(a), graph.systems.get(b)) else {
        return true;
    };
    // Les commandes d'un système peuvent toucher à tout : les suivants attendent qu'elles
    // soient appliquées.
    sa.system().has_deferred()
        || sa.access().is_exclusive()
        || sb.access().is_exclusive()
        || !sa.access().is_compatible(sb.access())
        // Une condition (`run_if`) lit le monde elle aussi : par prudence, un système sous
        // condition garde sa place.
        || graph.systems.has_conditions(a)
        || graph.systems.has_conditions(b)
}

/// Ordre d'ajout, sauf contrainte explicite (`before`, `chain`…).
fn insertion_order(graph: &ScheduleGraph, dependencies: &DiGraph<SystemKey>) -> Vec<SystemKey> {
    let mut waiting: Vec<(SystemKey, usize)> = graph
        .systems
        .iter()
        .map(|(key, ..)| key)
        .filter(|key| dependencies.contains_node(*key))
        .map(|key| {
            let before = dependencies.neighbors_directed(key, Direction::Incoming);
            (key, before.count())
        })
        .collect();
    let mut order = Vec::with_capacity(waiting.len());
    // Toujours le plus ancien système dont tous les prédécesseurs sont placés.
    while let Some(i) = waiting.iter().position(|(_, before)| *before == 0) {
        let (key, _) = waiting.remove(i);
        order.push(key);
        for next in dependencies.neighbors(key) {
            if let Some((_, before)) = waiting.iter_mut().find(|(k, _)| *k == next) {
                *before = before.saturating_sub(1);
            }
        }
    }
    order
}

impl ScheduleBuildPass for FixedOrder {
    type EdgeOptions = ();

    fn add_dependency(&mut self, _: NodeId, _: NodeId, _: Option<&()>) {}

    fn collapse_set(
        &mut self,
        _: SystemSetKey,
        _: &indexmap::IndexSet<SystemKey, bevy_platform::hash::FixedHasher>,
        _: &DiGraph<NodeId>,
    ) -> impl Iterator<Item = (NodeId, NodeId)> {
        std::iter::empty()
    }

    fn build(
        &mut self,
        _: &mut World,
        graph: &mut ScheduleGraph,
        mut dependencies: FlattenedDependencies<'_>,
    ) -> Result<(), ScheduleBuildError> {
        // Signale une boucle de contraintes avec le message de bevy.
        dependencies
            .toposort()
            .map_err(ScheduleBuildError::FlatDependencySort)?;
        let order = insertion_order(graph, dependencies.graph());
        for (i, a) in order.iter().enumerate() {
            for b in &order[i + 1..] {
                if ordered(graph, *a, *b) {
                    dependencies.add_edge(*a, *b);
                }
            }
        }
        Ok(())
    }
}

/// Seconde passe, après la pose des points d'application des commandes : les systèmes qui
/// n'attendent pas un tel point le précèdent. Dresse aussi le [`TickPlan`].
#[derive(Debug)]
pub(crate) struct FixedSync {
    /// `false` : tous les systèmes l'un après l'autre, dans le même ordre.
    pub parallel: bool,
    /// Nom des marques de fin d'étape, absentes du plan.
    pub mark: &'static str,
}

/// Systèmes qui attendent `from`, directement ou non.
fn followers(dependencies: &DiGraph<SystemKey>, from: SystemKey) -> HashSet<SystemKey> {
    let mut found = HashSet::new();
    let mut stack = vec![from];
    while let Some(key) = stack.pop() {
        for next in dependencies.neighbors(key) {
            if found.insert(next) {
                stack.push(next);
            }
        }
    }
    found
}

impl ScheduleBuildPass for FixedSync {
    type EdgeOptions = ();

    fn add_dependency(&mut self, _: NodeId, _: NodeId, _: Option<&()>) {}

    fn collapse_set(
        &mut self,
        _: SystemSetKey,
        _: &indexmap::IndexSet<SystemKey, bevy_platform::hash::FixedHasher>,
        _: &DiGraph<NodeId>,
    ) -> impl Iterator<Item = (NodeId, NodeId)> {
        std::iter::empty()
    }

    fn build(
        &mut self,
        world: &mut World,
        graph: &mut ScheduleGraph,
        mut dependencies: FlattenedDependencies<'_>,
    ) -> Result<(), ScheduleBuildError> {
        let keys: Vec<(SystemKey, String)> = graph
            .systems
            .iter()
            .filter(|(key, ..)| dependencies.graph().contains_node(*key))
            .map(|(key, system, ..)| (key, system.name().to_string()))
            .collect();
        for (sync, _) in keys.iter().filter(|(_, name)| name.contains(SYNC_POINT)) {
            let after = followers(dependencies.graph(), *sync);
            for (key, _) in keys.iter().filter(|(k, _)| k != sync && !after.contains(k)) {
                dependencies.add_edge(*key, *sync);
            }
        }

        // Vague d'un système : juste après la dernière dont il dépend.
        let order = insertion_order(graph, dependencies.graph());
        let mut wave_of: HashMap<SystemKey, usize> = HashMap::new();
        for key in &order {
            let wave = wave_of.get(key).copied().unwrap_or(0);
            for next in dependencies.graph().neighbors(*key) {
                let after = wave_of.entry(next).or_default();
                *after = (*after).max(wave + 1);
            }
        }
        let mut plan = TickPlan {
            parallel: self.parallel,
            waves: vec![Vec::new(); order.len()],
        };
        for (key, name) in &keys {
            if !name.contains(self.mark) && !name.contains(SYNC_POINT) {
                plan.waves[wave_of.get(key).copied().unwrap_or(0)].push(short_system_name(name));
            }
        }
        plan.waves.retain(|w| !w.is_empty());
        world.insert_resource(plan);
        if !self.parallel {
            for pair in order.windows(2) {
                dependencies.add_edge(pair[0], pair[1]);
            }
        }
        Ok(())
    }
}
