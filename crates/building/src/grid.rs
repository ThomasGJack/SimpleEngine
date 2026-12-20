//! Grilles de construction : grande grille de 3 m (fondations, murs, sols, toits) par
//! niveaux de 3 m, et grille fine de 0,5 m pour les meubles.
//!
//! Repère : Y vers le haut, 1 unité = 1 m. La case `(x, y, z)` couvre
//! `[3x, 3x + 3[ × [3z, 3z + 3[` au sol ; `y` est le niveau (0 = rez-de-chaussée).

use serde::{Deserialize, Serialize};

/// Côté d'une case de la grande grille (m).
pub const CELL_SIZE: f32 = 3.0;
/// Hauteur d'un niveau (m).
pub const LEVEL_HEIGHT: f32 = 3.0;
/// Hauteur d'une fondation : le sol du niveau 0 est à cette hauteur (m).
pub const FOUNDATION_HEIGHT: f32 = 0.4;
/// Pas de la grille fine des meubles (m).
pub const FINE_STEP: f32 = 0.5;
/// Niveau le plus haut autorisé.
pub const MAX_LEVEL: i32 = 9;

/// Case de la grande grille.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Cell {
    /// Colonne (X).
    pub x: i32,
    /// Niveau (Y).
    pub y: i32,
    /// Rangée (Z).
    pub z: i32,
}

impl Cell {
    /// Case `(x, y, z)`.
    #[must_use]
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// Depuis un tableau `[x, y, z]` (format JSON).
    #[must_use]
    pub const fn from_array(a: [i32; 3]) -> Self {
        Self::new(a[0], a[1], a[2])
    }

    /// Tableau `[x, y, z]`.
    #[must_use]
    pub const fn to_array(self) -> [i32; 3] {
        [self.x, self.y, self.z]
    }

    /// Case qui contient le point `pos` (m) ; le niveau est le plus proche de `pos[1]`.
    #[must_use]
    pub fn containing(pos: [f32; 3]) -> Self {
        Self::new(
            (pos[0] / CELL_SIZE).floor() as i32,
            level_of(pos[1]),
            (pos[2] / CELL_SIZE).floor() as i32,
        )
    }

    /// Même case, autre niveau.
    #[must_use]
    pub const fn at_level(self, y: i32) -> Self {
        Self::new(self.x, y, self.z)
    }

    /// Case voisine au même niveau.
    #[must_use]
    pub const fn offset(self, dx: i32, dz: i32) -> Self {
        Self::new(self.x + dx, self.y, self.z + dz)
    }

    /// Les 4 voisines au même niveau (N, E, S, O).
    #[must_use]
    pub const fn neighbors(self) -> [Self; 4] {
        [
            self.offset(0, 1),
            self.offset(1, 0),
            self.offset(0, -1),
            self.offset(-1, 0),
        ]
    }

    /// Les 4 bords de la case.
    #[must_use]
    pub fn edges(self) -> [Edge; 4] {
        Side::ALL.map(|s| Edge::of(self, s))
    }

    /// Centre du sol de la case (m).
    #[must_use]
    pub fn floor_center(self) -> [f32; 3] {
        [
            (self.x as f32 + 0.5) * CELL_SIZE,
            surface_height(self.y),
            (self.z as f32 + 0.5) * CELL_SIZE,
        ]
    }

    /// Rectangle au sol `[xmin, zmin, xmax, zmax]` (m).
    #[must_use]
    pub fn rect(self) -> [f32; 4] {
        let (x0, z0) = (self.x as f32 * CELL_SIZE, self.z as f32 * CELL_SIZE);
        [x0, z0, x0 + CELL_SIZE, z0 + CELL_SIZE]
    }
}

impl std::fmt::Display for Cell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({}, {}, {})", self.x, self.y, self.z)
    }
}

/// Hauteur (m) du sol praticable du niveau `y`.
#[must_use]
pub fn surface_height(y: i32) -> f32 {
    y as f32 * LEVEL_HEIGHT + FOUNDATION_HEIGHT
}

/// Niveau le plus proche de la hauteur `h` (m), jamais négatif.
#[must_use]
pub fn level_of(h: f32) -> i32 {
    (((h - FOUNDATION_HEIGHT) / LEVEL_HEIGHT).round() as i32).max(0)
}

/// Arrondit à la grille fine (0,5 m).
#[must_use]
pub fn snap_fine(v: f32) -> f32 {
    (v / FINE_STEP).round() * FINE_STEP
}

/// Arrondit un angle (degrés) au quart de tour le plus proche, dans `[0, 360[`.
#[must_use]
pub fn snap_angle(deg: f32) -> f32 {
    ((deg / 90.0).round() * 90.0).rem_euclid(360.0)
}

/// Côté d'une case, donné par la rotation d'une pièce (quarts de tour).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// +Z (rotation 0).
    North,
    /// +X (rotation 1).
    East,
    /// −Z (rotation 2).
    South,
    /// −X (rotation 3).
    West,
}

impl Side {
    /// Les 4 côtés, dans l'ordre des rotations.
    pub const ALL: [Self; 4] = [Self::North, Self::East, Self::South, Self::West];

    /// Côté de la rotation `r` (0 à 3).
    #[must_use]
    pub const fn from_rotation(r: u8) -> Self {
        Self::ALL[(r % 4) as usize]
    }

    /// Nom français.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::North => "nord (+Z)",
            Self::East => "est (+X)",
            Self::South => "sud (−Z)",
            Self::West => "ouest (−X)",
        }
    }
}

/// Axe d'un bord de case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Axis {
    /// Bord parallèle à X (entre deux cases voisines en Z).
    X,
    /// Bord parallèle à Z (entre deux cases voisines en X).
    Z,
}

/// Bord de case (emplacement d'un mur), sous forme canonique : un même mur vu depuis ses
/// deux cases a la même clé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Edge {
    /// Coin de départ en X (indice de case).
    pub x: i32,
    /// Niveau.
    pub y: i32,
    /// Coin de départ en Z (indice de case).
    pub z: i32,
    /// Direction.
    pub axis: Axis,
}

impl Edge {
    /// Bord `side` de `cell`.
    #[must_use]
    pub const fn of(cell: Cell, side: Side) -> Self {
        let (x, z, axis) = match side {
            Side::North => (cell.x, cell.z + 1, Axis::X),
            Side::South => (cell.x, cell.z, Axis::X),
            Side::East => (cell.x + 1, cell.z, Axis::Z),
            Side::West => (cell.x, cell.z, Axis::Z),
        };
        Self {
            x,
            y: cell.y,
            z,
            axis,
        }
    }

    /// Les deux cases que le bord sépare (même niveau).
    #[must_use]
    pub const fn cells(self) -> [Cell; 2] {
        match self.axis {
            Axis::X => [
                Cell::new(self.x, self.y, self.z - 1),
                Cell::new(self.x, self.y, self.z),
            ],
            Axis::Z => [
                Cell::new(self.x - 1, self.y, self.z),
                Cell::new(self.x, self.y, self.z),
            ],
        }
    }

    /// Même bord, autre niveau.
    #[must_use]
    pub const fn at_level(self, y: i32) -> Self {
        Self { y, ..self }
    }

    /// Segment au sol `[(x0, z0), (x1, z1)]` (m).
    #[must_use]
    pub fn segment(self) -> [[f32; 2]; 2] {
        let (x0, z0) = (self.x as f32 * CELL_SIZE, self.z as f32 * CELL_SIZE);
        match self.axis {
            Axis::X => [[x0, z0], [x0 + CELL_SIZE, z0]],
            Axis::Z => [[x0, z0], [x0, z0 + CELL_SIZE]],
        }
    }

    /// Vrai si le segment du bord passe à l'intérieur du rectangle `[xmin, zmin, xmax, zmax]`.
    #[must_use]
    pub fn crosses(self, rect: [f32; 4]) -> bool {
        const EPS: f32 = 1e-3;
        let [[x0, z0], [x1, z1]] = self.segment();
        match self.axis {
            Axis::X => {
                z0 > rect[1] + EPS && z0 < rect[3] - EPS && x1 > rect[0] + EPS && x0 < rect[2] - EPS
            }
            Axis::Z => {
                x0 > rect[0] + EPS && x0 < rect[2] - EPS && z1 > rect[1] + EPS && z0 < rect[3] - EPS
            }
        }
    }
}

/// Emplacement occupé par une pièce de construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Slot {
    /// Dessus d'une case (fondation, sol, toit).
    Surface(Cell),
    /// Bord d'une case (mur, porte, fenêtre).
    Edge(Edge),
    /// Volume d'une case (escalier).
    Volume(Cell),
}

/// Choisit la case (et le côté pour un mur) la plus proche d'un point `pos` (m) :
/// accroche des pièces posées « à la main ». Sans rotation imposée, un mur prend le bord le
/// plus proche du point.
#[must_use]
pub fn snap_to_cell(pos: [f32; 3], edge_piece: bool, rotation: Option<u8>) -> (Cell, u8) {
    let cell = Cell::containing(pos);
    if let Some(r) = rotation {
        return (cell, r % 4);
    }
    if !edge_piece {
        return (cell, 0);
    }
    let lx = pos[0] - cell.x as f32 * CELL_SIZE;
    let lz = pos[2] - cell.z as f32 * CELL_SIZE;
    // Distances aux côtés N, E, S, O.
    let d = [CELL_SIZE - lz, CELL_SIZE - lx, lz, lx];
    let mut best = 0;
    for (i, v) in d.iter().enumerate() {
        if *v < d[best] {
            best = i;
        }
    }
    (cell, best as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_are_shared_between_neighbors() {
        let a = Cell::new(0, 0, 0);
        assert_eq!(
            Edge::of(a, Side::North),
            Edge::of(a.offset(0, 1), Side::South)
        );
        assert_eq!(
            Edge::of(a, Side::East),
            Edge::of(a.offset(1, 0), Side::West)
        );
        let e = Edge::of(a, Side::East);
        assert!(e.cells().contains(&a) && e.cells().contains(&a.offset(1, 0)));
    }

    #[test]
    fn snapping() {
        assert_eq!(Cell::containing([-0.1, 0.0, 4.0]), Cell::new(-1, 0, 1));
        assert_eq!(Cell::containing([1.0, 3.3, 1.0]).y, 1);
        assert_eq!(
            snap_to_cell([1.5, 0.0, 2.9], true, None),
            (Cell::new(0, 0, 0), 0)
        );
        assert_eq!(
            snap_to_cell([0.1, 0.0, 1.5], true, None),
            (Cell::new(0, 0, 0), 3)
        );
        assert_eq!(snap_to_cell([0.1, 0.0, 1.5], true, Some(5)).1, 1);
        assert!((snap_fine(1.26) - 1.5).abs() < 1e-6);
        assert!((snap_angle(-80.0) - 270.0).abs() < 1e-6);
    }

    #[test]
    fn crossing() {
        let e = Edge::of(Cell::new(0, 0, 0), Side::North); // z = 3, x 0..3
        assert!(e.crosses([1.0, 2.5, 2.0, 3.5]));
        assert!(!e.crosses([1.0, 1.0, 2.0, 3.0]));
        assert!(!e.crosses([3.5, 2.5, 4.0, 3.5]));
    }
}
