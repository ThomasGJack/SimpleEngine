//! Ce que le temps pose sur la roche : coulures sombres sous les surplombs, mousse à l'ombre du
//! nord, lichen sur les faces éclairées, neige sur les replats.

use glam::{Vec2, Vec3};

use super::{Rock, Subsoil};
use crate::noise::Fbm;
use crate::river::valley::smooth;

/// Peintre d'un pays de roche.
#[derive(Debug, Clone)]
pub struct Paint<'a> {
    /// Sous-sol.
    pub subsoil: &'a Subsoil,
    /// Humidité : 0 désert, 1 montagne ou côte pluvieuse.
    pub wet: f32,
    /// Altitude (m) de la neige.
    pub snow_line: f32,
    /// Niveau de la mer (m) : le pied des falaises est sombre et mouillé.
    pub sea: f32,
    /// Bruit commun.
    pub grain: Fbm,
}

const MOSS: Vec3 = Vec3::new(0.27, 0.33, 0.13);
const LICHEN: Vec3 = Vec3::new(0.66, 0.63, 0.45);
const SNOW: Vec3 = Vec3::new(0.94, 0.95, 0.98);

impl<'a> Paint<'a> {
    /// Peintre d'un sous-sol ; `seed` change les taches.
    #[must_use]
    pub fn new(subsoil: &'a Subsoil, wet: f32, snow_line: f32, sea: f32, seed: u32) -> Self {
        Self {
            subsoil,
            wet,
            snow_line,
            sea,
            grain: Fbm {
                seed: seed ^ 0x9a17,
                octaves: 3,
                frequency: 1.0 / 14.0,
                lacunarity: 2.1,
                gain: 0.5,
            },
        }
    }

    /// Couleur (sRGB) d'une face de normale `n` au point `p`.
    #[must_use]
    pub fn color(&self, p: Vec3, n: Vec3) -> Vec3 {
        self.weathered(
            p,
            n,
            self.subsoil.color_at(p, &self.grain),
            self.subsoil.rock_at(p),
        )
    }

    /// Couleur d'un bloc venu d'ailleurs : sa propre roche, le même temps.
    #[must_use]
    pub fn block(&self, p: Vec3, n: Vec3, rock: Rock, tint: f32) -> Vec3 {
        self.weathered(p, n, Vec3::from(rock.color()) * tint, rock)
    }

    fn weathered(&self, p: Vec3, n: Vec3, fresh: Vec3, rock: Rock) -> Vec3 {
        let flat = Vec2::new(p.x, p.z);
        let spots = self.grain.sample(flat * 1.9 + Vec2::splat(p.y * 0.8));
        let wall = 1.0 - smooth(0.25, 0.6, n.y);
        // L'eau descend tout droit : le motif change dix fois moins vite en hauteur.
        let run = self.grain.sample(flat * 2.6 + Vec2::splat(p.y * 0.05));
        let mut c = fresh * (1.0 - 0.34 * self.wet.max(0.35) * wall * smooth(0.1, 0.45, run));
        // Une face couchée garde la poussière et pâlit.
        c *= 0.93 + 0.12 * n.y.max(0.0);
        if rock != Rock::Sand {
            let sunny = smooth(-0.1, 0.5, n.z) * smooth(-0.1, 0.3, n.y);
            c = c.lerp(
                LICHEN * c.element_sum() / 1.6,
                0.35 * sunny * smooth(0.12, 0.4, spots),
            );
            // Le nord est en −z : la mousse vit à l'ombre, là où l'eau tarde à sécher.
            let shade = smooth(0.15, 0.75, -n.z + n.y * 0.25) * smooth(-0.05, 0.25, n.y);
            let alive = 1.0 - smooth(self.snow_line - 250.0, self.snow_line - 50.0, p.y);
            c = c.lerp(
                MOSS * (1.0 + spots * 0.4),
                (0.3 * self.wet * shade * alive * smooth(-0.15, 0.25, spots)).clamp(0.0, 1.0),
            );
        }
        // Zone battue par les vagues : algues et roche mouillée.
        let tide = 1.0 - smooth(self.sea + 1.0, self.sea + 3.5, p.y + spots);
        c = c.lerp(c * Vec3::new(0.42, 0.45, 0.40), tide * self.wet);
        let snow = smooth(
            self.snow_line - 25.0,
            self.snow_line + 25.0,
            p.y + spots * 40.0,
        ) * smooth(0.62, 0.8, n.y);
        c.lerp(SNOW, snow)
            .clamp(Vec3::splat(0.02), Vec3::splat(0.97))
    }
}
