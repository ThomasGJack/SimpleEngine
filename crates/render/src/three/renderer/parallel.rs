//! Petites boucles parallèles du rendu (séquentielles sur le web).

/// Navigateur (phase 38) : pas de fils en wasm32, et les objets `wgpu` WebGPU ne sont pas
/// `Sync` ; même résultat, en séquentiel.
#[cfg(target_arch = "wasm32")]
pub(super) fn par_map<T, F: Fn(usize) -> T>(n: usize, f: F) -> Vec<T> {
    (0..n).map(f).collect()
}

/// Phase 91 : `f(0..n)` en parallèle par blocs (fils du système) au-delà de quelques
/// dizaines de milliers d'éléments ; même résultat, dans le même ordre, qu'en séquentiel.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_map<T: Send, F: Fn(usize) -> T + Sync>(n: usize, f: F) -> Vec<T> {
    const MIN_PER_THREAD: usize = 8192;
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(8)
        .min(n / MIN_PER_THREAD)
        .max(1);
    if threads == 1 {
        return (0..n).map(f).collect();
    }
    let chunk = n.div_ceil(threads);
    let f = &f;
    let parts: Vec<Vec<T>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let range = (t * chunk).min(n)..((t + 1) * chunk).min(n);
                scope.spawn(move || range.map(f).collect::<Vec<T>>())
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_default())
            .collect()
    });
    let mut out = Vec::with_capacity(n);
    for part in parts {
        out.extend(part);
    }
    out
}

/// Navigateur (phase 38) : comme [`par_fill`] natif, en séquentiel.
#[cfg(target_arch = "wasm32")]
pub(super) fn par_fill<T: Copy + Default, F: Fn(usize) -> T>(out: &mut Vec<T>, n: usize, f: F) {
    out.clear();
    out.extend((0..n).map(f));
}

/// Navigateur (phase 38) : comme [`par_chunks`] natif, en un seul bloc.
#[cfg(target_arch = "wasm32")]
pub(super) fn par_chunks<T, R, F: Fn(&[T], usize) -> R>(items: &[T], f: F) -> Vec<R> {
    vec![f(items, 0)]
}

/// Phase 92 : comme [`par_map`], mais écrit dans `out` (sa mémoire est gardée d'une
/// image à l'autre : pas de nouvelles pages à chaque image sur de grosses scènes).
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_fill<T: Copy + Send + Default, F: Fn(usize) -> T + Sync>(
    out: &mut Vec<T>,
    n: usize,
    f: F,
) {
    out.clear();
    out.resize(n, T::default());
    const MIN_PER_THREAD: usize = 8192;
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(8)
        .min(n / MIN_PER_THREAD)
        .max(1);
    let chunk = n.div_ceil(threads).max(1);
    let f = &f;
    if threads == 1 {
        for (k, slot) in out.iter_mut().enumerate() {
            *slot = f(k);
        }
        return;
    }
    std::thread::scope(|scope| {
        for (c, part) in out.chunks_mut(chunk).enumerate() {
            scope.spawn(move || {
                for (k, slot) in part.iter_mut().enumerate() {
                    *slot = f(c * chunk + k);
                }
            });
        }
    });
}

/// Phase 92 : `f(bloc, début du bloc)` sur des blocs de `items` répartis entre les fils
/// (comme [`par_map`]) ; résultats dans l'ordre des blocs.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_chunks<T: Sync, R: Send, F: Fn(&[T], usize) -> R + Sync>(
    items: &[T],
    f: F,
) -> Vec<R> {
    const MIN_PER_THREAD: usize = 8192;
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(8)
        .min(items.len() / MIN_PER_THREAD)
        .max(1);
    if threads == 1 {
        return vec![f(items, 0)];
    }
    let chunk = items.len().div_ceil(threads);
    let f = &f;
    std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .enumerate()
            .map(|(k, part)| scope.spawn(move || f(part, k * chunk)))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

/// Navigateur (phase 38) : comme [`par_jobs`] natif, en séquentiel.
#[cfg(target_arch = "wasm32")]
pub(super) fn par_jobs<T, F: Fn(usize) -> T>(n: usize, f: F) -> Vec<T> {
    (0..n).map(f).collect()
}

/// Phase 105 : `f(0..n)` pour quelques tâches lourdes, un fil par tâche ; résultats dans
/// l'ordre.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_jobs<T: Send, F: Fn(usize) -> T + Sync>(n: usize, f: F) -> Vec<T> {
    if n < 2 {
        return (0..n).map(f).collect();
    }
    let f = &f;
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..n).map(|k| scope.spawn(move || f(k))).collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}
