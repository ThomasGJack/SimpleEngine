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
            Some(pool) => (pool.install(work), pool.current_num_threads()),
            // La machine refuse de créer des fils : réserve commune du moteur.
            None => (work(), rayon::current_num_threads()),
        }
    }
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
