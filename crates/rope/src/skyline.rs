//! Système linéaire en ligne de ciel : chaque ligne ne garde que ce qui va de son premier terme
//! non nul à la diagonale. Une corde donne une bande de quelques termes, un corps relié à elle une
//! ligne pleine en bas : la résolution directe coûte à peine plus que le nombre de points.

/// Matrice et second membre. Se réemploie d'un pas à l'autre sans rien allouer.
#[derive(Debug, Default, Clone)]
pub struct Skyline {
    /// Première colonne de chaque ligne.
    first: Vec<usize>,
    /// Début de chaque ligne dans `low` et `up`.
    start: Vec<usize>,
    low: Vec<f64>,
    up: Vec<f64>,
    diagonal: Vec<f64>,
    /// Second membre, puis solution.
    pub right: Vec<f64>,
    /// Un frottement qui glisse rend la matrice dissymétrique.
    lopsided: bool,
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut sums = [0.0; 4];
    let (a4, b4) = (a.chunks_exact(4), b.chunks_exact(4));
    let rest: f64 = (a4.remainder().iter().zip(b4.remainder()))
        .map(|(x, y)| x * y)
        .sum();
    for (x, y) in a4.zip(b4) {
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
        self.up.resize(total, 0.0);
        self.diagonal.resize(size, 0.0);
        self.right.resize(size, 0.0);
    }

    /// Remet tout à zéro, sans changer de forme.
    pub fn clear(&mut self) {
        self.low.fill(0.0);
        self.up.fill(0.0);
        self.diagonal.fill(0.0);
        self.right.fill(0.0);
        self.lopsided = false;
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

    /// Prévient que la matrice n'est pas symétrique.
    pub fn lopsided(&mut self) {
        self.lopsided = true;
    }

    /// Ajoute `value` à la ligne `i`, colonne `j`. Le terme doit tenir sous la ligne de ciel.
    #[inline]
    pub fn add(&mut self, i: usize, j: usize, value: f64) {
        use std::cmp::Ordering;
        match i.cmp(&j) {
            Ordering::Equal => self.diagonal[i] += value,
            Ordering::Greater => {
                debug_assert!(j >= self.first[i], "terme ({i}, {j}) hors de la bande");
                self.low[self.start[i] + j - self.first[i]] += value;
            }
            Ordering::Less => {
                debug_assert!(i >= self.first[j], "terme ({i}, {j}) hors de la bande");
                self.up[self.start[j] + i - self.first[j]] += value;
            }
        }
    }

    /// Résout le système ; la solution remplace [`Self::right`]. `false` si un pivot est nul.
    pub fn solve(&mut self) -> bool {
        let sound = if self.lopsided {
            self.solve_lopsided()
        } else {
            self.solve_even()
        };
        sound && self.right.iter().all(|x| x.is_finite())
    }

    /// `L D Lᵀ` : la moitié du travail.
    fn solve_even(&mut self) -> bool {
        let n = self.len();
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
                let l = *g / self.diagonal[fi + k];
                pivot -= *g * l;
                value -= l * self.right[fi + k];
                *g = l;
            }
            if pivot.abs() < 1e-30 {
                return false;
            }
            self.diagonal[i] = pivot;
            self.right[i] = value;
        }
        for (x, d) in self.right.iter_mut().zip(&self.diagonal) {
            *x /= d;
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

    fn solve_lopsided(&mut self) -> bool {
        let n = self.len();
        for i in 0..n {
            let (fi, si) = (self.first[i], self.start[i]);
            let (low, row) = self.low.split_at_mut(si);
            let (up, column) = self.up.split_at_mut(si);
            let (row, column) = (&mut row[..i - fi], &mut column[..i - fi]);
            for j in fi..i {
                let (fj, sj) = (self.first[j], self.start[j]);
                let from = fi.max(fj);
                if from < j {
                    let (a, b) = (from - fi, j - fi);
                    let span = sj + from - fj..sj + j - fj;
                    row[b] -= dot(&row[a..b], &up[span.clone()]);
                    column[b] -= dot(&column[a..b], &low[span]);
                }
                row[j - fi] /= self.diagonal[j];
            }
            self.diagonal[i] -= dot(row, column);
            if self.diagonal[i].abs() < 1e-30 {
                return false;
            }
            self.right[i] -= dot(row, &self.right[fi..i]);
        }
        for i in (0..n).rev() {
            let (fi, si) = (self.first[i], self.start[i]);
            self.right[i] /= self.diagonal[i];
            let x = self.right[i];
            for (r, u) in (self.right[fi..i].iter_mut()).zip(&self.up[si..si + i - fi]) {
                *r -= u * x;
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
    fn both_ways_give_back_the_known_answer() {
        let n = 23;
        let first = |i: usize| {
            if i > 20 {
                0
            } else {
                i.saturating_sub(2 + i % 3)
            }
        };
        for even in [true, false] {
            let mut m = Skyline::default();
            m.shape(n, first);
            m.clear();
            let mut full = vec![vec![0.0; n]; n];
            for i in 0..n {
                for j in first(i)..=i {
                    let a = ((i * 7 + j * 13) % 11) as f64 * 0.1 - 0.4;
                    let (a, b) = match (i == j, even) {
                        (true, _) => (9.0 + a, 9.0 + a),
                        (_, true) => (a, a),
                        _ => (a, 0.3 - a),
                    };
                    full[i][j] = a;
                    full[j][i] = b;
                    m.add(i, j, a);
                    if i != j {
                        m.add(j, i, b);
                    }
                }
            }
            if !even {
                m.lopsided();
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
