//! Le pays d'une rivière : une montagne taillée par l'eau, une plaine, la mer.
//!
//! La montagne se soulève pendant que ses ruisseaux la creusent, d'autant plus vite qu'ils
//! drainent un grand bassin et descendent fort (loi de la puissance du courant, résolue d'un
//! coup à chaque pas : Braun et Willett, 2013). Les vallées, leurs branches et leurs crêtes en
//! sortent sans être dessinées.

use glam::Vec2;

use super::drain::{Drainage, around, stride};
use crate::noise::Fbm;
use crate::{Heightmap, Side, TerrainError};

/// Pente d'une plaine alluviale au bord de la mer.
pub const PLAIN: f32 = 0.0028;
/// Pente où un versant de montagne s'éboule.
const TALUS: f32 = 0.78;
/// Pas de creusement.
const STEPS: usize = 70;
/// Points au plus par côté pendant le creusement.
const COARSE: f32 = 420.0;

/// Le pays demandé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Country {
    /// Taille (x, z) en mètres.
    pub size: Vec2,
    /// Écart entre deux points (m).
    pub resolution: f32,
    /// Côté de la mer.
    pub sea: Side,
    /// Altitude de la mer (m).
    pub level: f32,
    /// Hauteur des plus hauts sommets au-dessus de la mer (m).
    pub relief: f32,
    /// Graine.
    pub seed: u32,
}

pub(crate) fn smooth(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Country {
    /// Avancée vers la mer (0 au fond des montagnes, 1 au large) et écart à l'axe (-1 à 1).
    fn place(&self, p: Vec2) -> (f32, f32) {
        let half = self.size * 0.5;
        let down = self.sea.dir();
        let along = (half * down.abs()).dot(Vec2::ONE);
        let across = (half * down.perp().abs()).dot(Vec2::ONE);
        (0.5 + 0.5 * p.dot(down) / along, p.dot(down.perp()) / across)
    }

    /// Longueur de la montagne au large (m).
    fn span(&self) -> f32 {
        (self.size * self.sea.dir().abs()).dot(Vec2::ONE)
    }

    /// Fabrique le relief, sans le lit des rivières.
    ///
    /// # Errors
    /// Taille ou résolution refusée.
    pub fn shape(&self) -> Result<Heightmap, TerrainError> {
        let ratio = (self.size.max_element() / COARSE / self.resolution)
            .ceil()
            .max(1.0);
        let cell = (self.resolution * ratio).min(64.0);
        let mut coarse = Heightmap::flat(self.size, cell, -self.size * 0.5, 0.0)?;
        self.carve(&mut coarse);
        if ratio <= 1.0 {
            return Ok(coarse);
        }
        let mut fine = Heightmap::flat(self.size, self.resolution, -self.size * 0.5, 0.0)?;
        // Ce que la grille grossière ne montre pas : ravines et rochers, sur les pentes seules.
        let grain = Fbm {
            seed: self.seed ^ 0x7e11,
            octaves: 4,
            frequency: 0.35 / cell,
            lacunarity: 2.0,
            gain: 0.5,
        };
        for j in 0..fine.rows() {
            for i in 0..fine.cols() {
                let p = fine.sample_pos(i, j);
                let slope = coarse.slope_at(p.x, p.y);
                let rough = smooth(6.0, 35.0, slope) * cell * 0.3;
                fine.set(i, j, cubic(&coarse, p) + grain.sample(p) * rough);
            }
        }
        Ok(fine)
    }

    #[allow(clippy::too_many_lines)]
    fn carve(&self, map: &mut Heightmap) {
        let (cols, rows, cell) = (map.cols(), map.rows(), map.spacing());
        let count = cols * rows;
        let small = self.size.min_element();
        let wide = Fbm {
            seed: self.seed,
            octaves: 4,
            frequency: 2.2 / small,
            lacunarity: 2.0,
            gain: 0.5,
        };
        let fine = Fbm {
            seed: self.seed ^ 0x51f0,
            octaves: 5,
            frequency: 10.0 / small,
            lacunarity: 2.0,
            gain: 0.6,
        };
        let across = (self.size * self.sea.dir().perp().abs()).dot(Vec2::ONE) * 0.5;
        // La côte et le pied des montagnes ondulent.
        let coast = |p: Vec2| 0.86 + 0.05 * wide.sample(p);
        let mut sea = vec![false; count];
        let mut lift = vec![0.0f32; count];
        let mut z = vec![0.0f32; count];
        let mut shore = vec![0.0f32; count];
        let mut tilt = vec![0.0f32; count];
        for at in 0..count {
            let p = map.sample_pos(at % cols, at / cols);
            let (u, v) = self.place(p);
            let bend = 0.55 * wide.sample(Vec2::new(u * small * 0.6, 7777.0));
            let aside = (v - bend).abs();
            let from = coast(p) - u;
            shore[at] = from * self.span();
            sea[at] = from <= 0.0;
            lift[at] = smooth(0.40, 0.72, from + 0.06 * wide.sample(p * 1.7));
            // Une cuvette douce rassemble les eaux dans une vallée principale.
            z[at] = 0.02 * from + 0.15 * aside + 0.03 * fine.sample(p);
            lift[at] *= (1.0 + 0.5 * wide.sample(p * 2.3) + 0.4 * fine.sample(p))
                * (0.25 + 0.75 * smooth(0.0, 0.7, aside))
                * (1.0 + 0.6 * (1.0 - smooth(0.0, 0.09, u.min((1.0 - v.abs()) * 0.5))));
            // Les bords de la carte sont des crêtes : aucune rivière ne les longe.
            // La plaine penche vers la rivière principale, plus que vers la mer.
            tilt[at] = aside * across * PLAIN * 1.6;
        }
        let edge = |at: usize| sea[at];
        // Unités du calcul : la montagne se soulève de 1 en tout ; l'échelle vient après. Cette
        // force laisse le temps à la dernière crête d'être rejointe par ses ruisseaux.
        let force = 24.0 / STEPS as f32;
        // En haut d'un versant, sans ruisseau, le sol descend quand même : pluie, gel, gravité.
        // Bassin à partir duquel un ruisseau prend le relais (racine, en m).
        let head = (self.relief / 6.0).clamp(cell, small * 0.05);
        for _ in 0..STEPS {
            for (z, up) in z.iter_mut().zip(&lift) {
                *z += *up / STEPS as f32;
            }
            map.data_mut().copy_from_slice(&z);
            let net = Drainage::new(map, edge);
            // Plus haut sommet attendu : l'éboulement se compte dans la bonne échelle.
            let top = net.filled.iter().fold(1e-3f32, |m, h| m.max(*h));
            let steep = TALUS * cell * top / self.relief;
            for at in &net.order {
                let at = *at as usize;
                let to = net.into[at] as usize;
                if to == at || sea[at] {
                    z[at] = 0.0;
                    continue;
                }
                let far = stride(at, to, cols);
                let bite = force * (net.area[at].sqrt() + head) / (cell * far);
                let new = (net.filled[at].min(z[at].max(z[to])) + bite * z[to]) / (1.0 + bite);
                // Un versant trop raide s'éboule jusqu'au plus bas de ses voisins.
                z[at] = around(at, cols, rows)
                    .fold(new, |h, (n, far)| h.min(z[n].max(z[to]) + steep * far));
            }
            soften_slopes(&mut z, cols, rows, 0.35);
        }
        let top = z.iter().fold(1e-3f32, |m, h| m.max(*h));
        let plain = |from: f32| from.max(0.0) * PLAIN;
        for at in 0..count {
            let p = map.sample_pos(at % cols, at / cols);
            let h = if sea[at] {
                // Plage douce, puis fond qui descend.
                (shore[at] * 0.04).max(-14.0)
            } else {
                let mountain = z[at] / top * self.relief;
                0.8 * smooth(0.0, 40.0, shore[at])
                    + mountain
                    + plain(shore[at])
                    + tilt[at] * smooth(0.0, 400.0, shore[at])
                    + 0.5 * fine.sample(p * 2.0) * smooth(20.0, 120.0, shore[at])
            };
            map.data_mut()[at] = self.level + h;
        }
    }
}

/// Le sol rampe sur les versants : chaque point glisse un peu vers la moyenne de ses voisins.
fn soften_slopes(z: &mut [f32], cols: usize, rows: usize, share: f32) {
    let old = z.to_vec();
    for j in 1..rows - 1 {
        for i in 1..cols - 1 {
            let at = j * cols + i;
            let mean = (old[at - 1] + old[at + 1] + old[at - cols] + old[at + cols]) * 0.25;
            z[at] += (mean - old[at]) * share;
        }
    }
}

/// Hauteur lissée par une courbe (Catmull-Rom) : pas de facettes entre deux points éloignés.
pub(crate) fn cubic(map: &Heightmap, p: Vec2) -> f32 {
    let g = map.grid_coords(p.x, p.y);
    let (i, j) = (g.x.floor(), g.y.floor());
    let (tx, ty) = (g.x - i, g.y - j);
    let weights = |t: f32| {
        [
            -0.5 * t + t * t - 0.5 * t * t * t,
            1.0 - 2.5 * t * t + 1.5 * t * t * t,
            0.5 * t + 2.0 * t * t - 1.5 * t * t * t,
            -0.5 * t * t + 0.5 * t * t * t,
        ]
    };
    let (wx, wy) = (weights(tx), weights(ty));
    let mut sum = 0.0;
    for (b, wy) in wy.iter().enumerate() {
        for (a, wx) in wx.iter().enumerate() {
            sum += wx * wy * map.get(i as isize + a as isize - 1, j as isize + b as isize - 1);
        }
    }
    sum
}
