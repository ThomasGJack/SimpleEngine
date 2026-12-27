//! Aperçu de dessus d'un monde Semis (PNG, calculé sur le processeur, sans GPU) : couleurs du
//! terrain, routes et rivières, arbres, murs du labyrinthe, salles du donjon (en
//! transparence, il est sous terre), tunnels, maisons du village et repères.

use glam::{Vec2, Vec3};
use image::{Rgba, RgbaImage};

use crate::dungeon::Tile;
use crate::graph::{ProcWorld, StructurePlan};
use crate::level2d::{Level2d, tile_color};
use crate::mesh::KEY_COLORS;

struct Canvas {
    img: RgbaImage,
    min: Vec2,
    scale: f32,
}

impl Canvas {
    fn px(&self, p: Vec2) -> (f32, f32) {
        (
            (p.x - self.min.x) * self.scale,
            (p.y - self.min.y) * self.scale,
        )
    }

    fn blend(&mut self, x: i64, y: i64, c: [u8; 4]) {
        if x < 0 || y < 0 || x >= i64::from(self.img.width()) || y >= i64::from(self.img.height()) {
            return;
        }
        let a = f32::from(c[3]) / 255.0;
        let p = self.img.get_pixel_mut(x as u32, y as u32);
        for k in 0..3 {
            p.0[k] = (f32::from(p.0[k]) * (1.0 - a) + f32::from(c[k]) * a) as u8;
        }
        p.0[3] = 255;
    }

    fn rect(&mut self, lo: Vec2, hi: Vec2, c: [u8; 4]) {
        let (x0, y0) = self.px(lo);
        let (x1, y1) = self.px(hi);
        let (x1, y1) = (x1.max(x0 + 1.0), y1.max(y0 + 1.0));
        for y in y0.floor() as i64..y1.ceil() as i64 {
            for x in x0.floor() as i64..x1.ceil() as i64 {
                self.blend(x, y, c);
            }
        }
    }

    fn disc(&mut self, p: Vec2, r_px: f32, c: [u8; 4]) {
        let (cx, cy) = self.px(p);
        let r = r_px.max(0.5);
        for y in (cy - r).floor() as i64..=(cy + r).ceil() as i64 {
            for x in (cx - r).floor() as i64..=(cx + r).ceil() as i64 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if dx * dx + dy * dy <= r * r {
                    self.blend(x, y, c);
                }
            }
        }
    }

    fn line(&mut self, a: Vec2, b: Vec2, width_px: f32, c: [u8; 4]) {
        let (ax, ay) = self.px(a);
        let (bx, by) = self.px(b);
        let len = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
        let n = len.ceil().max(1.0) as usize;
        for k in 0..=n {
            let t = k as f32 / n as f32;
            let p = Vec2::new(ax + (bx - ax) * t, ay + (by - ay) * t) / self.scale + self.min;
            self.disc(p, width_px * 0.5, c);
        }
    }
}

/// PNG de l'aperçu de dessus, côté le plus long `side` pixels.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn preview_png(world: &ProcWorld, side: u32) -> Vec<u8> {
    // Niveau 2D seul : on dessine la grille.
    if world.terrain.is_none()
        && world.structures.is_empty()
        && world.villages.is_empty()
        && world.plants.is_empty()
        && let Some(l) = world.levels.first()
    {
        return level_png(&l.level, side);
    }
    let (min, max) = match &world.terrain {
        Some(t) => (t.heights.origin(), t.heights.origin() + t.heights.size()),
        None => {
            let mut lo = Vec2::splat(f32::INFINITY);
            let mut hi = Vec2::splat(f32::NEG_INFINITY);
            let mut add = |p: Vec2| {
                lo = lo.min(p);
                hi = hi.max(p);
            };
            for p in &world.plants {
                add(Vec2::new(p.position.x, p.position.z));
            }
            for s in &world.structures {
                add(Vec2::new(s.origin.x, s.origin.z));
                let size = match &s.plan {
                    StructurePlan::Maze(m, d) => {
                        let (x, z) = d.footprint(m);
                        Vec2::new(x, z)
                    }
                    StructurePlan::Dungeon(d, dims) => {
                        Vec2::new(d.width as f32, d.depth as f32) * dims.tile
                    }
                };
                add(Vec2::new(s.origin.x, s.origin.z) + size);
            }
            for v in &world.villages {
                add(v.bounds.0);
                add(v.bounds.1);
            }
            if lo.x > hi.x {
                (Vec2::splat(-50.0), Vec2::splat(50.0))
            } else {
                (lo - Vec2::splat(10.0), hi + Vec2::splat(10.0))
            }
        }
    };
    let size = (max - min).max(Vec2::splat(1.0));
    let scale = side as f32 / size.max_element();
    let (w, h) = (
        ((size.x * scale) as u32).max(1),
        ((size.y * scale) as u32).max(1),
    );
    let img = match &world.terrain {
        Some(t) => se_terrain::bake_color(t, min, max, w, h),
        None => RgbaImage::from_pixel(w, h, Rgba([96, 128, 74, 255])),
    };
    let mut c = Canvas { img, min, scale };
    // Eau (mer, lacs, rivières) teintée en bleu, plus foncée en profondeur.
    if let Some(t) = &world.terrain {
        for y in 0..h {
            for x in 0..w {
                let p = min + (Vec2::new(x as f32, y as f32) + 0.5) / scale;
                if let Some(surface) = t.water_surface_at(p.x, p.y) {
                    let depth = (surface - t.height_at(p.x, p.y)).clamp(0.0, 12.0) / 12.0;
                    let a = (120.0 + 110.0 * depth) as u8;
                    c.blend(i64::from(x), i64::from(y), [40, 95, 150, a]);
                }
            }
        }
    }
    // Tunnels (sous terre) en brun pointillé.
    for cave in &world.tunnels {
        for (k, seg) in cave.points.windows(2).enumerate() {
            if k % 2 == 0 {
                c.line(
                    Vec2::new(seg[0][0], seg[0][2]),
                    Vec2::new(seg[1][0], seg[1][2]),
                    3.0,
                    [120, 70, 30, 200],
                );
            }
        }
    }
    // Donjons : salles en transparence, clés, portes, boss.
    for s in &world.structures {
        let o = Vec2::new(s.origin.x, s.origin.z);
        match &s.plan {
            StructurePlan::Dungeon(d, dims) => {
                for (f, g) in d.floors.iter().enumerate() {
                    let alpha = if f == 0 { 150 } else { 70 };
                    for y in 0..g.height {
                        for x in 0..g.width {
                            let t = *g.get(x as i64, y as i64).unwrap_or(&Tile::Rock);
                            let col = match t {
                                Tile::Rock => continue,
                                Tile::Locked(k) => {
                                    let kc = KEY_COLORS[usize::from(k) % KEY_COLORS.len()];
                                    [
                                        (kc[0] * 255.0) as u8,
                                        (kc[1] * 255.0) as u8,
                                        (kc[2] * 255.0) as u8,
                                        255,
                                    ]
                                }
                                Tile::Door => [150, 100, 50, 220],
                                Tile::StairsDown | Tile::StairsUp => [240, 240, 240, 220],
                                Tile::Floor => [120, 70, 160, alpha],
                            };
                            let lo = o + Vec2::new(x as f32, y as f32) * dims.tile;
                            c.rect(lo, lo + Vec2::splat(dims.tile), col);
                        }
                    }
                }
                for k in &d.keys {
                    let p = o + (Vec2::new(k.x as f32, k.y as f32) + 0.5) * dims.tile;
                    let kc = KEY_COLORS[usize::from(k.key) % KEY_COLORS.len()];
                    c.disc(p, 4.0, [20, 20, 20, 255]);
                    c.disc(
                        p,
                        3.0,
                        [
                            (kc[0] * 255.0) as u8,
                            (kc[1] * 255.0) as u8,
                            (kc[2] * 255.0) as u8,
                            255,
                        ],
                    );
                }
                if let Some(r) = d.rooms.get(d.boss_room) {
                    let (x, y) = r.center();
                    let p = o + (Vec2::new(x as f32, y as f32) + 0.5) * dims.tile;
                    c.disc(p, 5.0, [210, 30, 30, 255]);
                }
            }
            StructurePlan::Maze(m, dims) => {
                let g = m.wall_grid(m.levels - 1);
                let edge = |i: usize| -> f32 {
                    i.div_ceil(2) as f32 * dims.wall + (i / 2) as f32 * dims.corridor
                };
                c.rect(o, o + Vec2::from(dims.footprint(m)), [170, 150, 110, 255]);
                for y in 0..g.height {
                    for x in 0..g.width {
                        if g.get(x as i64, y as i64) == Some(&true) {
                            c.rect(
                                o + Vec2::new(edge(x), edge(y)),
                                o + Vec2::new(edge(x + 1), edge(y + 1)),
                                [30, 80, 28, 255],
                            );
                        }
                    }
                }
                // Solution en rouge clair.
                for w2 in m.solution.windows(2) {
                    let a = dims.cell_center(w2[0]);
                    let b = dims.cell_center(w2[1]);
                    c.line(
                        o + Vec2::new(a.x, a.z),
                        o + Vec2::new(b.x, b.z),
                        1.5,
                        [230, 80, 60, 160],
                    );
                }
            }
        }
    }
    // Villages : emprise et bâtiments.
    for v in &world.villages {
        c.rect(v.bounds.0, v.bounds.1, [200, 190, 160, 70]);
        for (center, half) in &v.buildings {
            c.rect(*center - *half, *center + *half, [150, 70, 50, 255]);
        }
    }
    // Plantes : arbres en vert sombre, buissons plus clairs, rochers gris.
    let tree_px = (2.2 * scale).clamp(1.0, 4.0);
    for p in &world.plants {
        let q = Vec2::new(p.position.x, p.position.z);
        let tree = crate::forest::tree_kind(&p.species).and_then(se_tree::tree);
        let needles = tree.is_some_and(|k| k.habit == se_tree::Habit::Whorled);
        let col = if needles || p.species.contains("sapin") {
            [18, 60, 30, 230]
        } else if tree.is_some() || p.species.contains("arbre") {
            [34, 92, 30, 230]
        } else if p.species.contains("rocher") {
            [130, 130, 125, 230]
        } else {
            [70, 120, 50, 200]
        };
        c.disc(
            q,
            tree_px
                * if p.species.contains("buisson") {
                    0.6
                } else {
                    1.0
                },
            col,
        );
    }
    // Repères principaux.
    for m in &world.markers {
        let p = Vec3::from(m.position);
        let q = Vec2::new(p.x, p.z);
        let col = if m.name.ends_with("entrance") {
            [250, 220, 60, 255]
        } else if m.name.contains(".exit") {
            [60, 200, 250, 255]
        } else if m.name.ends_with(".boss") {
            [220, 30, 30, 255]
        } else if m.name == "coast" || m.name.ends_with(".center") {
            [255, 255, 255, 255]
        } else {
            continue;
        };
        c.disc(q, 5.5, [0, 0, 0, 255]);
        c.disc(q, 4.0, col);
    }
    encode(c.img)
}

/// PNG d'un niveau 2D (une case = `side / max(largeur, hauteur)` pixels).
#[must_use]
pub fn level_png(level: &Level2d, side: u32) -> Vec<u8> {
    let g = &level.grid;
    let cell = (side as usize / g.width.max(g.height)).max(1) as u32;
    let mut img = RgbaImage::from_pixel(
        g.width as u32 * cell,
        g.height as u32 * cell,
        Rgba([135, 190, 230, 255]),
    );
    for y in 0..g.height {
        for x in 0..g.width {
            let col = tile_color(g.cells[y * g.width + x]);
            if col[3] == 0 {
                continue;
            }
            for dy in 0..cell {
                for dx in 0..cell {
                    img.put_pixel(x as u32 * cell + dx, y as u32 * cell + dy, Rgba(col));
                }
            }
        }
    }
    encode(img)
}

fn encode(img: RgbaImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let _ = image::DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png);
    out.into_inner()
}
