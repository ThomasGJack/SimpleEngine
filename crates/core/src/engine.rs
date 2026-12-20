//! Moteur : monde ECS + systèmes logiques exécutés à pas fixe.

use std::path::Path;
use std::time::Duration;

use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, SingleThreadedExecutor};
use bevy_ecs::system::ScheduleSystem;
use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;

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

/// Monde ECS et boucle logique à pas fixe.
///
/// La logique est déterministe : les systèmes s'exécutent sur un seul fil, dans l'ordre
/// où ils ont été ajoutés (sauf contrainte d'ordre explicite).
pub struct Engine {
    /// Monde `bevy_ecs` : toutes les données du jeu.
    pub world: World,
    /// Composants sérialisables (scènes, futurs outils MCP).
    pub registry: ComponentRegistry,
    fixed: Schedule,
    clock: FixedClock,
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
        let mut fixed = Schedule::default();
        fixed.set_executor(SingleThreadedExecutor::new());
        // Animations squelettiques : temps avancé à pas fixe (no-op sans `Animator`).
        fixed.add_systems(crate::animation::advance_animators);
        Ok(Self {
            world,
            registry: ComponentRegistry::with_base_components(),
            fixed,
            clock,
        })
    }

    /// Ajoute des systèmes à la logique à pas fixe.
    pub fn add_fixed_systems<M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self {
        self.fixed.add_systems(systems);
        self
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
        snapshot_previous_transforms(&mut self.world);
        advance_environment(&mut self.world, self.clock.step().as_secs_f32());
        self.fixed.run(&mut self.world);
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
