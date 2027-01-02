//! Compression de textures par blocs (phase 134) : encodeurs et décodeurs en Rust.
//!
//! | Machine | Couleur | Normales | HDR |
//! |---|---|---|---|
//! | PC, consoles, Mac | BC7 (`crate::ktx2`) | BC5 | BC6H |
//! | téléphones récents | ASTC 4×4 | ASTC 4×4 | RGB9E5 |
//! | anciens Android | ETC2 (+ alpha EAC) | EAC deux canaux | RGB9E5 |
//!
//! Le GPU lit les blocs tels quels. Les décodeurs servent de repli quand il ne connaît pas
//! le format : ils lisent ce que nos encodeurs écrivent, et refusent le reste avec un
//! message clair.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

pub mod astc;
pub mod bc;
pub mod etc2;

/// Pixel en flottants (le quatrième canal peut rester à 0).
pub(crate) type PixelF = [f32; 4];

/// Deux extrémités d'un segment de couleurs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fit {
    pub(crate) lo: PixelF,
    pub(crate) hi: PixelF,
}

/// Segment qui suit l'axe principal d'un nuage de 16 couleurs, borné à `0..=max`.
pub(crate) fn fit_line(pixels: &[PixelF; 16], max: f32) -> Fit {
    let mut mean = [0.0_f32; 4];
    for p in pixels {
        for c in 0..4 {
            mean[c] += p[c] / 16.0;
        }
    }
    let axis = crate::ktx2::principal_axis(pixels, mean);
    let (mut near, mut far) = (f32::MAX, f32::MIN);
    for p in pixels {
        let t: f32 = (0..4).map(|c| (p[c] - mean[c]) * axis[c]).sum();
        near = near.min(t);
        far = far.max(t);
    }
    let point = |t: f32| [0, 1, 2, 3].map(|c| (mean[c] + axis[c] * t).clamp(0.0, max));
    Fit {
        lo: point(near),
        hi: point(far),
    }
}

/// Extrémités optimales pour des poids donnés (0 = `lo`, 1 = `hi`) ; `None` si tous les
/// pixels ont le même poids.
pub(crate) fn least_squares(pixels: &[PixelF; 16], weights: &[f32; 16], max: f32) -> Option<Fit> {
    let (mut aa, mut ab, mut bb) = (0.0_f32, 0.0_f32, 0.0_f32);
    let (mut ax, mut bx) = ([0.0_f32; 4], [0.0_f32; 4]);
    for (p, &w) in pixels.iter().zip(weights) {
        let a = 1.0 - w;
        aa += a * a;
        ab += a * w;
        bb += w * w;
        for c in 0..4 {
            ax[c] += a * p[c];
            bx[c] += w * p[c];
        }
    }
    let det = aa * bb - ab * ab;
    (det.abs() >= 1e-6).then(|| Fit {
        lo: [0, 1, 2, 3].map(|c| ((ax[c] * bb - bx[c] * ab) / det).clamp(0.0, max)),
        hi: [0, 1, 2, 3].map(|c| ((bx[c] * aa - ax[c] * ab) / det).clamp(0.0, max)),
    })
}

/// Couleur la plus proche dans une palette : (rang, distance au carré).
pub(crate) fn nearest(p: &PixelF, palette: &[PixelF]) -> (usize, f32) {
    let mut best = (0, f32::MAX);
    for (k, q) in palette.iter().enumerate() {
        let d: f32 = (0..4).map(|c| (q[c] - p[c]) * (q[c] - p[c])).sum();
        if d < best.1 {
            best = (k, d);
        }
    }
    best
}

thread_local! {
    static ALONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Fait `work` sur ce seul fil, sans prendre les autres cœurs.
pub(crate) fn alone<R>(work: impl FnOnce() -> R) -> R {
    let before = ALONE.replace(true);
    let result = work();
    ALONE.set(before);
    result
}

/// Appelle `f(rang, rangée)` sur chaque rangée de `row` octets de `out`, réparties entre les
/// fils de calcul. Le résultat ne dépend pas du nombre de fils.
pub(crate) fn par_rows(out: &mut [u8], row: usize, f: impl Fn(usize, &mut [u8]) + Sync) {
    if row == 0 {
        return;
    }
    let rows = out.len() / row;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .min(rows / 8);
        if threads > 1 && !ALONE.get() {
            let next = std::sync::Mutex::new(out.chunks_mut(row).enumerate());
            std::thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(|| {
                        loop {
                            let job = next.lock().map_or(None, |mut jobs| jobs.next());
                            let Some((k, part)) = job else { break };
                            f(k, part);
                        }
                    });
                }
            });
            return;
        }
    }
    for (k, part) in out.chunks_mut(row).enumerate().take(rows) {
        f(k, part);
    }
}
