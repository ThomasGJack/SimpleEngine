//! Place de chaque plante, déduite de la graine : rien à stocker ni à envoyer.

use se_ecs::{Cohort, Planting};

use crate::{hash, unit};

/// Une plante d'une génération.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plant {
    /// Rang dans sa génération.
    pub index: u32,
    /// Position (X, Z) par rapport au centre de la plantation (m).
    pub at: [f32; 2],
    /// Rotation (radians).
    pub yaw: f32,
    /// Fragilité (0 à 1) : elle meurt quand la part en vie passe dessous.
    pub rank: f32,
    /// Taille par rapport à la moyenne.
    pub size: f32,
}

/// Les plantes d'une génération, vivantes ou non.
#[derive(Debug, Clone, Copy)]
pub struct Places {
    seed: u64,
    count: u32,
    corner: [f32; 2],
    size: [f32; 2],
    columns: u32,
    lines: u32,
    in_rows: bool,
}

impl Places {
    /// Places de la génération `id` (`count` plantes d'espèce `plant`) dans la zone `zone`.
    #[must_use]
    pub fn new(planting: &Planting, zone: usize, plant: u8, id: u16, count: u32) -> Self {
        let grid = planting.grid();
        let size = planting.zone_size();
        let (cx, cz) = (zone % grid[0], zone / grid[0]);
        let corner = [
            cx as f32 * size[0] - planting.area[0] / 2.0,
            cz as f32 * size[1] - planting.area[1] / 2.0,
        ];
        let n = count.max(1) as f32;
        let (columns, lines) = if planting.rows > 0.0 {
            let lines = ((size[1] / planting.rows).round() as u32).max(1);
            (count.div_ceil(lines).max(1), lines)
        } else {
            let columns = ((n * size[0] / size[1]).sqrt().ceil() as u32).max(1);
            (columns, count.div_ceil(columns).max(1))
        };
        Self {
            seed: hash(
                planting.seed,
                zone as u64,
                (u64::from(plant) << 32) | u64::from(id),
            ),
            count,
            corner,
            size,
            columns,
            lines,
            in_rows: planting.rows > 0.0,
        }
    }

    /// Places d'une génération existante.
    #[must_use]
    pub fn of(planting: &Planting, zone: usize, cohort: &Cohort) -> Self {
        Self::new(planting, zone, cohort.plant, cohort.id, cohort.count)
    }

    /// Fragilité de la plante `index`.
    #[must_use]
    pub fn rank(&self, index: u32) -> f32 {
        unit(self.seed, u64::from(index), 1)
    }

    /// La plante `index`.
    #[must_use]
    pub fn get(&self, index: u32) -> Plant {
        let roll = |channel| unit(self.seed, u64::from(index), channel);
        let (column, line) = (index % self.columns, index / self.columns);
        let (jx, jz) = if self.in_rows {
            (0.5 + (roll(2) - 0.5) * 0.3, 0.5 + (roll(3) - 0.5) * 0.12)
        } else {
            (roll(2), roll(3))
        };
        Plant {
            index,
            at: [
                self.corner[0] + (column as f32 + jx) * self.size[0] / self.columns as f32,
                self.corner[1] + (line as f32 + jz) * self.size[1] / self.lines as f32,
            ],
            yaw: roll(4) * std::f32::consts::TAU,
            rank: roll(1),
            size: 0.8 + 0.4 * roll(5),
        }
    }

    /// Toutes les plantes.
    pub fn iter(&self) -> impl Iterator<Item = Plant> + '_ {
        (0..self.count).map(|i| self.get(i))
    }
}

/// Zone qui contient le point (`x`, `z`), relatif au centre de la plantation.
#[must_use]
pub fn zone_at(planting: &Planting, x: f32, z: f32) -> Option<usize> {
    let grid = planting.grid();
    let size = planting.zone_size();
    let (fx, fz) = (
        (x + planting.area[0] / 2.0) / size[0],
        (z + planting.area[1] / 2.0) / size[1],
    );
    let inside = fx >= 0.0 && fz >= 0.0 && fx < grid[0] as f32 && fz < grid[1] as f32;
    inside.then(|| fz as usize * grid[0] + fx as usize)
}

/// Zones qui touchent le disque de centre (`x`, `z`) et de rayon `radius`.
#[must_use]
pub fn zones_near(planting: &Planting, x: f32, z: f32, radius: f32) -> Vec<usize> {
    let grid = planting.grid();
    (0..grid[0] * grid[1])
        .filter(|zone| distance(planting, *zone, x, z) <= radius)
        .collect()
}

/// Distance du point (`x`, `z`), relatif au centre de la plantation, à la zone.
#[must_use]
pub fn distance(planting: &Planting, zone: usize, x: f32, z: f32) -> f32 {
    let grid = planting.grid();
    let size = planting.zone_size();
    let gap = |p: f32, cell: usize, side: usize| {
        let low = cell as f32 * size[side] - planting.area[side] / 2.0;
        (low - p).max(p - low - size[side]).max(0.0)
    };
    gap(x, zone % grid[0], 0).hypot(gap(z, zone / grid[0], 1))
}
