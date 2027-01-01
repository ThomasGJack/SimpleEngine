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

/// Durée d'un tick (ms) qui occupe bien un fil : quelques centaines d'éclats de verre emmêlés
/// coûtent dix fois plus que les mêmes corps posés à plat, leur nombre ne suffit pas. Seize objets
/// mous valent 3,5 ms sur un fil : sur 8 cœurs, 4 fils les calculent deux fois plus vite.
#[cfg(not(target_arch = "wasm32"))]
const MS_PER_THREAD: f32 = 1.0;
/// Part de chaque fil supplémentaire qui sert vraiment.
#[cfg(not(target_arch = "wasm32"))]
const YIELD: f32 = 0.6;

/// Fils que plusieurs mondes se partagent, un monde à la fois.
#[cfg(not(target_arch = "wasm32"))]
struct Crew {
    pool: rayon::ThreadPool,
    turn: std::sync::Mutex<()>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Crew {
    /// Lance le tick d'un monde, chacun son tour. Sans ce tour, un fil qui attend la fin d'un
    /// travail du premier monde prendrait en attendant le tick entier d'un second, et le second
    /// pourrait attendre un travail resté dessous dans sa pile : les deux se figeraient.
    fn install<R: Send>(&self, work: impl FnOnce() -> R + Send) -> R {
        // Un seul fil : il n'est qu'à ce monde. Déjà sur un de ces fils : le tour est pris par le
        // monde qui nous appelle.
        if self.pool.current_num_threads() == 1 || self.pool.current_thread_index().is_some() {
            return self.pool.install(work);
        }
        let _turn = (self.turn.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        if rayon::current_thread_index().is_none() {
            return self.pool.install(work);
        }
        // Appelé d'un fil d'une autre réserve : `install` lui ferait prendre un autre travail en
        // attendant, peut-être un monde qui veut ce même tour. Un fil de passage attend pour lui.
        let mut work = Some(work);
        let mut done = None;
        let ran = std::thread::scope(|scope| {
            let errand = || done = work.take().map(|work| self.pool.install(work));
            std::thread::Builder::new()
                .name("physique-attente".to_owned())
                .spawn_scoped(scope, errand)
                .map(std::thread::ScopedJoinHandle::join)
        });
        if let Ok(Err(panic)) = ran {
            std::panic::resume_unwind(panic);
        }
        match (done, work) {
            (Some(done), _) => done,
            // La machine refuse un fil de plus : ce fil fait le travail lui-même.
            (None, Some(work)) => work(),
            (None, None) => unreachable!("le travail est fait ou rendu"),
        }
    }
}

/// Réserve de fils d'un monde physique.
#[derive(Default)]
pub(crate) struct Workers {
    #[cfg(not(target_arch = "wasm32"))]
    pool: Option<std::sync::Arc<Crew>>,
    /// Durée du dernier tick (ms) s'il avait tenu sur un seul fil.
    #[cfg(not(target_arch = "wasm32"))]
    load: f32,
}

#[cfg(not(target_arch = "wasm32"))]
impl Workers {
    /// Fils à employer pour `active` corps éveillés quand le tick précédent valait `load` ms sur
    /// un seul fil ; `wanted` est le réglage (0 : automatique).
    fn count(wanted: usize, active: usize, load: f32) -> usize {
        if wanted > 0 {
            return wanted;
        }
        // Tout dort : un tick lent vient alors de la machine, il n'y a rien à répartir.
        if active == 0 {
            return 1;
        }
        let by_load = (load / MS_PER_THREAD) as usize;
        let by_bodies = if active < WORTH_IT {
            1
        } else {
            active / PER_THREAD
        };
        let threads = by_bodies.max(by_load);
        if threads <= 1 {
            return 1;
        }
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        threads.next_power_of_two().min(cores)
    }

    /// Lance `work` sur le bon nombre de fils. Renvoie aussi ce nombre.
    pub(crate) fn run<R: Send>(
        &mut self,
        wanted: usize,
        active: usize,
        work: impl FnOnce() -> R + Send,
    ) -> (R, usize) {
        let count = Self::count(wanted, active, self.load);
        if self
            .pool
            .as_ref()
            .is_none_or(|p| p.pool.current_num_threads() != count)
        {
            self.pool = pool(count);
        }
        let started = std::time::Instant::now();
        let done = match &self.pool {
            Some(crew) => (crew.install(work), crew.pool.current_num_threads()),
            // La machine refuse de créer des fils : réserve commune du moteur.
            None => (work(), rayon::current_num_threads()),
        };
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        self.load = ms * (1.0 + YIELD * (done.1 as f32 - 1.0));
        done
    }
}

/// Applique `work` à chaque élément sur `threads` fils au plus, depuis un
/// [`crate::PhysicsDriver`]. Un petit monde tourne sur un seul fil : un pilote qui a beaucoup à
/// calculer s'y trouverait à l'étroit. Le fil appelant commence aussitôt, sans attendre le réveil
/// des autres. Chaque élément n'est vu que par un fil : le résultat ne dépend pas de leur nombre.
pub fn share<T: Send>(threads: usize, items: &mut [T], chunk: usize, work: impl Fn(&mut T) + Sync) {
    #[cfg(not(target_arch = "wasm32"))]
    if threads > 1
        && items.len() > chunk
        && let Some(crew) = pool(threads)
    {
        use std::sync::{Mutex, PoisonError};

        let left = Mutex::new(items.chunks_mut(chunk.max(1)));
        let help = || {
            loop {
                let next = left.lock().unwrap_or_else(PoisonError::into_inner).next();
                let Some(some) = next else { return };
                some.iter_mut().for_each(&work);
            }
        };
        crew.pool.in_place_scope(|scope| {
            for _ in 1..threads {
                scope.spawn(|_| help());
            }
            help();
        });
        return;
    }
    let _ = (threads, chunk);
    items.iter_mut().for_each(work);
}

/// Réserve de `count` fils, partagée par tous les mondes du programme. Celle d'un seul fil
/// ne l'est pas : deux petits mondes s'attendraient l'un l'autre.
#[cfg(not(target_arch = "wasm32"))]
fn pool(count: usize) -> Option<std::sync::Arc<Crew>> {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, PoisonError};

    static SHARED: Mutex<BTreeMap<usize, Arc<Crew>>> = Mutex::new(BTreeMap::new());
    let build = || {
        rayon::ThreadPoolBuilder::new()
            .num_threads(count)
            .thread_name(|i| format!("physique-{i}"))
            .start_handler(|_| se_threads::helper())
            .build()
            .ok()
            .map(|pool| {
                let turn = Mutex::new(());
                Arc::new(Crew { pool, turn })
            })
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn a_few_costly_bodies_get_several_threads() {
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        // Seize objets mous épars, puis le même tick une fois réparti.
        assert_eq!(Workers::count(0, 16, 3.5), 4.min(cores));
        assert_eq!(Workers::count(0, 16, 4.3), 4.min(cores));
        // Un petit monde ne réveille personne, un monde endormi non plus.
        assert_eq!(Workers::count(0, 16, 0.9), 1);
        assert_eq!(Workers::count(0, 0, 50.0), 1);
        assert_eq!(Workers::count(3, 16, 0.9), 3);
    }
}
