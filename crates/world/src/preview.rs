//! Aperçu PNG vu de dessus d'une carte streamée (outil `world_preview`) : une case par
//! tuile colorée selon son état, la trajectoire et le rayon de chargement des sources, les
//! portes des intérieurs. Sert à l'IA pour vérifier le streaming d'un coup d'œil.
//!
//! Couleurs : gris foncé = vide, gris = non chargée, jaune = lecture en arrière-plan,
//! orange = création en cours, vert = chargée, bleu = déchargement ; point blanc = tuile
//! modifiée (état gardé en mémoire) ; rouge = source, sa trajectoire et son rayon ;
//! magenta = porte d'intérieur (vif si l'intérieur est chargé). X vers la droite, Z vers le bas.

use glam::Vec2;
use image::{ImageEncoder, Rgba, RgbaImage};

use crate::WorldError;
use crate::format::TileCoord;
use crate::loader::CellKey;
use crate::streamer::{CellState, WorldStreamer};

/// Couleur d'un état de cellule.
#[must_use]
pub fn state_color(state: CellState) -> [u8; 4] {
    match state {
        CellState::Empty => [32, 36, 40, 255],
        CellState::Unloaded => [74, 80, 88, 255],
        CellState::Loading => [232, 197, 71, 255],
        CellState::Applying => [232, 135, 58, 255],
        CellState::Loaded => [76, 175, 106, 255],
        CellState::Unloading => [74, 134, 200, 255],
    }
}

struct Canvas {
    img: RgbaImage,
}

impl Canvas {
    fn put(&mut self, x: i64, y: i64, c: [u8; 4]) {
        if x >= 0 && y >= 0 && (x as u32) < self.img.width() && (y as u32) < self.img.height() {
            self.img.put_pixel(x as u32, y as u32, Rgba(c));
        }
    }

    fn rect(&mut self, x0: i64, y0: i64, w: i64, h: i64, c: [u8; 4]) {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                self.put(x, y, c);
            }
        }
    }

    fn disc(&mut self, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
        let ri = r.ceil() as i64;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if (dx * dx + dy * dy) as f32 <= r * r {
                    self.put(cx as i64 + dx, cy as i64 + dy, c);
                }
            }
        }
    }

    fn line(&mut self, a: Vec2, b: Vec2, width: f32, c: [u8; 4]) {
        let steps = (a.distance(b).ceil() as usize).max(1);
        for i in 0..=steps {
            let p = a.lerp(b, i as f32 / steps as f32);
            if width <= 1.0 {
                self.put(p.x as i64, p.y as i64, c);
            } else {
                self.disc(p.x, p.y, width * 0.5, c);
            }
        }
    }

    fn circle(&mut self, center: Vec2, r: f32, c: [u8; 4]) {
        let steps = ((r * std::f32::consts::TAU).ceil() as usize).max(8);
        for i in 0..steps {
            let a = i as f32 / steps as f32 * std::f32::consts::TAU;
            let p = center + Vec2::new(a.cos(), a.sin()) * r;
            self.put(p.x as i64, p.y as i64, c);
        }
    }
}

/// Aperçu de l'espace (`map`, `instance`), au plus `max_size` pixels de côté. Renvoie le PNG.
///
/// # Errors
/// Carte inconnue ou encodage PNG impossible.
pub fn render_preview(
    streamer: &WorldStreamer,
    map: u32,
    instance: u32,
    max_size: u32,
) -> Result<Vec<u8>, WorldError> {
    let file = streamer
        .map_file(map)
        .ok_or_else(|| WorldError::UnknownMap {
            name: map.to_string(),
            known: crate::error::list(
                streamer
                    .status()
                    .maps
                    .iter()
                    .map(|m| format!("{} (ID {})", m.name, m.id)),
            ),
        })?;
    let (w, h) = file.extent.size();
    let max_size = max_size.clamp(64, 4096);
    let px = (max_size / w.max(h).max(1)).max(2);
    let legend = 14;
    let width = w * px;
    let height = h * px + legend;
    let mut canvas = Canvas {
        img: RgbaImage::from_pixel(width, height, Rgba([20, 22, 26, 255])),
    };
    let min = file.extent.min;
    let ts = file.tile_size;
    let scale = px as f32 / ts;
    let origin = Vec2::new(min.x as f32, min.z as f32) * ts;
    let to_px = |p: Vec2| (p - origin) * scale;
    for tz in 0..h as i32 {
        for tx in 0..w as i32 {
            let c = TileCoord::new(min.x + tx, min.z + tz);
            let state = streamer.cell_state(map, instance, CellKey::Tile(c));
            let x0 = i64::from(tx) * i64::from(px);
            let y0 = i64::from(tz) * i64::from(px);
            let gap = i64::from(px >= 6);
            canvas.rect(
                x0,
                y0,
                i64::from(px) - gap,
                i64::from(px) - gap,
                state_color(state),
            );
            if px >= 6 && streamer.is_modified(map, instance, CellKey::Tile(c)) {
                canvas.rect(x0 + 1, y0 + 1, 2, 2, [255, 255, 255, 255]);
            }
        }
    }
    for interior in &file.interiors {
        let p = to_px(Vec2::from(interior.door));
        let loaded =
            streamer.cell_state(map, instance, CellKey::Interior(interior.id)) == CellState::Loaded;
        let c = if loaded {
            [255, 64, 255, 255]
        } else {
            [120, 50, 120, 255]
        };
        canvas.rect(p.x as i64 - 2, p.y as i64 - 2, 5, 5, c);
    }
    let status = streamer.status();
    let radius = streamer.config().load_radius;
    for s in status
        .sources
        .iter()
        .filter(|s| s.map == map && s.instance == instance)
    {
        let trail = streamer.trail(&s.name);
        for pair in trail.windows(2) {
            canvas.line(to_px(pair[0]), to_px(pair[1]), 2.0, [230, 70, 70, 255]);
        }
        let p = to_px(s.position);
        canvas.circle(p, radius * s.radius_scale * scale, [255, 220, 220, 255]);
        canvas.line(
            p,
            to_px(s.position + s.velocity * streamer.config().lookahead_secs),
            2.0,
            [255, 255, 255, 255],
        );
        canvas.disc(p.x, p.y, 4.0, [255, 40, 40, 255]);
    }
    // Légende : un carré par état, dans l'ordre vide → déchargement.
    let states = [
        CellState::Empty,
        CellState::Unloaded,
        CellState::Loading,
        CellState::Applying,
        CellState::Loaded,
        CellState::Unloading,
    ];
    for (i, st) in states.iter().enumerate() {
        canvas.rect(
            4 + i as i64 * 16,
            i64::from(h * px) + 3,
            10,
            9,
            state_color(*st),
        );
    }
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(
            canvas.img.as_raw(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| WorldError::Invalid(format!("encodage PNG impossible : {e}")))?;
    Ok(out)
}
