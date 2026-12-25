//! Vibrations d'une plaque libre : dalle posée, planche lâchée, plateau, vitre portée.
//!
//! Rien ne tient ses bords, ce qui change toutes ses notes : une plaque appuyée sur ses bords
//! (un sol) n'a ni les mêmes hauteurs ni le même ordre. Les premières notes viennent de
//! l'énergie de flexion écrite sur des polynômes de Legendre (Rayleigh-Ritz), les suivantes
//! de la formule de Warburton (1954), qui devient juste quand la plaque ondule beaucoup.

use std::f32::consts::PI;
use std::sync::{Arc, Mutex};

use super::Substance;

/// Polynômes par côté, au plus.
const ORDER: usize = 16;
/// Notes prises au calcul d'énergie.
const EXACT: usize = 20;
/// Proportions déjà calculées.
static KNOWN: Mutex<Vec<(Key, Arc<[Shape]>)>> = Mutex::new(Vec::new());
const KNOWN_SHAPES: usize = 256;
/// Proportions rangées à un demi pour cent près.
const STEPS: f32 = 200.0;

type Key = [i32; 3];

/// Une note d'une plaque de surface et de rigidité 1.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    /// ω·S·√(ρt/D).
    omega: f32,
    /// Part de l'énergie qui comprime une face et étire l'autre (0 : pure torsion).
    squeeze: f32,
}

/// Note d'une plaque libre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlateNote {
    /// Fréquence (Hz).
    pub hz: f32,
    /// Part de l'énergie qui change le volume : elle seule chauffe la matière.
    pub squeeze: f32,
}

/// Rigidités d'une plaque, celle d'une plaque isotrope de même raideur moyenne valant 1 :
/// le long, en travers, couplage et torsion.
fn stiffness(poisson: f32, grain: f32) -> [f64; 4] {
    let (nu, grain) = (f64::from(poisson), f64::from(grain));
    if grain <= 1.0 {
        return [1.0, 1.0, nu, (1.0 - nu) / 2.0];
    }
    // Bois : le module de cisaillement vaut environ un seizième de celui des fibres (*Wood
    // Handbook*, tableau 5-1), et les coefficients de Poisson se partagent en racine.
    let along = grain.sqrt();
    [along, 1.0 / along, nu / along, along / 16.0]
}

/// Notes d'une plaque libre de côtés `a` (le long des fibres) et `b`, épaisse de `t`, sous
/// `highest` Hz, de la plus grave à la plus aiguë.
pub(crate) fn free_plate(s: &Substance, [a, b]: [f32; 2], t: f32, highest: f32) -> Vec<PlateNote> {
    let scale = (s.bending(t) / (s.density * t)).sqrt() / (2.0 * PI * a * b);
    let key = [
        ((a / b).ln() * STEPS).round() as i32,
        (s.poisson * 100.0).round() as i32,
        (s.fibres * 10.0).round() as i32,
    ];
    let mut notes: Vec<PlateNote> = first_shapes(key)
        .iter()
        .map(|shape| PlateNote {
            hz: shape.omega * scale,
            squeeze: shape.squeeze,
        })
        .collect();
    let mut far = Vec::new();
    let d = stiffness(s.poisson, s.fibres).map(|d| d as f32);
    for m in 0..400 {
        let mut any = false;
        for n in 0..400 {
            let hz = warburton(a / b, d, m, n) * scale;
            if hz > highest {
                break;
            }
            any = true;
            if m + n > 1 {
                far.push(hz);
            }
        }
        if !any {
            break;
        }
    }
    far.sort_by(f32::total_cmp);
    let last = notes.last().map_or(0.0, |n| n.hz);
    notes.extend(far.into_iter().skip(EXACT).map(|hz| PlateNote {
        hz: hz.max(last),
        squeeze: 1.0,
    }));
    notes.retain(|n| n.hz <= highest);
    notes
}

/// Formule de Warburton pour quatre bords libres, dans l'unité de [`Shape::omega`].
fn warburton(ratio: f32, [along, across, mixed, twist]: [f32; 4], m: u32, n: u32) -> f32 {
    // G⁴, H et J de la table de Warburton.
    let row = |k: u32| match k {
        0 => (0.0, 0.0, 0.0),
        1 => (0.0, 0.0, 12.0 / (PI * PI)),
        2 => (1.506_f32.powi(4), 1.248, 5.017),
        _ => {
            let g = k as f32 - 0.5;
            let square = g * g;
            (
                square * square,
                square * (1.0 - 2.0 / (g * PI)),
                square * (1.0 + 6.0 / (g * PI)),
            )
        }
    };
    let ((gx, hx, jx), (gy, hy, jy)) = (row(m), row(n));
    let inside = along * gx / (ratio * ratio)
        + across * gy * ratio * ratio
        + 2.0 * mixed * hx * hy
        + 4.0 * twist * jx * jy;
    PI * PI * inside.sqrt()
}

fn first_shapes(key: Key) -> Arc<[Shape]> {
    if let Ok(known) = KNOWN.lock()
        && let Some((_, shapes)) = known.iter().find(|(k, _)| *k == key)
    {
        return shapes.clone();
    }
    let shapes: Arc<[Shape]> = solve(key).into();
    if let Ok(mut known) = KNOWN.lock() {
        known.truncate(KNOWN_SHAPES - 1);
        known.insert(0, (key, shapes.clone()));
    }
    shapes
}

type Table = [[f64; ORDER]; ORDER];

/// ∫φᵢ⁽ᵖ⁾·φⱼ⁽ᵠ⁾ sur [-1, 1], pour les polynômes de Legendre normés et leurs dérivées.
fn overlap(p: usize, q: usize) -> Table {
    let mut powers = [[0.0_f64; ORDER]; ORDER];
    powers[0][0] = 1.0;
    powers[1][1] = 1.0;
    for n in 1..ORDER - 1 {
        for k in 0..ORDER {
            let up = if k > 0 { powers[n][k - 1] } else { 0.0 };
            let n_ = n as f64;
            powers[n + 1][k] = ((2.0 * n_ + 1.0) * up - n_ * powers[n - 1][k]) / (n_ + 1.0);
        }
    }
    let derived = |i: usize, times: usize| {
        let mut c = powers[i].map(|v| v * (i as f64 + 0.5).sqrt());
        for _ in 0..times {
            for k in 1..ORDER {
                c[k - 1] = c[k] * k as f64;
            }
            c[ORDER - 1] = 0.0;
        }
        c
    };
    let mut table = [[0.0; ORDER]; ORDER];
    for (i, row) in table.iter_mut().enumerate() {
        let left = derived(i, p);
        for (j, out) in row.iter_mut().enumerate() {
            let right = derived(j, q);
            for (k, x) in left.iter().enumerate() {
                for (l, y) in right.iter().enumerate() {
                    if (k + l) % 2 == 0 {
                        *out += x * y * 2.0 / (k + l + 1) as f64;
                    }
                }
            }
        }
    }
    table
}

fn solve([ratio, poisson, fibres]: Key) -> Vec<Shape> {
    let ratio = f64::from((ratio as f32 / STEPS).exp());
    let d = stiffness(poisson as f32 / 100.0, fibres as f32 / 10.0);
    let (bend, slope, cross) = (overlap(2, 2), overlap(1, 1), overlap(2, 0));
    let same = |i: usize, j: usize| f64::from(u8::from(i == j));
    // Énergie entre deux formes (i, j) et (k, l), côtés √r et 1/√r.
    let energy =
        |[along, across, mixed, twist]: [f64; 4], [i, j]: [usize; 2], [k, l]: [usize; 2]| {
            16.0 * (along * bend[i][k] * same(j, l) / (ratio * ratio)
                + across * same(i, k) * bend[j][l] * ratio * ratio
                + mixed * (cross[i][k] * cross[l][j] + cross[k][i] * cross[j][l])
                + 4.0 * twist * slope[i][k] * slope[j][l])
        };
    // Un côté long ou souple ondule davantage : il lui faut plus de polynômes.
    let slender = ratio * (d[1] / d[0]).powf(0.25);
    let [nx, ny] = match slender {
        r if r > 1.5 => [16, 8],
        r if r < 1.0 / 1.5 => [8, 16],
        _ => [10, 10],
    };
    let mut shapes = Vec::new();
    // Formes paires et impaires de chaque côté : quatre problèmes sans rapport entre eux.
    for (px, py) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let terms: Vec<[usize; 2]> = (px..nx)
            .step_by(2)
            .flat_map(|i| (py..ny).step_by(2).map(move |j| [i, j]))
            .collect();
        let matrix: Vec<Vec<f64>> = terms
            .iter()
            .map(|x| terms.iter().map(|y| energy(d, *x, *y)).collect())
            .collect();
        for (value, vector) in eigen(matrix) {
            // Déplacement d'un bloc : aucune énergie.
            if value < 1.0 {
                continue;
            }
            let mut squeeze = 0.0;
            for (x, u) in terms.iter().zip(&vector) {
                for (y, v) in terms.iter().zip(&vector) {
                    squeeze += u * v * energy([1.0, 1.0, 1.0, 0.0], *x, *y);
                }
            }
            shapes.push(Shape {
                omega: value.sqrt() as f32,
                squeeze: ((squeeze / value) as f32).clamp(0.0, 2.0),
            });
        }
    }
    shapes.sort_by(|a, b| a.omega.total_cmp(&b.omega));
    shapes.truncate(EXACT);
    shapes
}

/// Valeurs et vecteurs propres d'une matrice symétrique (rotations de Jacobi).
fn eigen(mut m: Vec<Vec<f64>>) -> Vec<(f64, Vec<f64>)> {
    let n = m.len();
    let mut vectors: Vec<Vec<f64>> = (0..n)
        .map(|i| (0..n).map(|j| f64::from(u8::from(i == j))).collect())
        .collect();
    let size: f64 = m.iter().flatten().map(|v| v * v).sum::<f64>().max(1e-300);
    for _ in 0..30 {
        let mut off = 0.0;
        for p in 0..n {
            for q in p + 1..n {
                let x = m[p][q];
                off += x * x;
                if x * x < 1e-26 * size {
                    continue;
                }
                let theta = (m[q][q] - m[p][p]) / (2.0 * x);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for row in &mut m {
                    (row[p], row[q]) = (c * row[p] - s * row[q], s * row[p] + c * row[q]);
                }
                let (top, bottom) = m.split_at_mut(q);
                for (x, y) in top[p].iter_mut().zip(&mut bottom[0]) {
                    (*x, *y) = (c * *x - s * *y, s * *x + c * *y);
                }
                let (top, bottom) = vectors.split_at_mut(q);
                for (x, y) in top[p].iter_mut().zip(&mut bottom[0]) {
                    (*x, *y) = (c * *x - s * *y, s * *x + c * *y);
                }
            }
        }
        if off < 1e-20 * size {
            break;
        }
    }
    vectors
        .into_iter()
        .enumerate()
        .map(|(i, v)| (m[i][i], v))
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Leissa (1973), plaque carrée libre, ν = 0,3 : 13,49 ; 19,79 ; 24,43 ; 35,02 ; 61,53.
    /// Les valeurs exactes sont un peu plus basses que sa borne supérieure.
    #[test]
    fn a_free_square_plate_has_the_published_modes() {
        let shapes = solve([0, 30, 10]);
        for (shape, expected) in shapes
            .iter()
            .zip([13.47, 19.60, 24.27, 34.80, 34.80, 61.09])
        {
            assert!(
                (shape.omega / expected - 1.0).abs() < 0.003,
                "{} au lieu de {expected}",
                shape.omega
            );
        }
        assert!(shapes[0].squeeze < 0.1, "torsion : {:?}", shapes[0]);
    }

    /// Les deux calculs se raccordent.
    #[test]
    fn the_formula_takes_over_without_a_jump() {
        for ratio in [0, 40, 150, 270] {
            let shapes = solve([ratio, 30, 10]);
            let d = stiffness(0.3, 1.0).map(|d| d as f32);
            let r = (ratio as f32 / STEPS).exp();
            let mut far: Vec<f32> = (0..30)
                .flat_map(|m| (0..30).map(move |n| (m, n)))
                .filter(|(m, n)| m + n > 1)
                .map(|(m, n)| warburton(r, d, m, n))
                .collect();
            far.sort_by(f32::total_cmp);
            for i in EXACT - 4..EXACT {
                let off = shapes[i].omega / far[i] - 1.0;
                assert!(off.abs() < 0.1, "proportion {r}, note {i} : {off}");
            }
        }
    }
}
