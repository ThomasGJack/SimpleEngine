//! Carte des nuages qui montent, vue de dessus : ce que l'affichage lit au lieu d'une liste.

use glam::DVec2;

use crate::SkyNow;
use crate::clouds::{Cell, smooth};

/// Carré de ciel.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyMap {
    /// Centre (X, Z) en m.
    pub center: DVec2,
    /// Demi-côté (m).
    pub half: f64,
    /// Points par côté.
    pub side: usize,
    /// Par point, rangés par Z puis X : épaisseur du nuage au-dessus de sa base (km), matière
    /// (0 à 1), pluie (mm/h), enclume (0 à 1).
    pub texels: Vec<[f32; 4]>,
}

impl SkyNow<'_> {
    /// Carte de `side` × `side` points autour de `center`, jusqu'à `half` mètres.
    #[must_use]
    pub fn map(&self, center: DVec2, half: f64, side: usize) -> SkyMap {
        let cells = self.cells(center, half * std::f64::consts::SQRT_2);
        self.map_of(&cells, center, half, side)
    }

    /// Même carte, à partir de nuages déjà connus.
    #[must_use]
    pub fn map_of(&self, cells: &[Cell], center: DVec2, half: f64, side: usize) -> SkyMap {
        let mut map = SkyMap {
            center,
            half,
            side,
            texels: vec![[0.0; 4]; side * side],
        };
        for cell in cells {
            map.stamp(cell, self.updrafts.base);
        }
        map
    }
}

impl SkyMap {
    fn stamp(&mut self, cell: &Cell, base: f32) {
        let step = 2.0 * self.half / self.side as f64;
        let corner = self.center - self.half;
        let reach = f64::from(cell.radius) * if cell.anvil > 0.0 { 2.6 } else { 1.35 };
        let last = self.side as i64 - 1;
        let span = |c: f64, low: f64| {
            let a = ((c - reach - low) / step).floor() as i64;
            let b = ((c + reach - low) / step).ceil() as i64;
            (a.max(0), b.min(last))
        };
        let (x0, x1) = span(cell.center.x, corner.x);
        let (z0, z1) = span(cell.center.y, corner.y);
        let thick = (cell.top - base).max(0.0) * 1e-3;
        for z in z0..=z1 {
            for x in x0..=x1 {
                let at = corner + (DVec2::new(x as f64, z as f64) + 0.5) * step;
                let d = cell.edge(at);
                let out = &mut self.texels[z as usize * self.side + x as usize];
                if d < 1.0 {
                    out[0] = out[0].max(thick * (1.0 - d * d).powf(0.6));
                    out[1] = out[1].max(cell.amount * (1.0 - smooth(0.6, 1.0, d)));
                    out[2] += cell.rain_at(at);
                }
                if cell.anvil > 0.0 {
                    out[3] = out[3].max(cell.anvil * (1.0 - smooth(0.4, 1.0, d / 2.6)));
                }
            }
        }
    }
}
