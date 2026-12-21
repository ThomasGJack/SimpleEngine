//! Moteur : monde ECS + systèmes logiques exécutés à pas fixe.

use std::path::Path;
use std::time::{Duration, Instant};

use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, SingleThreadedExecutor};
use bevy_ecs::system::ScheduleSystem;
use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;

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

/// Étape du tick : les systèmes d'un appel à [`Engine::add_fixed_systems`], chronométrés
/// ensemble (phase 98).
struct Stage {
    schedule: Schedule,
    /// Nom lisible, calculé après la première exécution (systèmes initialisés).
    name: Option<String>,
}

impl Stage {
    fn new() -> Self {
        let mut schedule = Schedule::default();
        schedule.set_executor(SingleThreadedExecutor::new());
        Self {
            schedule,
            name: None,
        }
    }

    fn name(&mut self, index: usize) -> &str {
        let schedule = &self.schedule;
        self.name.get_or_insert_with(|| {
            let names: Vec<String> = schedule
                .systems()
                .map(|systems| {
                    systems
                        .map(|(_, system)| short_system_name(&system.name().to_string()))
                        .collect()
                })
                .unwrap_or_default();
            if names.is_empty() {
                format!("étape {index}")
            } else {
                names.join(" + ")
            }
        })
    }
}

/// Nombre d'étapes internes du tick avant les étapes des systèmes.
const BUILTIN_STAGES: usize = 3;

/// Monde ECS et boucle logique à pas fixe.
///
/// La logique est déterministe : les systèmes s'exécutent sur un seul fil, dans l'ordre
/// où ils ont été ajoutés (sauf contrainte d'ordre explicite à l'intérieur d'un même appel
/// à [`Engine::add_fixed_systems`]). Chaque appel forme une étape chronométrée : voir
/// [`TickProfile`] (ressource) et [`Engine::tick_profile`].
pub struct Engine {
    /// Monde `bevy_ecs` : toutes les données du jeu.
    pub world: World,
    /// Composants sérialisables (scènes, futurs outils MCP).
    pub registry: ComponentRegistry,
    stages: Vec<Stage>,
    clock: FixedClock,
    /// Noms des étapes (internes puis systèmes), tenus à jour avec `stages`.
    stage_names: Vec<String>,
    /// Durées du tick en cours (réutilisé : aucune allocation par tick).
    stage_times: Vec<Duration>,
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
        let mut engine = Self {
            world,
            registry: ComponentRegistry::with_base_components(),
            stages: Vec::new(),
            clock,
            stage_names: Vec::new(),
            stage_times: Vec::new(),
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
        let mut stage = Stage::new();
        stage.schedule.add_systems(systems);
        self.stages.push(stage);
        self
    }

    /// Ajoute des systèmes à la logique à pas fixe, juste avant l'étape qui contient le
    /// système nommé `before` (nom court, ex. `"vehicle_step_system"`) ; à la fin s'il n'y
    /// en a pas.
    ///
    /// Chaque appel à [`Self::add_fixed_systems`] est une étape à part (profil par étape,
    /// phase 98) : un `.before(...)` ne relie que des systèmes d'une même étape. Pour passer
    /// avant un système déjà ajouté par un autre crate, utiliser cette méthode.
    pub fn add_fixed_systems_before<M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
        before: &str,
    ) -> &mut Self {
        let mut index = self.stages.len();
        for (i, stage) in self.stages.iter_mut().enumerate() {
            if stage.schedule.initialize(&mut self.world).is_err() {
                continue;
            }
            let found = stage.schedule.systems().is_ok_and(|mut systems| {
                systems.any(|(_, system)| short_system_name(&system.name().to_string()) == before)
            });
            if found {
                index = i;
                break;
            }
        }
        let mut stage = Stage::new();
        stage.schedule.add_systems(systems);
        self.stages.insert(index, stage);
        // Les noms d'étapes sont recalculés au prochain tick.
        self.stage_names.clear();
        self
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
        let started = Instant::now();
        self.stage_times.clear();
        snapshot_previous_transforms(&mut self.world);
        let t1 = Instant::now();
        self.stage_times.push(t1 - started);
        advance_environment(&mut self.world, self.clock.step().as_secs_f32());
        let t2 = Instant::now();
        self.stage_times.push(t2 - t1);
        crate::sim_lod::update_sim_lod(&mut self.world);
        let mut last = Instant::now();
        self.stage_times.push(last - t2);
        for stage in &mut self.stages {
            stage.schedule.run(&mut self.world);
            let now = Instant::now();
            self.stage_times.push(now - last);
            last = now;
        }
        let total = last - started;
        if self.stage_names.len() != BUILTIN_STAGES + self.stages.len() {
            self.stage_names = vec![
                "snapshot_previous_transforms".to_owned(),
                "advance_environment".to_owned(),
                "sim_lod".to_owned(),
            ];
            for (i, stage) in self.stages.iter_mut().enumerate() {
                self.stage_names.push(stage.name(i).to_owned());
            }
        }
        let mut profile = self
            .world
            .get_resource_or_insert_with(|| TickProfile::new(self.clock.step()));
        profile.record(&self.stage_names, &self.stage_times, total);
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
            names,
            [
                "snapshot_previous_transforms",
                "advance_environment",
                "sim_lod",
                "advance_animators",
                "move_right"
            ]
        );
        assert_eq!(report.ticks, 5);
        assert_eq!(report.window, 5);
        assert!((report.budget_ms - 50.0).abs() < 1e-9);
        // Étape ajoutée après coup : nommée au tick suivant.
        engine.add_fixed_systems(move_right);
        engine.tick();
        assert_eq!(engine.tick_profile().report().stages.len(), 6);
    }

    #[derive(bevy_ecs::resource::Resource, Default)]
    struct Order(Vec<&'static str>);

    fn first(mut o: bevy_ecs::system::ResMut<Order>) {
        o.0.push("first");
    }
    fn second(mut o: bevy_ecs::system::ResMut<Order>) {
        o.0.push("second");
    }
    fn inserted(mut o: bevy_ecs::system::ResMut<Order>) {
        o.0.push("inserted");
    }

    #[test]
    fn systems_can_be_inserted_before_a_named_stage() {
        let mut engine = Engine::new(20.0).unwrap();
        engine.world.insert_resource(Order::default());
        engine.add_fixed_systems(first);
        engine.add_fixed_systems(second);
        engine.add_fixed_systems_before(inserted, "second");
        engine.add_fixed_systems_before(inserted, "absent");
        engine.tick();
        assert_eq!(
            engine.world.resource::<Order>().0,
            ["first", "inserted", "second", "inserted"]
        );
        let report = engine.tick_profile().report();
        assert_eq!(report.stages.len(), 8);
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
