//! Grille 2D générique (labyrinthes, donjons, grottes, niveaux 2D).

use serde::{Deserialize, Serialize};

/// Grille `width × height`, rangée ligne par ligne (`y` vers le bas de la liste).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grid<T> {
    /// Colonnes.
    pub width: usize,
    /// Lignes.
    pub height: usize,
    /// Cellules (`y * width + x`).
    pub cells: Vec<T>,
}

impl<T: Clone> Grid<T> {
    /// Grille remplie de `value`.
    #[must_use]
    pub fn new(width: usize, height: usize, value: T) -> Self {
        Self {
            width,
            height,
            cells: vec![value; width * height],
        }
    }

    /// `true` si `(x, y)` est dans la grille.
    #[must_use]
    pub fn contains(&self, x: i64, y: i64) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height
    }

    /// Cellule `(x, y)`, `None` hors de la grille.
    #[must_use]
    pub fn get(&self, x: i64, y: i64) -> Option<&T> {
        self.contains(x, y)
            .then(|| &self.cells[y as usize * self.width + x as usize])
    }

    /// Écrit la cellule `(x, y)` (ignoré hors de la grille).
    pub fn set(&mut self, x: i64, y: i64, value: T) {
        if self.contains(x, y) {
            let w = self.width;
            self.cells[y as usize * w + x as usize] = value;
        }
    }
}

/// Les 4 voisins orthogonaux `(dx, dy)`.
pub const DIRS4: [(i64, i64); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
