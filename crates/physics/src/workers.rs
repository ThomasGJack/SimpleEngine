//! Fils de calcul de la physique 3D (phase 117).
//!
//! `rapier3d` donne le même résultat au bit près quel que soit le nombre de fils : le choisir
//! selon la charge ne change donc que la durée. Un petit monde reste sur un seul fil, moins
//! cher que d'en réveiller plusieurs. Le navigateur n'a qu'un fil.

/// Corps éveillés à partir desquels plusieurs fils vont plus vite qu'un seul.
#[cfg(not(target_arch = "wasm32"))]
const WORTH_IT: usize = 400;
/// Corps éveillés qui occupent bien un fil. Mesuré sur 8 cœurs (16 fils) : 1 600 corps vont
/// aussi vite sur 8 fils que sur 16, 5 000 y gagnent encore 8 %.
#[cfg(not(target_arch = "wasm32"))]
const PER_THREAD: usize = 200;

/// Réserve de fils d'un monde physique.
#[derive(Default)]
pub(crate) struct Workers {
    #[cfg(not(target_arch = "wasm32"))]
    pool: Option<std::sync::Arc<rayon::ThreadPool>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Workers {
    /// Fils à employer pour `active` corps éveillés ; `wanted` est le réglage (0 :
    /// automatique).
    fn count(wanted: usize, active: usize) -> usize {
        if wanted > 0 {
            return wanted;
        }
        if active < WORTH_IT {
            return 1;
        }
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        (active / PER_THREAD).next_power_of_two().min(cores)
    }

    /// Lance `work` sur le bon nombre de fils. Renvoie aussi ce nombre.
    pub(crate) fn run<R: Send>(
        &mut self,
        wanted: usize,
        active: usize,
        work: impl FnOnce() -> R + Send,
    ) -> (R, usize) {
        let count = Self::count(wanted, active);
        if self
            .pool
            .as_ref()
            .is_none_or(|p| p.current_num_threads() != count)
        {
            self.pool = pool(count);
        }
        match &self.pool {
            Some(pool) => (
                pool.install(|| awake(active, work)),
                pool.current_num_threads(),
            ),
            // La machine refuse de créer des fils : réserve commune du moteur.
            None => (work(), rayon::current_num_threads()),
        }
    }
}

/// Lance `work` en gardant éveillés les autres fils de la réserve. Le calcul enchaîne des
/// dizaines de petites boucles parallèles par tick : endormir puis réveiller les fils entre deux
/// coûtait autant que certaines d'entre elles. Un fil qui attend prend le travail des autres ou
/// laisse sa place ; il se rendort dès que `work` est fini.
#[cfg(not(target_arch = "wasm32"))]
fn awake<R>(active: usize, work: impl FnOnce() -> R) -> R {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// Plus personne n'entre : un fil arrivé en retard pourrait être au milieu d'un calcul
    /// que tout le monde attend.
    const CLOSED: usize = 1 << 30;
    const DONE: usize = 1 << 31;
    /// Attente la plus longue pour que tous les fils arrivent.
    const GATHERING: std::time::Duration = std::time::Duration::from_micros(100);
    /// Tours sans travail avant de laisser la place aux autres programmes.
    const PATIENCE: u32 = 200;

    /// Un seul monde à la fois : deux mondes qui partagent la réserve retiendraient chacun le
    /// fil dont l'autre attend la fin.
    static BUSY: AtomicBool = AtomicBool::new(false);

    /// Prévient les fils à la fin, même si `work` panique.
    struct End(Arc<AtomicUsize>);
    impl Drop for End {
        fn drop(&mut self) {
            self.0.fetch_or(DONE, Ordering::AcqRel);
            BUSY.store(false, Ordering::Release);
        }
    }

    let threads = rayon::current_num_threads();
    if threads < 2 || active < WORTH_IT || BUSY.swap(true, Ordering::AcqRel) {
        return work();
    }
    let state = End(Arc::new(AtomicUsize::new(0)));
    let (seen, caller) = (Arc::clone(&state.0), rayon::current_thread_index());
    rayon::spawn_broadcast(move |context| {
        if Some(context.index()) == caller || seen.fetch_add(1, Ordering::AcqRel) >= CLOSED {
            return;
        }
        let mut idle = 0;
        while seen.load(Ordering::Acquire) < DONE {
            if rayon::yield_now() == Some(rayon::Yield::Executed) {
                idle = 0;
            } else if idle < PATIENCE {
                idle += 1;
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
    });
    let started = std::time::Instant::now();
    while state.0.load(Ordering::Acquire) < threads - 1 && started.elapsed() < GATHERING {
        std::hint::spin_loop();
    }
    state.0.fetch_or(CLOSED, Ordering::AcqRel);
    work()
}

/// Réserve de `count` fils, partagée par tous les mondes du programme. Celle d'un seul fil
/// ne l'est pas : deux petits mondes s'attendraient l'un l'autre.
#[cfg(not(target_arch = "wasm32"))]
fn pool(count: usize) -> Option<std::sync::Arc<rayon::ThreadPool>> {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, PoisonError};

    static SHARED: Mutex<BTreeMap<usize, Arc<rayon::ThreadPool>>> = Mutex::new(BTreeMap::new());
    let build = || {
        rayon::ThreadPoolBuilder::new()
            .num_threads(count)
            .thread_name(|i| format!("physique-{i}"))
            .build()
            .ok()
            .map(Arc::new)
    };
    if count == 1 {
        return build();
    }
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(pool) = shared.get(&count) {
        return Some(Arc::clone(pool));
    }
    let pool = build()?;
    shared.insert(count, Arc::clone(&pool));
    Some(pool)
}

#[cfg(target_arch = "wasm32")]
impl Workers {
    /// Lance `work` sur le seul fil du navigateur.
    pub(crate) fn run<R>(
        &mut self,
        _wanted: usize,
        _active: usize,
        work: impl FnOnce() -> R,
    ) -> (R, usize) {
        (work(), 1)
    }
}
