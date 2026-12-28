//! Cases carrées de la foule serrée : qui est près d'un point.

use glam::Vec2;

/// Corps rangés par case, dans l'ordre des lignes. Déterministe.
#[derive(Debug, Default)]
pub(crate) struct Grid {
    cell: f32,
    origin: Vec2,
    width: i32,
    depth: i32,
    /// `items[start[c]..start[c + 1]]` : les corps de la case `c`.
    start: Vec<u32>,
    items: Vec<u32>,
    homes: Vec<u32>,
}

/// Cases au plus : une foule très étalée prend des cases plus grandes.
const MAX_CELLS: f32 = 262_144.0;

impl Grid {
    pub(crate) fn rebuild(&mut self, cell: f32, spots: impl Iterator<Item = Vec2> + Clone) {
        let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        let mut n = 0;
        for p in spots.clone() {
            min = min.min(p);
            max = max.max(p);
            n += 1;
        }
        self.start.clear();
        self.items.clear();
        self.homes.clear();
        if n == 0 {
            (self.width, self.depth) = (0, 0);
            return;
        }
        let size = max - min;
        self.cell = cell.max((size.x.max(1.0) * size.y.max(1.0) / MAX_CELLS).sqrt());
        self.origin = min;
        self.width = (size.x / self.cell) as i32 + 1;
        self.depth = (size.y / self.cell) as i32 + 1;
        self.start.resize((self.width * self.depth) as usize + 1, 0);
        for p in spots {
            let c = (p - min) / self.cell;
            let home = c.y as i32 * self.width + c.x as i32;
            self.homes.push(home as u32);
            self.start[home as usize + 1] += 1;
        }
        for c in 1..self.start.len() {
            self.start[c] += self.start[c - 1];
        }
        self.items.resize(n, 0);
        // Rangement stable : chaque case garde l'ordre des corps.
        for (i, &home) in self.homes.iter().enumerate().rev() {
            // `start[home + 1]` finit la case ; on la remplit depuis la fin.
            let end = &mut self.start[home as usize + 1];
            *end -= 1;
            self.items[*end as usize] = i as u32;
        }
        // Chaque début a glissé d'une case : on le remet en place.
        self.start.remove(0);
        self.start.push(n as u32);
    }

    /// Corps au mètre carré dans les neuf cases autour de `p`.
    pub(crate) fn density(&self, p: Vec2) -> f32 {
        let mut n = 0;
        self.rows(p, self.cell, |_, first, last| n += last - first);
        n as f32 / (9.0 * self.cell * self.cell)
    }

    /// Corps des cases à moins de `reach` de `p` (à trier plus finement par l'appelant).
    pub(crate) fn for_each(&self, p: Vec2, reach: f32, mut f: impl FnMut(u32)) {
        self.rows(p, reach, |items, first, last| {
            items[first..last].iter().for_each(|i| f(*i));
        });
    }

    /// Une ligne de cases à la fois : `f(items, début, fin)`.
    fn rows(&self, p: Vec2, reach: f32, mut f: impl FnMut(&[u32], usize, usize)) {
        if self.width == 0 {
            return;
        }
        let low = ((p - self.origin - reach) / self.cell).floor();
        let high = ((p - self.origin + reach) / self.cell).floor();
        let (x0, x1) = ((low.x as i32).max(0), (high.x as i32).min(self.width - 1));
        let (z0, z1) = ((low.y as i32).max(0), (high.y as i32).min(self.depth - 1));
        if x0 > x1 {
            return;
        }
        for z in z0..=z1 {
            let row = z * self.width;
            let first = self.start[(row + x0) as usize] as usize;
            let last = self.start[(row + x1) as usize + 1] as usize;
            f(&self.items, first, last);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_near_is_found() {
        let mut rng = crate::Rng::new(4);
        let spots: Vec<Vec2> = (0..500)
            .map(|_| Vec2::new(rng.range(-20.0, 30.0), rng.range(5.0, 25.0)))
            .collect();
        let mut grid = Grid::default();
        grid.rebuild(1.0, spots.iter().copied());
        for (i, p) in spots.iter().enumerate() {
            let mut found = Vec::new();
            grid.for_each(*p, 2.0, |j| found.push(j as usize));
            found.retain(|j| spots[*j].distance(*p) <= 2.0);
            found.sort_unstable();
            let all: Vec<usize> = (0..spots.len())
                .filter(|j| spots[*j].distance(*p) <= 2.0)
                .collect();
            assert_eq!(found, all, "{i}");
        }
    }
}
