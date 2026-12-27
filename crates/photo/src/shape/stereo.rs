//! Profondeur en chaque pixel d'une photo, par ressemblance avec les photos voisines
//! (PatchMatch : M. Bleyer 2011 ; S. Galliani 2015).

use glam::{Mat3, Vec2, Vec3};
use rayon::prelude::*;

use super::view::{View, sample};

/// Demi-taille et pas du carreau comparé, en pixels.
const REACH: i32 = 6;
const STRIDE: i32 = 2;
const SPOTS: usize = 49;
/// Photos voisines comparées, et combien des meilleures comptent.
const NEAR: usize = 6;
const BEST: usize = 3;

/// Profondeurs d'une photo.
#[derive(Debug, Clone)]
pub struct Depths {
    /// Profondeur le long de l'axe, 0 : inconnue.
    pub z: Vec<f32>,
    /// Normale dans le repère du monde.
    pub normal: Vec<Vec3>,
}

/// Photos les plus utiles pour mesurer `i` : 8 à 40 degrés d'écart.
fn neighbours(views: &[View], i: usize, aim: Vec3) -> Vec<usize> {
    let ray = |v: &View| (aim - v.eye).normalize_or_zero();
    let mut all: Vec<(f32, usize)> = (0..views.len())
        .filter(|&j| j != i)
        .map(|j| {
            let a = ray(&views[i]).angle_between(ray(&views[j])).to_degrees();
            (if a < 8.0 { 100.0 - a } else { (a - 18.0).abs() }, j)
        })
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter()
        .filter(|v| v.0 < 32.0)
        .take(NEAR)
        .map(|v| v.1)
        .collect()
}

struct Patch {
    at: [Vec2; SPOTS],
    gray: [f32; SPOTS],
    weight: [f32; SPOTS],
    /// Écart type pondéré, et moyenne.
    spread: f32,
    mean: f32,
}

impl Patch {
    fn new(v: &View, x: usize, y: usize) -> Self {
        let mut p = Self {
            at: [Vec2::ZERO; SPOTS],
            gray: [0.0; SPOTS],
            weight: [0.0; SPOTS],
            spread: 0.0,
            mean: 0.0,
        };
        let c = v.gray[y * v.w + x];
        let (mut k, mut sum, mut sw, mut sq) = (0, 0.0, 0.0, 0.0);
        for dy in (-REACH..=REACH).step_by(STRIDE as usize) {
            for dx in (-REACH..=REACH).step_by(STRIDE as usize) {
                let (u, w) = (x as i32 + dx, y as i32 + dy);
                p.at[k] = Vec2::new(u as f32 + 0.5, w as f32 + 0.5);
                if u >= 0 && w >= 0 && (u as usize) < v.w && (w as usize) < v.h {
                    let i = w as usize * v.w + u as usize;
                    if v.mask[i] >= 0.5 {
                        let g = v.gray[i];
                        let far = ((dx * dx + dy * dy) as f32).sqrt() / REACH as f32;
                        let m = (-far - (g - c).abs() / 0.12).exp();
                        (p.gray[k], p.weight[k]) = (g, m);
                        sum += m * g;
                        sq += m * g * g;
                        sw += m;
                    }
                }
                k += 1;
            }
        }
        for m in &mut p.weight {
            *m /= sw;
        }
        p.mean = sum / sw;
        p.spread = (sq / sw - p.mean * p.mean).max(0.0).sqrt();
        p
    }
}

/// D'une photo vers une voisine.
struct Link<'a> {
    to: &'a View,
    rot: Mat3,
    t: Vec3,
}

/// Dissemblance (0 : pareil, 2 : contraire) d'un carreau posé sur le plan `(depth, n)`.
fn unlike(v: &View, links: &[Link<'_>], p: &Patch, x: usize, y: usize, depth: f32, n: Vec3) -> f32 {
    let mid = v.dir(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
    let plane = n.dot(mid) * depth;
    // Plan vu de dos ou par la tranche.
    if n.dot(mid) > -0.12 * mid.length() || depth.is_nan() || depth <= 0.0 {
        return 2.0;
    }
    let mut costs = [2f32; NEAR];
    for (cost, l) in costs.iter_mut().zip(links) {
        // X' = R·X + t·(n·X)/plan : une seule matrice.
        let k = l.t / plane;
        let h = l.rot + Mat3::from_cols(k * n.x, k * n.y, k * n.z);
        let f = 1.0 / v.focal;
        let base = h * v.dir(p.at[0]);
        let (dx, dy) = (h.x_axis * f, h.y_axis * f);
        let (mut s, mut q, mut c, mut seen) = (0.0, 0.0, 0.0, 0.0);
        for i in 0..SPOTS {
            let w = p.weight[i];
            if w <= 0.0 {
                continue;
            }
            let d = p.at[i] - p.at[0];
            let u = base + dx * d.x + dy * d.y;
            if u.z <= 1e-6 {
                continue;
            }
            let px = u.truncate() * (l.to.focal / u.z) + l.to.mid;
            if !l.to.holds(px, 1.0) {
                continue;
            }
            let g = sample(&l.to.gray, l.to.w, l.to.h, px);
            s += w * g;
            q += w * g * g;
            c += w * g * p.gray[i];
            seen += w;
        }
        if seen < 0.95 {
            continue;
        }
        let spread = (q - s * s).max(0.0).sqrt();
        // Bruit de l'appareil : sous 0,006 d'écart, la ressemblance ne veut rien dire.
        *cost = 1.0 - (c - s * p.mean) / ((spread + 0.004) * (p.spread + 0.004));
    }
    costs.sort_unstable_by(f32::total_cmp);
    let n = BEST.min(links.len());
    costs[..n].iter().sum::<f32>() / n as f32
}

/// Nombre pseudo-aléatoire entre -1 et 1.
fn rough(a: usize, b: usize) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// Profondeurs de la photo `i`. `start` donne, par pixel, une première profondeur et l'intervalle
/// permis, avec une normale (repère de l'appareil).
fn search(
    views: &[View],
    i: usize,
    near: &[usize],
    start: &(dyn Fn(usize) -> Option<(f32, f32, f32, Vec3)> + Sync),
    (rounds, tries): (usize, usize),
) -> (Vec<f32>, Vec<Vec3>, Vec<f32>) {
    let v = &views[i];
    let (w, h) = (v.w, v.h);
    let links: Vec<Link<'_>> = near
        .iter()
        .map(|&j| {
            let to = &views[j];
            let rot = to.rot * v.rot.transpose();
            Link {
                to,
                rot,
                t: to.t - rot * v.t,
            }
        })
        .collect();
    let mut state: Vec<(f32, Vec3, f32)> = vec![(0.0, Vec3::ZERO, 2.0); w * h];
    let first: Vec<_> = (0..w * h).map(start).collect();
    if links.len() < 2 {
        return (vec![0.0; w * h], vec![Vec3::ZERO; w * h], vec![2.0; w * h]);
    }
    let patches: Vec<Option<Box<Patch>>> = (0..w * h)
        .into_par_iter()
        .map(|k| first[k].map(|_| Box::new(Patch::new(v, k % w, k / w))))
        .collect();
    state.par_iter_mut().enumerate().for_each(|(k, s)| {
        if let (Some((z, lo, hi, n)), Some(p)) = (first[k], &patches[k]) {
            *s = (z, n, unlike(v, &links, p, k % w, k / w, z, n));
            // Et quelques profondeurs au hasard, pour les creux que l'enveloppe ne montre pas.
            for t in 0..tries {
                let z = (lo + hi + (hi - lo) * rough(k, 900 + t * 4)) * 0.5;
                let r = |a: usize| rough(k, 901 + t * 4 + a);
                let face = -v
                    .dir(Vec2::new((k % w) as f32 + 0.5, (k / w) as f32 + 0.5))
                    .normalize();
                let n = (face + Vec3::new(r(0), r(1), r(2)) * 0.8).normalize_or(n);
                let c = unlike(v, &links, p, k % w, k / w, z, n);
                if c < s.2 {
                    *s = (z, n, c);
                }
            }
        }
    });
    for round in 0..rounds {
        for color in 0..2usize {
            let old = state.clone();
            state.par_iter_mut().enumerate().for_each(|(k, s)| {
                let (x, y) = (k % w, k / w);
                if (x + y) % 2 != color {
                    return;
                }
                let (Some((_, lo, hi, n0)), Some(p)) = (first[k], &patches[k]) else {
                    return;
                };
                let mid = v.dir(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
                let trial = |s: &mut (f32, Vec3, f32), z: f32, n: Vec3| {
                    if z > lo && z < hi {
                        let c = unlike(v, &links, p, x, y, z, n);
                        if c < s.2 {
                            *s = (z, n, c);
                        }
                    }
                };
                for (dx, dy) in [
                    (-1, 0),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                    (-5, 0),
                    (5, 0),
                    (0, -5),
                    (0, 5),
                ] {
                    let (a, b) = (x as i32 + dx, y as i32 + dy);
                    if a < 0 || b < 0 || a >= w as i32 || b >= h as i32 {
                        continue;
                    }
                    let j = b as usize * w + a as usize;
                    let (z, n, c) = old[j];
                    if c < 2.0 {
                        // Où le plan du voisin croise notre rayon.
                        let q = v.dir(Vec2::new(a as f32 + 0.5, b as f32 + 0.5)) * z;
                        trial(s, n.dot(q) / n.dot(mid), n);
                    }
                }
                let r = |n: usize| rough(k, round * 16 + color * 8 + n);
                let wide = (hi - lo) * 0.5f32.powi(round as i32 + 1);
                let jolt = Vec3::new(r(0), r(1), r(2));
                let (z, n, _) = *s;
                trial(s, z + r(3) * wide * 0.5, n);
                let (z, n, _) = *s;
                trial(
                    s,
                    z,
                    (n + jolt * 0.6 * 0.6f32.powi(round as i32)).normalize_or(n0),
                );
                let (z, n, _) = *s;
                trial(s, z + r(4) * wide * 0.05, (n + jolt * 0.1).normalize_or(n0));
            });
        }
    }
    let mut out = (
        Vec::with_capacity(w * h),
        Vec::with_capacity(w * h),
        Vec::with_capacity(w * h),
    );
    for (k, (z, n, c)) in state.into_iter().enumerate() {
        out.0.push(z);
        out.1.push(n);
        // Un carreau uni ne se reconnaît pas d'une photo à l'autre.
        out.2
            .push(if patches[k].as_ref().is_some_and(|p| p.spread > 0.006) {
                c
            } else {
                2.0
            });
    }
    out
}

/// Profondeurs de toutes les photos, gardées seulement là où d'autres photos les confirment.
/// `rounds` : tours, puis profondeurs tirées au hasard par pixel au départ.
/// `first` : profondeur de départ, intervalle permis et normale (repère du monde) par pixel.
pub fn measure(
    views: &[View],
    aim: Vec3,
    first: &(dyn Fn(usize, usize) -> Option<(f32, f32, f32, Vec3)> + Sync),
    rounds: (usize, usize),
    tick: &mut dyn FnMut(f32) -> bool,
) -> Option<Vec<Depths>> {
    let near: Vec<Vec<usize>> = (0..views.len())
        .map(|i| neighbours(views, i, aim))
        .collect();
    let mut raw = Vec::new();
    for (i, v) in views.iter().enumerate() {
        if !tick(i as f32 / views.len() as f32) {
            return None;
        }
        let start = |k: usize| first(i, k).map(|(z, lo, hi, n)| (z, lo, hi, v.rot * n));
        raw.push(search(views, i, &near[i], &start, rounds));
    }
    Some(
        views
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let (z, n, c) = &raw[i];
                let kept: Vec<f32> = (0..v.w * v.h)
                    .into_par_iter()
                    .with_min_len(256)
                    .map(|k| {
                        if c[k] > 0.5 {
                            return 0.0;
                        }
                        let px = Vec2::new((k % v.w) as f32 + 0.5, (k / v.w) as f32 + 0.5);
                        let p = v.lift(px, z[k]);
                        let agree = near[i]
                            .iter()
                            .filter(|&&j| {
                                let to = &views[j];
                                let Some((q, far)) = to.project(p) else {
                                    return false;
                                };
                                if !to.holds(q, 1.0) {
                                    return false;
                                }
                                let m = q.y as usize * to.w + q.x as usize;
                                let (z2, c2) = (raw[j].0[m], raw[j].2[m]);
                                if c2 > 0.7 || (z2 - far).abs() > 0.008 * far {
                                    return false;
                                }
                                // Aller et retour : moins d'un pixel et demi.
                                v.project(to.lift(q, z2))
                                    .is_some_and(|(b, _)| b.distance(px) < 1.5)
                            })
                            .count();
                        if agree >= 2 { z[k] } else { 0.0 }
                    })
                    .collect();
                Depths {
                    z: kept,
                    normal: n.iter().map(|n| v.rot.transpose() * *n).collect(),
                }
            })
            .collect(),
    )
}
