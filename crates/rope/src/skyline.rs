//! Système linéaire en ligne de ciel : chaque ligne ne garde que ce qui va de son premier terme
//! non nul à la diagonale. Une corde donne une bande de quelques termes, un corps relié à elle une
//! ligne pleine en bas : la résolution directe coûte à peine plus que le nombre de points. La
//! matrice est symétrique : seule sa moitié basse est gardée.

use glam::DMat3;

/// Matrice et second membre. Se réemploie d'un pas à l'autre sans rien allouer.
#[derive(Debug, Default, Clone)]
pub struct Skyline {
    /// Première colonne de chaque ligne.
    first: Vec<usize>,
    /// Début de chaque ligne dans `low`.
    start: Vec<usize>,
    low: Vec<f64>,
    diagonal: Vec<f64>,
    inverse: Vec<f64>,
    /// Second membre, puis solution.
    pub right: Vec<f64>,
}

#[inline(always)]
fn dot(a: &[f64], b: &[f64]) -> f64 {
    if a.len() < 8 {
        return a.iter().zip(b).fold(0.0, |sum, (x, y)| sum + x * y);
    }
    let mut sums = [0.0; 4];
    let ((a4, a_rest), (b4, b_rest)) = (a.as_chunks::<4>(), b.as_chunks::<4>());
    let rest: f64 = a_rest.iter().zip(b_rest).map(|(x, y)| x * y).sum();
    for (x, y) in a4.iter().zip(b4) {
        for k in 0..4 {
            sums[k] += x[k] * y[k];
        }
    }
    rest + (sums[0] + sums[1]) + (sums[2] + sums[3])
}

impl Skyline {
    /// Donne sa forme à la matrice : `first` rend la première colonne de chaque ligne.
    pub fn shape(&mut self, size: usize, first: impl Fn(usize) -> usize) {
        self.first.clear();
        self.start.clear();
        let mut total = 0;
        for i in 0..size {
            let f = first(i).min(i);
            self.first.push(f);
            self.start.push(total);
            total += i - f;
        }
        self.low.resize(total, 0.0);
        self.diagonal.resize(size, 0.0);
        self.right.resize(size, 0.0);
    }

    /// Remet tout à zéro, sans changer de forme.
    pub fn clear(&mut self) {
        self.low.fill(0.0);
        self.diagonal.fill(0.0);
        self.right.fill(0.0);
    }

    /// Nombre d'inconnues.
    #[must_use]
    pub fn len(&self) -> usize {
        self.diagonal.len()
    }

    /// `true` sans inconnue.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.diagonal.is_empty()
    }

    /// Ajoute `value` à la ligne `i`, colonne `j <= i`. Le terme doit tenir sous la ligne de ciel.
    #[inline]
    pub fn add(&mut self, i: usize, j: usize, value: f64) {
        if i == j {
            self.diagonal[i] += value;
        } else {
            debug_assert!(
                j >= self.first[i] && j < i,
                "terme ({i}, {j}) hors de la bande"
            );
            self.low[self.start[i] + j - self.first[i]] += value;
        }
    }

    /// Ajoute un bloc de trois lignes sur trois colonnes. Un bloc au-dessus de la diagonale est le
    /// jumeau d'un bloc du bas, déjà compté.
    #[inline]
    pub fn add_block(&mut self, i: usize, j: usize, k: &DMat3) {
        if j > i {
            return;
        }
        let k = k.to_cols_array_2d();
        if i == j {
            for r in 0..3 {
                self.diagonal[i + r] += k[r][r];
                for c in 0..r {
                    self.low[self.start[i + r] + i + c - self.first[i + r]] += k[c][r];
                }
            }
            return;
        }
        for r in 0..3 {
            let at = self.start[i + r] + j - self.first[i + r];
            debug_assert!(j >= self.first[i + r], "bloc ({i}, {j}) hors de la bande");
            if let Some(row) = self.low.get_mut(at..at + 3) {
                for c in 0..3 {
                    row[c] += k[c][r];
                }
            }
        }
    }

    /// Ajoute `value` sur la diagonale du bloc (`i`, `j <= i`).
    #[inline]
    pub fn add_even(&mut self, i: usize, j: usize, value: f64) {
        for r in 0..3 {
            self.add(i + r, j + r, value);
        }
    }

    /// Résout le système ; la solution remplace [`Self::right`]. `false` si un pivot est nul.
    pub fn solve(&mut self) -> bool {
        self.factor() && self.right.iter().all(|x| x.is_finite())
    }

    /// `L D Lᵀ`.
    fn factor(&mut self) -> bool {
        let n = self.len();
        // Inverses des pivots : une division par ligne au lieu d'une par terme.
        self.inverse.clear();
        for i in 0..n {
            let (fi, si) = (self.first[i], self.start[i]);
            let (done, row) = self.low.split_at_mut(si);
            let row = &mut row[..i - fi];
            for j in fi..i {
                let (fj, sj) = (self.first[j], self.start[j]);
                let from = fi.max(fj);
                if from < j {
                    let other = &done[sj + from - fj..sj + j - fj];
                    row[j - fi] -= dot(&row[from - fi..j - fi], other);
                }
            }
            let mut pivot = self.diagonal[i];
            let mut value = self.right[i];
            for (k, g) in row.iter_mut().enumerate() {
                let l = *g * self.inverse[fi + k];
                pivot -= *g * l;
                value -= l * self.right[fi + k];
                *g = l;
            }
            if pivot.abs() < 1e-30 {
                return false;
            }
            self.inverse.push(1.0 / pivot);
            self.right[i] = value;
        }
        for (x, d) in self.right.iter_mut().zip(&self.inverse) {
            *x *= d;
        }
        for i in (0..n).rev() {
            let (fi, si) = (self.first[i], self.start[i]);
            let x = self.right[i];
            for (r, l) in (self.right[fi..i].iter_mut()).zip(&self.low[si..si + i - fi]) {
                *r -= l * x;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Matrice de bande irrégulière, avec une ligne pleine en bas ; comparée à son produit.
    #[test]
    fn a_known_system_gives_back_the_known_answer() {
        let n = 23;
        let first = |i: usize| {
            if i > 20 {
                0
            } else {
                i.saturating_sub(2 + i % 3)
            }
        };
        {
            let mut m = Skyline::default();
            m.shape(n, first);
            m.clear();
            let mut full = vec![vec![0.0; n]; n];
            for i in 0..n {
                for j in first(i)..=i {
                    let a = ((i * 7 + j * 13) % 11) as f64 * 0.1 - 0.4;
                    let a = if i == j { 9.0 + a } else { a };
                    full[i][j] = a;
                    full[j][i] = a;
                    m.add(i, j, a);
                }
            }
            let x: Vec<f64> = (0..n).map(|i| (i as f64).sin()).collect();
            for i in 0..n {
                m.right[i] = (0..n).map(|j| full[i][j] * x[j]).sum();
            }
            assert!(m.solve());
            for (a, b) in m.right.iter().zip(&x) {
                assert!((a - b).abs() < 1e-12, "{a} pour {b}");
            }
        }
    }
}
