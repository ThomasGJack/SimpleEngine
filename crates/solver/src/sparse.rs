//! Système linéaire par blocs de six inconnues : un bloc par corps, un lien par paire de corps.
//!
//! Factorisation de Cholesky creuse. Les corps sont éliminés des extrémités vers le centre : une
//! chaîne ou un arbre d'articulations ne crée aucun bloc de plus, donc le coût suit le nombre de
//! corps.

pub(crate) type Vec6 = [f64; 6];
pub(crate) type Mat6 = [[f64; 6]; 6];

const ZERO: Mat6 = [[0.0; 6]; 6];

/// Un bloc sous la diagonale : la ligne est le corps éliminé plus tard.
#[derive(Debug, Clone, Copy)]
struct Below {
    row: u32,
    /// Rangé par colonnes : chaque calcul avance alors sur des lignes entières de mémoire.
    value: Mat6,
    /// Faux : le bloc est nul (aucun appui fermé entre ces deux corps), rien à calculer.
    filled: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Sparse {
    /// Ordre d'élimination, et rang de chaque corps dans cet ordre.
    order: Vec<u32>,
    rank: Vec<u32>,
    diagonal: Vec<Mat6>,
    /// Ce que vaut au moins chaque pivot : celui de la masse du corps seul.
    floors: Vec<Vec6>,
    /// Blocs sous la diagonale de chaque colonne, triés par rang.
    columns: Vec<Vec<Below>>,
}

impl Sparse {
    /// Prépare la forme du système pour `n` corps reliés par `links`.
    pub fn shape(&mut self, n: usize, links: &[[u32; 2]]) {
        let mut near: Vec<Vec<u32>> = vec![Vec::new(); n];
        let join = |near: &mut Vec<Vec<u32>>, a: u32, b: u32| {
            for (a, b) in [(a, b), (b, a)] {
                let list = &mut near[a as usize];
                if let Err(at) = list.binary_search(&b) {
                    list.insert(at, b);
                }
            }
        };
        for [a, b] in links {
            if a != b {
                join(&mut near, *a, *b);
            }
        }
        self.order.clear();
        self.rank.clear();
        self.rank.resize(n, u32::MAX);
        self.columns.iter_mut().for_each(Vec::clear);
        self.columns.resize_with(n, Vec::new);
        let mut left: Vec<u32> = (0..n as u32).collect();
        while !left.is_empty() {
            // Le corps qui a le moins de voisins, le premier en cas d'égalité ; une extrémité
            // suffit.
            let (mut best, mut degree) = (0, usize::MAX);
            for (i, b) in left.iter().enumerate() {
                let d = near[*b as usize].len();
                if d < degree {
                    (best, degree) = (i, d);
                    if d <= 1 {
                        break;
                    }
                }
            }
            let body = left.remove(best);
            let around = std::mem::take(&mut near[body as usize]);
            for a in &around {
                near[*a as usize].retain(|b| *b != body);
            }
            for (i, a) in around.iter().enumerate() {
                for b in &around[i + 1..] {
                    join(&mut near, *a, *b);
                }
            }
            self.rank[body as usize] = self.order.len() as u32;
            self.order.push(body);
            self.columns[body as usize].extend(around.iter().map(|row| Below {
                row: *row,
                value: ZERO,
                filled: false,
            }));
        }
        for column in &mut self.columns {
            column.sort_unstable_by_key(|b| self.rank[b.row as usize]);
        }
    }

    /// Remet le système à zéro sans changer sa forme.
    pub fn clear(&mut self) {
        self.diagonal.clear();
        self.diagonal.resize(self.order.len(), ZERO);
        self.floors.clear();
        self.floors.resize(self.order.len(), [f64::MIN_POSITIVE; 6]);
        for b in self.columns.iter_mut().flatten() {
            if std::mem::take(&mut b.filled) {
                b.value = ZERO;
            }
        }
    }

    pub fn diagonal(&mut self, body: u32) -> &mut Mat6 {
        &mut self.diagonal[body as usize]
    }

    /// Masse d'un corps, avant toute équation.
    ///
    /// Une équation ne peut que raidir le système : un pivot ne descend jamais sous celui de la
    /// masse seule. Sans ce plancher, deux appuis confondus laissaient un pivot nul à l'arrondi
    /// près, et tout l'ensemble partait à l'infini.
    pub fn weigh(&mut self, body: u32, mass: Mat6) {
        let mut alone = mass;
        cholesky(&mut alone, &[f64::MIN_POSITIVE; 6]);
        self.floors[body as usize] = std::array::from_fn(|i| alone[i][i].powi(-2));
        self.diagonal[body as usize] = mass;
    }

    /// Ajoute `weight * a * bᵀ` au bloc (corps de `a`, corps de `b`).
    pub fn add_pair(&mut self, (a, ja): (u32, &Vec6), (b, jb): (u32, &Vec6), weight: f64) {
        let ((col, jc), (row, jr)) = if self.rank[a as usize] < self.rank[b as usize] {
            ((a, ja), (b, jb))
        } else {
            ((b, jb), (a, ja))
        };
        if let Some(block) = self.columns[col as usize].iter_mut().find(|c| c.row == row) {
            add_outer(&mut block.value, jc, jr, weight);
            block.filled = true;
        }
    }

    /// Factorise sur place.
    pub fn factor(&mut self) {
        for k in 0..self.order.len() {
            let body = self.order[k] as usize;
            let mut column = std::mem::take(&mut self.columns[body]);
            cholesky(&mut self.diagonal[body], &self.floors[body]);
            let d = self.diagonal[body];
            for b in column.iter_mut().filter(|b| b.filled) {
                // L_ik = H_ik D⁻ᵀ.
                forward_all(&d, &mut b.value);
            }
            for (i, a) in column.iter().enumerate().filter(|(_, a)| a.filled) {
                subtract_product(&mut self.diagonal[a.row as usize], &a.value, &a.value);
                for b in column[i + 1..].iter().filter(|b| b.filled) {
                    // `a` s'élimine avant `b`.
                    if let Some(t) =
                        (self.columns[a.row as usize].iter_mut()).find(|t| t.row == b.row)
                    {
                        subtract_product(&mut t.value, &a.value, &b.value);
                        t.filled = true;
                    }
                }
            }
            self.columns[body] = column;
        }
    }

    /// Résout sur place le système factorisé.
    pub fn solve(&self, x: &mut [Vec6]) {
        for body in &self.order {
            let body = *body as usize;
            let mut v = x[body];
            forward(&self.diagonal[body], &mut v);
            x[body] = v;
            for b in self.columns[body].iter().filter(|b| b.filled) {
                let out = &mut x[b.row as usize];
                for (column, v) in b.value.iter().zip(v) {
                    for (out, l) in out.iter_mut().zip(column) {
                        *out -= l * v;
                    }
                }
            }
        }
        for body in self.order.iter().rev() {
            let body = *body as usize;
            let mut v = x[body];
            for b in self.columns[body].iter().filter(|b| b.filled) {
                let below = &x[b.row as usize];
                for (out, column) in v.iter_mut().zip(&b.value) {
                    *out -= dot(column, below);
                }
            }
            backward(&self.diagonal[body], &mut v);
            x[body] = v;
        }
    }
}

#[inline(always)]
pub(crate) fn dot(a: &Vec6, b: &Vec6) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3] + a[4] * b[4] + a[5] * b[5]
}

/// `m += weight * a * bᵀ`.
#[inline(always)]
pub(crate) fn add_outer(m: &mut Mat6, a: &Vec6, b: &Vec6, weight: f64) {
    for (row, a) in m.iter_mut().zip(a) {
        let s = a * weight;
        for (out, b) in row.iter_mut().zip(b) {
            *out += s * b;
        }
    }
}

/// `m -= aᵀ * b`.
#[inline(always)]
fn subtract_product(m: &mut Mat6, a: &Mat6, b: &Mat6) {
    for (i, out) in m.iter_mut().enumerate() {
        let mut row = *out;
        for (a, b) in a.iter().zip(b) {
            for (x, b) in row.iter_mut().zip(b) {
                *x -= a[i] * b;
            }
        }
        *out = row;
    }
}

/// Cholesky d'un bloc, dans son triangle bas ; la diagonale garde l'inverse de ses termes.
/// Aucun pivot ne descend sous `floor`.
fn cholesky(m: &mut Mat6, floor: &Vec6) {
    for i in 0..6 {
        for j in 0..=i {
            let mut s = m[i][j];
            for k in 0..j {
                s -= m[i][k] * m[j][k];
            }
            m[i][j] = if i == j {
                1.0 / s.max(floor[i]).sqrt()
            } else {
                s * m[j][j]
            };
        }
    }
}

/// `m ← L⁻¹ m`, toutes les colonnes à la fois.
#[inline(always)]
fn forward_all(l: &Mat6, m: &mut Mat6) {
    for (i, lower) in l.iter().enumerate() {
        let (done, rest) = m.split_at_mut(i);
        let row = &mut rest[0];
        for (before, l) in done.iter().zip(lower) {
            for (x, b) in row.iter_mut().zip(before) {
                *x -= l * b;
            }
        }
        for x in row {
            *x *= lower[i];
        }
    }
}

/// `v ← L⁻¹ v`.
fn forward(l: &Mat6, v: &mut Vec6) {
    for i in 0..6 {
        let mut s = v[i];
        for k in 0..i {
            s -= l[i][k] * v[k];
        }
        v[i] = s * l[i][i];
    }
}

/// `v ← L⁻ᵀ v`.
fn backward(l: &Mat6, v: &mut Vec6) {
    for i in (0..6).rev() {
        let mut s = v[i];
        for k in i + 1..6 {
            s -= l[k][i] * v[k];
        }
        v[i] = s * l[i][i];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une boucle de cinq corps avec une branche : la solution remise dans le système redonne le
    /// second membre.
    #[test]
    fn a_loop_with_a_branch_is_solved_exactly() {
        let links = [[0, 1], [1, 2], [2, 3], [3, 0], [2, 4]];
        let mut s = Sparse::default();
        s.shape(5, &links);
        s.clear();
        let mut full = vec![vec![0.0; 30]; 30];
        for b in 0..5u32 {
            for i in 0..6 {
                s.diagonal(b)[i][i] = 1.0 + f64::from(b);
                full[b as usize * 6 + i][b as usize * 6 + i] = 1.0 + f64::from(b);
            }
        }
        for (n, [a, b]) in links.into_iter().enumerate() {
            for r in 0..3 {
                let j = |s: usize| -> Vec6 {
                    std::array::from_fn(|i| ((n * 7 + r * 3 + s * 5 + i * 11) as f64).sin())
                };
                let (ja, jb) = (j(0), j(1));
                add_outer(s.diagonal(a), &ja, &ja, 50.0);
                add_outer(s.diagonal(b), &jb, &jb, 50.0);
                s.add_pair((a, &ja), (b, &jb), 50.0);
                for (p, jp) in [(a, &ja), (b, &jb)] {
                    for (q, jq) in [(a, &ja), (b, &jb)] {
                        for i in 0..6 {
                            for k in 0..6 {
                                full[p as usize * 6 + i][q as usize * 6 + k] +=
                                    50.0 * jp[i] * jq[k];
                            }
                        }
                    }
                }
            }
        }
        let right: Vec<Vec6> = (0..5)
            .map(|b| std::array::from_fn(|i| (b * 6 + i) as f64 - 10.0))
            .collect();
        s.factor();
        let mut x = right.clone();
        s.solve(&mut x);
        for (row, r) in full.iter().zip(right.iter().flatten()) {
            let got: f64 = row.iter().zip(x.iter().flatten()).map(|(a, b)| a * b).sum();
            assert!((got - r).abs() < 1e-9, "{got} au lieu de {r}");
        }
    }
}
