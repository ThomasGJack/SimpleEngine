//! Parallélisme déterministe des systèmes lourds (phase 98, Élan 1).
//!
//! Les systèmes coûteux (navigation des foules, animation, physique…) découpent leur travail
//! en morceaux traités sur plusieurs fils, puis appliquent les résultats **dans l'ordre**,
//! sur le fil principal : le résultat est identique au calcul sur un seul fil, quel que soit
//! le nombre de cœurs.
//!
//! Phase 101 : les morceaux tournent sur la réserve de fils persistante de `rayon` (fils
//! lancés une fois) au lieu de fils lancés à chaque appel : [`par_for_each_mut`] et
//! [`par_fill`] n'allouent rien, ce qui garde le tick sans allocation une fois chaud.
//!
//! Découpage : quelques morceaux par fil ([`worker_threads`] : tous les cœurs par défaut), réglable
//! avec [`set_worker_threads`] (`1` = tout sur le fil appelant, utile pour comparer). Le
//! découpage ne change jamais le résultat.

use std::sync::atomic::{AtomicUsize, Ordering};

/// 0 = automatique (tous les cœurs).
static WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Cœurs disponibles, lus au premier appel.
static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Lance les fils de calcul d'un jeu à l'écran, au rang du fil qui les attend (`se_threads`). À
/// appeler avant le premier tick ; sans cet appel, ils se lancent au premier usage, au rang
/// ordinaire.
#[cfg(not(target_arch = "wasm32"))]
pub fn start_workers() {
    // Déjà lancés : ils gardent leur rang.
    let _ = rayon::ThreadPoolBuilder::new()
        .start_handler(|_| se_threads::helper())
        .build_global();
    se_ecs::schedule::start_system_threads(se_threads::helper);
}

/// Nombre de fils utilisés par [`par_map`] et [`par_for_each_mut`].
#[must_use]
pub fn worker_threads() -> usize {
    match WORKERS.load(Ordering::Relaxed) {
        // Lu une fois : sous Linux, `available_parallelism` relit les fichiers des cgroups
        // et alloue à chaque appel (phase 101).
        0 => *CORES
            .get_or_init(|| std::thread::available_parallelism().map_or(1, std::num::NonZero::get)),
        n => n,
    }
}

/// Fixe le nombre de fils (`0` = automatique, `1` = séquentiel).
pub fn set_worker_threads(threads: usize) {
    WORKERS.store(threads, Ordering::Relaxed);
}

/// Valeur donnée à [`set_worker_threads`] (`0` = automatique).
#[must_use]
pub fn chosen_worker_threads() -> usize {
    WORKERS.load(Ordering::Relaxed)
}

/// Morceaux par fil en réglage automatique : un fil en retard laisse les suivants aux autres.
const PARTS_PER_THREAD: usize = 3;

/// Taille des morceaux : au moins `min_chunk` éléments ; quelques morceaux par fil en
/// automatique, un seul quand le nombre de fils est fixé.
pub(crate) fn chunk_size(len: usize, min_chunk: usize) -> usize {
    let workers = worker_threads().max(1);
    let parts = if workers > 1 && WORKERS.load(Ordering::Relaxed) == 0 {
        workers * PARTS_PER_THREAD
    } else {
        workers
    };
    len.div_ceil(parts).max(min_chunk.max(1))
}

/// Lance `a` et `b` en même temps (l'une après l'autre avec un seul fil) et rend leurs
/// résultats. Le compilateur garantit qu'elles n'écrivent pas au même endroit : le résultat
/// ne dépend pas du nombre de fils. N'alloue rien.
pub fn par_join<A, B, RA, RB>(a: A, b: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    if worker_threads() <= 1 {
        (a(), b())
    } else {
        rayon::join(a, b)
    }
}

/// Lance un long calcul à part, sur la moitié des cœurs au plus : ses [`par_for_each_mut`] ne
/// prennent pas la place de ceux du jeu. Attend sa fin ; à appeler depuis un autre fil que celui
/// du jeu. `at_once` calculs semblables se partagent ces cœurs.
pub fn par_aside<R: Send>(at_once: usize, work: impl FnOnce() -> R + Send) -> R {
    let threads = (worker_threads() / 2 / at_once.max(1)).max(1);
    match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
        Ok(pool) => pool.install(work),
        Err(_) => work(),
    }
}

/// Fils réservés aux calculs à côté du jeu : choisis selon la machine tant que rien ne les fixe.
static BESIDE_THREADS: AtomicUsize = AtomicUsize::new(usize::MAX);

/// Fils réservés d'office : quatre à partir de seize fils de calcul, aucun en dessous. Mesuré sur
/// seize fils (phase 184) : huit font dépasser plus souvent le temps visé, et sur quatre cœurs un
/// seul fil de plus rallonge déjà quelques images.
const fn beside_by_default(workers: usize) -> usize {
    if workers >= 16 { 4 } else { 0 }
}

/// Réserve des calculs à côté du jeu, créée au premier.
static BESIDE: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();

/// Fixe les fils réservés à [`par_beside`] (`0` : ceux du jeu). Sans cet appel, quatre sur une
/// machine d'au moins seize fils, aucun sinon. À appeler avant le premier calcul : la réserve ne
/// change plus ensuite.
pub fn set_beside_threads(threads: usize) {
    BESIDE_THREADS.store(threads, Ordering::Relaxed);
}

/// Fait `work`, un calcul répété à chaque tick à côté du jeu ([`crate::beside`]), sur les fils que
/// [`set_beside_threads`] lui réserve, partagés entre tous ces calculs. Attend sa fin ; à appeler
/// depuis un autre fil que celui du jeu. Le résultat ne dépend pas du nombre de fils.
pub fn par_beside<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    let workers = worker_threads();
    let threads = match BESIDE_THREADS.load(Ordering::Relaxed) {
        usize::MAX => beside_by_default(workers),
        chosen => chosen,
    };
    if threads == 0 || workers <= 1 {
        return work();
    }
    let pool = BESIDE.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("à côté {i}"))
            .build()
            .ok()
    });
    match pool {
        Some(pool) => pool.install(work),
        None => work(),
    }
}

/// Applique `f(index, élément)` à chaque élément, en parallèle par morceaux d'au moins
/// `min_chunk` éléments. Résultats dans l'ordre de `items` (déterministe).
///
/// Alloue le vecteur résultat ; dans un système appelé à chaque tick, préférer [`par_fill`]
/// avec un tampon gardé.
pub fn par_map<T, R, F>(items: &[T], min_chunk: usize, f: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(usize, &T) -> R + Sync,
{
    let chunk = chunk_size(items.len(), min_chunk);
    if chunk >= items.len() {
        return items.iter().enumerate().map(|(i, t)| f(i, t)).collect();
    }
    let mut out: Vec<Option<R>> = Vec::with_capacity(items.len());
    out.resize_with(items.len(), || None);
    par_fill(items, &mut out, min_chunk, |i, t| Some(f(i, t)));
    out.into_iter().flatten().collect()
}

/// Écrit `out[i] = f(i, &items[i])` pour chaque élément, en parallèle par morceaux d'au moins
/// `min_chunk` éléments. N'alloue rien : `out` (même longueur que `items`, sinon seuls les
/// `min(len)` premiers sont traités) est un tampon que l'appelant garde d'un tick à l'autre.
pub fn par_fill<T, R, F>(items: &[T], out: &mut [R], min_chunk: usize, f: F)
where
    T: Sync,
    R: Send,
    F: Fn(usize, &T) -> R + Sync,
{
    let len = items.len().min(out.len());
    let (items, out) = (&items[..len], &mut out[..len]);
    let chunk = chunk_size(len, min_chunk);
    if chunk >= len {
        for (i, (t, slot)) in items.iter().zip(out.iter_mut()).enumerate() {
            *slot = f(i, t);
        }
        return;
    }
    let f = &f;
    split(items, out, chunk, 0, &|base, items: &[T], out: &mut [R]| {
        for (i, (t, slot)) in items.iter().zip(out.iter_mut()).enumerate() {
            *slot = f(base + i, t);
        }
    });
}

/// Applique `f(index)` de 0 à `len`, pour un calcul court (moins d'une milliseconde) dont chaque
/// élément pèse : l'appelant commence aussitôt, et `helpers` fils au plus viennent prendre des
/// blocs de `block` éléments dès qu'ils sont réveillés. [`par_map`], lui, confie tout le calcul à
/// la réserve et attend. Résultats dans l'ordre, les mêmes quel que soit le nombre de fils.
pub fn par_map_with_help<R, F>(len: usize, block: usize, helpers: usize, f: F) -> Vec<R>
where
    R: Send + Sync,
    F: Fn(usize) -> R + Sync,
{
    let block = block.max(1);
    let helpers = helpers
        .min(worker_threads().saturating_sub(1))
        .min(len.div_ceil(block).saturating_sub(1));
    if helpers == 0 {
        return (0..len).map(f).collect();
    }
    let mut out: Vec<std::sync::OnceLock<R>> = Vec::with_capacity(len);
    out.resize_with(len, std::sync::OnceLock::new);
    let next = AtomicUsize::new(0);
    let work = || {
        loop {
            let start = next.fetch_add(block, Ordering::Relaxed);
            if start >= len {
                return;
            }
            for (i, slot) in out.iter().enumerate().skip(start).take(block) {
                // Chaque bloc n'est pris qu'une fois : la place est toujours libre.
                let _ = slot.set(f(i));
            }
        }
    };
    rayon::in_place_scope(|scope| {
        for _ in 0..helpers {
            scope.spawn(|_| work());
        }
        work();
    });
    out.into_iter()
        .filter_map(std::sync::OnceLock::into_inner)
        .collect()
}

/// Découpe en deux moitiés (alignées sur `chunk`) traitées par `rayon::join`, jusqu'aux
/// morceaux d'au plus `chunk` éléments. `join` n'alloue pas (tâches sur la pile).
fn split<T, R, F>(items: &[T], out: &mut [R], chunk: usize, base: usize, f: &F)
where
    T: Sync,
    R: Send,
    F: Fn(usize, &[T], &mut [R]) + Sync,
{
    if items.len() <= chunk {
        f(base, items, out);
        return;
    }
    let parts = items.len().div_ceil(chunk);
    let mid = (parts / 2) * chunk;
    let (left_items, right_items) = items.split_at(mid);
    let (left_out, right_out) = out.split_at_mut(mid);
    rayon::join(
        || split(left_items, left_out, chunk, base, f),
        || split(right_items, right_out, chunk, base + mid, f),
    );
}

/// Applique `f(index, élément)` à chaque élément modifiable, en parallèle par morceaux d'au
/// moins `min_chunk` éléments. Chaque élément n'est vu que par un fil : déterministe si `f`
/// ne lit que l'élément et des données partagées en lecture seule. N'alloue rien.
pub fn par_for_each_mut<T, F>(items: &mut [T], min_chunk: usize, f: F)
where
    T: Send,
    F: Fn(usize, &mut T) + Sync,
{
    let chunk = chunk_size(items.len(), min_chunk);
    if chunk >= items.len() {
        for (i, t) in items.iter_mut().enumerate() {
            f(i, t);
        }
        return;
    }
    let f = &f;
    split_mut(items, chunk, 0, &|base, part: &mut [T]| {
        for (i, t) in part.iter_mut().enumerate() {
            f(base + i, t);
        }
    });
}

fn split_mut<T, F>(items: &mut [T], chunk: usize, base: usize, f: &F)
where
    T: Send,
    F: Fn(usize, &mut [T]) + Sync,
{
    if items.len() <= chunk {
        f(base, items);
        return;
    }
    let parts = items.len().div_ceil(chunk);
    let mid = (parts / 2) * chunk;
    let (left, right) = items.split_at_mut(mid);
    rayon::join(
        || split_mut(left, chunk, base, f),
        || split_mut(right, chunk, base + mid, f),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn par_map_keeps_order_and_matches_sequential() {
        let items: Vec<u64> = (0..10_007).collect();
        let seq: Vec<u64> = items.iter().map(|x| x * x + 1).collect();
        let par = par_map(&items, 64, |i, x| {
            assert_eq!(i as u64, *x);
            x * x + 1
        });
        assert_eq!(seq, par);
        assert!(par_map(&[] as &[u8], 1, |_, x| *x).is_empty());
    }

    #[test]
    fn par_map_with_help_keeps_order_with_any_help() {
        let seq: Vec<usize> = (0..101).map(|i| i * i).collect();
        for helpers in [0, 1, 3, 200] {
            for block in [0, 1, 7, 500] {
                assert_eq!(seq, par_map_with_help(101, block, helpers, |i| i * i));
            }
        }
        assert!(par_map_with_help(0, 1, 3, |i| i).is_empty());
    }

    #[test]
    fn small_machines_reserve_no_thread_beside_the_game() {
        assert_eq!([1, 4, 8, 15].map(beside_by_default), [0; 4]);
        assert_eq!([16, 32].map(beside_by_default), [4; 2]);
    }

    #[test]
    fn work_beside_the_game_keeps_its_own_threads_and_the_same_result() {
        let items: Vec<u64> = (0..5003).collect();
        let double = || {
            let name = std::thread::current().name().map(str::to_owned);
            (name, par_map(&items, 16, |i, x| i as u64 + x))
        };
        set_beside_threads(2);
        let (name, beside) = par_beside(double);
        assert_eq!(beside, double().1);
        if worker_threads() > 1 {
            assert!(name.is_some_and(|n| n.starts_with("à côté")));
        }
    }

    #[test]
    fn par_for_each_mut_sees_every_item_once() {
        let mut items = vec![0usize; 5003];
        par_for_each_mut(&mut items, 16, |i, x| *x += i + 1);
        assert!(items.iter().enumerate().all(|(i, x)| *x == i + 1));
    }

    #[test]
    fn par_fill_matches_sequential_with_any_thread_count() {
        let items: Vec<u32> = (0..4099).collect();
        let mut out = vec![0u64; items.len()];
        par_fill(&items, &mut out, 7, |i, x| u64::from(*x) * 3 + i as u64);
        assert!(out.iter().enumerate().all(|(i, v)| *v == i as u64 * 4));
    }

    #[test]
    fn small_inputs_stay_on_caller_thread() {
        let caller = std::thread::current().id();
        let ids = par_map(&[1, 2, 3], 64, |_, _| std::thread::current().id());
        assert!(ids.iter().all(|id| *id == caller));
    }
}
