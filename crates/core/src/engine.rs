//! Moteur : monde ECS + systèmes logiques exécutés à pas fixe.

use std::path::Path;
use std::time::{Duration, Instant};

use bevy_ecs::query::QueryState;
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, SingleThreadedExecutor};
use bevy_ecs::system::ScheduleSystem;
use bevy_ecs::world::{World, WorldId};
use se_ecs::ComponentRegistry;

use crate::memory::{AllocCounters, alloc_counters, alloc_probe_installed};
use crate::profile::{TickProfile, short_system_name};
use crate::{CoreError, FixedClock, scene, snapshot_previous_transforms};

/// Fréquence logique par défaut : 20 ticks par seconde (voir `docs/decisions.md`).
pub const DEFAULT_TICK_RATE: f64 = 20.0;

/// Numéro du tick logique en cours (ressource ECS). Commence à 0, +1 après chaque tick.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tick(pub u64);

/// Touches enfoncées (ressource ECS), remplie par la fenêtre (client, éditeur).
///
/// Noms en minuscules : caractères (`"w"`, `"z"`, `"1"`) ou touches nommées
/// (`"arrowup"`, `"arrowdown"`, `"space"`, `"enter"`, `"shift"`…). Lu par les scripts via
/// `input.key_down` ; préférer les actions d'`input.toml` (`input.pressed`, clavier + manette).
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct PressedKeys(pub std::collections::BTreeSet<String>);

/// Durée d'un tick logique en secondes (ressource ECS), pour les systèmes de déplacement.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct FixedStep(pub f32);

/// Avance l'[`se_ecs::Environment`] (heure, neige) de `dt` secondes : fait à chaque tick, sur
/// le serveur comme sur les clients (qui sont recalés par le serveur).
pub fn advance_environment(world: &mut World, dt: f32) {
    let mut query = world.query::<&mut se_ecs::Environment>();
    for mut env in query.iter_mut(world) {
        env.advance(dt);
    }
}

/// Chronomètre des étapes (ressource interne, phase 98). Chaque appel à
/// [`Engine::add_fixed_systems`] ajoute, après ses systèmes, une petite marque qui note le
/// temps écoulé depuis la marque précédente : un seul ordonnancement (les contraintes
/// d'ordre entre appels, ex. `.before(autre_système)`, sont respectées) et un temps par appel.
#[derive(Resource)]
struct StageClock {
    last: Instant,
    times: Vec<Duration>,
    /// Compteurs d'allocation relevés à chaque marque quand une sonde est installée
    /// (phase 101, voir [`crate::set_alloc_probe`]) ; sinon `allocs` reste vide.
    probe: bool,
    last_alloc: AllocCounters,
    allocs: Vec<AllocCounters>,
}

/// Les marques se reconnaissent à leur nom dans la liste des systèmes (nom des étapes).
const STAGE_MARK: &str = "stage_mark";

/// Marque de fin d'étape : temps depuis la marque précédente, dans l'ordre d'exécution
/// (le même que celui de `Schedule::systems`, qui sert à nommer les étapes).
fn stage_mark(world: &mut World) {
    let now = Instant::now();
    if let Some(mut clock) = world.get_resource_mut::<StageClock>() {
        let spent = now - clock.last;
        clock.last = now;
        clock.times.push(spent);
        if clock.probe {
            let counters = alloc_counters();
            let since = counters.since(clock.last_alloc);
            clock.last_alloc = counters;
            clock.allocs.push(since);
        }
    }
}

/// Nombre d'étapes internes du tick avant les étapes des systèmes.
const BUILTIN_STAGES: usize = 3;

/// Monde ECS et boucle logique à pas fixe.
///
/// La logique est déterministe : les systèmes s'exécutent sur un seul fil, dans l'ordre
/// où ils ont été ajoutés (sauf contrainte d'ordre explicite). Chaque appel à
/// [`Engine::add_fixed_systems`] forme une étape chronométrée : voir
/// [`TickProfile`] (ressource) et [`Engine::tick_profile`].
pub struct Engine {
    /// Monde `bevy_ecs` : toutes les données du jeu.
    pub world: World,
    /// Composants sérialisables (scènes, futurs outils MCP).
    pub registry: ComponentRegistry,
    fixed: Schedule,
    /// Nombre d'appels à `add_fixed_systems` (étapes chronométrées).
    stages: usize,
    clock: FixedClock,
    /// Noms des étapes (internes puis systèmes), tenus à jour avec `stages`.
    stage_names: Vec<String>,
    /// Durées du tick en cours (réutilisé : aucune allocation par tick).
    stage_times: Vec<Duration>,
    /// Allocations de chaque étape du tick en cours, puis du tick complet (phase 101 ; vide
    /// sans sonde, voir [`crate::set_alloc_probe`]).
    stage_allocs: Vec<AllocCounters>,
    /// Requête de l'étape `advance_environment`, gardée (créer une requête alloue).
    env_query: Option<(WorldId, QueryState<&'static mut se_ecs::Environment>)>,
    /// Requêtes et tampons du LOD de simulation (phase 99).
    sim_lod: crate::SimLodCache,
}

impl Engine {
    /// Moteur à `tick_rate` Hz avec les composants de base enregistrés.
    ///
    /// # Errors
    /// [`CoreError::InvalidTickRate`] si la fréquence n'est pas entre 1 et 1000 Hz.
    pub fn new(tick_rate: f64) -> Result<Self, CoreError> {
        let clock = FixedClock::from_hz(tick_rate)?;
        let mut world = World::new();
        world.insert_resource(Tick(0));
        world.insert_resource(PressedKeys::default());
        world.insert_resource(FixedStep(clock.step().as_secs_f32()));
        world.insert_resource(TickProfile::new(clock.step()));
        let mut fixed = Schedule::default();
        fixed.set_executor(SingleThreadedExecutor::new());
        let mut engine = Self {
            world,
            registry: ComponentRegistry::with_base_components(),
            fixed,
            stages: 0,
            clock,
            stage_names: Vec::new(),
            stage_times: Vec::new(),
            stage_allocs: Vec::new(),
            env_query: None,
            sim_lod: crate::SimLodCache::default(),
        };
        // LOD de simulation (phase 99) : réglable depuis les scènes et le MCP.
        let _ = engine.registry.register::<crate::SimLod>("SimLod");
        let _ = engine.registry.register::<crate::SimViewer>("SimViewer");
        // Animations squelettiques : temps avancé à pas fixe (no-op sans `Animator`).
        engine.add_fixed_systems(crate::animation::advance_animators);
        Ok(engine)
    }

    /// Ajoute des systèmes à la logique à pas fixe.
    pub fn add_fixed_systems<M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self {
        self.fixed.add_systems((systems, stage_mark).chain());
        self.stages += 1;
        self
    }

    /// Nom de chaque étape : systèmes rencontrés avant sa marque, dans l'ordre d'exécution.
    fn stage_labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = Vec::with_capacity(self.stages);
        let mut current: Vec<String> = Vec::new();
        if let Ok(systems) = self.fixed.systems() {
            for (_, system) in systems {
                let name = system.name().to_string();
                if name.contains(STAGE_MARK) {
                    labels.push(if current.is_empty() {
                        format!("étape {}", labels.len())
                    } else {
                        current.join(" + ")
                    });
                    current.clear();
                } else {
                    current.push(short_system_name(&name));
                }
            }
        }
        while labels.len() < self.stages {
            labels.push(format!("étape {}", labels.len()));
        }
        labels
    }

    /// Profil CPU du tick (étapes, moyennes, p95) : copie de la ressource [`TickProfile`].
    #[must_use]
    pub fn tick_profile(&self) -> TickProfile {
        self.world
            .get_resource::<TickProfile>()
            .cloned()
            .unwrap_or_default()
    }

    /// Durée d'un tick.
    #[must_use]
    pub fn step(&self) -> Duration {
        self.clock.step()
    }

    /// Numéro du prochain tick (= nombre de ticks déjà exécutés).
    #[must_use]
    pub fn tick_count(&self) -> u64 {
        self.world.get_resource::<Tick>().map_or(0, |t| t.0)
    }

    /// Exécute exactement un tick logique.
    pub fn tick(&mut self) {
        let probe = alloc_probe_installed();
        let alloc_start = alloc_counters();
        let started = Instant::now();
        self.stage_times.clear();
        self.stage_allocs.clear();
        snapshot_previous_transforms(&mut self.world);
        let t1 = Instant::now();
        self.stage_times.push(t1 - started);
        let alloc_t1 = alloc_counters();
        if probe {
            self.stage_allocs.push(alloc_t1.since(alloc_start));
        }
        // Le monde est un champ public : s'il a été remplacé, la requête est recréée.
        let world_id = self.world.id();
        if self
            .env_query
            .as_ref()
            .is_none_or(|(id, _)| *id != world_id)
        {
            self.env_query = Some((world_id, self.world.query()));
        }
        let dt = self.clock.step().as_secs_f32();
        if let Some((_, query)) = self.env_query.as_mut() {
            for mut env in query.iter_mut(&mut self.world) {
                env.advance(dt);
            }
        }
        let t2 = Instant::now();
        self.stage_times.push(t2 - t1);
        let alloc_env = alloc_counters();
        if probe {
            self.stage_allocs.push(alloc_env.since(alloc_t1));
        }
        self.sim_lod.update(&mut self.world);
        let start = Instant::now();
        self.stage_times.push(start - t2);
        let alloc_t2 = alloc_counters();
        if probe {
            self.stage_allocs.push(alloc_t2.since(alloc_env));
        }
        match self.world.get_resource_mut::<StageClock>() {
            Some(mut clock) => {
                clock.last = start;
                clock.times.clear();
                clock.probe = probe;
                clock.last_alloc = alloc_t2;
                clock.allocs.clear();
            }
            None => self.world.insert_resource(StageClock {
                last: start,
                times: Vec::with_capacity(self.stages),
                probe,
                last_alloc: alloc_t2,
                allocs: Vec::with_capacity(self.stages),
            }),
        }
        self.fixed.run(&mut self.world);
        // Objets attachés (phase 110) : les enfants suivent leur parent avant l'affichage,
        // la sauvegarde et l'envoi réseau.
        se_ecs::propagate_attachments(&mut self.world);
        let end = Instant::now();
        if let Some(clock) = self.world.get_resource::<StageClock>() {
            self.stage_times.extend_from_slice(&clock.times);
            self.stage_allocs.extend_from_slice(&clock.allocs);
        }
        // Étapes sans marque exécutée (schedule pas encore reconstruit) : zéro.
        self.stage_times
            .resize(BUILTIN_STAGES + self.stages, Duration::ZERO);
        let total = end - started;
        if probe {
            self.stage_allocs
                .resize(BUILTIN_STAGES + self.stages, AllocCounters::default());
            self.stage_allocs.push(alloc_counters().since(alloc_start));
        }
        if self.stage_names.len() != BUILTIN_STAGES + self.stages {
            self.stage_names = vec![
                "snapshot_previous_transforms".to_owned(),
                "advance_environment".to_owned(),
                "sim_lod".to_owned(),
            ];
            self.stage_names.extend(self.stage_labels());
        }
        let mut profile = self
            .world
            .get_resource_or_insert_with(|| TickProfile::new(self.clock.step()));
        profile.record_with_allocs(
            &self.stage_names,
            &self.stage_times,
            &self.stage_allocs,
            total,
        );
        let mut tick = self.world.get_resource_or_insert_with(Tick::default);
        tick.0 += 1;
    }

    /// Exécute `n` ticks d'affilée (mode `step(n)`, tests).
    pub fn run_ticks(&mut self, n: u64) {
        for _ in 0..n {
            self.tick();
        }
    }

    /// Avance le temps réel de `elapsed` et exécute les ticks dus. Renvoie leur nombre.
    pub fn advance(&mut self, elapsed: Duration) -> u32 {
        let ticks = self.clock.accumulate(elapsed);
        for _ in 0..ticks {
            self.tick();
        }
        ticks
    }

    /// Facteur d'interpolation du rendu, dans `[0, 1)`.
    #[must_use]
    pub fn alpha(&self) -> f32 {
        self.clock.alpha()
    }

    /// Remplace les entités de la scène actuelle par celles du fichier `.sescene`.
    ///
    /// # Errors
    /// Voir [`scene::load_scene`].
    pub fn load_scene(&mut self, path: impl AsRef<Path>) -> Result<usize, CoreError> {
        scene::load_scene(&mut self.world, &self.registry, path)
    }

    /// Sauvegarde les entités de la scène dans un fichier `.sescene`.
    ///
    /// # Errors
    /// Voir [`scene::save_scene`].
    pub fn save_scene(&mut self, path: impl AsRef<Path>) -> Result<(), CoreError> {
        scene::save_scene(&mut self.world, &self.registry, path)
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::system::{Query, Res};
    use se_ecs::Transform;

    use super::*;
    use crate::{PreviousTransform, interpolated_transform};

    fn move_right(step: Res<FixedStep>, mut query: Query<&mut Transform>) {
        for mut t in &mut query {
            t.translation.x += 2.0 * step.0;
        }
    }

    #[test]
    fn ticks_run_systems_and_count() {
        let mut engine = Engine::new(20.0).unwrap();
        engine.add_fixed_systems(move_right);
        let e = engine.world.spawn(Transform::IDENTITY).id();
        engine.run_ticks(20);
        assert_eq!(engine.tick_count(), 20);
        let x = engine.world.get::<Transform>(e).unwrap().translation.x;
        assert!((x - 2.0).abs() < 1e-5, "2 m/s pendant 1 s : {x}");
    }

    #[test]
    fn advance_and_interpolation() {
        let mut engine = Engine::new(20.0).unwrap();
        engine.add_fixed_systems(move_right);
        let e = engine.world.spawn(Transform::IDENTITY).id();
        // 75 ms à 20 Hz : 1 tick exécuté, alpha = 0,5.
        assert_eq!(engine.advance(Duration::from_millis(75)), 1);
        assert!((engine.alpha() - 0.5).abs() < 1e-4);
        let prev = engine.world.get::<PreviousTransform>(e).unwrap().0;
        assert_eq!(prev.translation.x, 0.0);
        let shown = interpolated_transform(&engine.world.entity(e), engine.alpha()).unwrap();
        assert!((shown.translation.x - 0.05).abs() < 1e-5, "{shown:?}");
    }

    #[test]
    fn profile_names_each_stage_in_order() {
        let mut engine = Engine::new(20.0).unwrap();
        engine.add_fixed_systems(move_right);
        engine.world.spawn(Transform::IDENTITY);
        engine.run_ticks(5);
        let report = engine.tick_profile().report();
        let names: Vec<&str> = report.stages.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names[..3],
            [
                "snapshot_previous_transforms",
                "advance_environment",
                "sim_lod"
            ]
        );
        let mut systems = names[3..].to_vec();
        systems.sort_unstable();
        assert_eq!(systems, ["advance_animators", "move_right"]);
        assert_eq!(report.ticks, 5);
        assert_eq!(report.window, 5);
        assert!((report.budget_ms - 50.0).abs() < 1e-9);
        // Étape ajoutée après coup : nommée au tick suivant.
        engine.add_fixed_systems(move_right);
        engine.tick();
        assert_eq!(engine.tick_profile().report().stages.len(), 6);
    }

    #[test]
    fn same_inputs_give_same_state() {
        let run = || {
            let mut engine = Engine::new(20.0).unwrap();
            engine.add_fixed_systems(move_right);
            for i in 0..50 {
                engine.world.spawn(Transform::from_xy(i as f32 * 0.1, 0.0));
            }
            engine.run_ticks(600);
            scene::scene_to_string(&mut engine.world, &engine.registry).unwrap()
        };
        assert_eq!(run(), run());
    }
}
