//! Carte du son vue de dessus (PNG) : ce qu'entendrait un auditeur placé en chaque point.
//! Sert à l'IA (outil MCP `audio_map`) et aux humains pour vérifier murs, portes et pièces
//! sans écouter.
//!
//! Couleurs : volume perçu du noir (rien) au jaune (fort) ; les zones étouffées par un
//! obstacle tirent vers le bleu. Murs en blanc, contours des pièces en vert, sources en rouge.

use std::io::Cursor;

use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use image::{ImageFormat, Rgb, RgbImage};
use serde::Serialize;

use crate::acoustics::{Acoustics, Listener, OPEN_CUTOFF_HZ, Obstacle, Source};
use crate::components::{AudioEmitter, collect_acoustics, entity_pose};
use crate::spatial::emitter_source;

/// Plan horizontal de la carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MapPlane {
    /// Jeux 3D : X vers la droite, Z vers le bas de l'image (vue de dessus, Y vers le haut).
    Xz,
    /// Jeux 2D : X vers la droite, Y vers le haut de l'image.
    Xy,
}

/// Réglages de la carte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioMapOptions {
    /// Pixels par mètre.
    pub pixels_per_meter: f32,
    /// Hauteur de l'oreille (3D, m) ; ignorée en 2D.
    pub ear_height: f32,
    /// Marge autour de la scène (m).
    pub margin: f32,
    /// Taille maximale de l'image (pixels, côté le plus long).
    pub max_size: u32,
}

impl Default for AudioMapOptions {
    fn default() -> Self {
        Self {
            pixels_per_meter: 16.0,
            ear_height: 1.7,
            margin: 4.0,
            max_size: 1024,
        }
    }
}

/// Résultat : image PNG + cadrage.
#[derive(Debug, Clone, Serialize)]
pub struct AudioMap {
    /// Image PNG encodée.
    #[serde(skip)]
    pub png: Vec<u8>,
    /// Largeur et hauteur en pixels.
    pub size: [u32; 2],
    /// Coin minimal couvert (m, dans le plan).
    pub min: [f32; 2],
    /// Coin maximal couvert (m, dans le plan).
    pub max: [f32; 2],
    /// Plan utilisé.
    pub plane: MapPlane,
    /// Nombre de sources dessinées.
    pub emitters: usize,
}

fn to_plane(p: Vec3, plane: MapPlane) -> Vec2 {
    match plane {
        MapPlane::Xz => Vec2::new(p.x, p.z),
        MapPlane::Xy => Vec2::new(p.x, p.y),
    }
}

/// Dessine la carte du son du monde. `plane = None` : XZ si la scène utilise `Transform3d`.
///
/// # Errors
/// Message lisible si la scène n'a aucune source, pièce ni obstacle, ou si l'encodage échoue.
pub fn render_audio_map(
    world: &World,
    plane: Option<MapPlane>,
    options: &AudioMapOptions,
) -> Result<AudioMap, String> {
    let plane = plane.unwrap_or_else(|| {
        if world
            .iter_entities()
            .any(|e| e.contains::<se_ecs::Transform3d>())
        {
            MapPlane::Xz
        } else {
            MapPlane::Xy
        }
    });
    let (acoustics, _) = collect_acoustics(world);
    let sources: Vec<Source> = world
        .iter_entities()
        .filter_map(|e| {
            let em = e.get::<AudioEmitter>().filter(|em| em.playing)?;
            let (pos, _) = entity_pose(&e)?;
            Some(emitter_source(em, pos))
        })
        .collect();

    let nowhere = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    let reach = sources.iter().fold(nowhere, |(low, high), s| {
        let p = to_plane(s.position, plane);
        (low.min(p - s.max_distance), high.max(p + s.max_distance))
    });
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut hi = Vec2::splat(f32::NEG_INFINITY);
    let mut grow = |p: Vec2| {
        lo = lo.min(p);
        hi = hi.max(p);
    };
    for z in acoustics.zones() {
        grow(to_plane(z.bounds.center - z.bounds.half, plane));
        grow(to_plane(z.bounds.center + z.bounds.half, plane));
    }
    // Un sol ou un plafond n'est pas un mur : il cacherait toute la carte.
    let walls: Vec<&Obstacle> = acoustics
        .obstacles()
        .iter()
        .filter(|o| {
            plane == MapPlane::Xy || {
                let half = o.block.bounds().half;
                half.y > 0.25 || half.x.min(half.z) < 0.5
            }
        })
        .collect();
    for o in &walls {
        let b = o.block.bounds();
        let (near, far) = (
            to_plane(b.center - b.half, plane),
            to_plane(b.center + b.half, plane),
        );
        if o.explicit {
            grow(near);
            grow(far);
        } else if far.cmpge(reach.0).all() && near.cmple(reach.1).all() {
            // Un mur du décor n'agrandit la carte que là où une source s'entend.
            grow(near.max(reach.0));
            grow(far.min(reach.1));
        }
    }
    for s in &sources {
        grow(to_plane(s.position, plane));
    }
    if !lo.is_finite() || !hi.is_finite() {
        return Err(
            "rien à dessiner : aucune entité AudioEmitter, ReverbZone ni AudioOccluder dans la scène"
                .to_owned(),
        );
    }
    lo -= Vec2::splat(options.margin);
    hi += Vec2::splat(options.margin);
    let extent = (hi - lo).max(Vec2::splat(1.0));
    let mut ppm = options.pixels_per_meter.max(1.0);
    let longest = extent.x.max(extent.y) * ppm;
    if longest > options.max_size as f32 {
        ppm *= options.max_size as f32 / longest;
    }
    let w = ((extent.x * ppm).ceil() as u32).max(1);
    let h = ((extent.y * ppm).ceil() as u32).max(1);

    // Pixel → point du monde (centre du pixel). En 2D, Y monte : l'image est retournée.
    let world_at = |px: u32, py: u32| -> Vec3 {
        let u = lo.x + (px as f32 + 0.5) / ppm;
        match plane {
            MapPlane::Xz => Vec3::new(u, options.ear_height, lo.y + (py as f32 + 0.5) / ppm),
            MapPlane::Xy => Vec3::new(u, hi.y - (py as f32 + 0.5) / ppm, 0.0),
        }
    };
    // Le son est calculé tous les `step` pixels : chercher les passages coûte plus cher.
    let step = CELL.max((w * h / MAX_CELLS).isqrt() + 1);
    let mut img = RgbImage::new(w, h);
    for y in (0..h).step_by(step as usize) {
        for x in (0..w).step_by(step as usize) {
            let p = world_at((x + step / 2).min(w - 1), (y + step / 2).min(h - 1));
            let color = sound_color(&acoustics, &sources, p, plane);
            for py in y..(y + step).min(h) {
                for px in x..(x + step).min(w) {
                    img.put_pixel(px, py, color);
                }
            }
        }
    }
    // Contours des pièces, murs, sources.
    for py in 0..h {
        for px in 0..w {
            let p = world_at(px, py);
            let solid = walls
                .iter()
                .filter(|o| {
                    let mut q = p;
                    if plane == MapPlane::Xz {
                        q.y = o.block.center.y;
                    }
                    o.block.contains(q)
                })
                .map(|o| o.surface.blocked_share())
                .reduce(f32::max);
            if let Some(a) = solid {
                let v = (120.0 + 135.0 * a) as u8;
                img.put_pixel(px, py, Rgb([v, v, v]));
                continue;
            }
            let edge = 1.0 / ppm;
            for z in acoustics.zones() {
                let c = to_plane(z.bounds.center, plane);
                let half = to_plane(z.bounds.half, plane);
                let d = (to_plane(p, plane) - c).abs();
                let inside = d.x <= half.x && d.y <= half.y;
                let on_edge = inside && (half.x - d.x < edge || half.y - d.y < edge);
                if on_edge {
                    img.put_pixel(px, py, Rgb([60, 220, 120]));
                }
            }
        }
    }
    let r = (0.35 * ppm).max(2.0);
    for s in &sources {
        let c = to_plane(s.position, plane);
        let (cx, cy) = match plane {
            MapPlane::Xz => ((c.x - lo.x) * ppm, (c.y - lo.y) * ppm),
            MapPlane::Xy => ((c.x - lo.x) * ppm, (hi.y - c.y) * ppm),
        };
        let ri = r.ceil() as i64;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if (dx * dx + dy * dy) as f32 <= r * r {
                    let (x, y) = (cx as i64 + dx, cy as i64 + dy);
                    if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
                        img.put_pixel(x as u32, y as u32, Rgb([235, 50, 40]));
                    }
                }
            }
        }
    }
    let mut png = Vec::new();
    img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(|e| format!("encodage PNG impossible : {e}"))?;
    Ok(AudioMap {
        png,
        size: [w, h],
        min: lo.to_array(),
        max: hi.to_array(),
        plane,
        emitters: sources.len(),
    })
}

/// Côté d'une case de calcul (pixels), et nombre de cases au plus.
const CELL: u32 = 3;
const MAX_CELLS: u32 = 12_000;

fn sound_color(acoustics: &Acoustics, sources: &[Source], p: Vec3, plane: MapPlane) -> Rgb<u8> {
    let listener = match plane {
        MapPlane::Xz => Listener::new(p, Vec3::X),
        MapPlane::Xy => Listener::flat(p),
    };
    let mut loud = 0.0_f32;
    let mut muffled = 0.0_f32;
    for s in sources {
        let hearing = acoustics.hear(&listener, s);
        loud += hearing.gain;
        let dull = 1.0 - (hearing.cutoff_hz / OPEN_CUTOFF_HZ).clamp(0.0, 1.0);
        muffled = muffled.max(dull * hearing.gain.sqrt());
    }
    let zone = acoustics.zone_at(p);
    let reverb = zone.and_then(|z| z.reverb).map_or(0.03, |r| r.mix);
    let l = loud.clamp(0.0, 1.0).sqrt();
    let clear = l * (1.0 - muffled);
    let r = 255.0 * clear;
    let g = 210.0 * clear + 30.0 * reverb;
    let b = 40.0 + 180.0 * muffled * l + 60.0 * reverb;
    Rgb([r as u8, g.min(255.0) as u8, b.min(255.0) as u8])
}
