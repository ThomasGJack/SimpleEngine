//! Niveaux 2D en tilemap : plateforme (vue de côté), donjon, labyrinthe ou grottes (vue de
//! dessus). Le niveau est une grille de [`Tile2d`] convertie en composant `Tilemap` avec un
//! petit tileset généré ([`tileset_png`]).

use image::{Rgba, RgbaImage};
use se_ecs::Tilemap;
use serde::{Deserialize, Serialize};

use crate::ProcError;
use crate::caves::{CaveMapParams, cave_map};
use crate::dungeon::{DungeonParams, Tile, generate_dungeon};
use crate::grid::Grid;
use crate::maze::{MazeParams, generate_maze};
use crate::rng::ProcRng;

/// Contenu d'une case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tile2d {
    /// Vide (rien à dessiner).
    Empty,
    /// Mur / roche.
    Wall,
    /// Sol praticable (vue de dessus).
    Floor,
    /// Porte.
    Door,
    /// Porte verrouillée.
    Locked,
    /// Clé.
    Key,
    /// Départ du joueur.
    Start,
    /// Arrivée.
    Goal,
    /// Sol d'une plateforme (vue de côté).
    Ground,
    /// Pics.
    Spikes,
}

impl Tile2d {
    /// Numéro de tuile dans le tileset (0 = vide, comme `Tilemap::tiles`).
    #[must_use]
    pub fn tile_value(self) -> u32 {
        match self {
            Self::Empty => 0,
            Self::Wall => 1,
            Self::Floor => 2,
            Self::Door => 3,
            Self::Locked => 4,
            Self::Key => 5,
            Self::Start => 6,
            Self::Goal => 7,
            Self::Ground => 8,
            Self::Spikes => 9,
        }
    }
}

/// Genre de niveau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level2dKind {
    /// Plateforme vue de côté : sol, trous, plateformes, pics.
    Platformer,
    /// Donjon vu de dessus.
    Dungeon,
    /// Labyrinthe vu de dessus.
    Maze,
    /// Grottes vues de dessus.
    Caves,
}

fn d_kind() -> Level2dKind {
    Level2dKind::Dungeon
}
fn d_width() -> usize {
    48
}
fn d_height() -> usize {
    32
}

/// Réglages d'un niveau 2D.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level2dParams {
    /// Genre.
    #[serde(default = "d_kind")]
    pub kind: Level2dKind,
    /// Colonnes (16 à 400).
    #[serde(default = "d_width")]
    pub width: usize,
    /// Lignes (12 à 400).
    #[serde(default = "d_height")]
    pub height: usize,
    /// Difficulté 0-1 (trous et pics, longueur du labyrinthe, clés du donjon).
    #[serde(default = "d_difficulty")]
    pub difficulty: f32,
}

fn d_difficulty() -> f32 {
    0.5
}

/// Niveau généré (`y = 0` en haut de la grille).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Level2d {
    /// Genre.
    pub kind: Level2dKind,
    /// Cases.
    pub grid: Grid<Tile2d>,
    /// Case de départ `(x, y)`.
    pub start: (usize, usize),
    /// Case d'arrivée `(x, y)`.
    pub goal: (usize, usize),
}

impl Level2d {
    /// Composant `Tilemap` (lignes de bas en haut, tuiles du tileset généré).
    #[must_use]
    pub fn tilemap(&self, tileset: &str, cell: f32) -> Tilemap {
        let (w, h) = (self.grid.width, self.grid.height);
        let mut tiles = Vec::with_capacity(w * h);
        for row in 0..h {
            let y = h - 1 - row;
            for x in 0..w {
                tiles.push(self.grid.cells[y * w + x].tile_value());
            }
        }
        Tilemap {
            width: w as u32,
            height: h as u32,
            cell_size: [cell, cell],
            tileset: tileset.to_owned(),
            tile_px: [16, 16],
            columns: 10,
            tiles,
            occludes_light: self.kind != Level2dKind::Platformer,
            ..Tilemap::default()
        }
    }

    /// Nombre de cases de chaque sorte (pour les rapports).
    #[must_use]
    pub fn count(&self, t: Tile2d) -> usize {
        self.grid.cells.iter().filter(|c| **c == t).count()
    }
}

/// Couleur d'une tuile (tileset et aperçus).
#[must_use]
pub fn tile_color(t: Tile2d) -> [u8; 4] {
    match t {
        Tile2d::Empty => [0, 0, 0, 0],
        Tile2d::Wall => [70, 64, 72, 255],
        Tile2d::Floor => [176, 160, 132, 255],
        Tile2d::Door => [140, 90, 40, 255],
        Tile2d::Locked => [220, 170, 30, 255],
        Tile2d::Key => [250, 210, 60, 255],
        Tile2d::Start => [80, 200, 90, 255],
        Tile2d::Goal => [220, 60, 60, 255],
        Tile2d::Ground => [110, 84, 50, 255],
        Tile2d::Spikes => [200, 200, 210, 255],
    }
}

/// Tileset PNG 160 × 16 (10 tuiles de 16 px, dans l'ordre de [`Tile2d::tile_value`] − 1).
#[must_use]
pub fn tileset_png() -> Vec<u8> {
    let order = [
        Tile2d::Wall,
        Tile2d::Floor,
        Tile2d::Door,
        Tile2d::Locked,
        Tile2d::Key,
        Tile2d::Start,
        Tile2d::Goal,
        Tile2d::Ground,
        Tile2d::Spikes,
    ];
    let mut img = RgbaImage::new(160, 16);
    for (i, t) in order.iter().enumerate() {
        let c = tile_color(*t);
        for y in 0..16u32 {
            for x in 0..16u32 {
                let border = x == 0 || y == 0 || x == 15 || y == 15;
                let shade = if border { 0.75 } else { 1.0 };
                let mut px = [
                    (f32::from(c[0]) * shade) as u8,
                    (f32::from(c[1]) * shade) as u8,
                    (f32::from(c[2]) * shade) as u8,
                    255,
                ];
                // Petits motifs : herbe sur le sol, pointes des pics, anneau de la clé.
                match t {
                    Tile2d::Ground if y < 3 => px = [70, 150, 60, 255],
                    Tile2d::Spikes if y as i32 > 15 - 2 * (8 - (x as i32 % 8 - 4).abs() * 2) => {
                        px = [235, 235, 240, 255];
                    }
                    Tile2d::Key if (5..11).contains(&x) && (5..11).contains(&y) => {
                        px = [120, 90, 20, 255];
                    }
                    _ => {}
                }
                img.put_pixel(i as u32 * 16 + x, y, Rgba(px));
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    // L'encodage PNG en mémoire n'échoue pas pour une image RGBA valide.
    let _ = image::DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png);
    out.into_inner()
}

fn platformer(w: usize, h: usize, difficulty: f32, rng: &mut ProcRng) -> Level2d {
    let mut g = Grid::new(w, h, Tile2d::Empty);
    let mut ground = (h * 2 / 3) as i64;
    let mut x = 0usize;
    let mut cols: Vec<Option<i64>> = vec![None; w];
    while x < w {
        let safe = x < 6 || x + 6 >= w;
        if !safe && rng.chance(0.12 + 0.2 * difficulty) {
            // Trou franchissable (2 à 3 cases).
            let gap = rng.range_usize(2, 3).min(w - x - 6);
            x += gap;
            continue;
        }
        let run = rng.range_usize(3, 8);
        for _ in 0..run {
            if x >= w {
                break;
            }
            cols[x] = Some(ground);
            x += 1;
        }
        let dh = rng.range_usize(0, 4) as i64 - 2;
        ground = (ground + dh).clamp(h as i64 / 3, h as i64 - 3);
    }
    for (x, c) in cols.iter().enumerate() {
        if let Some(top) = c {
            for y in *top..h as i64 {
                g.set(x as i64, y, Tile2d::Ground);
            }
        } else {
            // Au fond d'un trou : des pics.
            g.set(x as i64, h as i64 - 1, Tile2d::Spikes);
        }
    }
    // Plateformes au-dessus des trous et quelques bonus en l'air.
    for x in 1..w.saturating_sub(1) {
        if cols[x].is_none() && cols[x - 1].is_some() {
            let top = cols[x - 1].unwrap_or(h as i64 / 2) - 3;
            for dx in 0..3 {
                g.set((x + dx) as i64, top.max(2), Tile2d::Ground);
            }
        }
    }
    let start_y = cols[1].unwrap_or(h as i64 - 2) - 1;
    let goal_y = cols[w - 2].unwrap_or(h as i64 - 2) - 1;
    g.set(1, start_y, Tile2d::Start);
    g.set(w as i64 - 2, goal_y, Tile2d::Goal);
    Level2d {
        kind: Level2dKind::Platformer,
        grid: g,
        start: (1, start_y as usize),
        goal: (w - 2, goal_y as usize),
    }
}

/// Génère un niveau 2D (déterministe pour une graine donnée).
///
/// # Errors
/// Taille hors limites, ou erreur du générateur sous-jacent.
pub fn generate_level2d(p: &Level2dParams, seed: u64) -> Result<Level2d, ProcError> {
    if !(16..=400).contains(&p.width) || !(12..=400).contains(&p.height) {
        return Err(ProcError::Invalid(format!(
            "niveau 2D : {} × {} hors limites (16 à 400 × 12 à 400)",
            p.width, p.height
        )));
    }
    let mut rng = ProcRng::new(seed);
    let (w, h) = (p.width, p.height);
    Ok(match p.kind {
        Level2dKind::Platformer => platformer(w, h, p.difficulty.clamp(0.0, 1.0), &mut rng),
        Level2dKind::Maze => {
            let m = generate_maze(
                &MazeParams {
                    width: (w - 1) / 2,
                    height: (h - 1) / 2,
                    difficulty: p.difficulty.clamp(0.0, 1.0),
                    ..MazeParams::default()
                },
                rng.next_u64(),
            )?;
            let walls = m.wall_grid(0);
            let mut g = Grid::new(w, h, Tile2d::Wall);
            for y in 0..walls.height {
                for x in 0..walls.width {
                    if walls.get(x as i64, y as i64) == Some(&false) {
                        g.set(x as i64, y as i64, Tile2d::Floor);
                    }
                }
            }
            let s = m.border_opening(m.entrance);
            let e = m.exits.first().map_or((1, 1), |c| m.border_opening(*c));
            g.set(s.0, s.1, Tile2d::Start);
            g.set(e.0, e.1, Tile2d::Goal);
            Level2d {
                kind: Level2dKind::Maze,
                grid: g,
                start: (s.0 as usize, s.1 as usize),
                goal: (e.0 as usize, e.1 as usize),
            }
        }
        Level2dKind::Dungeon => {
            let d = generate_dungeon(
                &DungeonParams {
                    width: w,
                    depth: h,
                    rooms: ((w * h) / 120).clamp(4, 30),
                    keys: (p.difficulty * 3.0).round() as usize,
                    ..DungeonParams::default()
                },
                rng.next_u64(),
            )?;
            let f = &d.floors[0];
            let mut g = Grid::new(w, h, Tile2d::Wall);
            for y in 0..h {
                for x in 0..w {
                    let t = match f.get(x as i64, y as i64) {
                        Some(Tile::Rock) | None => Tile2d::Wall,
                        Some(Tile::Door) => Tile2d::Door,
                        Some(Tile::Locked(_)) => Tile2d::Locked,
                        Some(_) => Tile2d::Floor,
                    };
                    g.set(x as i64, y as i64, t);
                }
            }
            for k in &d.keys {
                g.set(k.x as i64, k.y as i64, Tile2d::Key);
            }
            let (_, sx, sy) = d.entrance;
            let (bx, by) = d.rooms[d.boss_room].center();
            g.set(sx as i64, sy as i64, Tile2d::Start);
            g.set(bx as i64, by as i64, Tile2d::Goal);
            Level2d {
                kind: Level2dKind::Dungeon,
                grid: g,
                start: (sx, sy),
                goal: (bx, by),
            }
        }
        Level2dKind::Caves => {
            let rock = cave_map(
                &CaveMapParams {
                    width: w,
                    height: h,
                    fill: 0.44 + 0.06 * p.difficulty.clamp(0.0, 1.0),
                    steps: 5,
                },
                rng.next_u64(),
            )?;
            let mut g = Grid::new(w, h, Tile2d::Wall);
            let mut open = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    if rock.get(x as i64, y as i64) == Some(&false) {
                        g.set(x as i64, y as i64, Tile2d::Floor);
                        open.push((x, y));
                    }
                }
            }
            let start = open
                .iter()
                .copied()
                .min_by_key(|(x, y)| (*x, *y))
                .unwrap_or((1, 1));
            let goal = open
                .iter()
                .copied()
                .max_by_key(|(x, y)| (*x, *y))
                .unwrap_or((1, 1));
            g.set(start.0 as i64, start.1 as i64, Tile2d::Start);
            g.set(goal.0 as i64, goal.1 as i64, Tile2d::Goal);
            Level2d {
                kind: Level2dKind::Caves,
                grid: g,
                start,
                goal,
            }
        }
    })
}
