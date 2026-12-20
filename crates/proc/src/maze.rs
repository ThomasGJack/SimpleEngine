//! Labyrinthes 2D ou 3D (plusieurs étages reliés par des escaliers).
//!
//! Algorithme « growing tree » : la `difficulty` règle la part de couloirs longs et sinueux
//! (proche du parcours en profondeur, difficile) contre les embranchements courts (proche de
//! Prim, facile), puis une partie des culs-de-sac est rouverte en boucles quand la
//! difficulté est basse. Entrée au bord ouest du rez-de-chaussée, sorties aux cellules de bord
//! les plus éloignées de l'entrée. Résolu par parcours en largeur (longueur de la solution).

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::ProcError;
use crate::rng::ProcRng;

/// Passage ouvert vers le nord (−z).
pub const OPEN_N: u8 = 1;
/// Passage ouvert vers l'est (+x).
pub const OPEN_E: u8 = 2;
/// Passage ouvert vers le sud (+z).
pub const OPEN_S: u8 = 4;
/// Passage ouvert vers l'ouest (−x).
pub const OPEN_W: u8 = 8;
/// Escalier vers l'étage du dessus.
pub const OPEN_UP: u8 = 16;
/// Escalier vers l'étage du dessous.
pub const OPEN_DOWN: u8 = 32;

fn d_width() -> usize {
    15
}
fn d_height() -> usize {
    15
}
fn d_levels() -> usize {
    1
}
fn d_difficulty() -> f32 {
    0.6
}
fn d_exits() -> usize {
    1
}

/// Réglages d'un labyrinthe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MazeParams {
    /// Cellules d'ouest en est (2 à 200).
    #[serde(default = "d_width")]
    pub width: usize,
    /// Cellules du nord au sud (2 à 200).
    #[serde(default = "d_height")]
    pub height: usize,
    /// Étages (1 = labyrinthe 2D, jusqu'à 8).
    #[serde(default = "d_levels")]
    pub levels: usize,
    /// 0 = facile (boucles, culs-de-sac courts), 1 = difficile (un seul chemin, long).
    #[serde(default = "d_difficulty")]
    pub difficulty: f32,
    /// Nombre de sorties (1 à 4).
    #[serde(default = "d_exits")]
    pub exits: usize,
}

impl Default for MazeParams {
    fn default() -> Self {
        Self {
            width: d_width(),
            height: d_height(),
            levels: d_levels(),
            difficulty: d_difficulty(),
            exits: d_exits(),
        }
    }
}

/// Une cellule `(x, y, étage)` ; `y` croît vers le sud.
pub type Cell = (usize, usize, usize);

/// Labyrinthe généré.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Maze {
    /// Colonnes.
    pub width: usize,
    /// Lignes.
    pub height: usize,
    /// Étages.
    pub levels: usize,
    /// Passages ouverts de chaque cellule (bits `OPEN_*`), indice [`Maze::index`].
    pub open: Vec<u8>,
    /// Entrée (bord ouest, étage 0).
    pub entrance: Cell,
    /// Sorties (bords, dernier étage en 3D).
    pub exits: Vec<Cell>,
    /// Chemin le plus court de l'entrée à la première sortie.
    pub solution: Vec<Cell>,
    /// Nombre de culs-de-sac.
    pub dead_ends: usize,
}

impl MazeParams {
    /// Vérifie les bornes.
    ///
    /// # Errors
    /// Champ hors limites, avec la plage permise.
    pub fn validate(&self) -> Result<(), ProcError> {
        if !(2..=200).contains(&self.width) || !(2..=200).contains(&self.height) {
            return Err(ProcError::Invalid(format!(
                "labyrinthe : width {} × height {} hors limites (2 à 200 cellules)",
                self.width, self.height
            )));
        }
        if !(1..=8).contains(&self.levels) {
            return Err(ProcError::Invalid(format!(
                "labyrinthe : levels = {} hors limites (1 à 8)",
                self.levels
            )));
        }
        if !(1..=4).contains(&self.exits) {
            return Err(ProcError::Invalid(format!(
                "labyrinthe : exits = {} hors limites (1 à 4)",
                self.exits
            )));
        }
        if !(0.0..=1.0).contains(&self.difficulty) {
            return Err(ProcError::Invalid(format!(
                "labyrinthe : difficulty = {} hors limites (0 à 1)",
                self.difficulty
            )));
        }
        Ok(())
    }
}

impl Maze {
    /// Indice d'une cellule dans [`Maze::open`].
    #[must_use]
    pub fn index(&self, (x, y, l): Cell) -> usize {
        (l * self.height + y) * self.width + x
    }

    /// Bits ouverts d'une cellule.
    #[must_use]
    pub fn cell(&self, c: Cell) -> u8 {
        self.open[self.index(c)]
    }

    /// Voisins accessibles d'une cellule.
    #[must_use]
    pub fn neighbors(&self, c: Cell) -> Vec<Cell> {
        let (x, y, l) = c;
        let o = self.cell(c);
        let mut out = Vec::with_capacity(6);
        if o & OPEN_N != 0 && y > 0 {
            out.push((x, y - 1, l));
        }
        if o & OPEN_S != 0 && y + 1 < self.height {
            out.push((x, y + 1, l));
        }
        if o & OPEN_E != 0 && x + 1 < self.width {
            out.push((x + 1, y, l));
        }
        if o & OPEN_W != 0 && x > 0 {
            out.push((x - 1, y, l));
        }
        if o & OPEN_UP != 0 && l + 1 < self.levels {
            out.push((x, y, l + 1));
        }
        if o & OPEN_DOWN != 0 && l > 0 {
            out.push((x, y, l - 1));
        }
        out
    }

    /// Distances (en cellules) depuis `from` ; `usize::MAX` = inaccessible.
    #[must_use]
    pub fn distances(&self, from: Cell) -> Vec<usize> {
        let mut dist = vec![usize::MAX; self.open.len()];
        let mut queue = VecDeque::new();
        dist[self.index(from)] = 0;
        queue.push_back(from);
        while let Some(c) = queue.pop_front() {
            let d = dist[self.index(c)];
            for n in self.neighbors(c) {
                let i = self.index(n);
                if dist[i] == usize::MAX {
                    dist[i] = d + 1;
                    queue.push_back(n);
                }
            }
        }
        dist
    }

    /// Chemin le plus court entre deux cellules (vide si impossible).
    #[must_use]
    pub fn solve(&self, from: Cell, to: Cell) -> Vec<Cell> {
        let dist = self.distances(to);
        if dist[self.index(from)] == usize::MAX {
            return Vec::new();
        }
        let mut path = vec![from];
        let mut c = from;
        while c != to {
            let d = dist[self.index(c)];
            let Some(next) = self
                .neighbors(c)
                .into_iter()
                .find(|n| dist[self.index(*n)] + 1 == d)
            else {
                return Vec::new();
            };
            path.push(next);
            c = next;
        }
        path
    }

    /// `true` si toutes les cellules sont accessibles depuis l'entrée.
    #[must_use]
    pub fn fully_connected(&self) -> bool {
        self.distances(self.entrance)
            .iter()
            .all(|d| *d != usize::MAX)
    }

    /// Grille de tuiles vue de dessus d'un étage : `(2w+1) × (2h+1)`, `true` = mur.
    /// Entrée et sorties de cet étage sont percées dans le mur extérieur.
    #[must_use]
    pub fn wall_grid(&self, level: usize) -> crate::Grid<bool> {
        let (gw, gh) = (2 * self.width + 1, 2 * self.height + 1);
        let mut g = crate::Grid::new(gw, gh, true);
        for y in 0..self.height {
            for x in 0..self.width {
                let o = self.cell((x, y, level));
                let (cx, cy) = (2 * x as i64 + 1, 2 * y as i64 + 1);
                g.set(cx, cy, false);
                if o & OPEN_E != 0 {
                    g.set(cx + 1, cy, false);
                }
                if o & OPEN_S != 0 {
                    g.set(cx, cy + 1, false);
                }
            }
        }
        for c in std::iter::once(&self.entrance).chain(&self.exits) {
            if c.2 == level {
                let (gx, gy) = self.border_opening(*c);
                g.set(gx, gy, false);
            }
        }
        g
    }

    /// Case du mur extérieur à ouvrir pour une entrée / sortie (coordonnées de tuiles).
    #[must_use]
    pub fn border_opening(&self, (x, y, _): Cell) -> (i64, i64) {
        let (cx, cy) = (2 * x as i64 + 1, 2 * y as i64 + 1);
        if x == 0 {
            (0, cy)
        } else if x + 1 == self.width {
            (cx + 1, cy)
        } else if y == 0 {
            (cx, 0)
        } else {
            (cx, cy + 1)
        }
    }
}

fn opposite(bit: u8) -> u8 {
    match bit {
        OPEN_N => OPEN_S,
        OPEN_S => OPEN_N,
        OPEN_E => OPEN_W,
        OPEN_W => OPEN_E,
        OPEN_UP => OPEN_DOWN,
        _ => OPEN_UP,
    }
}

/// Voisins (dans la grille, ouverts ou non) avec le bit de la direction.
fn grid_neighbors(m: &Maze, (x, y, l): Cell) -> Vec<(Cell, u8)> {
    let mut out = Vec::with_capacity(6);
    if y > 0 {
        out.push(((x, y - 1, l), OPEN_N));
    }
    if x + 1 < m.width {
        out.push(((x + 1, y, l), OPEN_E));
    }
    if y + 1 < m.height {
        out.push(((x, y + 1, l), OPEN_S));
    }
    if x > 0 {
        out.push(((x - 1, y, l), OPEN_W));
    }
    if l + 1 < m.levels {
        out.push(((x, y, l + 1), OPEN_UP));
    }
    if l > 0 {
        out.push(((x, y, l - 1), OPEN_DOWN));
    }
    out
}

fn connect(m: &mut Maze, a: Cell, b: Cell, bit: u8) {
    let (ia, ib) = (m.index(a), m.index(b));
    m.open[ia] |= bit;
    m.open[ib] |= opposite(bit);
}

fn is_border(m: &Maze, (x, y, _): Cell) -> bool {
    x == 0 || y == 0 || x + 1 == m.width || y + 1 == m.height
}

fn count_dead_ends(m: &Maze) -> usize {
    m.open
        .iter()
        .filter(|o| (**o & 0x3f).count_ones() == 1)
        .count()
}

/// Génère un labyrinthe (déterministe pour une graine donnée).
///
/// # Errors
/// Réglages hors limites.
pub fn generate_maze(params: &MazeParams, seed: u64) -> Result<Maze, ProcError> {
    params.validate()?;
    let mut rng = ProcRng::new(seed);
    let (w, h, levels) = (params.width, params.height, params.levels);
    let mut m = Maze {
        width: w,
        height: h,
        levels,
        open: vec![0; w * h * levels],
        entrance: (0, rng.below(h), 0),
        exits: Vec::new(),
        solution: Vec::new(),
        dead_ends: 0,
    };
    // Growing tree : `newest` = part du choix « dernière cellule » (couloirs longs).
    let newest = 0.35 + 0.65 * params.difficulty;
    let mut visited = vec![false; m.open.len()];
    let start = m.entrance;
    visited[m.index(start)] = true;
    let mut active = vec![start];
    // Les escaliers sont rares : un voisin vertical n'est pris que s'il est le seul choix ou
    // avec une faible probabilité (sinon le labyrinthe deviendrait une tour d'escaliers).
    let stair_p = 0.04;
    while !active.is_empty() {
        let k = if rng.chance(newest) {
            active.len() - 1
        } else {
            rng.below(active.len())
        };
        let c = active[k];
        let mut candidates: Vec<(Cell, u8)> = grid_neighbors(&m, c)
            .into_iter()
            .filter(|(n, _)| !visited[m.index(*n)])
            .collect();
        if candidates.is_empty() {
            active.swap_remove(k);
            continue;
        }
        let flat: Vec<(Cell, u8)> = candidates
            .iter()
            .copied()
            .filter(|(_, b)| *b & (OPEN_UP | OPEN_DOWN) == 0)
            .collect();
        if !flat.is_empty() && !rng.chance(stair_p) {
            candidates = flat;
        }
        let (n, bit) = candidates[rng.below(candidates.len())];
        connect(&mut m, c, n, bit);
        visited[m.index(n)] = true;
        active.push(n);
    }
    // Boucles : rouvre une partie des culs-de-sac quand la difficulté est basse.
    let braid = (1.0 - params.difficulty) * 0.6;
    for l in 0..levels {
        for y in 0..h {
            for x in 0..w {
                let c = (x, y, l);
                if (m.cell(c) & 0x3f).count_ones() == 1 && rng.chance(braid) {
                    let closed: Vec<(Cell, u8)> = grid_neighbors(&m, c)
                        .into_iter()
                        .filter(|(_, b)| *b & (OPEN_UP | OPEN_DOWN) == 0 && m.cell(c) & b == 0)
                        .collect();
                    if !closed.is_empty() {
                        let (n, bit) = closed[rng.below(closed.len())];
                        connect(&mut m, c, n, bit);
                    }
                }
            }
        }
    }
    // Sorties : cellules de bord du dernier étage les plus loin de l'entrée, sur des côtés
    // différents si possible.
    let dist = m.distances(m.entrance);
    let top = levels - 1;
    let mut border: Vec<(usize, Cell)> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y, top)))
        .filter(|c| is_border(&m, *c) && *c != m.entrance)
        .map(|c| (dist[m.index(c)], c))
        .collect();
    border.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let side = |(x, y, _): Cell| -> u8 {
        if x == 0 {
            3
        } else if x + 1 == w {
            1
        } else if y == 0 {
            0
        } else {
            2
        }
    };
    let mut used_sides = vec![side(m.entrance)];
    for (_, c) in &border {
        if m.exits.len() >= params.exits {
            break;
        }
        if !used_sides.contains(&side(*c)) || used_sides.len() >= 4 {
            used_sides.push(side(*c));
            m.exits.push(*c);
        }
    }
    for (_, c) in &border {
        if m.exits.len() >= params.exits {
            break;
        }
        if !m.exits.contains(c) {
            m.exits.push(*c);
        }
    }
    if let Some(first) = m.exits.first() {
        m.solution = m.solve(m.entrance, *first);
    }
    m.dead_ends = count_dead_ends(&m);
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maze_is_perfectly_connected_and_solvable() {
        for (levels, difficulty) in [(1, 1.0), (1, 0.0), (3, 0.6)] {
            let p = MazeParams {
                width: 12,
                height: 9,
                levels,
                difficulty,
                exits: 2,
            };
            let m = generate_maze(&p, 5).unwrap();
            assert!(m.fully_connected());
            assert_eq!(m.exits.len(), 2);
            assert!(m.solution.len() > 5);
            assert_eq!(m.solution.first(), Some(&m.entrance));
            if levels > 1 {
                assert_eq!(m.exits[0].2, levels - 1, "sortie au dernier étage");
            }
            assert_eq!(m, generate_maze(&p, 5).unwrap(), "déterministe");
        }
    }

    #[test]
    fn harder_mazes_have_longer_solutions_and_fewer_loops() {
        let mut easy = 0;
        let mut hard = 0;
        for seed in 0..10 {
            let mk = |d| MazeParams {
                width: 20,
                height: 20,
                difficulty: d,
                ..MazeParams::default()
            };
            easy += generate_maze(&mk(0.0), seed).unwrap().solution.len();
            hard += generate_maze(&mk(1.0), seed).unwrap().solution.len();
        }
        assert!(hard > easy, "difficile {hard} > facile {easy}");
    }

    #[test]
    fn readable_errors() {
        let e = generate_maze(
            &MazeParams {
                width: 500,
                ..MazeParams::default()
            },
            1,
        )
        .unwrap_err();
        assert!(e.to_string().contains("2 à 200"), "{e}");
    }
}
