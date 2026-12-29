//! Pression : le liquide ne se comprime pas, et l'air ne le retient pas.

use super::Liquid;
use super::grid::{AXES, BLOCK, CELLS, Grid};
use super::levels::Levels;

/// Inconnues par lot : assez pour qu'un autre cœur gagne plus qu'il ne coûte à réveiller.
pub(super) const CHUNK: usize = 8192;
const NONE: u32 = u32::MAX;
/// Cellules à partir desquelles le calcul par niveaux rembourse sa préparation.
const DEEP: usize = 1000;
const ROUNDS: usize = 300;
/// Erreur acceptée, rapportée au départ.
const ERROR: f64 = 1e-3;
/// Au-delà de tant de fois l'erreur de départ (au carré), le calcul s'emballe.
const RUNAWAY: f64 = 1e6;
/// Part dont le liquide se comprime alors : une poche fermée dont les parois avancent n'a sinon
/// aucune solution.
const SQUEEZE: f32 = 1e-4;
/// Part d'un tassement rattrapée à chaque pas, et tassement compté au plus.
const CATCH_UP: f32 = 0.2;
const CROWDED: f32 = 0.3;
/// Un creux dans le liquide se referme plus vite : sinon l'eau brassée gonfle.
const HOLLOW: f32 = 2.5;
const VOID: f32 = 0.5;
/// Plus petite distance à la surface, en cellules.
const NEAREST: f32 = 0.1;

#[derive(Clone, Copy)]
pub(super) struct Row {
    pub near: [u32; 6],
    pub link: [f32; 6],
    pub inverse: f32,
    pub diagonal: f32,
}

impl Row {
    /// Cette ligne, `i`, appliquée à `v`.
    pub fn times(&self, v: &[f32], i: usize) -> f32 {
        let mut sum = self.diagonal * v[i];
        // Une voisine absente a un lien nul, vers la cellule elle-même.
        for (n, link) in self.near.iter().zip(&self.link) {
            sum -= link * v[*n as usize];
        }
        sum
    }
}

/// Morceau de vecteur calculé par un fil, et sa part du produit scalaire.
struct Part<'a, const N: usize> {
    from: usize,
    parts: [&'a mut [f32]; N],
    sum: f64,
}

/// Découpe des vecteurs de même longueur, calcule chaque morceau et ajoute leurs sommes dans
/// l'ordre : le résultat ne dépend pas du nombre de fils.
pub(super) fn sweep<const N: usize>(
    vectors: [&mut [f32]; N],
    work: impl Fn(usize, [&mut [f32]; N]) -> f64 + Sync,
) -> f64 {
    if vectors[0].len() <= CHUNK {
        return work(0, vectors);
    }
    let mut chunks = vectors.map(|v| v.chunks_mut(CHUNK));
    let count = chunks[0].len();
    let mut parts: Vec<Part<N>> = (0..count)
        .map(|n| Part {
            from: n * CHUNK,
            parts: std::array::from_fn(|k| chunks[k].next().unwrap_or_default()),
            sum: 0.0,
        })
        .collect();
    se_core::par_for_each_mut(&mut parts, 1, |_, part| {
        let own = std::array::from_fn(|k| std::mem::take(&mut part.parts[k]));
        part.sum = work(part.from, own);
    });
    parts.iter().map(|p| p.sum).sum()
}

pub(super) fn product(a: f32, b: f32) -> f64 {
    f64::from(a * b)
}

/// Prépare un tour en divisant par la diagonale.
pub(super) fn by_diagonal(
    inverse: impl Fn(usize) -> f32 + Sync,
) -> impl FnMut(&[f32], &mut [f32]) -> f64 {
    move |rest, eased| {
        sweep([eased], |from, [eased]| {
            let mut sum = 0.0;
            for (k, out) in eased.iter_mut().enumerate() {
                let r = rest[from + k];
                *out = r * inverse(from + k);
                sum += product(r, *out);
            }
            sum
        })
    }
}

/// Gradient conjugué : cherche `x` tel que `row(state, x, i) = goal[i]`, où `prepare` met `state` à
/// jour pour chaque vecteur essayé. `ease` approche la solution d'un reste et rend leur produit.
/// Rend le nombre de tours, `rounds` s'il s'est emballé.
pub(super) fn solve<S: Sync>(
    x: &mut [f32],
    goal: &[f32],
    state: &mut S,
    prepare: impl Fn(&mut S, &[f32]),
    row: impl Fn(&S, &[f32], usize) -> f32 + Sync,
    mut ease: impl FnMut(&[f32], &mut [f32]) -> f64,
    (rounds, error): (usize, f64),
) -> usize {
    let n = x.len();
    let (mut rest, mut eased) = (vec![0.0; n], vec![0.0; n]);
    let wanted = ease(goal, &mut eased) * error * error;
    prepare(state, x);
    let (first, row, own) = (&*x, &row, &*state);
    sweep([&mut rest], |from, [rest]| {
        for (k, out) in rest.iter_mut().enumerate() {
            *out = goal[from + k] - row(own, first, from + k);
        }
        0.0
    });
    let mut size = ease(&rest, &mut eased);
    let most = RUNAWAY * size.max(wanted / (error * error));
    let mut way = eased.clone();
    let mut pushed = vec![0.0; n];
    for round in 0..rounds {
        if size <= wanted || size <= 1e-30 {
            return round;
        }
        prepare(state, &way);
        let own = &*state;
        let along = sweep([&mut pushed], |from, [pushed]| {
            let mut sum = 0.0;
            for (k, out) in pushed.iter_mut().enumerate() {
                *out = row(own, &way, from + k);
                sum += product(way[from + k], *out);
            }
            sum
        });
        if along <= 0.0 {
            return round;
        }
        let far = (size / along) as f32;
        sweep([&mut *x, &mut rest], |from, [x, rest]| {
            for k in 0..x.len() {
                x[k] += way[from + k] * far;
                rest[k] -= pushed[from + k] * far;
            }
            0.0
        });
        let next = ease(&rest, &mut eased);
        if next.is_nan() || next > most {
            return rounds;
        }
        let keep = (next / size) as f32;
        size = next;
        for (w, e) in way.iter_mut().zip(&eased) {
            *w = e + *w * keep;
        }
    }
    rounds
}

impl Grid {
    /// Part ouverte de la face `i` de l'axe `axis`, hors des parois.
    fn open(&self, axis: usize, i: usize) -> f32 {
        let far = self.wall_at_face(axis, i);
        // Le milieu de la face est dans la paroi : rien ne passe, même si la paroi est mince.
        if far <= 0.0 {
            return 0.0;
        }
        (far / self.cell + 0.5).min(1.0)
    }

    /// `true` si la cellule vide `i` est du côté de la paroi, pas de l'air.
    fn walled(&self, i: usize) -> bool {
        self.full[i] <= 0.0 && self.wall_at_center(i) <= 0.0
    }

    /// Part du chemin d'une cellule pleine à sa voisine vide où passe la surface.
    fn surface_between(&self, full: usize, empty: usize) -> f32 {
        let (a, b) = (self.depth[full], self.depth[empty]);
        (a / (a - b)).clamp(NEAREST, 1.0)
    }

    /// Avant la viscosité d'un liquide épais : pression et tension de surface donnent leur élan, que
    /// la viscosité lissera. Ajoutée après elle, la tension agiterait le bord d'une lave et en
    /// ferait sauter des gouttes. Rend le nombre de tours du calcul.
    pub fn press_first(&mut self, liquid: &Liquid, dt: f32) -> usize {
        let rounds = self.press(liquid, dt, 0.0);
        self.jump.fill(0.0);
        self.balance.clone_from(&self.pressure);
        rounds
    }

    /// Rend les vitesses incompressibles. Rend le nombre de tours du calcul.
    pub fn press_last(&mut self, liquid: &Liquid, dt: f32, second: bool) -> usize {
        if second {
            self.second.resize(self.pressure.len(), 0.0);
            std::mem::swap(&mut self.pressure, &mut self.second);
        }
        let rounds = self.press(liquid, dt, CATCH_UP);
        if second {
            self.second.clone_from(&self.pressure);
            // Le pas suivant part de la première : c'est elle qui porte le poids du liquide.
            std::mem::swap(&mut self.pressure, &mut self.balance);
        }
        rounds
    }

    /// Cherche les pressions `x` qui donnent `goal`, à peu près s'il n'y en a pas ; rend le nombre de
    /// tours.
    fn settle(&self, rows: &[Row], goal: &[f32], x: &mut [f32]) -> usize {
        let rounds = self.balance_out(rows, goal, x);
        if rounds < ROUNDS {
            return rounds;
        }
        let rows: Vec<Row> = (rows.iter())
            .map(|row| Row {
                diagonal: row.diagonal * (1.0 + SQUEEZE),
                inverse: row.inverse / (1.0 + SQUEEZE),
                ..*row
            })
            .collect();
        x.fill(0.0);
        rounds + self.balance_out(&rows, goal, x)
    }

    fn balance_out(&self, rows: &[Row], goal: &[f32], x: &mut [f32]) -> usize {
        let limits = (ROUNDS, ERROR);
        let row = |(): &(), v: &[f32], i: usize| rows[i].times(v, i);
        if rows.len() < DEEP {
            let inverse = by_diagonal(|i| rows[i].inverse);
            return solve(x, goal, &mut (), |(), _| {}, row, inverse, limits);
        }
        let place = (self.liquid.iter())
            .map(|i| self.cell_at(*i as usize))
            .collect();
        let mut levels = Levels::new(rows.to_vec(), place);
        let ease = |rest: &[f32], out: &mut [f32]| levels.cycle(rest, out);
        solve(x, goal, &mut (), |(), _| {}, row, ease, limits)
    }

    /// `catch_up` : part d'un tassement rattrapée.
    fn press(&mut self, liquid: &Liquid, dt: f32, catch_up: f32) -> usize {
        let mut place = vec![NONE; self.depth.len()];
        for (n, i) in (0..).zip(&self.liquid) {
            place[*i as usize] = n;
        }
        let grid = &*self;
        let scale = dt / (liquid.density * grid.cell * grid.cell);
        let rows: Vec<(Row, f32)> = se_core::par_map(&grid.liquid, 2048, |own, i| {
            let i = *i as usize;
            let mut row = Row {
                near: [own as u32; 6],
                link: [0.0; 6],
                inverse: 0.0,
                diagonal: 0.0,
            };
            let mut goal = 0.0;
            let mut inside = true;
            for a in AXES {
                for side in 0..2 {
                    let other = if side == 1 {
                        grid.up(a, i)
                    } else {
                        grid.down(a, i)
                    };
                    let face = if side == 1 { other } else { i };
                    let sign = if side == 1 { 1.0 } else { -1.0 };
                    let n = place[other];
                    // Une voisine presque toute dans la paroi : personne à pousser.
                    let blocked = n == NONE && grid.walled(other);
                    let open = if blocked { 0.0 } else { grid.open(a, face) };
                    let free = grid.velocity[a][face];
                    let wall = grid.wall_velocity[face][a];
                    goal -= sign * (open * free + (1.0 - open) * wall) / grid.cell;
                    if open <= 0.0 {
                        continue;
                    }
                    let mut link = scale * open;
                    if n == NONE {
                        let part = grid.surface_between(i, other);
                        link /= part;
                        let jump = grid.jump[i] * (1.0 - part) + grid.jump[other] * part;
                        goal += link * jump;
                        inside = false;
                    } else {
                        row.near[a * 2 + side] = n;
                        row.link[a * 2 + side] = link;
                    }
                    row.diagonal += link;
                }
            }
            // Des particules trop serrées ou trop espacées reprennent peu à peu leur place.
            let crowd = (grid.full[i] - 1.0).clamp(-VOID, CROWDED);
            if inside || crowd > 0.0 {
                goal += catch_up * if crowd < 0.0 { HOLLOW * crowd } else { crowd } / dt;
            }
            row.inverse = if row.diagonal > 0.0 {
                1.0 / row.diagonal
            } else {
                0.0
            };
            (row, goal)
        });
        let (rows, goal): (Vec<Row>, Vec<f32>) = rows.into_iter().unzip();
        let mut x: Vec<f32> = grid
            .liquid
            .iter()
            .map(|i| grid.pressure[*i as usize])
            .collect();
        let rounds = self.settle(&rows, &goal, &mut x);
        self.pressure.fill(0.0);
        for (i, p) in self.liquid.iter().zip(&x) {
            self.pressure[*i as usize] = if p.is_finite() { *p } else { 0.0 };
        }
        let push = dt / (liquid.density * self.cell);
        // Blocs qui portent du liquide, et ceux juste après : les autres n'ont aucune face à pousser.
        let mut wet = vec![false; self.depth.len() / BLOCK];
        for i in &self.liquid {
            wet[*i as usize / BLOCK] = true;
        }
        let own = wet.clone();
        for (n, _) in own.iter().enumerate().filter(|(_, w)| **w) {
            for a in AXES {
                wet[self.up(a, n * BLOCK + BLOCK - 1) / BLOCK] = true;
            }
        }
        for a in AXES {
            let mut velocity = std::mem::take(&mut self.velocity[a]);
            let grid = &*self;
            let place = &place;
            se_core::par_for_each_mut(&mut velocity, CELLS, |i, v| {
                if !wet[i / BLOCK] {
                    return;
                }
                let under = grid.down(a, i);
                if (place[i] == NONE && place[under] == NONE) || grid.open(a, i) <= 0.0 {
                    return;
                }
                let (front, back) = (place[i] != NONE, place[under] != NONE);
                let change = if front && back {
                    grid.pressure[i] - grid.pressure[under]
                } else {
                    let (full, empty) = if front { (i, under) } else { (under, i) };
                    if grid.walled(empty) {
                        *v = grid.wall_velocity[i][a];
                        return;
                    }
                    let part = grid.surface_between(full, empty);
                    let jump = grid.jump[full] * (1.0 - part) + grid.jump[empty] * part;
                    let change = (jump - grid.pressure[full]) / part;
                    if front { -change } else { change }
                };
                *v -= change * push;
            });
            self.velocity[a] = velocity;
        }
        rounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une rangée de cellules sans air au bout, où il entre plus d'eau qu'il n'en sort : la pression
    /// monte partout, sans jamais pousser plus fort que cette eau.
    #[test]
    fn a_closed_pocket_that_shrinks_keeps_a_sane_pressure() {
        let count = 600_u32;
        let rows: Vec<Row> = (0..count)
            .map(|i| {
                let near = [i.saturating_sub(1), (i + 1).min(count - 1), i, i, i, i];
                let link = near.map(|n| if n == i { 0.0 } else { 1.0 });
                let diagonal: f32 = link.iter().sum();
                Row {
                    near,
                    link,
                    inverse: 1.0 / diagonal,
                    diagonal,
                }
            })
            .collect();
        let goal: Vec<f32> = (0..count)
            .map(|i| if i % 7 == 0 { 0.3 } else { 0.0 })
            .collect();
        let mut x = vec![0.0; rows.len()];
        let rounds = Grid::new(0.01).settle(&rows, &goal, &mut x);
        let push = x.windows(2).map(|w| (w[1] - w[0]).abs());
        let push = push.fold(0.0, f32::max);
        println!("poche fermée : {rounds} tours, poussée {push}");
        assert!(push.is_finite() && push < goal.iter().sum(), "{push}");
    }
}
