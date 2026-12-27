//! Points remarquables d'une photo : maxima de différences de gaussiennes, orientés et décrits par
//! 128 nombres (méthode SIFT, D. Lowe 2004, brevet expiré), et leur mise en correspondance.

use rayon::prelude::*;

use crate::nn::cpu::{by_cols, by_rows, product};

/// Échelles par octave.
const STEPS: usize = 3;
const SIGMA: f32 = 1.6;
/// Points gardés par photo.
const KEPT: usize = 5000;
/// Longueur d'une description.
pub const WORDS: usize = 128;

/// Points remarquables d'une photo.
#[derive(Debug, Clone, Default)]
pub struct Features {
    /// Position, en pixels.
    pub at: Vec<[f32; 2]>,
    /// Taille de la tache décrite, en pixels.
    pub scale: Vec<f32>,
    /// Descriptions de longueur 1, l'une après l'autre.
    pub words: Vec<f32>,
}

#[derive(Clone)]
struct Plane {
    w: usize,
    h: usize,
    v: Vec<f32>,
}

impl Plane {
    fn blur(&self, sigma: f32) -> Self {
        let r = (sigma * 3.5).ceil() as usize;
        let mut k: Vec<f32> = (0..=r)
            .map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp())
            .collect();
        let sum = k[0] + 2.0 * k[1..].iter().sum::<f32>();
        k.iter_mut().for_each(|v| *v /= sum);
        let (w, h) = (self.w, self.h);
        let mut mid = vec![0f32; w * h];
        for (out, line) in mid.chunks_exact_mut(w).zip(self.v.chunks_exact(w)) {
            let mut wide = vec![line[0]; w + 2 * r];
            wide[r..r + w].copy_from_slice(line);
            wide[r + w..].fill(line[w - 1]);
            for (o, v) in out.iter_mut().zip(&wide[r..]) {
                *o = k[0] * v;
            }
            for (d, k) in k.iter().enumerate().skip(1) {
                let (a, b) = (&wide[r - d..], &wide[r + d..]);
                for ((o, a), b) in out.iter_mut().zip(a).zip(b) {
                    *o += k * (a + b);
                }
            }
        }
        let mut v = vec![0f32; w * h];
        for (y, out) in v.chunks_exact_mut(w).enumerate() {
            let line = |y: usize| &mid[y * w..(y + 1) * w];
            for (o, m) in out.iter_mut().zip(line(y)) {
                *o = k[0] * m;
            }
            for (d, k) in k.iter().enumerate().skip(1) {
                let (a, b) = (line(y.saturating_sub(d)), line((y + d).min(h - 1)));
                for ((o, a), b) in out.iter_mut().zip(a).zip(b) {
                    *o += k * (a + b);
                }
            }
        }
        Self { w, h, v }
    }

    fn half(&self) -> Self {
        let (w, h) = (self.w / 2, self.h / 2);
        let v = (0..w * h)
            .map(|i| self.v[(i / w) * 2 * self.w + (i % w) * 2])
            .collect();
        Self { w, h, v }
    }

    fn minus(&self, other: &Self) -> Self {
        let v = self.v.iter().zip(&other.v).map(|(a, b)| a - b).collect();
        Self {
            w: self.w,
            h: self.h,
            v,
        }
    }

    fn slope(&self, x: usize, y: usize) -> (f32, f32) {
        let i = y * self.w + x;
        (
            self.v[i + 1] - self.v[i - 1],
            self.v[i + self.w] - self.v[i - self.w],
        )
    }
}

struct Spot {
    octave: usize,
    layer: usize,
    x: f32,
    y: f32,
    sigma: f32,
    force: f32,
}

/// Affine un extremum au sous-pixel ; `None` s'il est faible ou posé sur une arête.
fn refine(
    dog: &[Plane],
    mut l: usize,
    mut x: usize,
    mut y: usize,
) -> Option<(usize, f32, f32, f32, f32)> {
    let (w, h) = (dog[0].w, dog[0].h);
    for _ in 0..4 {
        let at = |dl: isize, dx: isize, dy: isize| {
            dog[l.wrapping_add_signed(dl)].v
                [y.wrapping_add_signed(dy) * w + x.wrapping_add_signed(dx)]
        };
        let v = at(0, 0, 0);
        let g = [
            (at(0, 1, 0) - at(0, -1, 0)) * 0.5,
            (at(0, 0, 1) - at(0, 0, -1)) * 0.5,
            (at(1, 0, 0) - at(-1, 0, 0)) * 0.5,
        ];
        let xx = at(0, 1, 0) + at(0, -1, 0) - 2.0 * v;
        let yy = at(0, 0, 1) + at(0, 0, -1) - 2.0 * v;
        let ll = at(1, 0, 0) + at(-1, 0, 0) - 2.0 * v;
        let xy = (at(0, 1, 1) - at(0, -1, 1) - at(0, 1, -1) + at(0, -1, -1)) * 0.25;
        let xl = (at(1, 1, 0) - at(1, -1, 0) - at(-1, 1, 0) + at(-1, -1, 0)) * 0.25;
        let yl = (at(1, 0, 1) - at(1, 0, -1) - at(-1, 0, 1) + at(-1, 0, -1)) * 0.25;
        let m = glam::Mat3::from_cols_array(&[xx, xy, xl, xy, yy, yl, xl, yl, ll]);
        if m.determinant().abs() < 1e-20 {
            return None;
        }
        let g = glam::Vec3::from_array(g);
        let d = -(m.inverse() * g);
        if d.abs().max_element() < 0.6 {
            let force = v + 0.5 * g.dot(d);
            let (tr, det) = (xx + yy, xx * yy - xy * xy);
            // Rapport des courbures : 10 au plus.
            if force.abs() < 0.006 || det <= 0.0 || tr * tr * 10.0 >= 121.0 * det {
                return None;
            }
            return Some((
                l,
                x as f32 + d.x,
                y as f32 + d.y,
                l as f32 + d.z,
                force.abs(),
            ));
        }
        let step = |v: usize, d: f32| v.wrapping_add_signed(d.round().clamp(-2.0, 2.0) as isize);
        (x, y, l) = (step(x, d.x), step(y, d.y), step(l, d.z));
        if !(1..=STEPS).contains(&l) || !(5..w - 5).contains(&x) || !(5..h - 5).contains(&y) {
            return None;
        }
    }
    None
}

fn spots(dog: &[Plane], octave: usize, out: &mut Vec<Spot>) {
    let (w, h) = (dog[0].w, dog[0].h);
    for l in 1..=STEPS {
        let v = &dog[l].v;
        for y in 5..h - 5 {
            for x in 5..w - 5 {
                let i = y * w + x;
                let c = v[i];
                if c.abs() < 0.004 {
                    continue;
                }
                let s = c.signum();
                let top = [1, w, w - 1, w + 1]
                    .into_iter()
                    .all(|d| s * v[i - d] < s * c && s * v[i + d] < s * c)
                    && [&dog[l - 1].v, &dog[l + 1].v].into_iter().all(|v| {
                        (0..3).all(|r| (0..3).all(|k| s * v[i + r * w + k - w - 1] < s * c))
                    });
                if !top {
                    continue;
                }
                if let Some((layer, x, y, l, force)) = refine(dog, l, x, y) {
                    out.push(Spot {
                        octave,
                        layer,
                        x,
                        y,
                        sigma: SIGMA * 2f32.powf(l / STEPS as f32),
                        force,
                    });
                }
            }
        }
    }
}

/// Directions dominantes autour d'un point.
fn turns(p: &Plane, s: &Spot) -> Vec<f32> {
    const BINS: usize = 36;
    let sigma = 1.5 * s.sigma;
    let r = (3.0 * sigma).round() as isize;
    let (cx, cy) = (s.x.round() as isize, s.y.round() as isize);
    let mut bins = [0f32; BINS];
    for y in (cy - r).max(1)..=(cy + r).min(p.h as isize - 2) {
        for x in (cx - r).max(1)..=(cx + r).min(p.w as isize - 2) {
            let d2 = (x as f32 - s.x).powi(2) + (y as f32 - s.y).powi(2);
            let (gx, gy) = p.slope(x as usize, y as usize);
            let a = gy.atan2(gx).rem_euclid(std::f32::consts::TAU);
            let b = (a / std::f32::consts::TAU * BINS as f32).round() as usize % BINS;
            bins[b] += (-d2 / (2.0 * sigma * sigma)).exp() * gx.hypot(gy);
        }
    }
    for _ in 0..2 {
        let old = bins;
        for i in 0..BINS {
            bins[i] = (old[(i + BINS - 1) % BINS] + old[i] * 2.0 + old[(i + 1) % BINS]) * 0.25;
        }
    }
    let top = bins.iter().copied().fold(0.0, f32::max);
    let mut out = Vec::new();
    for i in 0..BINS {
        let (a, b, c) = (bins[(i + BINS - 1) % BINS], bins[i], bins[(i + 1) % BINS]);
        if b > a && b >= c && b >= 0.8 * top && out.len() < 3 {
            let d = 0.5 * (a - c) / (a - 2.0 * b + c);
            out.push((i as f32 + d) / BINS as f32 * std::f32::consts::TAU);
        }
    }
    out
}

/// Description 4 × 4 × 8 d'un point, dans son orientation.
fn describe(p: &Plane, s: &Spot, turn: f32) -> [f32; WORDS] {
    let cell = 3.0 * s.sigma;
    let r = (cell * 2.5 * std::f32::consts::SQRT_2).round() as isize;
    let (sin, cos) = turn.sin_cos();
    let (cx, cy) = (s.x.round() as isize, s.y.round() as isize);
    let mut out = [0f32; WORDS];
    for y in (cy - r).max(1)..=(cy + r).min(p.h as isize - 2) {
        for x in (cx - r).max(1)..=(cx + r).min(p.w as isize - 2) {
            let (dx, dy) = ((x as f32 - s.x) / cell, (y as f32 - s.y) / cell);
            let (u, v) = (cos * dx + sin * dy, cos * dy - sin * dx);
            let (a, b) = (u + 1.5, v + 1.5);
            if !(a > -1.0 && a < 4.0 && b > -1.0 && b < 4.0) {
                continue;
            }
            let (gx, gy) = p.slope(x as usize, y as usize);
            let force = gx.hypot(gy) * (-(u * u + v * v) / 8.0).exp();
            let o = (gy.atan2(gx) - turn).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU
                * 8.0;
            let (a0, b0, o0) = (a.floor(), b.floor(), o.floor());
            for (i, wa) in [(a0, 1.0 - (a - a0)), (a0 + 1.0, a - a0)] {
                for (j, wb) in [(b0, 1.0 - (b - b0)), (b0 + 1.0, b - b0)] {
                    if !(0.0..4.0).contains(&i) || !(0.0..4.0).contains(&j) {
                        continue;
                    }
                    let base = (j as usize * 4 + i as usize) * 8;
                    let f = force * wa * wb;
                    out[base + o0 as usize % 8] += f * (1.0 - (o - o0));
                    out[base + (o0 as usize + 1) % 8] += f * (o - o0);
                }
            }
        }
    }
    let unit = |v: &mut [f32; WORDS]| {
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
        v.iter_mut().for_each(|x| *x /= n);
    };
    unit(&mut out);
    out.iter_mut().for_each(|x| *x = x.min(0.2));
    // Racine de la part de chaque case : la distance compte alors mieux les petites cases.
    let sum = out.iter().sum::<f32>().max(1e-12);
    out.iter_mut().for_each(|x| *x = (*x / sum).sqrt());
    out
}

impl Features {
    /// Cherche les points d'une image en gris (0 à 1).
    #[must_use]
    pub fn find(gray: &[f32], [w, h]: [u32; 2]) -> Self {
        let mut base = Plane {
            w: w as usize,
            h: h as usize,
            v: gray.to_vec(),
        }
        .blur((SIGMA * SIGMA - 0.25f32).sqrt());
        let mut found = Vec::new();
        let mut octaves = Vec::new();
        for octave in 0..6 {
            if base.w.min(base.h) < 32 {
                break;
            }
            let mut stack = vec![base];
            for i in 1..STEPS + 3 {
                let s = |i: usize| SIGMA * 2f32.powf(i as f32 / STEPS as f32);
                let next = stack[i - 1].blur((s(i) * s(i) - s(i - 1) * s(i - 1)).sqrt());
                stack.push(next);
            }
            let dog: Vec<Plane> = stack.windows(2).map(|p| p[1].minus(&p[0])).collect();
            spots(&dog, octave, &mut found);
            base = stack[STEPS].half();
            octaves.push(stack);
        }
        // Les plus nets d'abord, mais partagés entre les cases de l'image.
        const GRID: usize = 8;
        let mut cells = vec![Vec::new(); GRID * GRID];
        for (i, s) in found.iter().enumerate() {
            let k = (1 << s.octave) as f32;
            let cell = |v: f32, n: u32| ((v * k / n as f32 * GRID as f32) as usize).min(GRID - 1);
            cells[cell(s.y, h) * GRID + cell(s.x, w)].push(i);
        }
        let mut rest = Vec::new();
        let mut keep = Vec::new();
        for c in &mut cells {
            c.sort_by(|a, b| found[*b].force.total_cmp(&found[*a].force));
            let cut = c.len().min(KEPT / 2 / (GRID * GRID));
            rest.extend(c.split_off(cut));
            keep.append(c);
        }
        rest.sort_by(|a, b| found[*b].force.total_cmp(&found[*a].force));
        rest.truncate(KEPT - keep.len());
        keep.append(&mut rest);
        let all: Vec<_> = keep
            .par_iter()
            .flat_map_iter(|&i| {
                let s = &found[i];
                let p = &octaves[s.octave][s.layer];
                turns(p, s).into_iter().map(move |t| (s, describe(p, s, t)))
            })
            .collect();
        let mut out = Self::default();
        for (s, words) in all {
            let k = (1 << s.octave) as f32;
            // Le pixel (i, j) a son centre en (i + ½, j + ½).
            out.at.push([s.x * k + 0.5, s.y * k + 0.5]);
            out.scale.push(s.sigma * k);
            out.words.extend(words);
        }
        out
    }

    /// Nombre de points.
    #[must_use]
    pub fn len(&self) -> usize {
        self.at.len()
    }

    /// Aucun point ?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    /// Paires de points réciproquement les plus proches, nettement devant le second choix.
    #[must_use]
    pub fn pair(&self, other: &Self, ratio: f32) -> Vec<[u32; 2]> {
        const BAND: usize = 256;
        let (n, m) = (self.len(), other.len());
        if n < 2 || m < 2 {
            return Vec::new();
        }
        let mut back = vec![(-1f32, 0u32); m];
        let mut best = Vec::with_capacity(n);
        let mut dots = vec![0f32; BAND * m];
        for start in (0..n).step_by(BAND) {
            let rows = BAND.min(n - start);
            product(
                &mut dots[..rows * m],
                false,
                [rows, WORDS, m],
                by_rows(&self.words[start * WORDS..], WORDS),
                by_cols(&other.words, WORDS),
                0.0,
            );
            for (r, line) in dots[..rows * m].chunks_exact(m).enumerate() {
                let (mut a, mut b, mut at) = (-1f32, -1f32, 0u32);
                for (j, (&d, back)) in line.iter().zip(&mut back).enumerate() {
                    if d > a {
                        (b, a, at) = (a, d, j as u32);
                    } else if d > b {
                        b = d;
                    }
                    if d > back.0 {
                        *back = (d, (start + r) as u32);
                    }
                }
                best.push((a, b, at));
            }
        }
        let far = |d: f32| (2.0 - 2.0 * d).max(0.0).sqrt();
        best.iter()
            .enumerate()
            .filter(|(i, (a, b, j))| {
                back[*j as usize].1 as usize == *i && far(*a) < ratio * far(*b)
            })
            .map(|(i, (_, _, j))| [i as u32, *j])
            .collect()
    }
}
