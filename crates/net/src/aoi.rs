//! Zone d'intérêt (AOI) par grille : un client ne reçoit que les entités des cellules
//! voisines de la sienne (cellules d'environ 50 m, CLAUDE.md §9).
//!
//! - Entrée dans la vue : cellule à au plus [`ENTER_RADIUS`] cellule de celle du joueur
//!   (carré 3 × 3, soit 150 m de côté).
//! - Sortie : au-delà de [`LEAVE_RADIUS`] cellules (carré 5 × 5) ; l'écart évite qu'une
//!   entité sur une frontière apparaisse et disparaisse sans cesse.

use std::collections::HashMap;

use glam::Vec2;

/// Taille de cellule par défaut (m).
pub const DEFAULT_CELL_SIZE: f32 = 50.0;
/// Rayon d'entrée, en cellules (distance de Tchebychev).
pub const ENTER_RADIUS: i32 = 1;
/// Rayon de sortie, en cellules.
pub const LEAVE_RADIUS: i32 = 2;

/// Coordonnées entières d'une cellule.
pub type Cell = (i32, i32);

/// Grille des entités répliquées, reconstruite à chaque tick.
#[derive(Debug, Clone)]
pub struct AoiGrid {
    cell_size: f32,
    cells: HashMap<Cell, Vec<(u32, Vec2)>>,
    /// Vecteurs des cellules quittées, repris par les prochaines cellules occupées.
    spare: Vec<Vec<(u32, Vec2)>>,
}

impl AoiGrid {
    /// Grille de cellules de `cell_size` mètres (minimum 1 m).
    #[must_use]
    pub fn new(cell_size: f32) -> Self {
        Self {
            cell_size: cell_size.max(1.0),
            cells: HashMap::new(),
            spare: Vec::new(),
        }
    }

    /// Taille d'une cellule (m).
    #[must_use]
    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }

    /// Vide la grille. Les vecteurs sont gardés pour éviter des allocations, mais une cellule
    /// restée vide depuis le dernier appel est oubliée : sinon la mémoire et la durée du tick
    /// suivraient toute la carte déjà parcourue, et non les entités présentes.
    pub fn clear(&mut self) {
        let spare = &mut self.spare;
        self.cells.retain(|_, entries| {
            if entries.is_empty() {
                spare.push(std::mem::take(entries));
                return false;
            }
            entries.clear();
            true
        });
    }

    /// Cellule contenant `position`.
    #[must_use]
    pub fn cell_of(&self, position: Vec2) -> Cell {
        (
            (position.x / self.cell_size).floor() as i32,
            (position.y / self.cell_size).floor() as i32,
        )
    }

    /// Centre de la cellule `cell` (m).
    #[must_use]
    pub fn cell_center(&self, cell: Cell) -> Vec2 {
        (Vec2::new(cell.0 as f32, cell.1 as f32) + 0.5) * self.cell_size
    }

    /// Ajoute une entité.
    pub fn insert(&mut self, net_id: u32, position: Vec2) {
        let cell = self.cell_of(position);
        let spare = &mut self.spare;
        self.cells
            .entry(cell)
            .or_insert_with(|| spare.pop().unwrap_or_default())
            .push((net_id, position));
    }

    /// Entités des cellules à au plus `radius` cellules de `center`.
    pub fn around(&self, center: Cell, radius: i32) -> impl Iterator<Item = (u32, Vec2)> + '_ {
        (-radius..=radius)
            .flat_map(move |dx| (-radius..=radius).map(move |dy| (center.0 + dx, center.1 + dy)))
            .filter_map(|cell| self.cells.get(&cell))
            .flat_map(|entries| entries.iter().copied())
    }

    /// Distance en cellules (Tchebychev) entre deux cellules.
    #[must_use]
    pub fn cell_distance(a: Cell, b: Cell) -> i32 {
        (a.0 - b.0).abs().max((a.1 - b.1).abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_only() {
        let mut grid = AoiGrid::new(50.0);
        grid.insert(1, Vec2::new(10.0, 10.0));
        grid.insert(2, Vec2::new(-30.0, 60.0)); // cellule (-1, 1) : voisine
        grid.insert(3, Vec2::new(120.0, 0.0)); // cellule (2, 0) : trop loin
        let center = grid.cell_of(Vec2::new(5.0, 5.0));
        assert_eq!(center, (0, 0));
        let mut seen: Vec<u32> = grid
            .around(center, ENTER_RADIUS)
            .map(|(id, _)| id)
            .collect();
        seen.sort_unstable();
        assert_eq!(seen, vec![1, 2]);
        assert_eq!(grid.cell_center((0, 0)), Vec2::new(25.0, 25.0));
        assert_eq!(AoiGrid::cell_distance((0, 0), (2, -1)), 2);
        grid.clear();
        assert_eq!(grid.around(center, 5).count(), 0);
    }

    /// Une entité qui traverse la carte ne laisse rien derrière elle.
    #[test]
    fn cells_left_behind_are_reused() {
        let mut grid = AoiGrid::new(50.0);
        for step in 0..10_000 {
            grid.clear();
            grid.insert(1, Vec2::new(step as f32 * 50.0, 0.0));
            grid.insert(2, Vec2::ZERO);
        }
        assert!(
            grid.cells.len() + grid.spare.len() <= 4,
            "{} cellules, {} en réserve",
            grid.cells.len(),
            grid.spare.len()
        );
        assert_eq!(grid.around((9_999, 0), 0).count(), 1);
        assert_eq!(grid.around((0, 0), 0).count(), 1);
    }
}
