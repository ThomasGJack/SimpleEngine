//! Où va l'eau : chaque point envoie la sienne au voisin le plus bas, jusqu'à la mer.
//!
//! Les creux sont remplis d'abord (Barnes, Lehman et Mulla, 2014, « Priority-Flood ») : l'eau en
//! sort par leur point le plus bas, et aucun ruisseau ne remonte.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::Vec2;

use crate::Heightmap;

/// Le réseau de drainage d'une carte.
#[derive(Debug, Clone, PartialEq)]
pub struct Drainage {
    /// Point où chaque point se vide ; lui-même pour une sortie.
    pub into: Vec<u32>,
    /// Points rangés de l'aval vers l'amont.
    pub order: Vec<u32>,
    /// Surface drainée (m²), le point compris.
    pub area: Vec<f32>,
    /// Plus long trajet de l'eau en amont (m).
    pub longest: Vec<f32>,
    /// Hauteur une fois les creux remplis (m).
    pub filled: Vec<f32>,
}

/// Voisins d'un point et distance, en pas de la grille.
const AROUND: [(isize, isize, f32); 8] = [
    (1, 0, 1.0),
    (0, 1, 1.0),
    (-1, 0, 1.0),
    (0, -1, 1.0),
    (1, 1, std::f32::consts::SQRT_2),
    (-1, 1, std::f32::consts::SQRT_2),
    (-1, -1, std::f32::consts::SQRT_2),
    (1, -1, std::f32::consts::SQRT_2),
];

/// Voisins de `at` dans une grille, avec leur distance en pas.
pub(super) fn around(
    at: usize,
    cols: usize,
    rows: usize,
) -> impl Iterator<Item = (usize, f32)> {
    let (i, j) = ((at % cols) as isize, (at / cols) as isize);
    AROUND.into_iter().filter_map(move |(di, dj, far)| {
        let (x, y) = (i + di, j + dj);
        (x >= 0 && y >= 0 && x < cols as isize && y < rows as isize)
            .then(|| (y as usize * cols + x as usize, far))
    })
}

/// Clé de tri d'une hauteur : même ordre que les nombres, sans surprise avec les négatifs.
fn rank(h: f32) -> i32 {
    let bits = h.to_bits() as i32;
    bits ^ (((bits >> 31) as u32) >> 1) as i32
}

impl Drainage {
    /// Suit l'eau sur `map`. `leaves` dit où elle quitte la carte : la mer, un bord. Sans aucune
    /// sortie, c'est le point le plus bas.
    #[must_use]
    pub fn new(map: &Heightmap, leaves: impl Fn(usize) -> bool) -> Self {
        let (cols, rows) = (map.cols(), map.rows());
        let heights = map.data();
        let count = heights.len();
        let mut filled = heights.to_vec();
        let mut into: Vec<u32> = (0..count as u32).collect();
        let mut order = Vec::with_capacity(count);
        let mut seen = vec![false; count];
        let mut heap = BinaryHeap::new();
        for (at, seen) in seen.iter_mut().enumerate() {
            if leaves(at) {
                *seen = true;
                heap.push(Reverse((rank(heights[at]), at as u32)));
            }
        }
        if heap.is_empty()
            && let Some(low) = (0..count).min_by(|a, b| heights[*a].total_cmp(&heights[*b]))
        {
            seen[low] = true;
            heap.push(Reverse((rank(heights[low]), low as u32)));
        }
        while let Some(Reverse((_, at))) = heap.pop() {
            order.push(at);
            let at = at as usize;
            for (next, _) in around(at, cols, rows) {
                if !seen[next] {
                    seen[next] = true;
                    into[next] = at as u32;
                    // Un creux rempli garde une pente infime vers sa sortie.
                    filled[next] = heights[next].max(filled[at].next_up());
                    heap.push(Reverse((rank(filled[next]), next as u32)));
                }
            }
        }
        // Hors d'un creux, la plus forte pente vaut mieux que l'ordre de remplissage.
        for at in 0..count {
            if into[at] as usize == at {
                continue;
            }
            let mut best = 0.0;
            for (next, far) in around(at, cols, rows) {
                let slope = (filled[at] - filled[next]) / far;
                if slope > best {
                    best = slope;
                    into[at] = next as u32;
                }
            }
        }
        let cell = map.spacing();
        let mut area = vec![cell * cell; count];
        let mut longest = vec![0.0f32; count];
        for at in order.iter().rev() {
            let at = *at as usize;
            let to = into[at] as usize;
            if to != at {
                let far = stride(at, to, cols) * cell;
                area[to] += area[at];
                longest[to] = longest[to].max(longest[at] + far);
            }
        }
        Self {
            into,
            order,
            area,
            longest,
            filled,
        }
    }

    /// Remonte la plus grosse branche depuis `outlet` tant que le bassin dépasse `least` m².
    /// Points de l'amont vers l'aval.
    #[must_use]
    pub fn trunk(&self, map: &Heightmap, outlet: usize, least: f32) -> Vec<usize> {
        let mut path = vec![outlet];
        let mut at = outlet;
        loop {
            let up = around(at, map.cols(), map.rows())
                .filter(|(n, _)| self.into[*n] as usize == at && *n != at)
                .max_by(|a, b| {
                    (self.area[a.0].total_cmp(&self.area[b.0])).then(b.0.cmp(&a.0))
                });
            match up {
                Some((next, _)) if self.area[next] >= least => {
                    path.push(next);
                    at = next;
                }
                _ => break,
            }
        }
        path.reverse();
        path
    }

    /// Exposant de la loi de Hack : longueur du plus long cours d'eau en fonction de la surface,
    /// `L ∝ A^h`, sur les bassins de `least` m² à un quart du plus grand. `None` si la carte est
    /// trop petite pour en compter trente.
    #[must_use]
    pub fn hack_exponent(&self, least: f32) -> Option<f32> {
        let most = self.area.iter().fold(0.0f32, |m, a| m.max(*a)) * 0.25;
        // Chaque bassin compte une fois : à l'endroit où il rejoint plus grand que lui.
        let basins: Vec<(f64, f64)> = (0..self.area.len())
            .filter(|at| {
                let to = self.into[*at] as usize;
                (least..=most).contains(&self.area[*at])
                    && (to == *at || self.area[to] > self.area[*at] * 1.5)
            })
            .map(|at| {
                (
                    libm::log(f64::from(self.area[at])),
                    libm::log(f64::from(self.longest[at].max(1.0))),
                )
            })
            .collect();
        if basins.len() < 30 {
            return None;
        }
        let n = basins.len() as f64;
        let (mx, my) = basins
            .iter()
            .fold((0.0, 0.0), |(x, y), b| (x + b.0 / n, y + b.1 / n));
        let (mut up, mut down) = (0.0, 0.0);
        for (x, y) in basins {
            up += (x - mx) * (y - my);
            down += (x - mx) * (x - mx);
        }
        Some((up / down) as f32)
    }
}

/// Distance entre deux points voisins, en pas de la grille.
pub(super) fn stride(a: usize, b: usize, cols: usize) -> f32 {
    if a % cols != b % cols && a / cols != b / cols {
        std::f32::consts::SQRT_2
    } else {
        1.0
    }
}

/// Moyenne glissante d'une ligne, bouts fixes.
#[must_use]
pub fn soften(line: &[Vec2], reach: usize) -> Vec<Vec2> {
    let last = line.len().saturating_sub(1);
    (0..line.len())
        .map(|k| {
            let r = reach.min(k).min(last - k);
            let span = &line[k - r..=k + r];
            span.iter().copied().sum::<Vec2>() / span.len() as f32
        })
        .collect()
}
