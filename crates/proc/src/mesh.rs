//! Maillages `.glb` des labyrinthes et donjons (boîtes fusionnées par rangées, écrites par
//! `se_populate::GlbBuilder`). Repère local : coin nord-ouest de la structure en (0, 0, 0),
//! x vers l'est, z vers le sud, y vers le haut ; 1 unité = 1 m.

use glam::Vec3;
use se_populate::GlbBuilder;
use serde::{Deserialize, Serialize};

use crate::dungeon::{Dungeon, Tile};
use crate::grid::Grid;
use crate::maze::Maze;

/// Aspect d'un labyrinthe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MazeStyle {
    /// Haies vertes (jardin).
    #[default]
    Hedge,
    /// Murs de pierre.
    Stone,
}

/// Couleurs des clés (et de leurs portes), dans l'ordre des numéros.
pub const KEY_COLORS: [[f32; 4]; 6] = [
    [0.95, 0.75, 0.15, 1.0],
    [0.85, 0.2, 0.2, 1.0],
    [0.2, 0.45, 0.95, 1.0],
    [0.3, 0.8, 0.35, 1.0],
    [0.7, 0.3, 0.85, 1.0],
    [0.95, 0.95, 0.95, 1.0],
];

/// Murs pleins d'une grille booléenne (`true` = mur), fusionnés par rangées.
fn wall_runs(g: &Grid<bool>, tile: f32, y0: f32, height: f32, part: &mut se_populate::MeshPart) {
    for y in 0..g.height as i64 {
        let mut x = 0i64;
        while x < g.width as i64 {
            if g.get(x, y) == Some(&true) {
                let start = x;
                while g.get(x, y) == Some(&true) {
                    x += 1;
                }
                part.cuboid(
                    Vec3::new(start as f32 * tile, y0, y as f32 * tile),
                    Vec3::new(x as f32 * tile, y0 + height, (y + 1) as f32 * tile),
                );
            } else {
                x += 1;
            }
        }
    }
}

/// Mesures d'un labyrinthe en mètres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MazeDims {
    /// Largeur d'un couloir (m).
    pub corridor: f32,
    /// Épaisseur des murs (m).
    pub wall: f32,
    /// Hauteur des murs (m).
    pub height: f32,
}

impl MazeDims {
    /// Hauteur d'un étage (murs + dalle).
    #[must_use]
    pub fn level_height(&self) -> f32 {
        self.height + 0.4
    }

    /// Taille au sol `(x, z)` du labyrinthe.
    #[must_use]
    pub fn footprint(&self, maze: &Maze) -> (f32, f32) {
        let step = self.corridor + self.wall;
        (
            maze.width as f32 * step + self.wall,
            maze.height as f32 * step + self.wall,
        )
    }

    /// Centre (local) d'une cellule `(x, y, étage)`.
    #[must_use]
    pub fn cell_center(&self, (x, y, l): (usize, usize, usize)) -> Vec3 {
        let step = self.corridor + self.wall;
        Vec3::new(
            self.wall + x as f32 * step + self.corridor * 0.5,
            l as f32 * self.level_height(),
            self.wall + y as f32 * step + self.corridor * 0.5,
        )
    }
}

/// `.glb` d'un labyrinthe : murs (grille de tuiles irrégulière : murs fins, couloirs larges),
/// dalles des étages supérieurs, rampes d'escalier.
#[must_use]
pub fn maze_glb(maze: &Maze, dims: &MazeDims, style: MazeStyle, name: &str) -> Vec<u8> {
    let (wall_color, floor_color) = match style {
        MazeStyle::Hedge => ([0.16, 0.42, 0.14, 1.0], [0.45, 0.4, 0.3, 1.0]),
        MazeStyle::Stone => ([0.55, 0.53, 0.5, 1.0], [0.35, 0.33, 0.3, 1.0]),
    };
    let mut b = GlbBuilder::new();
    // Coordonnée de bord de la tuile i (alternance mur / couloir).
    let edge = |i: usize| -> f32 {
        let walls = i.div_ceil(2);
        let corridors = i / 2;
        walls as f32 * dims.wall + corridors as f32 * dims.corridor
    };
    for l in 0..maze.levels {
        let g = maze.wall_grid(l);
        let y0 = l as f32 * dims.level_height();
        {
            let part = b.part("murs", wall_color);
            part.roughness = 0.9;
            for gy in 0..g.height {
                let mut gx = 0;
                while gx < g.width {
                    if g.get(gx as i64, gy as i64) == Some(&true) {
                        let start = gx;
                        while g.get(gx as i64, gy as i64) == Some(&true) {
                            gx += 1;
                        }
                        part.cuboid(
                            Vec3::new(edge(start), y0, edge(gy)),
                            Vec3::new(edge(gx), y0 + dims.height, edge(gy + 1)),
                        );
                    } else {
                        gx += 1;
                    }
                }
            }
        }
        let (fx, fz) = dims.footprint(maze);
        let part = b.part("sol", floor_color);
        part.roughness = 1.0;
        if l == 0 {
            part.cuboid(Vec3::new(0.0, -0.2, 0.0), Vec3::new(fx, 0.02, fz));
        } else {
            // Dalle percée aux escaliers qui arrivent d'en dessous.
            for y in 0..maze.height {
                for x in 0..maze.width {
                    let c = dims.cell_center((x, y, l));
                    let open_below = maze.cell((x, y, l)) & crate::maze::OPEN_DOWN != 0;
                    if !open_below {
                        let h = (dims.corridor + dims.wall) * 0.5;
                        part.cuboid(
                            Vec3::new(c.x - h, y0 - 0.4, c.z - h),
                            Vec3::new(c.x + h, y0, c.z + h),
                        );
                    }
                }
            }
        }
    }
    // Escaliers : marches dans la cellule du bas.
    let part = b.part("escaliers", [0.6, 0.5, 0.35, 1.0]);
    for l in 0..maze.levels.saturating_sub(1) {
        for y in 0..maze.height {
            for x in 0..maze.width {
                if maze.cell((x, y, l)) & crate::maze::OPEN_UP != 0 {
                    let c = dims.cell_center((x, y, l));
                    let steps = 8;
                    let rise = dims.level_height() / steps as f32;
                    let depth = dims.corridor / steps as f32;
                    for s in 0..steps {
                        let z0 = c.z - dims.corridor * 0.5 + s as f32 * depth;
                        part.cuboid(
                            Vec3::new(c.x - dims.corridor * 0.4, c.y, z0),
                            Vec3::new(
                                c.x + dims.corridor * 0.4,
                                c.y + rise * (s + 1) as f32,
                                z0 + depth,
                            ),
                        );
                    }
                }
            }
        }
    }
    b.to_glb(name)
}

/// Mesures d'un donjon en mètres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DungeonDims {
    /// Côté d'une tuile (m).
    pub tile: f32,
    /// Hauteur des murs (m).
    pub wall: f32,
    /// Distance verticale entre deux étages (m).
    pub floor_gap: f32,
}

impl Default for DungeonDims {
    fn default() -> Self {
        Self {
            tile: 2.0,
            wall: 3.5,
            floor_gap: 6.0,
        }
    }
}

impl DungeonDims {
    /// Centre (local) d'une tuile ; les étages descendent (étage 0 en y = 0).
    #[must_use]
    pub fn tile_center(&self, floor: usize, x: usize, y: usize) -> Vec3 {
        Vec3::new(
            (x as f32 + 0.5) * self.tile,
            -(floor as f32) * self.floor_gap,
            (y as f32 + 0.5) * self.tile,
        )
    }
}

/// `.glb` d'un donjon : sols, murs autour de chaque tuile praticable, cadres de portes,
/// portes verrouillées et clés à la couleur de leur numéro, escaliers, marque du boss.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn dungeon_glb(d: &Dungeon, dims: &DungeonDims, name: &str) -> Vec<u8> {
    let mut b = GlbBuilder::new();
    let t = dims.tile;
    for (f, g) in d.floors.iter().enumerate() {
        let y0 = -(f as f32) * dims.floor_gap;
        let open = Grid {
            width: g.width,
            height: g.height,
            cells: g
                .cells
                .iter()
                .map(|c| *c != Tile::Rock)
                .collect::<Vec<bool>>(),
        };
        {
            let part = b.part("sol", [0.24, 0.21, 0.19, 1.0]);
            part.roughness = 1.0;
            wall_runs(&open, t, y0 - 0.3, 0.3, part);
        }
        // Murs : tuiles de roche voisines d'une tuile praticable.
        let mut wall = Grid::new(g.width, g.height, false);
        for y in 0..g.height as i64 {
            for x in 0..g.width as i64 {
                if g.get(x, y) != Some(&Tile::Rock) {
                    continue;
                }
                let near = (-1..=1).any(|dy| {
                    (-1..=1).any(|dx| matches!(g.get(x + dx, y + dy), Some(c) if *c != Tile::Rock))
                });
                wall.set(x, y, near);
            }
        }
        {
            let part = b.part("murs", [0.15, 0.14, 0.16, 1.0]);
            part.roughness = 0.95;
            wall_runs(&wall, t, y0, dims.wall, part);
        }
        // Plafond au-dessus des tuiles praticables et des murs (le donjon est sous terre).
        let roof = Grid {
            width: g.width,
            height: g.height,
            cells: open
                .cells
                .iter()
                .zip(&wall.cells)
                .map(|(a, b)| *a || *b)
                .collect::<Vec<bool>>(),
        };
        let part = b.part("plafond", [0.09, 0.08, 0.09, 1.0]);
        part.roughness = 1.0;
        wall_runs(&roof, t, y0 + dims.wall, 0.4, part);
    }
    // Portes, escaliers.
    for (f, g) in d.floors.iter().enumerate() {
        for y in 0..g.height {
            for x in 0..g.width {
                let c = dims.tile_center(f, x, y);
                let tile = *g.get(x as i64, y as i64).unwrap_or(&Tile::Rock);
                // Orientation : le passage est-il est-ouest ?
                let ew = matches!(g.get(x as i64 - 1, y as i64), Some(v) if *v != Tile::Rock)
                    && matches!(g.get(x as i64 + 1, y as i64), Some(v) if *v != Tile::Rock);
                let h = t * 0.5;
                match tile {
                    Tile::Door | Tile::Locked(_) => {
                        let part = b.part("portes", [0.45, 0.28, 0.12, 1.0]);
                        let a = if ew {
                            Vec3::new(0.15, 0.0, h)
                        } else {
                            Vec3::new(h, 0.0, 0.15)
                        };
                        let top = dims.wall * 0.85;
                        // Linteau.
                        part.cuboid(c - a + Vec3::Y * top, c + a + Vec3::Y * (top + 0.3));
                        if let Tile::Locked(k) = tile {
                            let color = KEY_COLORS[usize::from(k) % KEY_COLORS.len()];
                            let part = b.part(&format!("porte verrouillée {k}"), color);
                            part.metallic = 0.6;
                            part.cuboid(c - a * 0.9, c + a * 0.9 + Vec3::Y * top);
                        }
                    }
                    Tile::StairsDown => {
                        let part = b.part("escaliers", [0.55, 0.5, 0.42, 1.0]);
                        let steps = 10;
                        let drop = dims.floor_gap / steps as f32;
                        for s in 0..steps {
                            let z0 = c.z - h + s as f32 * (t / steps as f32);
                            part.cuboid(
                                Vec3::new(c.x - h * 0.9, c.y - drop * (s + 1) as f32, z0),
                                Vec3::new(
                                    c.x + h * 0.9,
                                    c.y - drop * s as f32 - 0.25,
                                    z0 + t / steps as f32,
                                ),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    for k in &d.keys {
        let c = dims.tile_center(k.floor, k.x, k.y);
        let color = KEY_COLORS[usize::from(k.key) % KEY_COLORS.len()];
        let part = b.part(&format!("clé {}", k.key), color);
        part.metallic = 0.8;
        part.cuboid(
            c + Vec3::new(-0.25, 0.8, -0.25),
            c + Vec3::new(0.25, 1.3, 0.25),
        );
        part.cuboid(c + Vec3::new(-0.5, 0.0, -0.5), c + Vec3::new(0.5, 0.6, 0.5));
    }
    if let Some(r) = d.rooms.get(d.boss_room) {
        let (x, y) = r.center();
        let c = dims.tile_center(r.floor, x, y);
        let part = b.part("boss", [0.75, 0.08, 0.08, 1.0]);
        part.cuboid(c + Vec3::new(-0.8, 0.0, -0.8), c + Vec3::new(0.8, 2.6, 0.8));
    }
    let (f, x, y) = d.entrance;
    let c = dims.tile_center(f, x, y);
    let part = b.part("entrée", [0.95, 0.85, 0.4, 1.0]);
    part.cuboid(
        c + Vec3::new(-0.6, 0.0, -0.6),
        c + Vec3::new(0.6, 0.15, 0.6),
    );
    b.to_glb(name)
}
