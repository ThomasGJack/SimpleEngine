//! Petites boucles parallèles du rendu (séquentielles sur le web).
//!
//! Elles passent par la réserve de fils de `rayon`, comme celles de `se_core` : une image d'une
//! grosse scène en fait une vingtaine, et lancer des fils à chaque fois en prenait plusieurs
//! millisecondes.

#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

/// Le plus petit travail confié à un fil.
const MIN_PER_THREAD: usize = 4096;

/// Navigateur (phase 38) : pas de fils en wasm32, et les objets `wgpu` WebGPU ne sont pas
/// `Sync` ; même résultat, en séquentiel.
#[cfg(target_arch = "wasm32")]
pub(super) fn par_map<T, F: Fn(usize) -> T>(n: usize, f: F) -> Vec<T> {
    (0..n).map(f).collect()
}

/// Phase 91 : `f(0..n)` en parallèle par blocs (fils du système) au-delà de quelques
/// dizaines de milliers d'éléments ; même résultat, dans le même ordre, qu'en séquentiel.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_map<T: Send, F: Fn(usize) -> T + Sync + Send>(n: usize, f: F) -> Vec<T> {
    if n < 2 * MIN_PER_THREAD {
        return (0..n).map(f).collect();
    }
    (0..n)
        .into_par_iter()
        .with_min_len(MIN_PER_THREAD)
        .map(f)
        .collect()
}

/// Navigateur (phase 38) : comme [`par_fill`] natif, en séquentiel.
#[cfg(target_arch = "wasm32")]
pub(in crate::three) fn par_fill<T: Copy + Default, F: Fn(usize) -> T>(
    out: &mut Vec<T>,
    n: usize,
    f: F,
) {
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
pub(in crate::three) fn par_fill<T: Copy + Send + Default, F: Fn(usize) -> T + Sync + Send>(
    out: &mut Vec<T>,
    n: usize,
    f: F,
) {
    // Tout est réécrit : inutile de remettre à zéro ce qui reste de l'image précédente.
    out.resize(n, T::default());
    if n < 2 * MIN_PER_THREAD {
        for (k, slot) in out.iter_mut().enumerate() {
            *slot = f(k);
        }
        return;
    }
    out.par_iter_mut()
        .with_min_len(MIN_PER_THREAD)
        .enumerate()
        .for_each(|(k, slot)| *slot = f(k));
}

/// Phase 92 : `f(bloc, début du bloc)` sur des blocs de `items` répartis entre les fils
/// (comme [`par_map`]) ; résultats dans l'ordre des blocs.
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::three) fn par_chunks<T: Sync, R: Send, F: Fn(&[T], usize) -> R + Sync + Send>(
    items: &[T],
    f: F,
) -> Vec<R> {
    let chunk = chunk_for(items.len());
    if chunk >= items.len() {
        return vec![f(items, 0)];
    }
    items
        .par_chunks(chunk)
        .enumerate()
        .map(|(k, part)| f(part, k * chunk))
        .collect()
}

/// Phase 105 : ajoute `f(élément)` à `out` pour chaque élément de `items`, dans l'ordre.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_append<F: Fn(u32) -> u32 + Sync + Send>(out: &mut Vec<u32>, items: &[u32], f: F) {
    if items.len() < 2 * MIN_PER_THREAD {
        out.extend(items.iter().map(|&i| f(i)));
        return;
    }
    out.par_extend(items.par_iter().with_min_len(MIN_PER_THREAD).map(|&i| f(i)));
}

/// Navigateur (phase 38) : comme [`par_append`] natif, en séquentiel.
#[cfg(target_arch = "wasm32")]
pub(super) fn par_append<F: Fn(u32) -> u32>(out: &mut Vec<u32>, items: &[u32], f: F) {
    out.extend(items.iter().map(|&i| f(i)));
}

/// Phase 105 : `f(0..n)` pour quelques tâches lourdes et inégales, réparties entre les fils au
/// fur et à mesure ; résultats dans l'ordre.
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::three) fn par_jobs<T: Send, F: Fn(usize) -> T + Sync + Send>(
    n: usize,
    f: F,
) -> Vec<T> {
    (0..n).into_par_iter().with_max_len(1).map(f).collect()
}

/// [`par_jobs`] si le travail total (`work` éléments) en vaut la peine, sinon en séquentiel.
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::three) fn par_jobs_if<T: Send, F: Fn(usize) -> T + Sync + Send>(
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
pub(in crate::three) fn par_jobs_if<T, F: Fn(usize) -> T>(_work: usize, n: usize, f: F) -> Vec<T> {
    (0..n).map(f).collect()
}

/// Taille des blocs qui répartissent `n` éléments entre les fils (un seul bloc s'ils sont peu).
pub(super) fn chunk_for(n: usize) -> usize {
    #[cfg(target_arch = "wasm32")]
    let threads = 1;
    #[cfg(not(target_arch = "wasm32"))]
    let threads = rayon::current_num_threads().min(16);
    n.div_ceil(threads.min(n / MIN_PER_THREAD).max(1)).max(1)
}

/// Phase 105 : `f` sur chaque bloc de travail, blocs répartis entre les fils.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn par_each<T: Send, F: Fn(T) + Sync + Send>(parts: Vec<T>, f: F) {
    parts.into_par_iter().with_max_len(1).for_each(f);
}

/// [`par_each`] si le travail total (`work` éléments) en vaut la peine, sinon en séquentiel.
pub(super) fn par_each_if<T: Send, F: Fn(T) + Sync + Send>(work: usize, parts: Vec<T>, f: F) {
    if work < 8192 {
        parts.into_iter().for_each(f);
    } else {
        par_each(parts, f);
    }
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
