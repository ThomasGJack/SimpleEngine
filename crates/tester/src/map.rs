//! La carte du test : zones visitées, morts, abandons et défauts numérotés.

use image::{Rgb, RgbImage};

use crate::report::Report;
use crate::scenery::Scenery;

const BACK: Rgb<u8> = Rgb([22, 24, 30]);
const DECOR: Rgb<u8> = Rgb([74, 80, 94]);
const DEATH: Rgb<u8> = Rgb([232, 64, 64]);
const QUIT: Rgb<u8> = Rgb([240, 170, 50]);
const MARK: Rgb<u8> = Rgb([255, 255, 255]);
/// Largeur ou hauteur maximale de l'image.
const SIDE: f32 = 900.0;

/// Chiffres 3 × 5, une ligne par rangée de bits.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

struct Sheet {
    image: RgbImage,
    scale: f32,
    left: f32,
    top: f32,
}

impl Sheet {
    fn at(&self, x: f32, y: f32) -> (i32, i32) {
        (
            ((x - self.left) * self.scale) as i32,
            ((y - self.top) * self.scale) as i32,
        )
    }

    fn fill(&mut self, from: (i32, i32), to: (i32, i32), color: Rgb<u8>, strength: f32) {
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        for y in from.1.max(0)..to.1.min(h) {
            for x in from.0.max(0)..to.0.min(w) {
                let pixel = self.image.get_pixel_mut(x as u32, y as u32);
                for (p, c) in pixel.0.iter_mut().zip(color.0) {
                    *p = (f32::from(*p) * (1.0 - strength) + f32::from(c) * strength) as u8;
                }
            }
        }
    }

    fn disc(&mut self, center: (i32, i32), radius: i32, color: Rgb<u8>) {
        for y in -radius..=radius {
            for x in -radius..=radius {
                if x * x + y * y <= radius * radius {
                    let p = (center.0 + x, center.1 + y);
                    self.fill(p, (p.0 + 1, p.1 + 1), color, 1.0);
                }
            }
        }
    }

    fn number(&mut self, center: (i32, i32), number: usize) {
        let digits: Vec<usize> = number
            .to_string()
            .bytes()
            .map(|b| usize::from(b.saturating_sub(b'0')))
            .collect();
        let size = 3;
        let wide = digits.len() as i32 * 4 * size - size;
        self.disc(center, 15, Rgb([10, 10, 12]));
        self.disc(center, 13, Rgb([70, 120, 245]));
        for (i, digit) in digits.iter().enumerate() {
            for (row, bits) in DIGITS[digit % 10].iter().enumerate() {
                for column in 0..3 {
                    if bits & (4 >> column) != 0 {
                        let x = center.0 - wide / 2 + (i as i32 * 4 + column) * size;
                        let y = center.1 - 5 * size / 2 + row as i32 * size;
                        self.fill((x, y), (x + size, y + size), MARK, 1.0);
                    }
                }
            }
        }
    }
}

/// Dessine la carte, vue de côté pour un jeu de plateforme, vue de dessus en 3D.
///
/// # Errors
/// Encodage PNG impossible.
pub fn draw(report: &Report, scenery: &Scenery) -> Result<Vec<u8>, String> {
    let flat = scenery.flat;
    // Écran vers le bas : la hauteur 2D est retournée, la profondeur 3D va déjà vers nous.
    let plane = |p: [f32; 3]| (p[0], if flat { -p[1] } else { p[2] });
    let size = report.zone_size.max(0.1);
    let mut low = plane(scenery.low.to_array());
    let mut high = plane(scenery.high.to_array());
    if low.1 > high.1 {
        std::mem::swap(&mut low.1, &mut high.1);
    }
    let margin = ((high.0 - low.0).max(high.1 - low.1) * 0.04).max(1.0);
    let (left, top) = (low.0 - margin, low.1 - margin);
    let (wide, tall) = (high.0 - low.0 + margin * 2.0, high.1 - low.1 + margin * 2.0);
    let scale = SIDE / wide.max(tall).max(1.0);
    let mut sheet = Sheet {
        image: RgbImage::from_pixel(
            ((wide * scale) as u32).clamp(32, 1000),
            ((tall * scale) as u32).clamp(32, 1000),
            BACK,
        ),
        scale,
        left,
        top,
    };
    let area = (high.0 - low.0) * (high.1 - low.1);
    for thing in &scenery.things {
        let Some(half) = thing.half else {
            continue;
        };
        let (hx, hy) = (half.x, if flat { half.y } else { half.z });
        if thing.solid.is_none() && thing.script.is_none() {
            continue;
        }
        let (x, y) = plane(thing.place.to_array());
        let (from, to) = (sheet.at(x - hx, y - hy), sheet.at(x + hx, y + hy));
        if hx * hy * 4.0 > area * 0.5 {
            // Le grand sol, en léger : on voit ce qui n'a pas été visité.
            sheet.fill(from, to, DECOR, 0.3);
            continue;
        }
        sheet.fill(
            from,
            (to.0.max(from.0 + 2), to.1.max(from.1 + 2)),
            DECOR,
            1.0,
        );
    }
    let most = report
        .zones
        .iter()
        .map(|z| z.traffic.ticks)
        .max()
        .unwrap_or(1)
        .max(2) as f32;
    for zone in &report.zones {
        let corner = zone.cell.map(|c| c as f32 * size);
        let (x, y) = plane(corner);
        let y = if flat { y - size } else { y };
        let heat = (zone.traffic.ticks as f32).ln_1p() / most.ln_1p();
        let color = Rgb([
            (40.0 + heat * 60.0) as u8,
            (130.0 + heat * 100.0) as u8,
            (120.0 + heat * 20.0) as u8,
        ]);
        let (from, to) = (sheet.at(x, y), sheet.at(x + size, y + size));
        sheet.fill(from, to, color, 0.18 + heat * 0.35);
    }
    for zone in &report.zones {
        let center = zone.cell.map(|c| (c as f32 + 0.5) * size);
        let (x, y) = plane(center);
        let at = sheet.at(x, y);
        if zone.traffic.deaths > 0 {
            let radius = 3 + (zone.traffic.deaths as f32).ln_1p() as i32;
            sheet.disc(at, radius, DEATH);
        }
        if zone.traffic.quits > 0 {
            sheet.disc((at.0 + 6, at.1), 4, QUIT);
        }
    }
    let mut taken: Vec<(i32, i32)> = Vec::new();
    for defect in &report.defects {
        let Some(place) = defect.place else {
            continue;
        };
        let (x, y) = plane(place);
        let mut at = sheet.at(x, y);
        let (w, h) = (sheet.image.width() as i32, sheet.image.height() as i32);
        at = (at.0.clamp(16, w - 16), at.1.clamp(16, h - 16));
        // Deux défauts au même endroit se posent côte à côte.
        while taken
            .iter()
            .any(|t| (t.0 - at.0).abs() < 28 && (t.1 - at.1).abs() < 28)
        {
            at.0 += 30;
            if at.0 > w - 16 {
                at = (16, at.1 + 30);
            }
            if at.1 > h - 16 {
                break;
            }
        }
        taken.push(at);
        sheet.number(at, defect.number);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    sheet
        .image
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| format!("carte impossible à écrire : {e}"))?;
    Ok(png.into_inner())
}
