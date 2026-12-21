//! Parallélisme déterministe des systèmes lourds (phase 98, Élan 1).
//!
//! Les systèmes coûteux (navigation des foules, animation, physique…) découpent leur travail
//! en morceaux traités sur plusieurs fils, puis appliquent les résultats **dans l'ordre**,
//! sur le fil principal : le résultat est identique au calcul sur un seul fil, quel que soit
//! le nombre de cœurs. Les fils sont **persistants** (réserve `bevy_tasks`, créée au premier
//! usage) : lancer un fil système coûte trop cher pour le refaire à chaque tick (mesuré sur
//! Windows : aucun gain à 16 fils avec des fils créés à chaque appel). Le fil appelant
//! travaille aussi.
//!
//! Nombre de fils : tous les cœurs ([`std::thread::available_parallelism`]), réglable avec
//! [`set_worker_threads`] (`1` = tout sur le fil appelant, utile pour comparer).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bevy_tasks::{TaskPool, TaskPoolBuilder};

/// 0 = automatique (tous les cœurs).
static WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Réserve de fils, recréée si le nombre de fils voulu change.
static POOL: Mutex<Option<(usize, Arc<TaskPool>)>> = Mutex::new(None);

/// Réserve pour `workers` fils au total (le fil appelant compte pour un).
fn pool(workers: usize) -> Arc<TaskPool> {
    let mut slot = POOL.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((n, pool)) = slot.as_ref()
        && *n == workers
    {
        return pool.clone();
    }
    let pool = Arc::new(
        TaskPoolBuilder::new()
            .num_threads(workers.saturating_sub(1).max(1))
            .thread_name("se-par".to_owned())
            .build(),
    );
    *slot = Some((workers, pool.clone()));
    pool
}

/// Nombre de fils utilisés par [`par_map`] et [`par_for_each_mut`].
#[must_use]
pub fn worker_threads() -> usize {
    match WORKERS.load(Ordering::Relaxed) {
        0 => std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
        n => n,
    }
}

/// Fixe le nombre de fils (`0` = automatique, `1` = séquentiel).
pub fn set_worker_threads(threads: usize) {
    WORKERS.store(threads, Ordering::Relaxed);
}

/// Taille des morceaux : au moins `min_chunk` éléments, au plus un morceau par fil.
fn chunk_size(len: usize, min_chunk: usize) -> usize {
    let workers = worker_threads().max(1);
    len.div_ceil(workers).max(min_chunk.max(1))
}

/// Applique `f(index, élément)` à chaque élément, en parallèle par morceaux d'au moins
/// `min_chunk` éléments. Résultats dans l'ordre de `items` (déterministe).
pub fn par_map<T, R, F>(items: &[T], min_chunk: usize, f: F) -> Vec<R>
where
    T: Sync,
    R: Send + 'static,
    F: Fn(usize, &T) -> R + Sync,
{
    let chunk = chunk_size(items.len(), min_chunk);
    if chunk >= items.len() {
        return items.iter().enumerate().map(|(i, t)| f(i, t)).collect();
    }
    let f = &f;
    let parts = pool(worker_threads()).scope(|scope| {
        for (k, part) in items.chunks(chunk).enumerate() {
            scope.spawn(async move {
                let base = k * chunk;
                part.iter()
                    .enumerate()
                    .map(|(i, t)| f(base + i, t))
                    .collect::<Vec<R>>()
            });
        }
    });
    // `scope` rend les résultats dans l'ordre des `spawn` : ordre de `items`.
    let mut out = Vec::with_capacity(items.len());
    for part in parts {
        out.extend(part);
    }
    out
}

/// Applique `f(index, élément)` à chaque élément modifiable, en parallèle par morceaux d'au
/// moins `min_chunk` éléments. Chaque élément n'est vu que par un fil : déterministe si `f`
/// ne lit que l'élément et des données partagées en lecture seule.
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
    pool(worker_threads()).scope(|scope| {
        for (k, part) in items.chunks_mut(chunk).enumerate() {
            scope.spawn(async move {
                for (i, t) in part.iter_mut().enumerate() {
                    f(k * chunk + i, t);
                }
            });
        }
    });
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
    fn par_for_each_mut_sees_every_item_once() {
        let mut items = vec![0usize; 5003];
        par_for_each_mut(&mut items, 16, |i, x| *x += i + 1);
        assert!(items.iter().enumerate().all(|(i, x)| *x == i + 1));
    }

    #[test]
    fn small_inputs_stay_on_caller_thread() {
        let caller = std::thread::current().id();
        let ids = par_map(&[1, 2, 3], 64, |_, _| std::thread::current().id());
        assert!(ids.iter().all(|id| *id == caller));
    }
}
