//! SimpleEngine : répartiteur récrit (voir `LISEZ-MOI.md`). L'original confiait chaque système à
//! un autre fil, même s'il ne durait rien : réveiller ce fil coûte cent fois plus que le système.
//!
//! Ici, chaque fil qui participe prend lui-même le prochain système prêt. Le fil appelant suffit
//! tant que les systèmes sont courts ; il ne demande de l'aide que si plusieurs systèmes longs
//! peuvent tourner ensemble. La durée d'un système est celle de ses derniers passages.
//!
//! Les règles de l'original ne changent pas : un système attend ses prédécesseurs, jamais deux
//! systèmes en conflit ne tournent ensemble, un système exclusif ou `!Send` reste sur le fil
//! appelant.

use alloc::{boxed::Box, vec, vec::Vec};
use bevy_platform::cell::SyncUnsafeCell;
use bevy_platform::sync::Arc;
use bevy_platform::time::Instant;
use bevy_tasks::{ComputeTaskPool, Scope, TaskPool, ThreadExecutor};
use core::{
    any::Any,
    panic::AssertUnwindSafe,
    sync::atomic::{AtomicBool, Ordering},
};
use fixedbitset::FixedBitSet;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::Thread;

use crate::{
    error::{BevyError, ErrorContext, ErrorHandler, Result},
    prelude::Resource,
    schedule::{
        is_apply_deferred, ConditionWithAccess, SystemExecutor, SystemSchedule, SystemWithAccess,
    },
    system::{BoxedSystem, RunSystemError, ScheduleSystem},
    world::{unsafe_world_cell::UnsafeWorldCell, World},
};

use super::{__rust_begin_short_backtrace, launch_cost::outside_launch_cost};

/// Durée (ns) à partir de laquelle un système vaut la peine de réveiller un autre fil.
const LONG: u32 = 30_000;

/// Travail (ns) en systèmes courts qui justifie une aide : elle met du temps à arriver, et ce fil
/// les aurait presque finis avant.
const SHARE: u64 = 150_000;

/// Tours d'attente active avant d'endormir le fil appelant : quelques dizaines de microsecondes.
const SPINS: u32 = 2_000;

/// Ce que partagent les fils qui participent à un passage.
struct Shared<'a> {
    state: Mutex<Progress<'a>>,
    systems: &'a [SyncUnsafeCell<SystemWithAccess>],
    world_cell: UnsafeWorldCell<'a>,
    error_handler: ErrorHandler,
    /// Nombre d'aides possibles, en plus du fil appelant.
    helpers: usize,
    /// Le fil appelant a peut-être quelque chose à faire.
    signal: AtomicBool,
    caller: Thread,
}

/// Où en est le passage, sous un seul verrou.
struct Progress<'a> {
    state: &'a mut ExecutorState,
    conditions: Conditions<'a>,
}

struct Conditions<'a> {
    system_conditions: &'a mut [Vec<ConditionWithAccess>],
    set_conditions: &'a mut [Vec<ConditionWithAccess>],
    sets_with_conditions_of_systems: &'a [FixedBitSet],
    systems_in_sets_with_conditions: &'a [FixedBitSet],
}

/// Per-system data used by the [`MultiThreadedExecutor`].
// Copied here because it can't be read from the system when it's running.
struct SystemTaskMetadata {
    /// The set of systems whose `component_access_set()` conflicts with this one.
    conflicting_systems: FixedBitSet,
    /// The set of systems whose `component_access_set()` conflicts with this system's conditions.
    /// Note that this is separate from `conflicting_systems` to handle the case where
    /// a system is skipped by an earlier system set condition or system stepping,
    /// and needs access to run its conditions but not for itself.
    condition_conflicting_systems: FixedBitSet,
    /// Indices of the systems that directly depend on the system.
    dependents: Vec<usize>,
    /// Is `true` if the system does not access `!Send` data.
    is_send: bool,
    /// Is `true` if the system is exclusive.
    is_exclusive: bool,
}

/// Runs the schedule using a thread pool. Non-conflicting systems can run in parallel.
pub struct MultiThreadedExecutor {
    state: Mutex<ExecutorState>,
    /// Setting when true applies deferred system buffers after all systems have run
    apply_final_deferred: bool,
    starting_systems: FixedBitSet,
}

/// The state of the executor while running.
pub struct ExecutorState {
    /// Metadata for scheduling and running system tasks.
    system_task_metadata: Vec<SystemTaskMetadata>,
    /// The set of systems whose `component_access_set()` conflicts with this system set's conditions.
    set_condition_conflicting_systems: Vec<FixedBitSet>,
    /// Returns `true` if a system with non-`Send` access is running.
    local_thread_running: bool,
    /// Returns `true` if an exclusive system is running.
    exclusive_running: bool,
    /// The number of systems that are running.
    num_running_systems: usize,
    /// The number of dependencies each system has that have not been satisfied. A dependency
    /// is satisfied when the predecessor completes.
    num_dependencies_remaining: Vec<usize>,
    /// System sets whose conditions have been evaluated.
    evaluated_sets: FixedBitSet,
    /// Systems that have no remaining dependencies and are waiting to run.
    ready_systems: FixedBitSet,
    /// Ceux de `ready_systems` qui durent longtemps.
    ready_long: FixedBitSet,
    /// Durée totale (ns) des systèmes prêts et courts.
    short_work: u64,
    /// Systems that are running.
    running_systems: FixedBitSet,
    /// Systems that got skipped.
    skipped_systems: FixedBitSet,
    /// Systems whose conditions have been evaluated and were run or skipped.
    completed_systems: FixedBitSet,
    /// Systems that have run but have not had their buffers applied.
    unapplied_systems: FixedBitSet,
    /// Durée récente de chaque système (ns), gardée d'un passage à l'autre ; 0 : jamais mesuré.
    cost: Vec<u32>,
    /// Aides demandées et pas encore reparties.
    helpers: usize,
    /// Parmi elles, celles qui n'ont pas encore commencé.
    arriving: usize,
    /// Le fil appelant n'a rien trouvé à faire.
    caller_waiting: bool,
    /// When set, tells the executor that a thread has panicked.
    panic_payload: Option<Box<dyn Any + Send>>,
}

/// Ce qu'un fil doit faire après avoir regardé l'état.
enum Next {
    /// Lancer ce système.
    Run(usize),
    /// Point d'application : appliquer les commandes de ces systèmes.
    Apply(usize, FixedBitSet),
    /// Rien pour ce fil en ce moment.
    Wait,
    /// Tous les systèmes sont passés.
    Done,
}

/// Décision prise sous le verrou.
struct Decision {
    next: Next,
    /// Aides à faire venir, déjà comptées.
    call: usize,
    /// Prévenir le fil appelant.
    wake: bool,
}

/// Un système qui vient de finir.
struct Finished {
    system_index: usize,
    /// Durée (ns).
    cost: u32,
    result: Result<(), Box<dyn Any + Send>>,
}

impl Default for MultiThreadedExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemExecutor for MultiThreadedExecutor {
    fn init(&mut self, schedule: &SystemSchedule) {
        let state = self.state.get_mut().unwrap();
        // pre-allocate space
        let sys_count = schedule.system_ids.len();
        let set_count = schedule.set_ids.len();

        self.starting_systems = FixedBitSet::with_capacity(sys_count);
        state.evaluated_sets = FixedBitSet::with_capacity(set_count);
        state.ready_systems = FixedBitSet::with_capacity(sys_count);
        state.ready_long = FixedBitSet::with_capacity(sys_count);
        state.cost = vec![0; sys_count];
        state.running_systems = FixedBitSet::with_capacity(sys_count);
        state.completed_systems = FixedBitSet::with_capacity(sys_count);
        state.skipped_systems = FixedBitSet::with_capacity(sys_count);
        state.unapplied_systems = FixedBitSet::with_capacity(sys_count);

        state.system_task_metadata = Vec::with_capacity(sys_count);
        for index in 0..sys_count {
            state.system_task_metadata.push(SystemTaskMetadata {
                conflicting_systems: FixedBitSet::with_capacity(sys_count),
                condition_conflicting_systems: FixedBitSet::with_capacity(sys_count),
                dependents: schedule.system_dependents[index].clone(),
                is_send: schedule.systems[index].system.is_send(),
                is_exclusive: schedule.systems[index].access.is_exclusive(),
            });
            // A system with no dependencies is a starting system.
            if schedule.system_dependencies[index] == 0 {
                self.starting_systems.insert(index);
            }
        }

        {
            for index1 in 0..sys_count {
                let system1 = &schedule.systems[index1];
                for index2 in 0..index1 {
                    let system2 = &schedule.systems[index2];
                    if !system2.access.is_compatible(&system1.access) {
                        state.system_task_metadata[index1]
                            .conflicting_systems
                            .insert(index2);
                        state.system_task_metadata[index2]
                            .conflicting_systems
                            .insert(index1);
                    }
                }

                for index2 in 0..sys_count {
                    let system2 = &schedule.systems[index2];
                    if schedule.system_conditions[index1]
                        .iter()
                        .any(|condition| !system2.access.is_compatible(&condition.access))
                    {
                        state.system_task_metadata[index1]
                            .condition_conflicting_systems
                            .insert(index2);
                    }
                }
            }

            state.set_condition_conflicting_systems.clear();
            state.set_condition_conflicting_systems.reserve(set_count);
            for set_idx in 0..set_count {
                let mut conflicting_systems = FixedBitSet::with_capacity(sys_count);
                for sys_index in 0..sys_count {
                    let system = &schedule.systems[sys_index];
                    if schedule.set_conditions[set_idx]
                        .iter()
                        .any(|condition| !system.access.is_compatible(&condition.access))
                    {
                        conflicting_systems.insert(sys_index);
                    }
                }
                state
                    .set_condition_conflicting_systems
                    .push(conflicting_systems);
            }
        }

        state.num_dependencies_remaining = Vec::with_capacity(sys_count);
    }

    fn run(
        &mut self,
        schedule: &mut SystemSchedule,
        world: &mut World,
        _skip_systems: Option<&FixedBitSet>,
        error_handler: ErrorHandler,
    ) {
        if schedule.systems.is_empty() {
            return;
        }
        let state = self.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        // reset counts
        state.num_running_systems = 0;
        state.local_thread_running = false;
        state.exclusive_running = false;
        state.helpers = 0;
        state.arriving = 0;
        state.caller_waiting = false;
        state.short_work = 0;
        state
            .num_dependencies_remaining
            .clone_from(&schedule.system_dependencies);
        for system_index in self.starting_systems.ones() {
            state.set_ready(system_index);
        }

        // If stepping is enabled, make sure we skip those systems that should
        // not be run.
        #[cfg(feature = "bevy_debug_stepping")]
        if let Some(skipped_systems) = _skip_systems {
            debug_assert_eq!(skipped_systems.len(), state.completed_systems.len());
            // mark skipped systems as completed
            state.completed_systems |= skipped_systems;

            // signal the dependencies for each of the skipped systems, as
            // though they had run
            for system_index in skipped_systems.ones() {
                state.signal_dependents(system_index);
                state.unset_ready(system_index);
            }
        }

        let systems = SyncUnsafeCell::from_mut(schedule.systems.as_mut_slice()).as_slice_of_cells();
        {
            let pool = ComputeTaskPool::get_or_init(TaskPool::default);
            let shared = Shared {
                state: Mutex::new(Progress {
                    state: &mut *state,
                    conditions: Conditions {
                        system_conditions: &mut schedule.system_conditions,
                        set_conditions: &mut schedule.set_conditions,
                        sets_with_conditions_of_systems: &schedule.sets_with_conditions_of_systems,
                        systems_in_sets_with_conditions: &schedule.systems_in_sets_with_conditions,
                    },
                }),
                systems,
                world_cell: world.as_unsafe_world_cell(),
                error_handler,
                helpers: pool.thread_num().saturating_sub(1),
                signal: AtomicBool::new(false),
                caller: std::thread::current(),
            };
            let shared = &shared;
            // Seul d'abord : beaucoup de passages n'ont jamais besoin d'aide, et ouvrir la
            // réserve de fils a un prix.
            if let Some(first) = shared.work_alone() {
                // En attendant la fin, le fil appelant prend aussi les tâches de la réserve : une
                // aide qui n'a pas encore commencé n'a plus rien à faire, il l'écarte lui-même.
                pool.scope_with_executor(true, None, |scope| {
                    shared.work(scope, Some(first));
                });
            }
        }

        if self.apply_final_deferred {
            // Do one final apply buffers after all systems have completed
            // Commands should be applied while on the scope's thread, not the executor's thread
            let res = apply_deferred(&state.unapplied_systems, systems, world, error_handler);
            if let Err(payload) = res {
                state.panic_payload = Some(payload);
            }
            state.unapplied_systems.clear();
        }

        // check to see if there was a panic
        if let Some(payload) = state.panic_payload.take() {
            std::panic::resume_unwind(payload);
        }

        debug_assert!(state.ready_systems.is_clear());
        debug_assert!(state.running_systems.is_clear());
        state.evaluated_sets.clear();
        state.skipped_systems.clear();
        state.completed_systems.clear();
    }

    fn set_apply_final_deferred(&mut self, value: bool) {
        self.apply_final_deferred = value;
    }
}

impl<'a> Shared<'a> {
    fn lock(&self) -> MutexGuard<'_, Progress<'a>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fait avancer les systèmes sur le fil appelant. Rend `None` quand tout est fini, ou la
    /// décision en cours dès qu'une aide serait utile.
    fn work_alone(&self) -> Option<Decision> {
        let mut finished = None;
        let mut clock = Instant::now();
        loop {
            let decision = self.lock().decide(self, finished.take(), true);
            if decision.call > 0 {
                return Some(decision);
            }
            match self.run(decision.next, &mut clock) {
                Some(done) => finished = Some(done),
                // Personne d'autre ne travaille : ne rien trouver veut dire que tout est fini.
                None => return None,
            }
        }
    }

    /// Prend des systèmes tant qu'il y en a. Le fil appelant arrive avec sa première décision et
    /// reste jusqu'à la fin ; une aide repart dès qu'elle n'a plus rien à faire.
    fn work<'scope, 'env: 'scope>(
        &'env self,
        scope: &'scope Scope<'scope, 'env, ()>,
        first: Option<Decision>,
    ) {
        let caller = first.is_some();
        let mut decision = match first {
            Some(first) => first,
            None => {
                let mut progress = self.lock();
                progress.state.arriving -= 1;
                progress.decide(self, None, false)
            }
        };
        let mut clock = Instant::now();
        loop {
            if decision.wake || decision.call > 0 {
                if decision.wake {
                    self.signal.store(true, Ordering::Release);
                    self.caller.unpark();
                }
                for _ in 0..decision.call {
                    scope.spawn(async move { self.work(scope, None) });
                }
                // Prévenir les autres ne fait pas partie du système qui suit.
                clock = Instant::now();
            }
            let over = matches!(decision.next, Next::Done);
            let finished = self.run(decision.next, &mut clock);
            if finished.is_none() {
                if over || !caller {
                    return;
                }
                outside_launch_cost(|| self.wait());
                clock = Instant::now();
            }
            decision = self.lock().decide(self, finished, caller);
        }
    }

    /// Fil appelant : attend qu'une aide ait changé quelque chose.
    fn wait(&self) {
        for _ in 0..SPINS {
            if self.signal.swap(false, Ordering::Acquire) {
                return;
            }
            core::hint::spin_loop();
        }
        while !self.signal.swap(false, Ordering::Acquire) {
            std::thread::park();
        }
    }

    /// Lance ce qui a été décidé, hors du verrou. `None` s'il n'y a rien à lancer.
    ///
    /// `clock` : fin du système précédent sur ce fil. Une seule lecture de l'heure par système,
    /// car sur un système vide elle coûte autant que tout le reste.
    fn run(&self, next: Next, clock: &mut Instant) -> Option<Finished> {
        let (system_index, result) = match next {
            Next::Wait | Next::Done => return None,
            Next::Apply(system_index, unapplied_systems) => {
                // SAFETY: un point d'application est exclusif : aucun autre système ne tourne, et
                // `decide` n'en lance ni n'évalue aucun avant qu'il soit fini.
                let world = unsafe { self.world_cell.world_mut() };
                let result =
                    apply_deferred(&unapplied_systems, self.systems, world, self.error_handler);
                (system_index, result)
            }
            Next::Run(system_index) => {
                // SAFETY: `decide` a marqué ce système « en cours » pour ce fil seul : il n'existe
                // aucune autre référence.
                let system = unsafe { &mut *self.systems[system_index].get() };
                let result = outside_launch_cost(|| {
                    if system.access.is_exclusive() {
                        // SAFETY: système exclusif : aucun autre ne tourne, et `decide` n'en lance ni
                        // n'évalue aucun avant qu'il soit fini.
                        let world = unsafe { self.world_cell.world_mut() };
                        handle_errors(
                            |system| __rust_begin_short_backtrace::run(system, world),
                            &mut system.system,
                            self.error_handler,
                            "Exclusive system panicked",
                        )
                    } else {
                        handle_errors(
                            // SAFETY:
                            // - aucun système en conflit ne tourne (`can_run`), donc l'accès au monde
                            //   que demande celui-ci est libre ;
                            // - il n'est pas exclusif.
                            |system| unsafe {
                                __rust_begin_short_backtrace::run_unsafe(system, self.world_cell)
                            },
                            &mut system.system,
                            self.error_handler,
                            "System panicked",
                        )
                    }
                });
                (system_index, result)
            }
        };
        let now = Instant::now();
        let cost = u32::try_from(now.duration_since(*clock).as_nanos()).unwrap_or(u32::MAX);
        *clock = now;
        Some(Finished {
            system_index,
            cost,
            result,
        })
    }
}

impl Progress<'_> {
    /// Note le système que ce fil vient de finir, puis choisit ce qu'il fait ensuite.
    fn decide(&mut self, shared: &Shared, finished: Option<Finished>, caller: bool) -> Decision {
        if let Some(finished) = finished {
            self.state.finish_system_and_handle_dependents(finished);
        }
        if caller {
            self.state.caller_waiting = false;
        }
        let next = self.pick(shared, caller);
        let (mut call, mut wake) = (0, false);
        match next {
            Next::Run(_) | Next::Apply(..) if !self.state.exclusive_running => {
                let short = matches!(next, Next::Run(i) if !self.state.is_long(i));
                let mut others = self.waiting_work();
                // Un système court passe vite : ce fil prendra ensuite l'un des longs.
                others = others.saturating_sub(usize::from(short));
                if !caller && self.state.caller_waiting && others > 0 {
                    wake = true;
                    others -= 1;
                }
                let room = shared.helpers.saturating_sub(self.state.helpers);
                call = others.saturating_sub(self.state.arriving).min(room);
                self.state.helpers += call;
                self.state.arriving += call;
            }
            Next::Run(_) | Next::Apply(..) => {}
            Next::Wait | Next::Done if caller => self.state.caller_waiting = true,
            Next::Wait | Next::Done => {
                self.state.helpers -= 1;
                wake = self.state.caller_waiting;
            }
        }
        // Un système réservé au fil appelant ne doit pas attendre la fin des aides.
        if !caller && self.state.caller_waiting && !wake {
            wake = self.state.ready_systems.ones().any(|i| {
                let meta = &self.state.system_task_metadata[i];
                !meta.is_send && !meta.is_exclusive
            });
        }
        if wake {
            // Déjà prévenu : inutile de recommencer avant qu'il ait regardé.
            self.state.caller_waiting = false;
        }
        Decision { next, call, wake }
    }

    /// Nombre de fils que les systèmes prêts occuperaient utilement.
    fn waiting_work(&mut self) -> usize {
        let shorts = (self.state.short_work / SHARE) as usize;
        if self.state.ready_long.is_clear() {
            return shorts;
        }
        let state = &*self.state;
        let conditions = &self.conditions;
        let longs = state
            .ready_long
            .ones()
            .filter(|i| state.can_run(*i, conditions))
            .count();
        shorts + longs
    }

    /// Choisit un système pour ce fil et le marque « en cours » : les courts d'abord, dans
    /// l'ordre, puis le plus long.
    fn pick(&mut self, shared: &Shared, caller: bool) -> Next {
        if self.state.exclusive_running {
            return Next::Wait;
        }
        loop {
            let state = &*self.state;
            let conditions = &self.conditions;
            let suits = |i: &usize| {
                (caller || state.system_task_metadata[*i].anywhere())
                    && state.can_run(*i, conditions)
            };
            let short = state
                .ready_systems
                .difference(&state.ready_long)
                .find(suits);
            let Some(system_index) = short.or_else(|| {
                state
                    .ready_long
                    .ones()
                    .filter(suits)
                    // À durée égale, le premier.
                    .max_by_key(|i| (state.cost[*i], core::cmp::Reverse(*i)))
            }) else {
                let over = state.num_running_systems == 0 && state.ready_systems.is_clear();
                return if over { Next::Done } else { Next::Wait };
            };
            self.state.unset_ready(system_index);

            // SAFETY: ce système était prêt, donc pas en cours : aucune autre référence.
            let system = &mut unsafe { &mut *shared.systems[system_index].get() }.system;
            // SAFETY: `can_run` a répondu oui : aucun système en cours ne gêne ces conditions.
            let should_run = unsafe {
                self.state.should_run(
                    system_index,
                    system,
                    &mut self.conditions,
                    shared.world_cell,
                    shared.error_handler,
                )
            };
            if !should_run {
                // Ses dépendants sont peut-être prêts : on regarde de nouveau.
                self.state.skip_system_and_signal_dependents(system_index);
                continue;
            }

            let state = &mut *self.state;
            state.running_systems.insert(system_index);
            state.num_running_systems += 1;
            let meta = &state.system_task_metadata[system_index];
            state.local_thread_running |= !meta.anywhere();
            if !meta.is_exclusive {
                return Next::Run(system_index);
            }
            state.exclusive_running = true;
            if is_apply_deferred(&**system) {
                // TODO: avoid allocation
                let unapplied_systems = state.unapplied_systems.clone();
                state.unapplied_systems.clear();
                return Next::Apply(system_index, unapplied_systems);
            }
            return Next::Run(system_index);
        }
    }
}

impl SystemTaskMetadata {
    /// Peut tourner sur n'importe quel fil.
    fn anywhere(&self) -> bool {
        self.is_send && !self.is_exclusive
    }
}

impl MultiThreadedExecutor {
    /// Creates a new `multi_threaded` executor for use with a [`Schedule`].
    ///
    /// [`Schedule`]: crate::schedule::Schedule
    pub fn new() -> Self {
        Self {
            state: Mutex::new(ExecutorState::new()),
            starting_systems: FixedBitSet::new(),
            apply_final_deferred: true,
        }
    }
}

impl ExecutorState {
    fn new() -> Self {
        Self {
            system_task_metadata: Vec::new(),
            set_condition_conflicting_systems: Vec::new(),
            num_running_systems: 0,
            num_dependencies_remaining: Vec::new(),
            local_thread_running: false,
            exclusive_running: false,
            evaluated_sets: FixedBitSet::new(),
            ready_systems: FixedBitSet::new(),
            ready_long: FixedBitSet::new(),
            short_work: 0,
            running_systems: FixedBitSet::new(),
            skipped_systems: FixedBitSet::new(),
            completed_systems: FixedBitSet::new(),
            unapplied_systems: FixedBitSet::new(),
            cost: Vec::new(),
            helpers: 0,
            arriving: 0,
            caller_waiting: false,
            panic_payload: None,
        }
    }

    /// Un système jamais mesuré compte comme long : mieux vaut demander une aide de trop que
    /// faire attendre tout le monde derrière une première fois très lente.
    fn is_long(&self, system_index: usize) -> bool {
        let cost = self.cost[system_index];
        cost == 0 || cost >= LONG
    }

    fn set_ready(&mut self, system_index: usize) {
        self.ready_systems.insert(system_index);
        if self.is_long(system_index) {
            self.ready_long.insert(system_index);
        } else {
            self.short_work += u64::from(self.cost[system_index]);
        }
    }

    fn unset_ready(&mut self, system_index: usize) {
        if !self.ready_systems.contains(system_index) {
            return;
        }
        self.ready_systems.remove(system_index);
        if self.ready_long.contains(system_index) {
            self.ready_long.remove(system_index);
        } else {
            self.short_work -= u64::from(self.cost[system_index]);
        }
    }

    fn can_run(&self, system_index: usize, conditions: &Conditions) -> bool {
        let system_meta = &self.system_task_metadata[system_index];
        if system_meta.is_exclusive && self.num_running_systems > 0 {
            return false;
        }

        if !system_meta.is_send && self.local_thread_running {
            return false;
        }

        for set_idx in conditions.sets_with_conditions_of_systems[system_index]
            .difference(&self.evaluated_sets)
        {
            if !self.set_condition_conflicting_systems[set_idx].is_disjoint(&self.running_systems) {
                return false;
            }
        }

        if !system_meta
            .condition_conflicting_systems
            .is_disjoint(&self.running_systems)
        {
            return false;
        }

        self.skipped_systems.contains(system_index)
            || system_meta
                .conflicting_systems
                .is_disjoint(&self.running_systems)
    }

    /// # Safety
    /// * `world` must have permission to read any world data required by
    ///   the system's conditions: this includes conditions for the system
    ///   itself, and conditions for any of the system's sets.
    unsafe fn should_run(
        &mut self,
        system_index: usize,
        system: &mut ScheduleSystem,
        conditions: &mut Conditions,
        world: UnsafeWorldCell,
        error_handler: ErrorHandler,
    ) -> bool {
        let mut should_run = !self.skipped_systems.contains(system_index);

        for set_idx in conditions.sets_with_conditions_of_systems[system_index].ones() {
            if self.evaluated_sets.contains(set_idx) {
                continue;
            }

            // Evaluate the system set's conditions.
            // SAFETY:
            // - The caller ensures that `world` has permission to read any data
            //   required by the conditions.
            let set_conditions_met = unsafe {
                evaluate_and_fold_conditions(
                    &mut conditions.set_conditions[set_idx],
                    world,
                    error_handler,
                    system,
                    true,
                )
            };

            if !set_conditions_met {
                self.skipped_systems
                    .union_with(&conditions.systems_in_sets_with_conditions[set_idx]);
            }

            should_run &= set_conditions_met;
            self.evaluated_sets.insert(set_idx);
        }

        // Evaluate the system's conditions.
        // SAFETY:
        // - The caller ensures that `world` has permission to read any data
        //   required by the conditions.
        let system_conditions_met = unsafe {
            evaluate_and_fold_conditions(
                &mut conditions.system_conditions[system_index],
                world,
                error_handler,
                system,
                false,
            )
        };

        if !system_conditions_met {
            self.skipped_systems.insert(system_index);
        }

        should_run &= system_conditions_met;

        should_run
    }

    fn finish_system_and_handle_dependents(&mut self, finished: Finished) {
        let Finished {
            system_index,
            cost,
            result,
        } = finished;
        if let Err(payload) = result {
            // set the payload to propagate the error
            self.panic_payload = Some(payload);
        }

        let meta = &self.system_task_metadata[system_index];
        if meta.is_exclusive {
            self.exclusive_running = false;
        }
        if !meta.anywhere() {
            self.local_thread_running = false;
        }

        // Moyenne des derniers passages ; le premier compte seul. Zéro veut dire « jamais mesuré ».
        let cost = cost.max(1);
        let known = &mut self.cost[system_index];
        *known = match *known {
            0 => cost,
            old => old - old / 4 + cost / 4,
        };

        debug_assert!(self.num_running_systems >= 1);
        self.num_running_systems -= 1;
        self.running_systems.remove(system_index);
        self.completed_systems.insert(system_index);
        self.unapplied_systems.insert(system_index);

        self.signal_dependents(system_index);
    }

    fn skip_system_and_signal_dependents(&mut self, system_index: usize) {
        self.completed_systems.insert(system_index);
        self.signal_dependents(system_index);
    }

    /// Called when `system_index` completes, satisfying one dependency for each of its
    /// dependents and marking any that become ready to run.
    fn signal_dependents(&mut self, system_index: usize) {
        for rank in 0..self.system_task_metadata[system_index].dependents.len() {
            let dep_idx = self.system_task_metadata[system_index].dependents[rank];
            let remaining = &mut self.num_dependencies_remaining[dep_idx];
            debug_assert!(*remaining >= 1);
            *remaining -= 1;
            if *remaining == 0 && !self.completed_systems.contains(dep_idx) {
                self.set_ready(dep_idx);
            }
        }
    }
}

fn apply_deferred(
    unapplied_systems: &FixedBitSet,
    systems: &[SyncUnsafeCell<SystemWithAccess>],
    world: &mut World,
    error_handler: ErrorHandler,
) -> Result<(), Box<dyn Any + Send>> {
    for system_index in unapplied_systems.ones() {
        // SAFETY: none of these systems are running, no other references exist
        let system = &mut unsafe { &mut *systems[system_index].get() }.system;
        handle_errors(
            |system| {
                system.apply_deferred(world);
                Ok(())
            },
            system,
            error_handler,
            "Encountered a panic while applying system buffers",
        )?;
    }
    Ok(())
}

/// # Safety
/// - `world` must have permission to read any world data
///   required by `conditions`.
unsafe fn evaluate_and_fold_conditions(
    conditions: &mut [ConditionWithAccess],
    world: UnsafeWorldCell,
    error_handler: ErrorHandler,
    for_system: &ScheduleSystem,
    on_set: bool,
) -> bool {
    #[expect(
        clippy::unnecessary_fold,
        reason = "Short-circuiting here would prevent conditions from mutating their own state as needed."
    )]
    conditions
        .iter_mut()
        .map(|ConditionWithAccess { condition, .. }| {
            let potential_unwind = std::panic::catch_unwind(AssertUnwindSafe(||
                // SAFETY:
                // - The caller ensures that `world` has permission to read any data
                //   required by the condition.
                unsafe {__rust_begin_short_backtrace::readonly_run_unsafe(&mut **condition, world)}
            ));
            match potential_unwind {
                // Let the error handler handle the panic
                Err(payload) => {
                    __rust_begin_short_backtrace::error_handler(
                        error_handler,
                        BevyError::panic(
                            "Encountered panic",
                            payload,
                        ),
                        ErrorContext::RunCondition {
                            name: condition.name(),
                            last_run: condition.get_last_run(),
                            system: for_system.name(),
                            on_set,
                        },
                    ); false},
                // Condition returned an error, let the error handler handle it
                Ok(Err(RunSystemError::Failed(err))) => {
                    __rust_begin_short_backtrace::error_handler(
                        error_handler,
                        err,
                        ErrorContext::RunCondition {
                            name: condition.name(),
                            last_run: condition.get_last_run(),
                            system: for_system.name(),
                            on_set,
                        },
                    ); false
                },
                Ok(Err(RunSystemError::Skipped(_))) => false,
                Ok(Ok(result)) => result,
            }
        })
        .fold(true, |acc, res| acc && res)
}

/// Handle a potential panic or failed system by invoking the error handler
/// and/or returning a panic payload with which to resume unwinding.
fn handle_errors(
    f: impl FnOnce(&mut BoxedSystem) -> Result<(), RunSystemError>,
    system: &mut BoxedSystem,
    error_handler: ErrorHandler,
    error_message: &str,
) -> Result<(), Box<dyn Any + Send>> {
    let potential_unwind = std::panic::catch_unwind(AssertUnwindSafe(|| f(system)));
    match potential_unwind {
        // Let the error handler handle the panic, passing on any panic it throws
        Err(payload) => std::panic::catch_unwind(AssertUnwindSafe(|| {
            __rust_begin_short_backtrace::error_handler(
                error_handler,
                BevyError::panic(error_message, payload),
                ErrorContext::System {
                    name: system.name(),
                    last_run: system.get_last_run(),
                },
            );
        })),
        // System returned an error, let the error handler handle it, passing on any panic it throws
        Ok(Err(RunSystemError::Failed(err))) => std::panic::catch_unwind(AssertUnwindSafe(|| {
            __rust_begin_short_backtrace::error_handler(
                error_handler,
                err,
                ErrorContext::System {
                    name: system.name(),
                    last_run: system.get_last_run(),
                },
            );
        })),
        // Success (or skipped system)
        _ => Ok(()),
    }
}

/// New-typed [`ThreadExecutor`] [`Resource`] that is used to run systems on the main thread
#[derive(Resource, Clone)]
pub struct MainThreadExecutor(pub Arc<ThreadExecutor<'static>>);

impl Default for MainThreadExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl MainThreadExecutor {
    /// Creates a new executor that can be used to run systems on the main thread.
    pub fn new() -> Self {
        MainThreadExecutor(TaskPool::get_thread_executor())
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use core::{
        panic::AssertUnwindSafe,
        sync::atomic::{AtomicBool, Ordering::Relaxed},
    };
    use std::panic::catch_unwind;

    use crate::{
        change_detection::Tick,
        error::{BevyError, ErrorContext, FallbackErrorHandler},
        prelude::Resource,
        schedule::{IntoScheduleConfigs, MultiThreadedExecutor, Schedule},
        system::{
            Commands, NonSendMut, SystemAccess, SystemMeta, SystemParam, SystemParamValidationError,
        },
        world::{unsafe_world_cell::UnsafeWorldCell, World},
    };

    #[derive(Resource)]
    struct R;

    struct ExclusiveMarker;

    // SAFETY: No world data is accessed.
    unsafe impl SystemParam for ExclusiveMarker {
        type State = ();
        type Item<'world, 'state> = ExclusiveMarker;

        fn init_state(_world: &mut World) -> Self::State {}

        fn init_access(
            _state: &Self::State,
            system_meta: &mut SystemMeta,
            system_access: &mut SystemAccess,
            _world: &mut World,
        ) {
            system_access.require_exclusive_access::<Self>(system_meta);
        }

        unsafe fn get_param<'world, 'state>(
            _state: &'state mut Self::State,
            _system_meta: &SystemMeta,
            _world: UnsafeWorldCell<'world>,
            _change_tick: Tick,
        ) -> Result<Self::Item<'world, 'state>, SystemParamValidationError> {
            Ok(ExclusiveMarker)
        }
    }

    #[test]
    fn skipped_systems_notify_dependents() {
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.set_executor(MultiThreadedExecutor::new());
        schedule.add_systems(
            (
                (|| {}).run_if(|| false),
                // This system depends on a system that is always skipped.
                |mut commands: Commands| {
                    commands.insert_resource(R);
                },
            )
                .chain(),
        );
        schedule.run(&mut world);
        assert!(world.get_resource::<R>().is_some());
    }

    /// Regression test for case where exclusive system left local thread state as not
    /// cleared and prevented subsequent non-send system runs
    #[test]
    fn exclusive_system_reporting_send_releases_the_local_thread() {
        #[derive(Default)]
        struct NonSendMarker(bool);

        let mut world = World::new();
        world.insert_non_send(NonSendMarker::default());

        let mut schedule = Schedule::default();
        schedule.set_executor(MultiThreadedExecutor::new());
        schedule.add_systems(
            (
                |_: ExclusiveMarker| {},
                |mut marker: NonSendMut<NonSendMarker>| {
                    marker.0 = true;
                },
            )
                .chain(),
        );

        schedule.run(&mut world);
        assert!(world.non_send::<NonSendMarker>().0);
    }

    /// Regression test for a weird bug flagged by MIRI in
    /// `spawn_exclusive_system_task`, related to a `&mut World` being captured
    /// inside an `async` block and somehow remaining alive even after its last use.
    #[test]
    fn check_spawn_exclusive_system_task_miri() {
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.set_executor(MultiThreadedExecutor::new());
        schedule.add_systems(((|_: Commands| {}), |_: Commands| {}).chain());
        schedule.run(&mut world);
    }

    #[test]
    fn panic_to_error() {
        let mut world = World::new();

        let mut schedule_error = Schedule::default();
        schedule_error.set_executor(MultiThreadedExecutor::new());
        schedule_error.add_systems(|| Err(BevyError::ignore("")));

        let mut schedule_panic = Schedule::default();
        schedule_panic.set_executor(MultiThreadedExecutor::new());
        schedule_panic.add_systems(|| {
            panic!("System's panic payload");
        });

        static HANDLER_CALLED: AtomicBool = AtomicBool::new(false);
        fn handle(_: BevyError, ctx: ErrorContext) {
            assert!(matches!(ctx, ErrorContext::System { .. }));
            HANDLER_CALLED.store(true, Relaxed);
        }
        world.insert_resource(FallbackErrorHandler(handle));

        // System error
        schedule_error.run(&mut world);
        assert!(HANDLER_CALLED.load(Relaxed));

        // System panic
        HANDLER_CALLED.store(false, Relaxed);
        schedule_panic.run(&mut world);
        assert!(HANDLER_CALLED.load(Relaxed));

        const PANIC_PAYLOAD: &str = "UwU";
        fn panic(_: BevyError, ctx: ErrorContext) {
            assert!(matches!(ctx, ErrorContext::System { .. }));
            panic!("{}", PANIC_PAYLOAD);
        }
        world.insert_resource(FallbackErrorHandler(panic));

        // System error, handler panic
        let result = catch_unwind(AssertUnwindSafe(|| schedule_error.run(&mut world)));
        let payload = result.unwrap_err();
        assert_eq!(
            payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .unwrap_or_else(|| payload.downcast_ref::<&str>().unwrap()),
            PANIC_PAYLOAD
        );

        // System panic, handler panic
        let result = catch_unwind(AssertUnwindSafe(|| schedule_panic.run(&mut world)));
        let payload = result.unwrap_err();
        assert_eq!(
            payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .unwrap_or_else(|| payload.downcast_ref::<&str>().unwrap()),
            PANIC_PAYLOAD
        );

        static SYSTEM_RAN: AtomicBool = AtomicBool::new(false);
        let system = || {
            SYSTEM_RAN.store(true, Relaxed);
        };
        let mut schedule_condition_error = Schedule::default();
        schedule_condition_error.set_executor(MultiThreadedExecutor::new());
        schedule_condition_error.add_systems(system.run_if(|| Err(BevyError::ignore(""))));

        let mut schedule_condition_panic = Schedule::default();
        schedule_condition_panic.set_executor(MultiThreadedExecutor::new());
        schedule_condition_panic.add_systems(system.run_if(|| {
            panic!("Condition's panic payload");
        }));

        world.insert_resource(FallbackErrorHandler(handle));

        // Condition error
        schedule_error.run(&mut world);
        assert!(HANDLER_CALLED.load(Relaxed));
        assert!(!SYSTEM_RAN.load(Relaxed));

        // Condition panic
        HANDLER_CALLED.store(false, Relaxed);
        schedule_panic.run(&mut world);
        assert!(HANDLER_CALLED.load(Relaxed));
        assert!(!SYSTEM_RAN.load(Relaxed));

        world.insert_resource(FallbackErrorHandler(panic));

        // Condition error, handler panic
        let result = catch_unwind(AssertUnwindSafe(|| schedule_error.run(&mut world)));
        let payload = result.unwrap_err();
        assert_eq!(
            payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .unwrap_or_else(|| payload.downcast_ref::<&str>().unwrap()),
            PANIC_PAYLOAD
        );
        assert!(!SYSTEM_RAN.load(Relaxed));

        // Condition panic, handler panic
        let result = catch_unwind(AssertUnwindSafe(|| schedule_panic.run(&mut world)));
        let payload = result.unwrap_err();
        assert_eq!(
            payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .unwrap_or_else(|| payload.downcast_ref::<&str>().unwrap()),
            PANIC_PAYLOAD
        );
        assert!(!SYSTEM_RAN.load(Relaxed));
    }

    /// Un mélange de systèmes courts, longs, exclusifs, `!Send` et conditionnels donne le même
    /// résultat que l'ordre écrit, à chaque passage, et chaque système passe une seule fois.
    #[test]
    fn mixed_systems_run_once_and_in_order() {
        use crate::{
            schedule::SystemSet,
            system::{Local, ResMut},
        };
        use alloc::vec::Vec;
        use std::time::{Duration, Instant};

        #[derive(Resource, Default)]
        struct Log(Vec<usize>);
        #[derive(Resource, Default)]
        struct Counters<const N: usize>(usize);
        #[derive(Default)]
        struct Local1(usize);
        #[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
        struct Never;

        fn busy(micros: u64) {
            let start = Instant::now();
            while start.elapsed() < Duration::from_micros(micros) {
                core::hint::spin_loop();
            }
        }
        fn count<const N: usize, const MICROS: u64>(mut c: ResMut<Counters<N>>) {
            busy(MICROS);
            c.0 += 1;
        }

        let mut world = World::new();
        world.init_resource::<Log>();
        world.init_resource::<Counters<0>>();
        world.init_resource::<Counters<1>>();
        world.init_resource::<Counters<2>>();
        world.init_resource::<Counters<3>>();
        world.insert_non_send(Local1::default());

        let mut schedule = Schedule::default();
        schedule.set_executor(MultiThreadedExecutor::new());
        schedule.configure_sets(Never.run_if(|| false));
        schedule.add_systems((
            count::<0, 100>,
            count::<1, 80>,
            count::<2, 0>,
            count::<3, 150>,
            |mut local: NonSendMut<Local1>| local.0 += 1,
            (
                |mut log: ResMut<Log>| log.0.push(0),
                |world: &mut World| world.resource_mut::<Log>().0.push(1),
                |mut commands: Commands, mut run: Local<usize>| {
                    *run += 1;
                    commands.queue(|world: &mut World| world.resource_mut::<Log>().0.push(2));
                },
                |mut log: ResMut<Log>| {
                    busy(60);
                    log.0.push(3);
                },
                (|mut log: ResMut<Log>| log.0.push(99)).in_set(Never),
                |mut log: ResMut<Log>| log.0.push(4),
            )
                .chain(),
        ));
        const RUNS: usize = 300;
        for _ in 0..RUNS {
            schedule.run(&mut world);
        }
        assert_eq!(world.resource::<Counters<0>>().0, RUNS);
        assert_eq!(world.resource::<Counters<1>>().0, RUNS);
        assert_eq!(world.resource::<Counters<2>>().0, RUNS);
        assert_eq!(world.resource::<Counters<3>>().0, RUNS);
        assert_eq!(world.non_send::<Local1>().0, RUNS);
        let log = &world.resource::<Log>().0;
        assert_eq!(log.len(), 5 * RUNS);
        for run in log.chunks(5) {
            assert_eq!(run, [0, 1, 2, 3, 4]);
        }
    }

    /// Une panne dans un long système sort du passage, et le suivant se déroule normalement.
    #[test]
    fn a_panic_among_long_systems_leaves_the_schedule_usable() {
        use core::sync::atomic::AtomicUsize;
        static RUNS: AtomicUsize = AtomicUsize::new(0);
        fn long() {
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        let mut world = World::new();
        let mut schedule = Schedule::default();
        schedule.set_executor(MultiThreadedExecutor::new());
        schedule.add_systems((long, long, long, || {
            long();
            if RUNS.fetch_add(1, Relaxed) == 2 {
                panic!("third run");
            }
        }));
        for run in 0..6 {
            let result = catch_unwind(AssertUnwindSafe(|| schedule.run(&mut world)));
            assert_eq!(result.is_err(), run == 2);
        }
    }
}
