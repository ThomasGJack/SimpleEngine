//! Base réduite (analyse en composantes principales) : une forme de mille nombres se résume à
//! quelques dizaines de poids.

use rayon::prelude::*;

use crate::math::BrainRng;

/// Moyenne et directions orthonormées, de la plus importante à la moins importante.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Basis {
    /// Forme moyenne.
    pub mean: Vec<f32>,
    /// Directions, l'une après l'autre.
    pub axes: Vec<f32>,
}

fn dot(a: &[f32], b: &[f32]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| f64::from(*a) * f64::from(*b))
        .sum()
}

/// Rend les lignes de `q` orthonormées (Gram-Schmidt, deux passes).
fn orthonormal(q: &mut [Vec<f32>]) {
    for i in 0..q.len() {
        let (done, rest) = q.split_at_mut(i);
        let row = &mut rest[0];
        for _ in 0..2 {
            for other in done.iter() {
                let d = dot(row, other) as f32;
                row.iter_mut().zip(other).for_each(|(r, o)| *r -= d * o);
            }
        }
        let size = dot(row, row).sqrt();
        let k = if size > 1e-12 {
            (1.0 / size) as f32
        } else {
            0.0
        };
        row.iter_mut().for_each(|r| *r *= k);
    }
}

impl Basis {
    /// Les `count` directions qui expliquent le mieux les lignes de `y` (`width` valeurs chacune),
    /// trouvées par itérations de sous-espace. Même graine, mêmes directions.
    #[must_use]
    pub fn of(y: &[f32], width: usize, count: usize, seed: u64) -> Self {
        let rows = y.len().checked_div(width).unwrap_or(0);
        let mut mean = vec![0.0f64; width];
        for row in y.chunks_exact(width.max(1)) {
            mean.iter_mut()
                .zip(row)
                .for_each(|(m, v)| *m += f64::from(*v));
        }
        let mean: Vec<f32> = (mean.iter())
            .map(|m| (m / rows.max(1) as f64) as f32)
            .collect();
        // Quelques directions de trop : les dernières gardées convergent plus vite.
        let count = count.min(width).min(rows);
        let wide = (count + 8).min(width);
        let mut rng = BrainRng::new(seed);
        let mut q: Vec<Vec<f32>> = (0..wide)
            .map(|_| (0..width).map(|_| rng.signed()).collect())
            .collect();
        orthonormal(&mut q);
        // Des paquets de taille fixe : la somme ne dépend pas du nombre de cœurs.
        let shards: Vec<&[f32]> = y.chunks(width.max(1) * 512).collect();
        let mut size = vec![0.0f64; wide];
        for _ in 0..12 {
            let sums: Vec<Vec<f64>> = (shards.par_iter())
                .map(|shard| {
                    let mut sum = vec![0.0f64; wide * width];
                    let mut row = vec![0.0f32; width];
                    for y in shard.chunks_exact(width) {
                        for ((r, y), m) in row.iter_mut().zip(y).zip(&mean) {
                            *r = y - m;
                        }
                        for (axis, sum) in q.iter().zip(sum.chunks_exact_mut(width)) {
                            let c = f64::from(crate::math::dot_f32(axis, &row));
                            sum.iter_mut()
                                .zip(&row)
                                .for_each(|(s, r)| *s += c * f64::from(*r));
                        }
                    }
                    sum
                })
                .collect();
            let mut next = vec![0.0f64; wide * width];
            for sum in &sums {
                next.iter_mut().zip(sum).for_each(|(n, s)| *n += s);
            }
            let mut rows: Vec<(f64, Vec<f32>)> = next
                .chunks_exact(width.max(1))
                .map(|r| {
                    let size = r.iter().map(|v| v * v).sum::<f64>().sqrt();
                    let k = if size > 0.0 { 1.0 / size } else { 0.0 };
                    (size, r.iter().map(|v| (v * k) as f32).collect())
                })
                .collect();
            rows.sort_by(|a, b| b.0.total_cmp(&a.0));
            size = rows.iter().map(|r| r.0).collect();
            q = rows.into_iter().map(|r| r.1).collect();
            orthonormal(&mut q);
        }
        debug_assert_eq!(size.len(), wide);
        q.truncate(count);
        Self {
            mean,
            axes: q.concat(),
        }
    }

    /// Nombre de directions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.axes.len().checked_div(self.mean.len()).unwrap_or(0)
    }

    /// `true` sans direction.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.axes.is_empty()
    }

    /// Poids de chaque direction dans la forme `y`.
    #[must_use]
    pub fn reduce(&self, y: &[f32]) -> Vec<f32> {
        let row: Vec<f32> = y.iter().zip(&self.mean).map(|(y, m)| y - m).collect();
        self.axes
            .chunks_exact(self.mean.len().max(1))
            .map(|a| crate::math::dot_f32(a, &row))
            .collect()
    }

    /// Ajoute à `out` la forme de poids `c`.
    pub fn expand(&self, c: &[f32], out: &mut [f32]) {
        out.iter_mut().zip(&self.mean).for_each(|(o, m)| *o += m);
        // Quatre directions à la fois : la forme n'est relue qu'une fois sur quatre.
        let width = self.mean.len().max(1);
        for (c, axes) in c.chunks(4).zip(self.axes.chunks(width * 4)) {
            if let [c0, c1, c2, c3] = *c {
                let (a, b) = axes.split_at(width * 2);
                let ((a0, a1), (a2, a3)) = (a.split_at(width), b.split_at(width));
                let four = a0.iter().zip(a1).zip(a2.iter().zip(a3));
                for (o, ((a0, a1), (a2, a3))) in out.iter_mut().zip(four) {
                    *o += (c0 * a0 + c1 * a1) + (c2 * a2 + c3 * a3);
                }
            } else {
                for (c, axis) in c.iter().zip(axes.chunks_exact(width)) {
                    out.iter_mut().zip(axis).for_each(|(o, a)| *o += c * a);
                }
            }
        }
    }
}
