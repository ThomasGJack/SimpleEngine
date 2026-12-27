//! Position relative de deux appareils (cinq points, D. Nistér 2004 ; matrice d'action de
//! H. Stewénius 2006) et position d'un appareil devant des points connus (trois points,
//! J. Grunert 1841, forme de R. Haralick 1994).

use glam::{DMat3, DVec2, DVec3};
use nalgebra::{Matrix4, SMatrix, SVector};

/// Tirage déterministe (xorshift).
#[derive(Debug, Clone)]
pub struct Dice(u64);

impl Dice {
    /// Dé d'une graine.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// Entier sous `n`.
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % n.max(1) as u64) as usize
    }

    /// `N` indices différents sous `n`.
    pub fn pick<const N: usize>(&mut self, n: usize) -> [usize; N] {
        let mut out = [usize::MAX; N];
        for i in 0..N {
            loop {
                let v = self.below(n);
                if !out[..i].contains(&v) {
                    out[i] = v;
                    break;
                }
            }
        }
        out
    }
}

/// Exposants de `x`, `y`, `z` de chaque monôme, degré 3 d'abord.
const MONOMIALS: [[u8; 3]; 20] = [
    [3, 0, 0],
    [2, 1, 0],
    [2, 0, 1],
    [1, 2, 0],
    [1, 1, 1],
    [1, 0, 2],
    [0, 3, 0],
    [0, 2, 1],
    [0, 1, 2],
    [0, 0, 3],
    [2, 0, 0],
    [1, 1, 0],
    [1, 0, 1],
    [0, 2, 0],
    [0, 1, 1],
    [0, 0, 2],
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
    [0, 0, 0],
];

type Poly = [f64; 20];

/// Place du produit de deux monômes (20 : degré trop haut, jamais atteint).
const TIMES: [[u8; 20]; 20] = {
    let mut out = [[20u8; 20]; 20];
    let mut i = 0;
    while i < 20 {
        let mut j = 0;
        while j < 20 {
            let mut k = 0;
            while k < 20 {
                let (a, b, c) = (MONOMIALS[i], MONOMIALS[j], MONOMIALS[k]);
                if a[0] + b[0] == c[0] && a[1] + b[1] == c[1] && a[2] + b[2] == c[2] {
                    out[i][j] = k as u8;
                }
                k += 1;
            }
            j += 1;
        }
        i += 1;
    }
    out
};

/// `out += s·a·b`, en ne parcourant que les monômes utiles (`a` et `b` commencent là).
fn accumulate(out: &mut Poly, a: &Poly, from_a: usize, b: &Poly, from_b: usize, s: f64) {
    for i in from_a..20 {
        for j in from_b..20 {
            let k = TIMES[i][j] as usize;
            if k < 20 {
                out[k] += s * a[i] * b[j];
            }
        }
    }
}

/// Matrices essentielles de cinq paires de directions (`z = 1`) : `b·E·a = 0`.
#[must_use]
pub fn five_points(a: &[DVec2; 5], b: &[DVec2; 5]) -> Vec<DMat3> {
    // Noyau du système linéaire, par la décomposition des vecteurs propres de AᵀA.
    let mut m = SMatrix::<f64, 9, 9>::zeros();
    for (a, b) in a.iter().zip(b) {
        let row = SVector::<f64, 9>::from([
            b.x * a.x,
            b.x * a.y,
            b.x,
            b.y * a.x,
            b.y * a.y,
            b.y,
            a.x,
            a.y,
            1.0,
        ]);
        m += row * row.transpose();
    }
    let eigen = m.symmetric_eigen();
    let mut order: [usize; 9] = std::array::from_fn(|i| i);
    order.sort_by(|a, b| eigen.eigenvalues[*a].total_cmp(&eigen.eigenvalues[*b]));
    // E = x·X + y·Y + z·Z + W.
    let mut e = [[[0f64; 20]; 3]; 3];
    for (k, &col) in order[..4].iter().enumerate() {
        for r in 0..9 {
            e[r / 3][r % 3][16 + k] = eigen.eigenvectors[(r, col)];
        }
    }
    let mut rows = SMatrix::<f64, 10, 20>::zeros();
    // det E = 0.
    let mut det = [0f64; 20];
    for (i, j, k, s) in [
        (0, 1, 2, 1.0),
        (1, 2, 0, 1.0),
        (2, 0, 1, 1.0),
        (2, 1, 0, -1.0),
        (0, 2, 1, -1.0),
        (1, 0, 2, -1.0),
    ] {
        let mut two = [0f64; 20];
        accumulate(&mut two, &e[0][i], 16, &e[1][j], 16, s);
        accumulate(&mut det, &two, 10, &e[2][k], 16, 1.0);
    }
    // 2·E·Eᵀ·E − tr(E·Eᵀ)·E = 0.
    let mut eet = [[[0f64; 20]; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            for k in 0..3 {
                let (a, b) = (e[i][k], e[j][k]);
                accumulate(&mut eet[i][j], &a, 16, &b, 16, 1.0);
            }
        }
    }
    let trace: Poly = std::array::from_fn(|i| eet[0][0][i] + eet[1][1][i] + eet[2][2][i]);
    for i in 0..3 {
        for j in 0..3 {
            let mut p = [0f64; 20];
            for k in 0..3 {
                accumulate(&mut p, &eet[i][k], 10, &e[k][j], 16, 2.0);
            }
            accumulate(&mut p, &trace, 10, &e[i][j], 16, -1.0);
            for (c, v) in p.iter().enumerate() {
                rows[(i * 3 + j, c)] = *v;
            }
        }
    }
    for (c, v) in det.iter().enumerate() {
        rows[(9, c)] = *v;
    }
    let left = rows.fixed_view::<10, 10>(0, 0).into_owned();
    let right = rows.fixed_view::<10, 10>(0, 10).into_owned();
    let Some(b10) = left.lu().solve(&right) else {
        return Vec::new();
    };
    // Multiplier la base [x² xy xz y² yz z² x y z 1] par x.
    let mut action = SMatrix::<f64, 10, 10>::zeros();
    for r in 0..6 {
        for c in 0..10 {
            action[(r, c)] = -b10[(r, c)];
        }
    }
    for (r, c) in [(6, 0), (7, 1), (8, 2), (9, 6)] {
        action[(r, c)] = 1.0;
    }
    let Some(schur) = nalgebra::Schur::try_new(action, 1e-13, 200) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for l in schur.complex_eigenvalues().iter() {
        if l.im.abs() > 1e-8 * (1.0 + l.re.abs()) {
            continue;
        }
        let shift = l.re + 1e-9 * (1.0 + l.re.abs());
        let lu = (action - SMatrix::<f64, 10, 10>::identity() * shift).lu();
        let mut v = SVector::<f64, 10>::repeat(1.0);
        let mut good = true;
        for _ in 0..2 {
            match lu.solve(&v) {
                Some(s) if s.norm().is_finite() && s.norm() > 0.0 => v = s / s.norm(),
                _ => good = false,
            }
        }
        if !good || v[9].abs() < 1e-12 {
            continue;
        }
        let k = [v[6] / v[9], v[7] / v[9], v[8] / v[9], 1.0];
        let at = |r: usize, c: usize| (0..4).map(|i| k[i] * e[r][c][16 + i]).sum::<f64>();
        let mut m = DMat3::ZERO;
        for r in 0..3 {
            for c in 0..3 {
                m.col_mut(c)[r] = at(r, c);
            }
        }
        out.push(m);
    }
    out
}

/// Carré de l'écart de Sampson d'une paire, dans l'unité des directions.
#[must_use]
pub fn sampson(e: &DMat3, a: DVec2, b: DVec2) -> f64 {
    let ea = *e * a.extend(1.0);
    let eb = e.transpose() * b.extend(1.0);
    let d = b.extend(1.0).dot(ea);
    d * d / (ea.truncate().length_squared() + eb.truncate().length_squared()).max(1e-300)
}

/// Rotation et direction de déplacement tirées de `E`, celles qui mettent les points devant.
#[must_use]
pub fn split(e: &DMat3, pairs: &[(DVec2, DVec2)]) -> Option<(DMat3, DVec3)> {
    let m = nalgebra::Matrix3::from_column_slice(&e.to_cols_array());
    let svd = m.svd(true, true);
    let (mut u, mut vt) = (svd.u?, svd.v_t?);
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| svd.singular_values[*b].total_cmp(&svd.singular_values[*a]));
    u = nalgebra::Matrix3::from_columns(&order.map(|i| u.column(i).into_owned()));
    vt = nalgebra::Matrix3::from_rows(&order.map(|i| vt.row(i).into_owned()));
    if u.determinant() < 0.0 {
        u = -u;
    }
    if vt.determinant() < 0.0 {
        vt = -vt;
    }
    let w = nalgebra::Matrix3::new(0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0);
    let glam = |m: nalgebra::Matrix3<f64>| DMat3::from_cols_slice(m.as_slice());
    let t = DVec3::new(u[(0, 2)], u[(1, 2)], u[(2, 2)]);
    let mut best = (0, None);
    for r in [glam(u * w * vt), glam(u * w.transpose() * vt)] {
        for t in [t, -t] {
            let front = pairs
                .iter()
                .filter(|(a, b)| {
                    middle(&r, t, *a, *b).is_some_and(|p| p.z > 0.0 && (r * p + t).z > 0.0)
                })
                .count();
            if front > best.0 {
                best = (front, Some((r, t)));
            }
        }
    }
    best.1
}

/// Point le plus proche de deux rayons, dans le repère du premier appareil.
#[must_use]
pub fn middle(r: &DMat3, t: DVec3, a: DVec2, b: DVec2) -> Option<DVec3> {
    let (da, eye) = (a.extend(1.0), -(r.transpose() * t));
    let db = r.transpose() * b.extend(1.0);
    let (aa, ab, bb) = (da.dot(da), da.dot(db), db.dot(db));
    let det = aa * bb - ab * ab;
    if det < 1e-12 * aa * bb {
        return None;
    }
    let (ea, eb) = (da.dot(eye), db.dot(eye));
    let s = (ea * bb - eb * ab) / det;
    let u = (ea * ab - eb * aa) / det;
    Some((da * s + eye + db * u) * 0.5)
}

/// Racines réelles de `c[0]·x⁴ + … + c[4]`.
fn quartic(c: [f64; 5]) -> Vec<f64> {
    if c[0].abs() < 1e-14 {
        return Vec::new();
    }
    let n = [c[1] / c[0], c[2] / c[0], c[3] / c[0], c[4] / c[0]];
    #[rustfmt::skip]
    let m = Matrix4::new(
        -n[0], -n[1], -n[2], -n[3],
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
    );
    let Some(schur) = nalgebra::Schur::try_new(m, 1e-14, 200) else {
        return Vec::new();
    };
    schur
        .complex_eigenvalues()
        .iter()
        .filter(|l| l.im.abs() < 1e-5 * (1.0 + l.re.abs()))
        .map(|l| {
            let mut x = l.re;
            for _ in 0..3 {
                let f = (((x + n[0]) * x + n[1]) * x + n[2]) * x + n[3];
                let d = ((4.0 * x + 3.0 * n[0]) * x + 2.0 * n[1]) * x + n[2];
                if d.abs() > 1e-14 {
                    x -= f / d;
                }
            }
            x
        })
        .collect()
}

/// Positions possibles d'un appareil qui voit les points `p` dans les directions `d` (`z = 1`).
#[must_use]
pub fn three_points(p: &[DVec3; 3], d: &[DVec2; 3]) -> Vec<(DMat3, DVec3)> {
    let j = d.map(|d| d.extend(1.0).normalize());
    let (a2, b2, c2) = (
        p[1].distance_squared(p[2]),
        p[0].distance_squared(p[2]),
        p[0].distance_squared(p[1]),
    );
    let spread = (p[1] - p[0]).cross(p[2] - p[0]).length();
    if b2 < 1e-18 || spread < 1e-3 * a2.max(b2).max(c2) {
        return Vec::new();
    }
    let (ca, cb, cg) = (j[1].dot(j[2]), j[0].dot(j[2]), j[0].dot(j[1]));
    let (q, s) = ((a2 - c2) / b2, (a2 + c2) / b2);
    let (a, c) = (a2 / b2, c2 / b2);
    let roots = quartic([
        (q - 1.0).powi(2) - 4.0 * c * ca * ca,
        4.0 * (q * (1.0 - q) * cb - (1.0 - s) * ca * cg + 2.0 * c * ca * ca * cb),
        2.0 * (q * q - 1.0 + 2.0 * q * q * cb * cb + 2.0 * (1.0 - c) * ca * ca
            - 4.0 * s * ca * cb * cg
            + 2.0 * (1.0 - a) * cg * cg),
        4.0 * (-q * (1.0 + q) * cb + 2.0 * a * cg * cg * cb - (1.0 - s) * ca * cg),
        (1.0 + q).powi(2) - 4.0 * a * cg * cg,
    ]);
    let frame = |a: DVec3, b: DVec3, c: DVec3| {
        let x = (b - a).normalize_or_zero();
        let z = x.cross(c - a).normalize_or_zero();
        DMat3::from_cols(x, z.cross(x), z)
    };
    let world = frame(p[0], p[1], p[2]);
    roots
        .into_iter()
        .filter_map(|v| {
            let low = 2.0 * (cg - v * ca);
            if v <= 0.0 || low.abs() < 1e-12 {
                return None;
            }
            let u = ((q - 1.0) * v * v - 2.0 * q * cb * v + 1.0 + q) / low;
            let s1 = (b2 / (1.0 + v * v - 2.0 * v * cb)).sqrt();
            if !(u > 0.0 && s1.is_finite()) {
                return None;
            }
            let c = [j[0] * s1, j[1] * s1 * u, j[2] * s1 * v];
            let rot = frame(c[0], c[1], c[2]) * world.transpose();
            Some((rot, c[0] - rot * p[0]))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solvers_find_the_true_pose() {
        let mut dice = Dice::new(5);
        let mut worst = (0f64, 0f64);
        for _ in 0..200 {
            let mut u = || dice.below(20001) as f64 / 10000.0 - 1.0;
            let r = DMat3::from_rotation_z(u() * 0.4)
                * DMat3::from_rotation_y(u() * 0.6)
                * DMat3::from_rotation_x(u() * 0.4);
            let t = DVec3::new(u(), u(), u() * 0.5);
            let p: [DVec3; 5] = std::array::from_fn(|_| DVec3::new(u(), u(), 5.0 + u()));
            let flat = |v: DVec3| v.truncate() / v.z;
            let (a, b) = (p.map(flat), p.map(|p| flat(r * p + t)));
            // [t]× · R
            let tx = DMat3::from_cols(
                DVec3::new(0.0, t.z, -t.y),
                DVec3::new(-t.z, 0.0, t.x),
                DVec3::new(t.y, -t.x, 0.0),
            );
            let want = tx * r;
            let want = want
                * (1.0
                    / want
                        .to_cols_array()
                        .iter()
                        .map(|v| v * v)
                        .sum::<f64>()
                        .sqrt());
            let gap = |e: &DMat3| {
                let n = e.to_cols_array().iter().map(|v| v * v).sum::<f64>().sqrt();
                let e = *e * (1.0 / n);
                let d = |s: f64| {
                    (e * s - want)
                        .to_cols_array()
                        .iter()
                        .fold(0f64, |m, v| m.max(v.abs()))
                };
                d(1.0).min(d(-1.0))
            };
            let best = five_points(&a, &b).iter().map(gap).fold(f64::MAX, f64::min);
            worst.0 = worst.0.max(best);
            let near = three_points(&[p[0], p[1], p[2]], &[b[0], b[1], b[2]])
                .iter()
                .map(|(r2, t2)| (*t2 - t).length() + (r2.x_axis - r.x_axis).length())
                .fold(f64::MAX, f64::min);
            worst.1 = worst.1.max(near);
        }
        assert!(worst.0 < 1e-4 && worst.1 < 1e-4, "{worst:?}");
    }
}
