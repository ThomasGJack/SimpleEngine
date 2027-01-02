//! Système linéaire en ligne de ciel, par blocs de trois inconnues (un point, un déplacement ou une
//! rotation) : chaque ligne ne garde que ce qui va de son premier bloc non nul à la diagonale. Une
//! corde donne une bande de deux blocs, un corps relié à elle une ligne pleine en bas : la
//! résolution directe coûte à peine plus que le nombre de points. La matrice est symétrique :
//! seule sa moitié basse est gardée.

use glam::{DMat3, DVec3};

/// Matrice et second membre. Se réemploie d'un pas à l'autre sans rien allouer.
#[derive(Debug, Default, Clone)]
pub struct Skyline {
    /// Première colonne de chaque ligne.
    first: Vec<usize>,
    marked: Vec<usize>,
    /// Début de chaque ligne dans `low`.
    start: Vec<usize>,
    low: Vec<DMat3>,
    diagonal: Vec<DMat3>,
    pivots: Vec<Pivot>,
    /// Part de la matrice qui ne change pas d'un passage à l'autre.
    kept: [Vec<DMat3>; 2],
    /// Second membre, puis solution.
    pub right: Vec<DVec3>,
}

/// Bloc de la diagonale, décomposé en `L D Lᵀ`.
#[derive(Debug, Clone, Copy)]
struct Pivot {
    /// Termes (1, 0), (2, 0) et (2, 1) de `L`.
    low: DVec3,
    /// Inverse de `D`.
    inverse: DVec3,
}

impl Pivot {
    /// Seule la moitié basse de `m` est lue. `None` si un pivot est nul.
    #[inline(always)]
    fn of(m: &DMat3) -> Option<Self> {
        let (x, y, z) = (m.x_axis, m.y_axis, m.z_axis);
        let i0 = 1.0 / x.x;
        let (l10, l20) = (x.y * i0, x.z * i0);
        let d1 = y.y - x.y * l10;
        let t = y.z - x.z * l10;
        let i1 = 1.0 / d1;
        let l21 = t * i1;
        let d2 = z.z - x.z * l20 - t * l21;
        let least = x.x.abs().min(d1.abs()).min(d2.abs());
        (least >= 1e-30).then(|| Self {
            low: DVec3::new(l10, l20, l21),
            inverse: DVec3::new(i0, i1, 1.0 / d2),
        })
    }

    /// `m · P⁻¹`.
    #[inline(always)]
    fn divide(&self, m: &DMat3) -> DMat3 {
        let l = self.low;
        let x = m.x_axis;
        let y = m.y_axis - x * l.x;
        let z = m.z_axis - x * l.y - y * l.z;
        let z = z * self.inverse.z;
        let y = y * self.inverse.y - z * l.z;
        let x = x * self.inverse.x - y * l.x - z * l.y;
        DMat3::from_cols(x, y, z)
    }

    /// `P⁻¹ · v`.
    #[inline(always)]
    fn solve(&self, v: DVec3) -> DVec3 {
        let l = self.low;
        let x = v.x;
        let y = v.y - x * l.x;
        let z = v.z - x * l.y - y * l.z;
        let z = z * self.inverse.z;
        let y = y * self.inverse.y - z * l.z;
        DVec3::new(x * self.inverse.x - y * l.x - z * l.y, y, z)
    }
}

/// `m − a · bᵀ`.
#[inline(always)]
fn less(m: &DMat3, a: &DMat3, b: &DMat3) -> DMat3 {
    let (x, y, z) = (b.x_axis, b.y_axis, b.z_axis);
    DMat3::from_cols(
        m.x_axis - a.x_axis * x.x - a.y_axis * y.x - a.z_axis * z.x,
        m.y_axis - a.x_axis * x.y - a.y_axis * y.y - a.z_axis * z.y,
        m.z_axis - a.x_axis * x.z - a.y_axis * y.z - a.z_axis * z.z,
    )
}

/// [`less`] pour un bloc de la diagonale : sa moitié basse seulement.
#[inline(always)]
fn less_low(m: &DMat3, a: &DMat3, b: &DMat3) -> DMat3 {
    let (x, y, z) = (b.x_axis, b.y_axis, b.z_axis);
    let (p, q, r) = (a.x_axis, a.y_axis, a.z_axis);
    DMat3::from_cols(
        m.x_axis - p * x.x - q * y.x - r * z.x,
        DVec3::new(
            0.0,
            m.y_axis.y - p.y * x.y - q.y * y.y - r.y * z.y,
            m.y_axis.z - p.z * x.y - q.z * y.y - r.z * z.y,
        ),
        DVec3::new(0.0, 0.0, m.z_axis.z - p.z * x.z - q.z * y.z - r.z * z.z),
    )
}

impl Skyline {
    /// Commence une matrice de `size` blocs, d'abord réduite à sa diagonale.
    pub fn begin(&mut self, size: usize) {
        self.first.clear();
        self.first.extend(0..size);
    }

    /// La ligne `row` a un bloc dans la colonne `column`.
    #[inline]
    pub fn reach(&mut self, row: usize, column: usize) {
        let first = &mut self.first[row];
        *first = column.min(*first);
    }

    /// Produits de blocs d'une résolution, à peu près.
    #[must_use]
    pub fn cost(&self) -> f64 {
        let wide = self.first.iter().enumerate().map(|(i, f)| (i - f) as f64);
        wide.map(|w| 1.0 + 0.5 * w * w).sum()
    }

    /// Garde la forme atteinte jusqu'ici : [`Self::retreat`] y revient.
    pub fn mark(&mut self) {
        self.marked.clone_from(&self.first);
    }

    /// Revient à la forme gardée.
    pub fn retreat(&mut self) {
        self.first.clone_from(&self.marked);
    }

    /// La forme est complète : fait la place des blocs.
    pub fn shape(&mut self) {
        self.start.clear();
        let mut total = 0;
        for (i, f) in self.first.iter().enumerate() {
            self.start.push(total);
            total += i - f;
        }
        self.low.resize(total, DMat3::ZERO);
        self.diagonal.resize(self.first.len(), DMat3::ZERO);
        self.right.resize(self.first.len(), DVec3::ZERO);
    }

    /// Remet tout à zéro, sans changer de forme.
    pub fn clear(&mut self) {
        self.low.fill(DMat3::ZERO);
        self.diagonal.fill(DMat3::ZERO);
        self.right.fill(DVec3::ZERO);
    }

    /// Garde les blocs posés jusqu'ici : [`Self::restore`] y revient.
    pub fn keep(&mut self) {
        self.kept[0].clone_from(&self.low);
        self.kept[1].clone_from(&self.diagonal);
    }

    /// Revient aux blocs gardés, second membre à zéro.
    pub fn restore(&mut self) {
        self.low.clone_from(&self.kept[0]);
        self.diagonal.clone_from(&self.kept[1]);
        self.right.fill(DVec3::ZERO);
    }

    /// Bloc (`i`, `j < i`). Il doit tenir sous la ligne de ciel.
    #[inline(always)]
    fn low_at(&mut self, i: usize, j: usize) -> &mut DMat3 {
        debug_assert!(
            j >= self.first[i] && j < i,
            "bloc ({i}, {j}) hors de la bande"
        );
        &mut self.low[self.start[i] + j - self.first[i]]
    }

    /// Ajoute un bloc. Au-dessus de la diagonale, il est le jumeau d'un bloc du bas, déjà compté.
    #[inline(always)]
    pub fn add_block(&mut self, i: usize, j: usize, k: &DMat3) {
        if j == i {
            self.diagonal[i] += *k;
        } else if j < i {
            *self.low_at(i, j) += *k;
        }
    }

    /// Ajoute `value` sur la diagonale du bloc (`i`, `j <= i`).
    #[inline(always)]
    pub fn add_even(&mut self, i: usize, j: usize, value: f64) {
        let block = if i == j {
            &mut self.diagonal[i]
        } else {
            self.low_at(i, j)
        };
        block.x_axis.x += value;
        block.y_axis.y += value;
        block.z_axis.z += value;
    }

    /// Résout le système ; la solution remplace [`Self::right`]. `false` si un pivot est nul.
    pub fn solve(&mut self) -> bool {
        self.factor() && self.right.iter().all(|x| x.is_finite())
    }

    /// `L D Lᵀ`, par blocs.
    fn factor(&mut self) -> bool {
        self.pivots.clear();
        self.pivots.reserve(self.first.len());
        for (i, (fi, si)) in self.first.iter().zip(&self.start).enumerate() {
            let (fi, si) = (*fi, *si);
            // Le cas courant, un point relié au seul point d'avant : ni boucle ni ligne à couper.
            if fi + 1 >= i {
                let (mut block, mut value) = (self.diagonal[i], self.right[i]);
                if fi < i {
                    let g = &mut self.low[si];
                    let l = self.pivots[fi].divide(g);
                    block = less_low(&block, g, &l);
                    value -= l * self.right[fi];
                    *g = l;
                }
                let Some(pivot) = Pivot::of(&block) else {
                    return false;
                };
                self.pivots.push(pivot);
                self.right[i] = value;
                continue;
            }
            let (done, row) = self.low.split_at_mut(si);
            let row = &mut row[..i - fi];
            for j in fi + 1..i {
                let (fj, sj) = (self.first[j], self.start[j]);
                let from = fi.max(fj);
                if from < j {
                    let (before, this) = row.split_at_mut(j - fi);
                    let other = &done[sj + from - fj..sj + j - fj];
                    for (a, b) in before[from - fi..].iter().zip(other) {
                        this[0] = less(&this[0], a, b);
                    }
                }
            }
            let mut block = self.diagonal[i];
            let mut value = self.right[i];
            for ((g, pivot), x) in (row.iter_mut())
                .zip(&self.pivots[fi..])
                .zip(&self.right[fi..])
            {
                let l = pivot.divide(g);
                block = less_low(&block, g, &l);
                value -= l * *x;
                *g = l;
            }
            let Some(pivot) = Pivot::of(&block) else {
                return false;
            };
            self.pivots.push(pivot);
            self.right[i] = value;
        }
        for (x, pivot) in self.right.iter_mut().zip(&self.pivots) {
            *x = pivot.solve(*x);
        }
        for (i, (fi, si)) in self.first.iter().zip(&self.start).enumerate().rev() {
            let (before, x) = self.right.split_at_mut(i);
            let x = x[0];
            for (r, l) in before[*fi..].iter_mut().zip(&self.low[*si..]) {
                *r -= DVec3::new(l.x_axis.dot(x), l.y_axis.dot(x), l.z_axis.dot(x));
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
        let n = 13;
        let first = |i: usize| {
            if i > 10 {
                0
            } else {
                i.saturating_sub(1 + i % 3)
            }
        };
        let mut m = Skyline::default();
        m.begin(n);
        (0..n).for_each(|i| m.reach(i, first(i)));
        m.shape();
        m.clear();
        let mut full = vec![vec![DMat3::ZERO; n]; n];
        for i in 0..n {
            for j in first(i)..=i {
                let at = |r: usize, c: usize| {
                    let (p, q) = (3 * i + r, 3 * j + c);
                    let (p, q) = (p.max(q), p.min(q));
                    let a = ((p * 7 + q * 13) % 11) as f64 * 0.1 - 0.4;
                    if p == q { 30.0 + a } else { a }
                };
                let a = DMat3::from_cols_array_2d(&[0, 1, 2].map(|c| [0, 1, 2].map(|r| at(r, c))));
                full[i][j] = a;
                full[j][i] = a.transpose();
                m.add_block(i, j, &a);
            }
        }
        let x: Vec<DVec3> = (0..n)
            .map(|i| DVec3::new((i as f64).sin(), 1.0 - i as f64, (3.0 * i as f64).cos()))
            .collect();
        for i in 0..n {
            m.right[i] = (0..n).map(|j| full[i][j] * x[j]).sum();
        }
        assert!(m.solve());
        for (a, b) in m.right.iter().zip(&x) {
            assert!((*a - *b).abs().max_element() < 1e-12, "{a} pour {b}");
        }
    }
}
