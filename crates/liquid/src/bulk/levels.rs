//! Pression calculée par niveaux : fine au bord, de plus en plus grosse vers le cœur.
//!
//! Le poids d'une cuve se fait sentir d'un bout à l'autre du liquide. Cellule après cellule, il faut
//! autant de tours de calcul que la cuve a de cellules ; sur une grille deux fois plus grosse, puis
//! quatre fois, il traverse en quelques tours. Chaque tour du calcul fin est donc préparé par un
//! aller-retour sur ces grilles (McAdams, Sifakis et Teran, « A parallel multigrid Poisson solver
//! for fluids simulation on large grids », 2010). Le résultat est celui de la grille fine : seul le
//! chemin pour y arriver est plus court.

use std::collections::HashMap;

use glam::IVec3;

use super::pressure::{Row, product, sweep};

/// Un niveau assez petit pour être résolu tel quel, et ses tours.
const LAST: usize = 48;
const LAST_ROUNDS: usize = 8;
/// Un lien entre deux grosses cellules va deux fois plus loin que ceux qu'il remplace.
const STRETCH: f32 = 0.5;

pub(super) struct Level {
    rows: Vec<Row>,
    /// Grosse cellule de chacune, au niveau suivant.
    parent: Vec<u32>,
    goal: Vec<f32>,
    x: Vec<f32>,
    rest: Vec<f32>,
    old: Vec<f32>,
}

impl Level {
    fn new(rows: Vec<Row>) -> Self {
        let n = rows.len();
        Self {
            rows,
            parent: Vec::new(),
            goal: vec![0.0; n],
            x: vec![0.0; n],
            rest: vec![0.0; n],
            old: vec![0.0; n],
        }
    }

    /// Le niveau suivant : `parent` nomme la grosse cellule de chacune, `count` les compte.
    fn grouped(&self, parent: &[u32], count: usize) -> Vec<Row> {
        let mut out: Vec<Row> = (0..count as u32)
            .map(|n| Row {
                near: [n; 6],
                link: [0.0; 6],
                inverse: 0.0,
                diagonal: 0.0,
            })
            .collect();
        for (i, row) in self.rows.iter().enumerate() {
            let home = parent[i];
            let big = &mut out[home as usize];
            // Ce qui lie à l'air ne change pas ; ce qui lie à une voisine de la même grosse cellule
            // disparaît.
            let mut diagonal = row.diagonal;
            for (d, (n, link)) in row.near.iter().zip(&row.link).enumerate() {
                diagonal -= link;
                let there = parent[*n as usize];
                if there != home {
                    big.near[d] = there;
                    big.link[d] += STRETCH * link;
                    diagonal += STRETCH * link;
                }
            }
            big.diagonal += diagonal;
        }
        for row in &mut out {
            row.inverse = if row.diagonal > 0.0 {
                1.0 / row.diagonal
            } else {
                0.0
            };
        }
        out
    }

    /// Part de rien et passe une fois sur chaque cellule, dans l'ordre.
    fn down(&mut self) {
        let (rows, goal) = (&self.rows, &self.goal);
        sweep([&mut self.x], |from, [x]| {
            for k in 0..x.len() {
                let row = &rows[from + k];
                let mut sum = goal[from + k];
                for (n, link) in row.near.iter().zip(&row.link) {
                    // Celles d'avant, dans ce lot.
                    let n = (*n as usize).wrapping_sub(from);
                    if n < k {
                        sum += link * x[n];
                    }
                }
                x[k] = sum * row.inverse;
            }
            0.0
        });
        let x = &self.x;
        sweep([&mut self.rest], |from, [rest]| {
            for (k, out) in rest.iter_mut().enumerate() {
                *out = goal[from + k] - rows[from + k].times(x, from + k);
            }
            0.0
        });
    }

    /// Repasse sur chaque cellule dans l'ordre inverse.
    fn up(&mut self) {
        self.old.clone_from(&self.x);
        let (rows, goal, old) = (&self.rows, &self.goal, &self.old);
        sweep([&mut self.x], |from, [x]| {
            for k in (0..x.len()).rev() {
                let row = &rows[from + k];
                let mut sum = goal[from + k];
                for (n, link) in row.near.iter().zip(&row.link) {
                    let n = *n as usize;
                    sum += link * x.get(n.wrapping_sub(from)).unwrap_or(&old[n]);
                }
                x[k] = sum * row.inverse;
            }
            0.0
        });
    }
}

/// Réunit les cellules par huit : la grosse de chacune, et la place des grosses.
fn group(place: &[IVec3]) -> (Vec<u32>, Vec<IVec3>) {
    let (mut low, mut high) = (IVec3::MAX, IVec3::MIN);
    for p in place {
        low = low.min(*p >> 1);
        high = high.max(*p >> 1);
    }
    let size = high - low + 1;
    let mut above = Vec::with_capacity(place.len() / 4);
    let mut name = |known: &mut u32, big: IVec3| {
        if *known == u32::MAX {
            *known = above.len() as u32;
            above.push(big);
        }
        *known
    };
    let room = size.as_i64vec3().element_product();
    let parent = if room <= 64 * place.len() as i64 + 4096 {
        let mut table = vec![u32::MAX; room as usize];
        (place.iter())
            .map(|p| {
                let big = *p >> 1;
                let b: IVec3 = big - low;
                name(
                    &mut table[(b.x + size.x * (b.y + size.y * b.z)) as usize],
                    big,
                )
            })
            .collect()
    } else {
        // Des gouttes éparpillées au loin.
        let mut table = HashMap::with_capacity(place.len() / 4);
        (place.iter())
            .map(|p| name(table.entry(*p >> 1).or_insert(u32::MAX), *p >> 1))
            .collect()
    };
    (parent, above)
}

pub(super) struct Levels(Vec<Level>);

impl Levels {
    /// `rows` : la grille fine, dont chaque cellule est en `place` (cellules du monde).
    pub fn new(rows: Vec<Row>, place: Vec<IVec3>) -> Self {
        let mut levels = vec![Level::new(rows)];
        let mut place = place;
        while let Some(last) = levels.last_mut()
            && last.rows.len() > LAST
        {
            let (parent, above) = group(&place);
            if above.len() == place.len() {
                break;
            }
            let rows = last.grouped(&parent, above.len());
            last.parent = parent;
            place = above;
            levels.push(Level::new(rows));
        }
        Self(levels)
    }

    /// Aller-retour : `out` approche la solution de la grille fine pour `goal`.
    pub fn cycle(&mut self, goal: &[f32], out: &mut [f32]) -> f64 {
        self.0[0].goal.copy_from_slice(goal);
        let last = self.0.len() - 1;
        for n in 0..last {
            let (fine, big) = self.0.split_at_mut(n + 1);
            let (fine, big) = (&mut fine[n], &mut big[0]);
            fine.down();
            big.goal.fill(0.0);
            for (rest, home) in fine.rest.iter().zip(&fine.parent) {
                big.goal[*home as usize] += rest;
            }
        }
        self.0[last].down();
        for _ in 1..LAST_ROUNDS {
            self.0[last].up();
            self.0[last].onward();
        }
        self.0[last].up();
        for n in (0..last).rev() {
            let (fine, big) = self.0.split_at_mut(n + 1);
            let (fine, big) = (&mut fine[n], &big[0]);
            for (x, home) in fine.x.iter_mut().zip(&fine.parent) {
                *x += big.x[*home as usize];
            }
            fine.up();
        }
        let x = &self.0[0].x;
        sweep([out], |from, [out]| {
            let mut sum = 0.0;
            for (k, out) in out.iter_mut().enumerate() {
                *out = x[from + k];
                sum += product(*out, goal[from + k]);
            }
            sum
        })
    }
}

impl Level {
    /// Passe dans l'ordre, à partir de ce qui est déjà trouvé : pour le plus petit niveau.
    fn onward(&mut self) {
        for i in 0..self.rows.len() {
            let row = &self.rows[i];
            let mut sum = self.goal[i];
            for (n, link) in row.near.iter().zip(&row.link) {
                sum += link * self.x[*n as usize];
            }
            self.x[i] = sum * row.inverse;
        }
    }
}
