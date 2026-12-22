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
pub(in crate::three) fn par_chunks<T, R, F: Fn(&[T], usize) -> R>(items: &[T], f: F) -> Vec<R> {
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
    // Tout est réécrit : inutile de remettre à zéro ce qui reste de l'image précédente.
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
pub(in crate::three) fn par_chunks<T: Sync, R: Send, F: Fn(&[T], usize) -> R + Sync>(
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

/// Phase 105 : `f(0..n)` pour quelques tâches lourdes et inégales, réparties entre les fils au
/// fur et à mesure ; résultats dans l'ordre.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_jobs<T: Send, F: Fn(usize) -> T + Sync>(n: usize, f: F) -> Vec<T> {
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(8)
        .min(n);
    if threads < 2 {
        return (0..n).map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (f, next) = (&f, &next);
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(move || {
                    let mut out = Vec::new();
                    loop {
                        let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if k >= n {
                            return out;
                        }
                        out.push((k, f(k)));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .flatten()
            .collect()
    });
    done.sort_unstable_by_key(|&(k, _)| k);
    done.into_iter().map(|(_, t)| t).collect()
}

/// [`par_jobs`] si le travail total (`work` éléments) en vaut la peine, sinon en séquentiel.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_jobs_if<T: Send, F: Fn(usize) -> T + Sync>(
    work: usize,
    n: usize,
    f: F,
) -> Vec<T> {
    if work < 8192 {
        return (0..n).map(f).collect();
    }
    par_jobs(n, f)
}

/// Navigateur (phase 38) : comme [`par_jobs_if`] natif, en séquentiel.
#[cfg(target_arch = "wasm32")]
pub(super) fn par_jobs_if<T, F: Fn(usize) -> T>(_work: usize, n: usize, f: F) -> Vec<T> {
    (0..n).map(f).collect()
}

/// Taille des blocs qui répartissent `n` éléments entre les fils (un seul bloc s'ils sont peu).
pub(super) fn chunk_for(n: usize) -> usize {
    const MIN_PER_THREAD: usize = 8192;
    let threads = if cfg!(target_arch = "wasm32") {
        1
    } else {
        std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .min(8)
            .min(n / MIN_PER_THREAD)
            .max(1)
    };
    n.div_ceil(threads).max(1)
}

/// Phase 105 : `f` sur chaque bloc de travail, un fil par bloc.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_each<T: Send, F: Fn(T) + Sync>(parts: Vec<T>, f: F) {
    if parts.len() < 2 {
        parts.into_iter().for_each(f);
        return;
    }
    let f = &f;
    std::thread::scope(|scope| {
        for part in parts {
            scope.spawn(move || f(part));
        }
    });
}

/// Navigateur (phase 38) : comme [`par_each`] natif, en séquentiel.
#[cfg(target_arch = "wasm32")]
pub(super) fn par_each<T, F: Fn(T)>(parts: Vec<T>, f: F) {
    parts.into_iter().for_each(f);
}

/// Phase 105 : calcul confié à un fil à part, repris quelques images plus tard.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub(crate) struct BackgroundJob<T>(std::thread::JoinHandle<T>);

#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + 'static> BackgroundJob<T> {
    /// Lance `f`.
    pub(crate) fn spawn(f: impl FnOnce() -> T + Send + 'static) -> Self {
        Self(std::thread::spawn(f))
    }

    /// Le résultat est-il prêt ?
    pub(crate) fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    /// Résultat, attendu s'il n'est pas prêt ; `None` si le calcul a échoué.
    pub(crate) fn wait(self) -> Option<T> {
        self.0.join().ok()
    }
}

/// Navigateur (phase 38) : pas de fil, le calcul est fait tout de suite.
#[cfg(target_arch = "wasm32")]
#[derive(Debug)]
pub(crate) struct BackgroundJob<T>(T);

#[cfg(target_arch = "wasm32")]
impl<T> BackgroundJob<T> {
    pub(crate) fn spawn(f: impl FnOnce() -> T) -> Self {
        Self(f())
    }

    pub(crate) fn is_finished(&self) -> bool {
        true
    }

    pub(crate) fn wait(self) -> Option<T> {
        Some(self.0)
    }
}
