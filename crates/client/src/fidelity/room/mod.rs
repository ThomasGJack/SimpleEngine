//! Phase 186 : pièce de référence, de jour et de nuit, face à un calcul fait par un autre
//! logiciel (Cycles) en lux et en candelas : `docs/references-calculees/docs/11_lumiere.md`.
//!
//! - [`measure_points`] : éclairement et luminance aux 37 points de la fiche, par le luxmètre du
//!   moteur ;
//! - [`compare_zones`] : les 576 zones de l'image, lues dans une capture comme la fiche le demande.
//!
//! `zones.csv` et `points.csv` reprennent les colonnes utiles des CSV de la référence.

use std::path::Path;

use anyhow::{Context, Result, bail};
use glam::Vec3;
use se_core::Engine;
use se_ecs::{RenderQuality, RenderSettings};
use se_render::{
    CANDELA_PER_UNIT, Frame3d, HdrImage, ImageData, LightProbe, MeterSettings, OffscreenRenderer,
    RenderError,
};

use crate::view3d::{SceneModels, with_offscreen_frame};

/// Les trois éclairages comparés, dans `assets/scenes/lumiere`.
pub const ROOMS: [&str; 3] = [
    "piece_reference_jour",
    "piece_reference_nuit",
    "piece_reference_nuit_deux_lampes",
];
/// Colonnes et lignes de zones dans l'image.
pub const GRID: (u32, u32) = (32, 18);
/// Un canal à ce niveau ou plus est écrasé par la courbe d'affichage : la zone ne se lit plus.
const WHITE: u8 = 250;
/// Nombres de rebonds donnés par la fiche.
pub const BOUNCES: [u32; 6] = [0, 1, 2, 4, 8, 32];

/// Un point de la fiche et ses valeurs.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// Nom, comme dans la fiche.
    pub name: String,
    /// Place et direction du capteur.
    pub position: Vec3,
    /// Direction vers laquelle il est tourné.
    pub normal: Vec3,
    /// Vu par la caméra de la scène.
    pub seen: bool,
    /// Lux après chacun des rebonds de [`BOUNCES`] ; le premier vient de la géométrie seule.
    pub lux: [f32; 6],
    /// Luminance vers la caméra (cd/m²).
    pub luminance: f32,
}

/// Points de la scène `room`.
///
/// # Errors
/// Scène inconnue.
pub fn points(room: &str) -> Result<Vec<Point>> {
    let mut out = Vec::new();
    for line in rows(include_str!("points.csv"), room) {
        let [name, numbers @ ..] = &line[..] else {
            continue;
        };
        let n = numbers
            .iter()
            .map(|v| v.parse::<f32>())
            .collect::<Result<Vec<_>, _>>()
            .with_context(|| format!("points.csv, {name}"))?;
        let [x, y, z, nx, ny, nz, seen, a, b, c, d, e, f, luminance] = n[..] else {
            bail!("points.csv, {name} : {} nombres au lieu de 14", n.len());
        };
        out.push(Point {
            name: (*name).to_owned(),
            position: Vec3::new(x, y, z),
            normal: Vec3::new(nx, ny, nz),
            seen: seen > 0.5,
            lux: [a, b, c, d, e, f],
            luminance,
        });
    }
    known(room, !out.is_empty())?;
    Ok(out)
}

/// Luminance attendue des 576 zones de `room`, ligne par ligne (cd/m²).
///
/// # Errors
/// Scène inconnue.
pub fn zones(room: &str) -> Result<Vec<f32>> {
    let out = rows(include_str!("zones.csv"), room)
        .map(|line| {
            line.last()
                .copied()
                .unwrap_or_default()
                .parse()
                .context("zones.csv")
        })
        .collect::<Result<Vec<f32>>>()?;
    known(room, out.len() == (GRID.0 * GRID.1) as usize)?;
    Ok(out)
}

fn rows<'a>(text: &'a str, room: &'a str) -> impl Iterator<Item = Vec<&'a str>> {
    text.lines().filter_map(move |line| {
        let mut cells = line.trim_end().split(',');
        (cells.next() == Some(room)).then(|| cells.collect())
    })
}

fn known(room: &str, found: bool) -> Result<()> {
    if !found {
        bail!(
            "pièce de référence « {room} » inconnue ; pièces : {}",
            ROOMS.join(", ")
        );
    }
    Ok(())
}

/// Ouvre la scène `room` et prête son image à `run`.
///
/// # Errors
/// Scène introuvable, erreur GPU, erreur de `run`.
pub fn with_room<T>(
    renderer: &mut OffscreenRenderer,
    assets: &Path,
    room: &str,
    (size, quality): ((u32, u32), RenderQuality),
    run: impl FnOnce(&mut OffscreenRenderer, &Frame3d<'_>) -> Result<T, RenderError>,
) -> Result<T> {
    let set = |s: &mut RenderSettings| s.quality = Some(quality);
    with_room_set(renderer, assets, room, (size, &set), run)
}

/// Change les réglages de rendu d'une scène avant sa photo.
type SetSettings<'a> = &'a dyn Fn(&mut RenderSettings);

/// Comme [`with_room`], après avoir changé les réglages de rendu de la scène par `set`.
///
/// # Errors
/// Scène introuvable, erreur GPU, erreur de `run`.
pub fn with_room_set<T>(
    renderer: &mut OffscreenRenderer,
    assets: &Path,
    room: &str,
    (size, set): ((u32, u32), SetSettings<'_>),
    run: impl FnOnce(&mut OffscreenRenderer, &Frame3d<'_>) -> Result<T, RenderError>,
) -> Result<T> {
    let mut engine = Engine::new(20.0)?;
    let file = super::light::scene_file(assets, room);
    engine
        .load_scene(&file)
        .with_context(|| format!("scène « {} »", file.display()))?;
    let world = &mut engine.world;
    for mut s in world.query::<&mut RenderSettings>().iter_mut(world) {
        set(&mut s);
    }
    let mut models = SceneModels::new(assets.to_path_buf());
    with_offscreen_frame(renderer, size, &mut engine, &mut models, run)
}

/// Un point mesuré par le moteur.
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    /// Ce que dit la fiche.
    pub point: Point,
    /// Lux après chacun des rebonds de [`BOUNCES`].
    pub lux: [f32; 6],
    /// Luminance vers la caméra (cd/m²), si le point se voit.
    pub luminance: Option<f32>,
}

/// Mesure les 37 points de `room` avec le luxmètre du moteur, ou seulement ceux nommés dans `only`,
/// jusqu'à l'erreur type et au nombre de tirages demandés.
///
/// # Errors
/// Scène inconnue, GPU sans ray tracing.
pub fn measure_points(
    renderer: &mut OffscreenRenderer,
    assets: &Path,
    room: &str,
    only: &[String],
    (precision, max_samples): (f32, u32),
) -> Result<Vec<Measured>> {
    let mut points = points(room)?;
    points.retain(|p| only.is_empty() || only.contains(&p.name));
    let nits = CANDELA_PER_UNIT;
    let settings = MeterSettings {
        bounces: &BOUNCES[1..],
        precision,
        max_samples,
    };
    // Un coin de ciel aperçu entre deux planches ne reçoit qu'un tirage sur cent ou moins. La
    // lumière directe seule coûte peu : on en tire bien davantage.
    let straight = MeterSettings {
        bounces: &BOUNCES[..1],
        max_samples: max_samples.saturating_mul(16),
        ..settings
    };
    let look = ((320, 180), RenderQuality::High);
    let (lux, seen) = with_room(renderer, assets, room, look, |r, frame| {
        let on_surface: Vec<_> = points
            .iter()
            .map(|p| LightProbe::Received {
                position: p.position,
                normal: p.normal,
            })
            .collect();
        let from_camera: Vec<_> = points
            .iter()
            .map(|p| LightProbe::Seen {
                position: p.position,
                eye: frame.camera.position,
            })
            .collect();
        let mut lux = r.measure_light(frame, &on_surface, &straight)?;
        lux.extend(r.measure_light(frame, &on_surface, &settings)?);
        let last = MeterSettings {
            bounces: &BOUNCES[5..],
            ..settings
        };
        Ok((lux, r.measure_light(frame, &from_camera, &last)?))
    })?;
    Ok(points
        .into_iter()
        .enumerate()
        .map(|(i, point)| Measured {
            lux: std::array::from_fn(|k| {
                lux.get(k)
                    .and_then(|row| row.get(i))
                    .map_or(0.0, |l| l.value() * nits)
            }),
            luminance: seen
                .first()
                .and_then(|row| row.get(i))
                .filter(|_| point.seen)
                .map(|l| l.value() * nits),
            point,
        })
        .collect())
}

/// Lumière d'une capture au format d'affichage : codage sRGB et courbe ACES défaits, divisée par
/// l'exposition (EV). Une composante écrasée par le blanc devient infinie.
#[must_use]
pub fn undo_display(image: &ImageData, exposure_ev: f32) -> HdrImage {
    let table: [f32; 256] = std::array::from_fn(|v| {
        if v >= usize::from(WHITE) {
            return f32::INFINITY;
        }
        let e = v as f32 / 255.0;
        let y = if e <= 0.040_45 {
            e / 12.92
        } else {
            ((e + 0.055) / 1.055).powf(2.4)
        };
        // Courbe de Narkowicz (`composite.wgsl`) résolue pour l'entrée.
        let (a, b, c) = (2.43 * y - 2.51, 0.59 * y - 0.03, 0.14 * y);
        ((-b - (b * b - 4.0 * a * c).max(0.0).sqrt()) / (2.0 * a)).max(0.0) / exposure_ev.exp2()
    });
    HdrImage {
        width: image.width(),
        height: image.height(),
        pixels: image
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [0, 1, 2].map(|c| table[usize::from(p[c])]))
            .collect(),
    }
}

/// Écart des zones d'une image à la fiche.
#[derive(Debug, Clone, PartialEq)]
pub struct ZoneGap {
    /// Écart de chaque zone (0,05 : 5 % trop clair), ligne par ligne ; `None` : zone blanche.
    pub gaps: Vec<Option<f32>>,
    /// Écart médian, en valeur absolue.
    pub median: f32,
    /// Pire écart, en valeur absolue, et sa zone (colonne, ligne).
    pub worst: (f32, (u32, u32)),
    /// Écart moyen avec son signe : positif, le moteur est trop clair partout.
    pub bias: f32,
}

/// Luminance moyenne de chaque zone, `None` si un pixel y est écrasé.
#[must_use]
pub fn zone_luminance(image: &HdrImage) -> Vec<Option<f32>> {
    let (columns, lines) = GRID;
    let mut out = Vec::with_capacity((columns * lines) as usize);
    for line in 0..lines {
        for column in 0..columns {
            let span = |k: u32, n: u32, size: u32| k * size / n..((k + 1) * size / n).min(size);
            let (mut sum, mut count) = (0.0f64, 0u32);
            for y in span(line, lines, image.height) {
                for x in span(column, columns, image.width) {
                    let [r, g, b] = image.pixels[(y * image.width + x) as usize];
                    sum += f64::from(0.2126 * r + 0.7152 * g + 0.0722 * b);
                    count += 1;
                }
            }
            let mean = (sum / f64::from(count.max(1))) as f32 * CANDELA_PER_UNIT;
            out.push(mean.is_finite().then_some(mean));
        }
    }
    out
}

/// Compare les zones de `image` (lumière avant exposition) à celles de la fiche.
///
/// `skip` : zones à écarter en plus, illisibles dans une autre capture de la même pièce.
///
/// # Errors
/// Scène inconnue.
pub fn compare_zones(room: &str, image: &HdrImage, skip: &[bool]) -> Result<ZoneGap> {
    let expected = zones(room)?;
    let gaps: Vec<Option<f32>> = zone_luminance(image)
        .into_iter()
        .zip(&expected)
        .enumerate()
        .map(|(i, (seen, want))| {
            seen.filter(|_| !skip.get(i).copied().unwrap_or(false))
                .map(|seen| seen / want - 1.0)
        })
        .collect();
    let mut sizes: Vec<f32> = gaps.iter().flatten().map(|g| g.abs()).collect();
    if sizes.is_empty() {
        bail!("aucune zone lisible : image toute blanche");
    }
    sizes.sort_by(f32::total_cmp);
    let worst = gaps
        .iter()
        .enumerate()
        .filter_map(|(i, g)| Some((g.as_ref()?.abs(), i as u32)))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or((0.0, (0, 0)), |(g, i)| (g, (i % GRID.0, i / GRID.0)));
    Ok(ZoneGap {
        median: sizes[sizes.len() / 2],
        worst,
        bias: gaps.iter().flatten().sum::<f32>() / sizes.len() as f32,
        gaps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_is_complete() {
        for room in ROOMS {
            let points = points(room).unwrap();
            assert_eq!(points.len(), 37);
            assert_eq!(zones(room).unwrap().len(), 576);
        }
        let day = points(ROOMS[0]).unwrap();
        assert!((day[0].lux[5] - 1756.0).abs() < 1.0 && (day[0].luminance - 429.0).abs() < 1.0);
        let error = points("piece_inconnue").unwrap_err().to_string();
        assert!(error.contains("piece_reference_jour"), "{error}");
    }

    #[test]
    fn a_capture_gives_back_its_light() {
        // Gris moyen : 0,18 × 2² passe par la courbe ACES puis le codage sRGB, et revient.
        let x: f32 = 0.18 * 4.0;
        let y = x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14);
        let v = ((1.055 * y.powf(1.0 / 2.4) - 0.055) * 255.0).round() as u8;
        let image = ImageData::from_rgba(2, 1, vec![v, v, v, 255, 255, 0, 0, 255]).unwrap();
        let light = undo_display(&image, 2.0);
        assert!((light.pixels[0][0] - 0.18).abs() < 0.002);
        assert!(light.pixels[1][0].is_infinite() && light.pixels[1][1] == 0.0);
    }
}
