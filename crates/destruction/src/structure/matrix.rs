//! Résolution de `K·u = f` pour une structure : matrice creuse symétrique par blocs de 6
//! (3 déplacements, 3 rotations par cellule), factorisée par la méthode de Cholesky après
//! renumérotation par degré minimal.
//!
//! Seules les quatre opérations et la racine carrée servent : le résultat est le même sur
//! toutes les machines.

use std::collections::{BTreeMap, BTreeSet};

/// Bloc 6 × 6, par lignes.
pub type Block = [[f64; 6]; 6];
/// Force et moment, ou déplacement et rotation, d'une cellule.
pub type Six = [f64; 6];

/// Bloc nul.
pub const ZERO: Block = [[0.0; 6]; 6];

/// Matrice symétrique en construction : blocs `(i, j)` avec `i ≥ j`.
#[derive(Debug, Clone, Default)]
pub struct Stiffness {
    rows: Vec<BTreeMap<usize, Block>>,
}

impl Stiffness {
    /// Matrice nulle de `n` cellules.
    #[must_use]
    pub fn new(n: usize) -> Self {
        Self {
            rows: vec![BTreeMap::new(); n],
        }
    }

    /// Ajoute `block` à la place `(i, j)` ; la partie symétrique est sous-entendue. Pour
    /// `i ≠ j`, n'appeler qu'une fois par paire.
    pub fn add(&mut self, i: usize, j: usize, block: &Block) {
        let (row, col, flip) = if i >= j { (i, j, false) } else { (j, i, true) };
        let slot = self.rows[row].entry(col).or_insert(ZERO);
        for a in 0..6 {
            for b in 0..6 {
                slot[a][b] += if flip { block[b][a] } else { block[a][b] };
            }
        }
    }

    /// Factorise. `None` si une cellule ne tient à rien (matrice singulière).
    #[must_use]
    pub fn factor(self) -> Option<Factor> {
        let n = self.rows.len();
        // Voisins encore présents, blocs rangés du côté du plus grand numéro.
        let mut near: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
        for (i, row) in self.rows.iter().enumerate() {
            for &j in row.keys().filter(|j| **j != i) {
                near[i].insert(j);
                near[j].insert(i);
            }
        }
        let mut rows = self.rows;
        let mut queue: BTreeSet<(usize, usize)> =
            near.iter().enumerate().map(|(i, s)| (s.len(), i)).collect();
        let mut columns = Vec::with_capacity(n);
        while let Some((_, k)) = queue.pop_first() {
            let pivot = cholesky(rows[k].get(&k)?)?;
            let around: Vec<usize> = std::mem::take(&mut near[k]).into_iter().collect();
            // L_ik = A_ik · L_kk⁻ᵀ
            let mut below: Vec<(usize, Block)> = Vec::with_capacity(around.len());
            for &i in &around {
                let a = if i > k {
                    rows[i].remove(&k)?
                } else {
                    transpose(&rows[k].remove(&i)?)
                };
                below.push((i, right_solve(&a, &pivot)));
            }
            for (x, (i, li)) in below.iter().enumerate() {
                for (j, lj) in &below[..=x] {
                    let slot = rows[*i].entry(*j).or_insert(ZERO);
                    subtract_product(slot, li, lj);
                }
            }
            for &i in &around {
                queue.remove(&(near[i].len(), i));
                near[i].remove(&k);
                near[i].extend(around.iter().copied().filter(|j| *j != i));
                queue.insert((near[i].len(), i));
            }
            columns.push(Column { k, pivot, below });
        }
        Some(Factor { columns })
    }
}

#[derive(Debug, Clone)]
struct Column {
    k: usize,
    pivot: Block,
    below: Vec<(usize, Block)>,
}

/// Matrice factorisée : chaque nouveau chargement se résout presque sans calcul.
#[derive(Debug, Clone)]
pub struct Factor {
    columns: Vec<Column>,
}

impl Factor {
    /// Remplace les forces par les déplacements.
    pub fn solve(&self, x: &mut [Six]) {
        for c in &self.columns {
            let mut y = x[c.k];
            for r in 0..6 {
                for s in 0..r {
                    y[r] -= c.pivot[r][s] * y[s];
                }
                y[r] /= c.pivot[r][r];
            }
            x[c.k] = y;
            for (i, l) in &c.below {
                for r in 0..6 {
                    for s in 0..6 {
                        x[*i][r] -= l[r][s] * y[s];
                    }
                }
            }
        }
        for c in self.columns.iter().rev() {
            let mut y = x[c.k];
            for (i, l) in &c.below {
                for r in 0..6 {
                    for s in 0..6 {
                        y[s] -= l[r][s] * x[*i][r];
                    }
                }
            }
            for r in (0..6).rev() {
                for s in r + 1..6 {
                    y[r] -= c.pivot[s][r] * y[s];
                }
                y[r] /= c.pivot[r][r];
            }
            x[c.k] = y;
        }
    }

    /// Blocs gardés (taille du travail).
    #[must_use]
    pub fn blocks(&self) -> usize {
        self.columns.iter().map(|c| c.below.len() + 1).sum()
    }
}

/// Transposée.
#[must_use]
pub fn transpose(a: &Block) -> Block {
    let mut out = ZERO;
    for (r, row) in a.iter().enumerate() {
        for (s, v) in row.iter().enumerate() {
            out[s][r] = *v;
        }
    }
    out
}

fn cholesky(a: &Block) -> Option<Block> {
    let mut l = ZERO;
    for r in 0..6 {
        for s in 0..=r {
            let mut v = a[r][s];
            for t in 0..s {
                v -= l[r][t] * l[s][t];
            }
            if r == s {
                // Un reste négligeable devant la raideur de départ : rien ne retient ce sens.
                if v.is_nan() || v <= 1e-13 * a[r][r].abs() {
                    return None;
                }
                l[r][r] = v.sqrt();
            } else {
                l[r][s] = v / l[s][s];
            }
        }
    }
    Some(l)
}

/// `a · l⁻ᵀ`.
fn right_solve(a: &Block, l: &Block) -> Block {
    let mut out = *a;
    for row in &mut out {
        for s in 0..6 {
            for t in 0..s {
                row[s] -= row[t] * l[s][t];
            }
            row[s] /= l[s][s];
        }
    }
    out
}

/// `slot -= a · bᵀ`.
fn subtract_product(slot: &mut Block, a: &Block, b: &Block) {
    for (row, ar) in slot.iter_mut().zip(a) {
        for (v, br) in row.iter_mut().zip(b) {
            let mut sum = 0.0;
            for t in 0..6 {
                sum += ar[t] * br[t];
            }
            *v -= sum;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_grid_of_blocks_is_solved_exactly() {
        let n = 25;
        let id = |x: usize, y: usize| 5 * y + x;
        let mut k = Stiffness::new(n);
        let mut dense = vec![vec![0.0; 6 * n]; 6 * n];
        let mut put = |i: usize, j: usize, b: Block| {
            k.add(i, j, &b);
            for r in 0..6 {
                for s in 0..6 {
                    dense[6 * i + r][6 * j + s] += b[r][s];
                    if i != j {
                        dense[6 * j + s][6 * i + r] += b[r][s];
                    }
                }
            }
        };
        for y in 0..5 {
            for x in 0..5 {
                let mut d = ZERO;
                for (r, row) in d.iter_mut().enumerate() {
                    row[r] = 40.0 + r as f64;
                }
                put(id(x, y), id(x, y), d);
                let mut c = ZERO;
                for (r, row) in c.iter_mut().enumerate() {
                    for (s, v) in row.iter_mut().enumerate() {
                        *v = ((r * 7 + s * 3 + x + y) % 5) as f64 * 0.4 - 0.7;
                    }
                }
                if x > 0 {
                    put(id(x, y), id(x - 1, y), c);
                }
                if y > 0 {
                    put(id(x, y - 1), id(x, y), c);
                }
            }
        }
        let force: Vec<Six> = (0..n)
            .map(|i| [i as f64, 1.0, -2.0, 0.5, 0.0, 3.0])
            .collect();
        let mut x = force.clone();
        k.factor().unwrap().solve(&mut x);
        for i in 0..6 * n {
            let sum: f64 = (0..6 * n).map(|j| dense[i][j] * x[j / 6][j % 6]).sum();
            assert!((sum - force[i / 6][i % 6]).abs() < 1e-9, "ligne {i}");
        }
        // Une cellule sans appui se voit.
        assert!(Stiffness::new(2).factor().is_none());
    }
}
