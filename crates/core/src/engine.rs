//! Moteur : monde ECS + systèmes logiques exécutés à pas fixe.

use std::path::Path;
use std::time::Duration;
use web_time::Instant;

use se_ecs::ComponentRegistry;
use se_ecs::change_detection::{DetectChangesMut, Mut};
use se_ecs::error::FallbackErrorHandler;
use se_ecs::query::QueryState;
use se_ecs::resource::Resource;
use se_ecs::schedule::passes::AutoInsertApplyDeferredPass;
use se_ecs::schedule::{
    IntoScheduleConfigs, NodeId, Schedule, SingleThreadedExecutor, Stepping, SystemSet,
    measure_launch_cost,
};
use se_ecs::system::{ResMut, ScheduleSystem};
use se_ecs::world::{World, WorldId};

use crate::faults::{
    SystemFault, SystemFaults, capture_error, panic_text, run_ticking, take_caught,
};
use crate::memory::{AllocCounters, alloc_counters, alloc_probe_installed};
use crate::ordering::{FixedOrder, FixedSync, ParallelSystems, SYNC_POINT, TickPlan};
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

/// Point du monde 2D sous la souris ou le doigt (ressource ECS), rempli par la fenêtre à chaque
/// image. `None` en 3D, sans fenêtre, ou tant que la souris n'a pas bougé. Lu par les scripts via
/// `input.mouse_position`.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub struct MousePoint(pub Option<[f32; 2]>);

/// Copie du registre des composants (ressource ECS), pour les systèmes qui reconnaissent un
/// composant par son nom. Tenue à jour par [`Engine::tick`] : l'ordre d'installation des
/// briques du moteur ne compte pas.
#[derive(Resource, Clone, Default)]
pub struct KnownComponents(pub ComponentRegistry);

/// Durée d'un tick logique en secondes (ressource ECS), pour les systèmes de déplacement.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct FixedStep(pub f32);

/// L'environnement et, s'il y en a un, son ciel vivant (phase 159).
type SkyQuery = QueryState<(
    &'static mut se_ecs::Environment,
    Option<&'static mut se_ecs::LivingSky>,
    Option<&'static se_ecs::Climate>,
)>;

/// Avance l'[`se_ecs::Environment`] (heure, neige) de `dt` secondes : fait à chaque tick, sur
/// le serveur comme sur les clients (qui sont recalés par le serveur).
pub fn advance_environment(world: &mut World, dt: f32) {
    let mut query: SkyQuery = world.query();
    query.iter_mut(world).for_each(|e| advance_one(e, dt));
}

type SkyItem<'w> = (
    Mut<'w, se_ecs::Environment>,
    Option<Mut<'w, se_ecs::LivingSky>>,
    Option<&'w se_ecs::Climate>,
);

fn advance_one((mut env, sky, climate): SkyItem<'_>, dt: f32) {
    env.advance(dt);
    // Une date sans climat (vrai ciel d'une ville) garde la neige des scènes simples.
    if env.year.is_some() && climate.is_none() {
        env.settle_snow(dt);
    }
    if let Some(mut sky) = sky {
        sky.advance(dt, &env);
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
///
/// Avec des systèmes en parallèle, une étape compte le temps écoulé depuis la fin de la
/// précédente : la somme reste la durée du tick.
fn stage_mark(clock: Option<ResMut<StageClock>>) {
    let now = Instant::now();
    if let Some(mut clock) = clock {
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

/// Étapes internes du tick, avant celles des systèmes.
const BUILTIN: [&str; BUILTIN_STAGES] = [
    "snapshot_previous_transforms",
    "advance_environment",
    "sim_lod",
];
const BUILTIN_STAGES: usize = 3;

/// Un tick sur combien mesure le coût du lancement des systèmes ([`TickProfile::record_launch`]).
const LAUNCH_SAMPLE_TICKS: u64 = 100;
/// Premier tick mesuré : les tout premiers installent la partie et ne ressemblent pas aux autres.
const FIRST_LAUNCH_SAMPLE: u64 = 5;

/// Gain attendu à partir duquel le réglage automatique lance les systèmes en parallèle (ms par
/// tick) : la répartition elle-même coûte quelques dizaines de microsecondes.
const PARALLEL_WORTH_MS: f64 = 0.25;

/// Le jeu solo est arrêté (menu de pause) : seuls les systèmes de
/// [`Engine::add_paused_systems`] tournent. Le numéro du tick continue d'avancer.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GamePaused(pub bool);

impl GamePaused {
    /// Lecture directe.
    #[must_use]
    pub fn is_on(world: &World) -> bool {
        world.get_resource::<Self>().is_some_and(|p| p.0)
    }

    pub(crate) fn read(world: &mut World) -> Option<serde_json::Value> {
        Self::is_on(world).then_some(serde_json::Value::Bool(true))
    }

    #[allow(clippy::unnecessary_wraps)] // forme imposée par `SessionHooks`
    pub(crate) fn write(world: &mut World, value: &serde_json::Value) -> Result<(), String> {
        world.insert_resource(Self(value.as_bool().unwrap_or(false)));
        Ok(())
    }
}

/// Vitesse du jeu solo : 1 normale, 0,5 deux fois plus lente. Tout ralentit ensemble, physique
/// comprise, et chaque tick reste le même : seul leur rythme à l'horloge change. En ligne, le
/// temps est celui du serveur.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct GameSpeed(f32);

impl GameSpeed {
    /// Vitesses admises : cent fois plus lent, quatre fois plus vite.
    pub const RANGE: std::ops::RangeInclusive<f32> = 0.01..=4.0;

    /// Règle la vitesse de `world`.
    ///
    /// # Errors
    /// Vitesse hors de [`Self::RANGE`].
    pub fn set(world: &mut World, speed: f32) -> Result<(), String> {
        if !Self::RANGE.contains(&speed) {
            return Err(format!(
                "vitesse de jeu {speed} hors limites : de {} à {} (1 = normale)",
                Self::RANGE.start(),
                Self::RANGE.end()
            ));
        }
        world.insert_resource(Self(speed));
        Ok(())
    }

    /// Vitesse en cours.
    #[must_use]
    pub fn of(world: &World) -> f32 {
        world.get_resource::<Self>().map_or(1.0, |s| s.0)
    }
}

/// Décide au début de chaque tick si le jeu est en pause (un menu qui l'arrête est ouvert).
#[derive(Resource, Clone, Copy)]
pub struct PauseWhen(pub fn(&World) -> bool);

/// Étape des systèmes qui tournent pendant la pause.
#[derive(se_ecs::schedule::ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct PausedTick;

/// Ensemble vide, voir [`Engine::build_order`].
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
struct OrderChoice;

/// État d'un système (phase 111).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SystemStatus {
    /// Nom court.
    pub name: String,
    /// `false` s'il a été désactivé (panique, ou à la main).
    pub enabled: bool,
}

/// Monde ECS et boucle logique à pas fixe.
///
/// La logique est déterministe : les systèmes s'exécutent dans l'ordre où ils ont été ajoutés
/// (sauf contrainte d'ordre explicite). Deux systèmes qui ne touchent pas aux mêmes données
/// peuvent tourner en même temps (phase 112, [`Engine::set_parallel_systems`]), ce qui ne
/// change pas le résultat. Chaque appel à
/// [`Engine::add_fixed_systems`] forme une étape chronométrée : voir
/// [`TickProfile`] (ressource) et [`Engine::tick_profile`].
pub struct Engine {
    /// Monde ECS : toutes les données du jeu.
    pub world: World,
    /// Composants sérialisables (scènes, futurs outils MCP).
    pub registry: ComponentRegistry,
    fixed: Schedule,
    /// Systèmes lancés à la place de `fixed` quand le jeu est en pause.
    paused: Schedule,
    /// Une partie enregistrée est en train d'être rejouée : c'est elle qui décide de la pause.
    pub(crate) replaying: bool,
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
    env_query: Option<(WorldId, SkyQuery)>,
    /// Requêtes et tampons du LOD de simulation (phase 99).
    sim_lod: crate::SimLodCache,
    /// Systèmes désactivés, par nom complet (phase 111).
    disabled: std::collections::BTreeSet<String>,
    /// Noms complets de tous les systèmes, relevés avec `stage_names`.
    system_names: Vec<String>,
    /// `disabled` a changé : la ressource `Stepping` est à refaire.
    stepping_dirty: bool,
    /// Réglage des systèmes en parallèle (phase 112).
    parallel: ParallelSystems,
    /// L'ordonnancement est construit pour l'exécuteur parallèle.
    parallel_now: bool,
    /// Enregistrement de la partie (phase 111).
    pub(crate) recorder: Option<Box<crate::session::Recorder>>,
}

/// Lance une étape interne ; une panique est rendue en texte au lieu de remonter.
fn guarded(f: impl FnOnce()) -> Option<String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .err()
        .map(|payload| panic_text(&*payload))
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
        world.insert_resource(MousePoint::default());
        world.insert_resource(FixedStep(clock.step().as_secs_f32()));
        world.insert_resource(TickProfile::new(clock.step()));
        world.insert_resource(FallbackErrorHandler(capture_error));
        world.insert_resource(SystemFaults::default());
        world.insert_resource(crate::SessionHooks::base());
        crate::effects::note_starts(&mut world);
        let mut fixed = Schedule::default();
        fixed.set_executor(SingleThreadedExecutor::new());
        let mut paused = Schedule::new(PausedTick);
        paused.set_executor(SingleThreadedExecutor::new());
        let mut engine = Self {
            world,
            registry: ComponentRegistry::with_base_components(),
            fixed,
            paused,
            replaying: false,
            stages: 0,
            clock,
            stage_names: Vec::new(),
            stage_times: Vec::new(),
            stage_allocs: Vec::new(),
            env_query: None,
            sim_lod: crate::SimLodCache::default(),
            disabled: std::collections::BTreeSet::new(),
            system_names: Vec::new(),
            stepping_dirty: false,
            parallel: ParallelSystems::default(),
            parallel_now: false,
            recorder: None,
        };
        engine.build_order(false);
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
        // `Stepping` garde l'ordre des systèmes : à refaire dès qu'il change.
        self.stepping_dirty = true;
        self
    }

    /// Ajoute des systèmes qui tournent, dans cet ordre, quand le jeu est en pause : tous les
    /// autres s'arrêtent (voir [`GamePaused`]).
    pub fn add_paused_systems<M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self {
        self.paused.add_systems(systems);
        self
    }

    /// Construit l'ordonnancement pour un seul fil, ou pour plusieurs.
    fn build_order(&mut self, parallel: bool) {
        self.parallel_now = parallel;
        // L'ordre des passes compte : les nôtres encadrent celle de l'ECS.
        let settings = self.fixed.get_build_settings();
        self.fixed.remove_build_pass::<FixedOrder>();
        self.fixed.remove_build_pass::<FixedSync>();
        self.fixed
            .remove_build_pass::<AutoInsertApplyDeferredPass>();
        self.fixed.add_build_pass(FixedOrder);
        self.fixed.set_build_settings(settings);
        self.fixed.add_build_pass(FixedSync {
            parallel,
            mark: STAGE_MARK,
        });
        // Déclarer un ensemble vide fait reconstruire l'ordre au prochain tick.
        self.fixed.configure_sets(OrderChoice);
        self.reset_executor();
        self.stepping_dirty = true;
    }

    fn reset_executor(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.parallel_now {
            self.fixed
                .set_executor(se_ecs::schedule::MultiThreadedExecutor::new());
            return;
        }
        self.fixed.set_executor(SingleThreadedExecutor::new());
    }

    /// Quand lancer en même temps les systèmes sans conflit (défaut :
    /// [`ParallelSystems::Auto`]). Le résultat ne change pas, seulement la durée du tick.
    pub fn set_parallel_systems(&mut self, mode: ParallelSystems) {
        self.parallel = mode;
    }

    /// Réglage en cours, voir [`Self::set_parallel_systems`].
    #[must_use]
    pub fn parallel_systems(&self) -> ParallelSystems {
        self.parallel
    }

    /// Choisit l'exécuteur du tick qui vient.
    fn choose_order(&mut self) {
        if self.stepping_dirty && self.parallel == ParallelSystems::Always {
            // Systèmes ajoutés depuis le dernier tick : le plan est à refaire avant de choisir.
            self.refresh_system_names();
        }
        let wanted = cfg!(not(target_arch = "wasm32"))
            && crate::worker_threads() > 1
            && match self.parallel {
                ParallelSystems::Never => false,
                ParallelSystems::Always => self
                    .world
                    .get_resource::<TickPlan>()
                    .is_some_and(TickPlan::has_parallel_work),
                ParallelSystems::Auto if !self.clock_due() => self.parallel_now,
                ParallelSystems::Auto => self.parallel_gain_ms() > PARALLEL_WORTH_MS,
            };
        if wanted != self.parallel_now {
            self.build_order(wanted);
        }
    }

    /// Le réglage automatique ne se décide que de temps en temps, sur des moyennes.
    fn clock_due(&self) -> bool {
        let ticks = self
            .world
            .get_resource::<TickProfile>()
            .map_or(0, TickProfile::ticks);
        ticks > 0 && ticks.is_multiple_of(crate::profile::PROFILE_WINDOW as u64)
    }

    /// Temps que les systèmes d'une même vague gagneraient à tourner ensemble (estimation,
    /// ms par tick).
    fn parallel_gain_ms(&self) -> f64 {
        let Some(plan) = self
            .world
            .get_resource::<TickPlan>()
            .filter(|p| p.has_parallel_work())
        else {
            return 0.0;
        };
        let stages = self.tick_profile().report().stages;
        // Une étape de plusieurs systèmes n'a qu'une durée : partagée à parts égales.
        let cost = |system: &String| {
            stages
                .iter()
                .find_map(|s| {
                    let names: Vec<&str> = s.name.split(" + ").collect();
                    names
                        .contains(&system.as_str())
                        .then(|| s.mean_ms / names.len() as f64)
                })
                .unwrap_or(0.0)
        };
        plan.waves
            .iter()
            .filter(|w| w.len() > 1)
            .map(|wave| {
                let costs: Vec<f64> = wave.iter().map(cost).collect();
                costs.iter().sum::<f64>() - costs.iter().copied().fold(0.0, f64::max)
            })
            .sum()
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
                } else if !name.contains(SYNC_POINT) {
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

    /// Fautes attrapées depuis le lancement (phase 111).
    #[must_use]
    pub fn faults(&self) -> SystemFaults {
        self.world
            .get_resource::<SystemFaults>()
            .cloned()
            .unwrap_or_default()
    }

    /// Fautes attrapées depuis le dernier appel : chaque programme (client, serveur, éditeur)
    /// les affiche dans sa console. Ne coûte rien quand il n'y en a pas.
    pub fn take_new_faults(&mut self) -> Vec<SystemFault> {
        self.world
            .get_resource_mut::<SystemFaults>()
            .map_or_else(Vec::new, |mut f| f.bypass_change_detection().take_new())
    }

    fn note_fault(&mut self, system: &str, message: String, disabled: bool) {
        let tick = self.tick_count();
        self.world
            .get_resource_or_insert_with(SystemFaults::default)
            .push(system.to_owned(), tick, message, disabled);
    }

    /// Relève les noms des systèmes (le premier tick construit l'ordonnancement).
    fn refresh_system_names(&mut self) {
        if let Err(e) = self.fixed.initialize(&mut self.world) {
            // Contraintes d'ordre impossibles à satisfaire : signalé, les noms restent vides.
            let message = e.to_string(self.fixed.graph(), &self.world);
            self.note_fault("ordonnancement", message, false);
            return;
        }
        if let Ok(systems) = self.fixed.systems() {
            self.system_names = systems
                .map(|(_, s)| s.name().to_string())
                .filter(|n| !n.contains(STAGE_MARK) && !n.contains(SYNC_POINT))
                .collect();
        }
    }

    /// Systèmes de la logique, dans l'ordre d'exécution, avec leur état (phase 111).
    pub fn systems(&mut self) -> Vec<SystemStatus> {
        self.refresh_system_names();
        BUILTIN
            .into_iter()
            .chain(self.system_names.iter().map(String::as_str))
            .chain(["propagate_attachments"])
            .map(|name| SystemStatus {
                name: short_system_name(name),
                enabled: !self.disabled.contains(name),
            })
            .collect()
    }

    /// Noms courts des systèmes désactivés.
    #[must_use]
    pub fn disabled_systems(&self) -> Vec<String> {
        self.disabled.iter().map(|n| short_system_name(n)).collect()
    }

    /// Remplace la liste des systèmes désactivés (noms courts ; les inconnus sont ignorés).
    pub(crate) fn set_disabled_systems(&mut self, names: &[String]) {
        self.refresh_system_names();
        self.disabled = self
            .all_names()
            .into_iter()
            .filter(|n| names.contains(&short_system_name(n)))
            .collect();
        self.stepping_dirty = true;
    }

    fn all_names(&self) -> Vec<String> {
        BUILTIN
            .into_iter()
            .chain(["propagate_attachments"])
            .map(str::to_owned)
            .chain(self.system_names.iter().cloned())
            .collect()
    }

    /// Relance (`true`) ou arrête (`false`) un système, par son nom court ou complet.
    /// Renvoie `false` s'il était déjà dans cet état.
    ///
    /// # Errors
    /// [`CoreError::UnknownSystem`], avec la liste des systèmes.
    pub fn enable_system(&mut self, name: &str, enabled: bool) -> Result<bool, CoreError> {
        self.refresh_system_names();
        let found: Vec<String> = self
            .all_names()
            .into_iter()
            .filter(|n| n == name || short_system_name(n) == name)
            .collect();
        if found.is_empty() {
            let known: Vec<String> = self
                .all_names()
                .iter()
                .map(|n| short_system_name(n))
                .collect();
            return Err(CoreError::UnknownSystem {
                name: name.to_owned(),
                known: known.join(", "),
            });
        }
        let mut changed = false;
        for name in found {
            changed |= if enabled {
                self.disabled.remove(&name)
            } else {
                self.disabled.insert(name)
            };
        }
        self.stepping_dirty |= changed;
        Ok(changed)
    }

    /// Remet à zéro les caches internes du moteur (départ d'une partie enregistrée).
    pub(crate) fn reset_internal_caches(&mut self) {
        self.sim_lod = crate::SimLodCache::default();
    }

    /// Ne lance pas les systèmes désactivés à ce tick (rien à faire s'il n'y en a pas).
    fn apply_disabled(&mut self) {
        if self.disabled.is_empty() {
            if std::mem::take(&mut self.stepping_dirty) {
                self.world.remove_resource::<Stepping>();
            }
            return;
        }
        if self.stepping_dirty || !self.world.contains_resource::<Stepping>() {
            self.refresh_system_names();
            let label = self.fixed.label();
            let mut stepping = Stepping::new();
            stepping.add_schedule(label).enable();
            if let Ok(systems) = self.fixed.systems() {
                for (key, system) in systems {
                    if self.disabled.contains(&system.name().to_string()) {
                        stepping.never_run_node(label, NodeId::System(key));
                    }
                }
            }
            self.world.insert_resource(stepping);
            self.stepping_dirty = false;
            let _ = self.world.run_system_cached(Stepping::begin_frame);
        }
        if let Some(mut stepping) = self.world.get_resource_mut::<Stepping>() {
            stepping.continue_frame();
        }
        let _ = self.world.run_system_cached(Stepping::begin_frame);
    }

    /// Range les fautes attrapées et désactive les systèmes concernés.
    fn collect_faults(&mut self) {
        for caught in take_caught() {
            let disabled = caught.system.is_some();
            let name = short_system_name(caught.system.as_deref().unwrap_or(&caught.name));
            if let Some(system) = caught.system {
                self.disabled.insert(system);
                self.stepping_dirty = true;
            }
            self.note_fault(&name, caught.message, disabled);
        }
    }

    /// Lance une étape interne si elle est active ; une panique la désactive.
    fn run_builtin(&mut self, name: &str, f: impl FnOnce(&mut Self)) {
        if self.disabled.contains(name) {
            return;
        }
        if let Some(message) = guarded(|| f(self)) {
            self.disabled.insert(name.to_owned());
            self.note_fault(name, message, true);
        }
    }

    /// Exécute exactement un tick logique.
    ///
    /// Un système qui panique n'arrête pas le tick : il est signalé dans [`SystemFaults`] et
    /// désactivé (phase 111).
    pub fn tick(&mut self) {
        let known = self.world.get_resource::<KnownComponents>();
        if known.is_none_or(|k| k.0.len() != self.registry.len()) {
            self.world
                .insert_resource(KnownComponents(self.registry.clone()));
        }
        if !self.replaying
            && let Some(PauseWhen(when)) = self.world.get_resource().copied()
        {
            let on = when(&self.world);
            if GamePaused::is_on(&self.world) != on {
                self.world.insert_resource(GamePaused(on));
            }
        }
        let paused = GamePaused::is_on(&self.world);
        self.record_before();
        self.choose_order();
        self.apply_disabled();
        // Rien ne doit rester d'un autre moteur sur ce fil.
        take_caught();
        let probe = alloc_probe_installed();
        let alloc_start = alloc_counters();
        let started = Instant::now();
        self.stage_times.clear();
        self.stage_allocs.clear();
        self.run_builtin(BUILTIN[0], |e| snapshot_previous_transforms(&mut e.world));
        let t1 = Instant::now();
        self.stage_times.push(t1 - started);
        let alloc_t1 = alloc_counters();
        if probe {
            self.stage_allocs.push(alloc_t1.since(alloc_start));
        }
        if !paused {
            self.run_builtin(BUILTIN[1], Self::advance_environments);
        }
        let t2 = Instant::now();
        self.stage_times.push(t2 - t1);
        let alloc_env = alloc_counters();
        if probe {
            self.stage_allocs.push(alloc_env.since(alloc_t1));
        }
        if !paused {
            self.run_builtin(BUILTIN[2], |e| e.sim_lod.update(&mut e.world));
        }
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
        // Deux lectures d'horloge par système : de temps en temps suffit.
        let sample_launch = self
            .world
            .get_resource::<TickProfile>()
            .is_some_and(|p| p.ticks() % LAUNCH_SAMPLE_TICKS == FIRST_LAUNCH_SAMPLE);
        let mut launch_cost = None;
        let world = &mut self.world;
        if paused {
            let schedule = &mut self.paused;
            if !run_ticking(|| schedule.run(world)) {
                schedule.set_executor(SingleThreadedExecutor::new());
            }
        } else {
            let fixed = &mut self.fixed;
            let fine = if sample_launch {
                let (fine, cost) = measure_launch_cost(|| run_ticking(|| fixed.run(world)));
                launch_cost = Some(cost);
                fine
            } else {
                run_ticking(|| fixed.run(world))
            };
            if !fine {
                self.reset_executor();
            }
        }
        // Objets attachés (phase 110) : les enfants suivent leur parent avant l'affichage,
        // la sauvegarde et l'envoi réseau.
        self.run_builtin("propagate_attachments", |e| {
            se_ecs::propagate_attachments(&mut e.world);
        });
        // En pause, les systèmes qui lisent les retraits ne tournent pas : ils les liront après.
        if !paused {
            se_ecs::forget_removals(&mut self.world);
        }
        self.collect_faults();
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
            self.stage_names = BUILTIN.into_iter().map(str::to_owned).collect();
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
        if let Some(cost) = launch_cost {
            profile.record_launch(cost);
        }
        let mut tick = self.world.get_resource_or_insert_with(Tick::default);
        tick.0 += 1;
        self.record_after();
    }

    fn advance_environments(&mut self) {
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
            query
                .iter_mut(&mut self.world)
                .for_each(|e| advance_one(e, dt));
        }
    }

    /// Exécute `n` ticks d'affilée (mode `step(n)`, tests).
    pub fn run_ticks(&mut self, n: u64) {
        for _ in 0..n {
            self.tick();
        }
    }

    /// Avance le temps réel de `elapsed`, à la vitesse de [`GameSpeed`], et exécute les ticks
    /// dus. Renvoie leur nombre.
    pub fn advance(&mut self, elapsed: Duration) -> u32 {
        let speed = GameSpeed::of(&self.world);
        let elapsed = if speed == 1.0 {
            elapsed
        } else {
            elapsed.mul_f32(speed)
        };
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
    use se_ecs::Transform;
    use se_ecs::system::{Query, Res};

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

    fn fragile(world: &mut World) {
        let tick = world.resource::<Tick>().0;
        assert!(tick != 3, "division du fromage par zéro");
    }

    #[test]
    fn a_panicking_system_is_reported_and_disabled_and_the_game_goes_on() {
        let mut engine = Engine::new(20.0).unwrap();
        engine.add_fixed_systems(fragile);
        engine.add_fixed_systems(move_right);
        let e = engine.world.spawn(Transform::IDENTITY).id();
        engine.run_ticks(20);
        assert_eq!(engine.tick_count(), 20);
        let x = engine.world.get::<Transform>(e).unwrap().translation.x;
        assert!((x - 2.0).abs() < 1e-5, "les autres systèmes tournent : {x}");
        let faults = engine.faults();
        assert_eq!(faults.total(), 1);
        let fault = faults.last_of("fragile").unwrap();
        assert_eq!((fault.tick, fault.disabled), (3, true));
        assert!(fault.message.contains("fromage"), "{fault:?}");
        assert_eq!(engine.disabled_systems(), ["fragile"]);
        let off: Vec<String> = engine
            .systems()
            .into_iter()
            .filter(|s| !s.enabled)
            .map(|s| s.name)
            .collect();
        assert_eq!(off, ["fragile"]);

        // Un système ajouté pendant qu'un autre est désactivé tourne normalement.
        engine.add_fixed_systems(move_right.before(fragile));
        engine.run_ticks(10);
        let x = engine.world.get::<Transform>(e).unwrap().translation.x;
        assert!((x - 4.0).abs() < 1e-4, "{x}");

        // Relancé, il tourne ; il est de nouveau arrêté s'il panique encore.
        assert!(engine.enable_system("fragile", true).unwrap());
        engine.run_ticks(5);
        assert!(engine.disabled_systems().is_empty());
        engine.world.insert_resource(Tick(3));
        engine.run_ticks(2);
        assert_eq!(engine.faults().total(), 2);
        assert_eq!(engine.disabled_systems(), ["fragile"]);
        let error = engine
            .enable_system("absent", true)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("absent") && error.contains("move_right"),
            "{error}"
        );
    }

    #[test]
    fn a_missing_resource_disables_only_its_system() {
        #[derive(Resource)]
        struct Missing;
        fn needs(_: Res<Missing>) {}
        let mut engine = Engine::new(20.0).unwrap();
        engine.add_fixed_systems(needs);
        engine.add_fixed_systems(move_right);
        let e = engine.world.spawn(Transform::IDENTITY).id();
        engine.run_ticks(3);
        assert_eq!(engine.disabled_systems(), ["needs"]);
        assert!(engine.world.get::<Transform>(e).unwrap().translation.x > 0.2);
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
    fn a_slowed_game_plays_the_same_ticks_later() {
        let mut engine = Engine::new(20.0).unwrap();
        GameSpeed::set(&mut engine.world, 0.5).unwrap();
        assert_eq!(engine.advance(Duration::from_millis(60)), 0);
        assert!((engine.alpha() - 0.6).abs() < 1e-3);
        assert_eq!(engine.advance(Duration::from_millis(60)), 1);
        let refused = GameSpeed::set(&mut engine.world, 0.0).unwrap_err();
        assert!(refused.contains("0.01 à 4"), "{refused}");
        assert_eq!(GameSpeed::of(&engine.world), 0.5);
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
