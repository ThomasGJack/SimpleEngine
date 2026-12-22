//! Phase 121 — reflet exact d'un panneau : le lobe GGX remplacé par un cosinus transformé
//! linéairement (Heitz, Dupuy, Hill et Neubelt 2016), dont l'intégrale sur un polygone est connue.
//!
//! Pour chaque rugosité et chaque angle de vue, `lamp_lobe_table.rs` donne la matrice inverse
//! `[[a, 0, b], [0, c, 0], [d, 0, 1]]`, et la part du lobe mieux décrite par un simple cosinus (les
//! longues queues de GGX). Notre ajustement est dans les tests de ce fichier, qui
//! réécrivent la table (`write_the_table`) et vérifient qu'elle est à jour.

use super::lamp_lobe_table::LOBE_TABLE;

/// Côté de la table : rugosité en lignes, angle en colonnes.
pub(crate) const LOBE_SIZE: usize = 24;
/// Mots de la table (5 par case).
pub(crate) const LOBE_WORDS: usize = LOBE_SIZE * LOBE_SIZE * 5;

/// Table prête pour le GPU.
pub(crate) fn lobe_words() -> &'static [f32] {
    LOBE_TABLE.as_flattened()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::f64::consts::{PI, TAU};
    use std::fmt::Write;

    type V3 = [f64; 3];

    fn dot(a: V3, b: V3) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    fn unit(a: V3) -> V3 {
        let l = dot(a, a).sqrt();
        a.map(|x| x / l)
    }

    /// Case (rugosité, cosinus de vue) de la table.
    fn cell(row: usize, column: usize) -> (f64, f64) {
        let last = (LOBE_SIZE - 1) as f64;
        let x = column as f64 / last;
        (0.04 + 0.96 * row as f64 / last, (1.0 - x * x).max(0.02))
    }

    /// Reflet simple GGX vu d'un angle : densité de lumière renvoyée, cosinus compris.
    struct Lobe {
        a: f64,
        v: V3,
    }

    impl Lobe {
        fn new(roughness: f64, mu: f64) -> Self {
            Self {
                a: roughness * roughness,
                v: [(1.0 - mu * mu).max(0.0).sqrt(), 0.0, mu],
            }
        }

        fn lambda(&self, c: f64) -> f64 {
            ((1.0 + self.a * self.a * (1.0 / (c * c) - 1.0)).sqrt() - 1.0) * 0.5
        }

        /// (reflet × cosinus, densité du tirage `sample`).
        fn eval(&self, l: V3) -> (f64, f64) {
            if l[2] <= 0.0 {
                return (0.0, 0.0);
            }
            let h = unit([l[0] + self.v[0], l[1] + self.v[1], l[2] + self.v[2]]);
            let a2 = self.a * self.a;
            let sin2 = h[0] * h[0] + h[1] * h[1];
            let d = a2 / (PI * (a2 * h[2] * h[2] + sin2).powi(2));
            let (gv, gl) = (self.lambda(self.v[2]), self.lambda(l[2]));
            let visible = d / (4.0 * self.v[2]);
            (visible / (1.0 + gv + gl), visible / (1.0 + gv))
        }

        /// Direction réfléchie tirée selon les normales visibles (Heitz 2018).
        fn sample(&self, u: f64, w: f64) -> V3 {
            let a = self.a;
            let vh = unit([a * self.v[0], 0.0, self.v[2]]);
            let (r, phi) = (u.sqrt(), TAU * w);
            let t1 = r * phi.cos();
            let s = 0.5 * (1.0 + vh[2]);
            let t2 = (1.0 - s) * (1.0 - t1 * t1).sqrt() + s * r * phi.sin();
            let t3 = (1.0 - t1 * t1 - t2 * t2).max(0.0).sqrt();
            let n = [-vh[2] * t2 + vh[0] * t3, t1, vh[0] * t2 + vh[2] * t3];
            let h = unit([a * n[0], a * n[1], n[2].max(0.0)]);
            let k = 2.0 * dot(self.v, h);
            std::array::from_fn(|i| k * h[i] - self.v[i])
        }
    }

    /// Cosinus transformé par `basis × [[p0, 0, p2], [0, p1, 0], [0, 0, 1]]`.
    struct Shape {
        m: [V3; 3],
        inverse: [V3; 3],
        det: f64,
        tail: f64,
    }

    impl Shape {
        fn new(z: V3, p: [f64; 4]) -> Self {
            let x = [z[2], 0.0, -z[0]];
            let y = [0.0, 1.0, 0.0];
            let columns = [
                x.map(|v| v * p[0]),
                y.map(|v| v * p[1]),
                std::array::from_fn(|i| x[i] * p[2] + z[i]),
            ];
            let m: [V3; 3] = std::array::from_fn(|r| std::array::from_fn(|c| columns[c][r]));
            let det = m[1][1] * (m[0][0] * m[2][2] - m[0][2] * m[2][0]);
            let k = m[1][1] / det;
            let inverse = [
                [m[2][2] * k, 0.0, -m[0][2] * k],
                [0.0, 1.0 / m[1][1], 0.0],
                [-m[2][0] * k, 0.0, m[0][0] * k],
            ];
            Self {
                m,
                inverse,
                det,
                tail: p[3],
            }
        }

        fn density(&self, l: V3) -> f64 {
            let q: V3 = std::array::from_fn(|r| dot(self.inverse[r], l));
            let len2 = dot(q, q);
            let lobe = (q[2].max(0.0) / PI) / (len2 * len2) / self.det.abs();
            lobe * (1.0 - self.tail) + self.tail * l[2].max(0.0) / PI
        }

        fn sample(&self, u: f64, w: f64) -> V3 {
            let (r, phi) = (u.sqrt(), TAU * w);
            let q = [r * phi.cos(), r * phi.sin(), (1.0 - u).sqrt()];
            unit(std::array::from_fn(|k| dot(self.m[k], q)))
        }
    }

    const GRID: usize = 24;

    fn grid() -> impl Iterator<Item = (f64, f64)> {
        (0..GRID * GRID).map(|i| {
            (
                ((i % GRID) as f64 + 0.5) / GRID as f64,
                ((i / GRID) as f64 + 0.5) / GRID as f64,
            )
        })
    }

    /// Part réfléchie et direction moyenne du lobe.
    fn moments(lobe: &Lobe) -> (f64, V3) {
        let (mut total, mut mean) = (0.0, [0.0; 3]);
        for (u, w) in grid() {
            let l = lobe.sample(u, w);
            let (f, pdf) = lobe.eval(l);
            if pdf > 0.0 {
                total += f / pdf;
                for k in [0, 2] {
                    mean[k] += l[k] * f / pdf;
                }
            }
        }
        (total / (GRID * GRID) as f64, unit(mean))
    }

    /// Écart entre le lobe normalisé et la forme `p`, sur des directions tirées des deux.
    fn error(lobe: &Lobe, total: f64, z: V3, p: [f64; 4]) -> f64 {
        if p[0] < 1e-7 || p[1] < 1e-7 || !(0.0..0.6).contains(&p[3]) {
            return f64::INFINITY;
        }
        let shape = Shape::new(z, p);
        let mut sum = 0.0;
        for (u, w) in grid() {
            // Troisième tirage : tout l'hémisphère, pour les queues du lobe.
            let (r, phi) = (u.sqrt(), TAU * w);
            let wide = [r * phi.cos(), r * phi.sin(), (1.0 - u).sqrt()];
            for l in [lobe.sample(u, w), shape.sample(u, w), wide] {
                let (f, pdf) = lobe.eval(l);
                let g = shape.density(l);
                let gap = (f / total - g).abs();
                if pdf + g > 0.0 {
                    sum += gap.powi(2) / (pdf + g + l[2].max(0.0) / PI);
                }
            }
        }
        sum
    }

    /// Descente de Nelder et Mead ; `steps` : premiers écarts essayés.
    fn minimise<const N: usize>(
        mut f: impl FnMut([f64; N]) -> f64,
        start: [f64; N],
        steps: [f64; N],
    ) -> [f64; N] {
        let mut s: Vec<([f64; N], f64)> = (0..=N)
            .map(|i| {
                let mut p = start;
                if i > 0 {
                    p[i - 1] += steps[i - 1];
                }
                (p, f(p))
            })
            .collect();
        for _ in 0..400 {
            s.sort_by(|a, b| a.1.total_cmp(&b.1));
            if s[N].1 - s[0].1 <= 1e-9 * s[0].1.abs() {
                break;
            }
            let c: [f64; N] =
                std::array::from_fn(|k| s[..N].iter().map(|e| e.0[k]).sum::<f64>() / N as f64);
            let worst = s[N].0;
            let mut at = |t: f64| {
                let p = std::array::from_fn(|k| c[k] + t * (worst[k] - c[k]));
                (p, f(p))
            };
            let mirror = at(-1.0);
            if mirror.1 < s[0].1 {
                let far = at(-2.0);
                s[N] = if far.1 < mirror.1 { far } else { mirror };
            } else if mirror.1 < s[N - 1].1 {
                s[N] = mirror;
            } else {
                let near = at(if mirror.1 < s[N].1 { -0.5 } else { 0.5 });
                if near.1 < s[N].1.min(mirror.1) {
                    s[N] = near;
                } else {
                    let best = s[0].0;
                    for e in &mut s[1..] {
                        e.0 = std::array::from_fn(|k| (best[k] + e.0[k]) * 0.5);
                        e.1 = f(e.0);
                    }
                }
            }
        }
        s.sort_by(|a, b| a.1.total_cmp(&b.1));
        s[0].0
    }

    fn fit_row(row: usize) -> Vec<[f32; 5]> {
        let mut out = Vec::with_capacity(LOBE_SIZE);
        let mut p = [1.0, 1.0, 0.0, 0.0];
        for column in 0..LOBE_SIZE {
            let (roughness, mu) = cell(row, column);
            let lobe = Lobe::new(roughness, mu);
            let (total, mean) = moments(&lobe);
            // De face, le lobe est rond.
            let z = if column == 0 { [0.0, 0.0, 1.0] } else { mean };
            if column == 0 {
                let start = (2.0 * roughness * roughness).max(0.001);
                let round = |q: [f64; 2]| error(&lobe, total, z, [q[0], q[0], 0.0, q[1]]);
                let r = minimise(round, [start, 0.01], [start * 0.2, 0.02]);
                p = [r[0], r[0], 0.0, r[1]];
            } else {
                let steps = [p[0] * 0.1, p[1] * 0.1, p[0] * 0.1, 0.01];
                p = minimise(|q| error(&lobe, total, z, q), p, steps);
            }
            let i = Shape::new(z, p).inverse;
            let k = 1.0 / i[2][2];
            out.push([i[0][0] * k, i[0][2] * k, i[1][1] * k, i[2][0] * k, p[3]].map(|v| v as f32));
        }
        out
    }

    /// Réécrit la table. `cargo test --release -p se_render --lib write_the_table -- --ignored`
    #[test]
    #[ignore = "réécrit lamp_lobe_table.rs"]
    fn write_the_table() {
        let rows: Vec<Vec<[f32; 5]>> = std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..LOBE_SIZE)
                .map(|row| scope.spawn(move || fit_row(row)))
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        let mut text = String::from(
            "//! Matrices du reflet des panneaux (phase 121), écrites par\n//! `lamp_lobe::tests::write_the_table`.\n\n#[rustfmt::skip]\npub(super) const LOBE_TABLE: [[f32; 5]; 576] = [\n",
        );
        for v in rows.iter().flatten() {
            let _ = writeln!(text, "    {v:?},");
        }
        text.push_str("];\n");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/three/lamp_lobe_table.rs");
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn stored_rows_match_a_fresh_fit() {
        for row in [6, 17] {
            for (column, fresh) in fit_row(row).iter().enumerate().step_by(7) {
                let stored = LOBE_TABLE[row * LOBE_SIZE + column];
                for k in 0..5 {
                    assert!(
                        (stored[k] - fresh[k]).abs() < 2e-3 * (1.0 + fresh[k].abs()),
                        "ligne {row}, colonne {column} : {stored:?} au lieu de {fresh:?}"
                    );
                }
            }
        }
    }
}
