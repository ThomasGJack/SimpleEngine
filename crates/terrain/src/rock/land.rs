//! Les pays de roche : une montagne taillée par ses ruisseaux, un canyon, une côte à falaises, des
//! buttes, des dômes, des dunes. Chaque forme part d'une cause simple (l'eau, la mer, le vent),
//! puis passe par la même usure (`weather`) selon son sous-sol.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use super::weather::{Fallen, collapse, ease_steps, pile, round_off, terrace};
use super::{Rock, SAND_SLOPE, Subsoil};
use crate::noise::{Fbm, Rng};
use crate::river::drain::{Drainage, around, stride};
use crate::river::valley::{cubic, smooth};
use crate::{Heightmap, Side, TerrainError, exact};

/// Forme générale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Landscape {
    /// Montagnes de part et d'autre d'une vallée.
    Peaks,
    /// Plateau entaillé par une rivière.
    Canyon,
    /// Buttes isolées dans une plaine sèche.
    Mesas,
    /// Côte à falaises.
    Coast,
    /// Falaise au milieu des terres.
    Scarp,
    /// Dômes arrondis.
    Domes,
    /// Champ de dunes.
    Dunes,
}

impl Landscape {
    /// Nom français.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Peaks => "vallée de montagne",
            Self::Canyon => "canyon",
            Self::Mesas => "buttes",
            Self::Coast => "côte à falaises",
            Self::Scarp => "falaise",
            Self::Domes => "dômes",
            Self::Dunes => "dunes",
        }
    }
}

/// Le pays demandé.
#[derive(Debug, Clone, PartialEq)]
pub struct RockLand<'a> {
    /// Forme.
    pub landscape: Landscape,
    /// Sous-sol.
    pub subsoil: &'a Subsoil,
    /// Taille (x, z) en mètres.
    pub size: Vec2,
    /// Écart entre deux points (m).
    pub resolution: f32,
    /// Côté de la mer, ou du bas de la falaise.
    pub open: Side,
    /// Altitude de l'eau (m).
    pub level: f32,
    /// Hauteur du relief (m).
    pub relief: f32,
    /// Graine.
    pub seed: u32,
}

/// Points au plus par côté pendant le creusement par l'eau.
const COARSE: f32 = 400.0;
/// Hauteur du sol le plus bas au-dessus de l'eau, loin de la mer (m).
const DRY: f32 = 8.0;

impl RockLand<'_> {
    fn fbm(&self, salt: u32, octaves: u32, length: f32, gain: f32) -> Fbm {
        Fbm {
            seed: self.seed ^ salt,
            octaves,
            frequency: 1.0 / length,
            lacunarity: 2.0,
            gain,
        }
    }

    /// Fabrique le relief et ses éboulis.
    ///
    /// # Errors
    /// Taille ou résolution refusée.
    pub fn shape(&self) -> Result<(Heightmap, Fallen), TerrainError> {
        let mut map = match self.landscape {
            Landscape::Peaks | Landscape::Canyon => self.by_water()?,
            _ => {
                let mut map =
                    Heightmap::flat(self.size, self.resolution, -self.size * 0.5, self.level)?;
                self.fill(&mut map);
                map
            }
        };
        // Les gradins demandent une pente : une dune et un dôme n'en ont pas.
        let steps = match self.landscape {
            Landscape::Peaks => 0.35,
            Landscape::Canyon => 0.95,
            _ => 0.0,
        };
        terrace(&mut map, self.subsoil, steps);
        let mut fallen = collapse(&mut map, self.subsoil);
        if self.landscape == Landscape::Domes {
            round_off(&mut map, (6.0 / self.resolution) as usize + 1, |_| 1.0);
        }
        ease_steps(&mut map);
        let (part, floor) = match self.landscape {
            Landscape::Dunes => (0.0, f32::MIN),
            // La mer emporte presque tout.
            Landscape::Coast => (0.04, self.level - 3.0),
            Landscape::Mesas | Landscape::Scarp => (0.35, f32::MIN),
            _ => (0.5, f32::MIN),
        };
        // Une montagne s'éboule aussi sans falaise : le gel détache un peu de chaque face raide.
        if matches!(
            self.landscape,
            Landscape::Peaks | Landscape::Canyon | Landscape::Domes
        ) {
            let frost = match self.landscape {
                Landscape::Peaks => 5.0,
                Landscape::Domes => 1.0,
                _ => 2.0,
            };
            for (at, fall) in fallen.iter_mut().enumerate() {
                let p = map.sample_pos(at % map.cols(), at / map.cols());
                *fall += frost * smooth(38.0, 60.0, map.slope_at(p.x, p.y));
            }
        }
        let fallen = pile(&mut map, self.subsoil, &fallen, part, floor);
        Ok((map, fallen))
    }

    /// Vallée principale : une ligne sinueuse d'un bord à l'autre, dans le sens de la pente.
    /// Renvoie l'avancée (0 à 1) et l'écart à la rivière (m).
    fn trunk(&self, p: Vec2) -> (f32, f32) {
        let down = self.open.dir();
        let long = (self.size * down.abs()).dot(Vec2::ONE);
        let wide = (self.size * down.perp().abs()).dot(Vec2::ONE);
        let u = 0.5 + p.dot(down) / long;
        let wander = self.fbm(0x7a11, 3, 0.55, 0.5);
        let calm = if self.landscape == Landscape::Canyon {
            0.24
        } else {
            0.13
        };
        let middle = wander.sample(Vec2::new(u, 3.7)) * wide * calm;
        (u, (p.dot(down.perp()) - middle).abs())
    }

    /// Relief creusé par les ruisseaux : ils partent de la vallée principale et remontent.
    fn by_water(&self) -> Result<Heightmap, TerrainError> {
        let ratio = (self.size.max_element() / COARSE / self.resolution)
            .ceil()
            .max(1.0);
        let cell = self.resolution * ratio;
        let mut coarse = Heightmap::flat(self.size, cell, -self.size * 0.5, 0.0)?;
        self.carve(&mut coarse);
        let mut fine = Heightmap::flat(self.size, self.resolution, -self.size * 0.5, 0.0)?;
        let grain = self.fbm(0x7e11, 5, cell * 5.0, 0.55);
        let cols = fine.cols();
        let shape = |at: usize| {
            let p = fine.sample_pos(at % cols, at / cols);
            let rough = smooth(12.0, 40.0, coarse.slope_at(p.x, p.y)) * cell * 1.7;
            cubic(&coarse, p) + grain.sample(p) * rough
        };
        let mut heights = vec![0.0; cols * fine.rows()];
        se_core::par_for_each_mut(&mut heights, cols, |at, h| *h = shape(at));
        fine.data_mut().copy_from_slice(&heights);
        Ok(fine)
    }

    fn carve(&self, map: &mut Heightmap) {
        let (cols, rows, cell) = (map.cols(), map.rows(), map.spacing());
        let count = cols * rows;
        let small = self.size.min_element();
        let canyon = self.landscape == Landscape::Canyon;
        let wide = self.fbm(0, 4, small * 0.45, 0.5);
        let fine = self.fbm(0x51f0, 5, small * 0.1, 0.6);
        // Fond de vallée : plat, habitable.
        let floor = if canyon {
            (self.relief * 0.07).max(cell * 1.5)
        } else {
            (self.relief * 0.16).max(cell * 2.0)
        };
        let mut low = vec![false; count];
        let mut lift = vec![0.0f32; count];
        let mut z = vec![0.0f32; count];
        let mut along = vec![0.0f32; count];
        for at in 0..count {
            let p = map.sample_pos(at % cols, at / cols);
            let (u, aside) = self.trunk(p);
            along[at] = 1.0 - u;
            low[at] = aside < floor * (1.0 + 0.35 * wide.sample(p * 2.0));
            let shape = 1.0 + 0.45 * wide.sample(p) + 0.3 * fine.sample(p);
            if canyon {
                z[at] = if low[at] {
                    0.0
                } else {
                    1.0 + 0.02 * fine.sample(p)
                };
            } else {
                lift[at] = shape * smooth(0.0, small * 0.16, aside).mul_add(0.8, 0.2);
                z[at] = 0.02 * aside / small + 0.02 * fine.sample(p);
            }
        }
        let (steps, force) = if canyon {
            (14, 0.45)
        } else {
            (70, 24.0 / 70.0)
        };
        // Aucun versant ne dépasse ce que sa roche tient. Fissurée ici, massive là : la limite
        // change d'un endroit à l'autre, et les hautes faces nues sont les plus raides.
        let solid = self.fbm(0x50c1, 3, small * 0.16, 0.55);
        let firm: Vec<f32> = (0..count)
            .map(|at| exact::exp(1.3 * solid.sample(map.sample_pos(at % cols, at / cols))))
            .collect();
        let talus = |at: usize, high: f32| {
            if canyon {
                4.0
            } else {
                (0.40 + 0.53 * high) * firm[at]
            }
        };
        let head = (self.relief / 6.0).clamp(cell, small * 0.05);
        // Une roche dure se creuse moins vite.
        let soft: Vec<f32> = (self.subsoil.beds.iter())
            .map(|b| match b.rock {
                Rock::Granite | Rock::Basalt => 0.7,
                Rock::Limestone | Rock::Sandstone => 1.0,
                Rock::Chalk => 1.25,
                Rock::Shale => 1.7,
                Rock::Sand => 3.0,
            })
            .collect();
        let rises: Vec<f32> = (0..count)
            .map(|at| self.subsoil.rise(map.sample_pos(at % cols, at / cols)))
            .collect();
        for _ in 0..steps {
            for (z, up) in z.iter_mut().zip(&lift) {
                *z += *up / steps as f32;
            }
            map.data_mut().copy_from_slice(&z);
            let net = Drainage::new(map, |at| low[at]);
            let top = net.filled.iter().fold(1e-3f32, |m, h| m.max(*h));
            let steep = cell * top / self.relief;
            for at in &net.order {
                let at = *at as usize;
                let to = net.into[at] as usize;
                if low[at] || to == at {
                    if low[at] {
                        z[at] = 0.0;
                    }
                    continue;
                }
                let real = z[at] / top * self.relief + self.level + DRY;
                let ease = soft[self.subsoil.bed_at(real - rises[at]).0];
                let far = stride(at, to, cols);
                let bite = force * ease * (net.area[at].sqrt() + head) / (cell * far);
                let new = (net.filled[at].min(z[at].max(z[to])) + bite * z[to]) / (1.0 + bite);
                let steep = steep * talus(at, z[at] / top);
                z[at] = around(at, cols, rows)
                    .fold(new, |h, (n, far)| h.min(z[n].max(z[to]) + steep * far));
            }
        }
        let top = z.iter().fold(1e-3f32, |m, h| m.max(*h));
        for at in 0..count {
            let p = map.sample_pos(at % cols, at / cols);
            // Un plateau ondule.
            let swell = if canyon { self.relief * 0.09 } else { 0.0 };
            // Le fond de la vallée descend vers l'aval, sans piège à eau.
            let bottom = DRY + along[at] * small * 0.012;
            map.data_mut()[at] = self.level
                + bottom
                + z[at] / top * (self.relief + swell * fine.sample(p * 1.3))
                + 0.4 * fine.sample(p * 3.0);
        }
    }

    fn fill(&self, map: &mut Heightmap) {
        let small = self.size.min_element();
        let wide = self.fbm(0, 4, small * 0.4, 0.5);
        let edge = self.fbm(0xed6e, 5, (self.relief * 6.0).min(small * 0.5), 0.55);
        // Éperons et couloirs : les fissures découpent la paroi de haut en bas.
        let rib = self.fbm(0x71b5, 4, 70.0, 0.62);
        let soft = self.fbm(0x50f7, 4, 180.0, 0.5);
        let mounts = self.mounts();
        for at in 0..map.data().len() {
            let p = map.sample_pos(at % map.cols(), at / map.cols());
            map.data_mut()[at] = self.level
                + match self.landscape {
                    Landscape::Dunes => DRY + self.dune(p, &wide),
                    Landscape::Domes => {
                        let ground = DRY + 6.0 * soft.sample(p) + 10.0 * wide.sample(p);
                        mounts.iter().fold(ground, |h, m| {
                            let q = p - m.at;
                            let r = Vec2::new(q.dot(m.long), q.dot(m.long.perp()) * 1.5).length();
                            let r = r / m.radius * (1.0 + 0.12 * edge.sample(p));
                            if r >= 1.0 {
                                return h;
                            }
                            // Dalles qui s'écaillent : de larges marches douces.
                            let dome = exact::pow(1.0 - r * r, 0.62) * m.height;
                            let slab = 9.0;
                            let part = dome / slab;
                            let step = (part.floor() + smooth(0.55, 1.0, part.fract())) * slab;
                            h.max(ground + dome * 0.8 + step * 0.2)
                        })
                    }
                    Landscape::Mesas => {
                        let ground = DRY + 5.0 * soft.sample(p) + 8.0 * wide.sample(p);
                        let mut out = ground;
                        for m in &mounts {
                            let q = p - m.at;
                            let r = Vec2::new(q.dot(m.long), q.dot(m.long.perp()) * 1.6).length();
                            let shore = m.radius * (1.0 + 0.35 * edge.sample(p * 1.3))
                                + rib.sample(p) * (self.relief * 0.12).min(16.0);
                            if r < shore {
                                out = out.max(DRY + m.height + 2.0 * soft.sample(p));
                            }
                        }
                        out
                    }
                    _ => self.brink(p, (&wide, &edge, &soft, &rib), &mounts),
                };
        }
    }

    /// Falaise : un plateau d'un côté, la mer ou la plaine de l'autre.
    fn brink(
        &self,
        p: Vec2,
        (wide, edge, soft, rib): (&Fbm, &Fbm, &Fbm, &Fbm),
        stacks: &[Mount],
    ) -> f32 {
        let down = self.open.dir();
        let half = (self.size * down.abs()).dot(Vec2::ONE) * 0.5;
        let sea = self.landscape == Landscape::Coast;
        // Caps et criques.
        let from = -p.dot(down)
            + half * 0.12
            + (wide.sample(p * 1.3) * 0.16 + edge.sample(p) * 0.07) * half
            + (rib.sample(p) * 0.5 - rib.ridged(p * 0.6) * 0.35) * (self.relief * 0.4).min(30.0);
        let top = self.relief * (1.0 + 0.10 * wide.sample(p * 0.8))
            + 5.0 * soft.sample(p)
            + from.max(0.0) * 0.02;
        let foot = if sea {
            // Une plate-forme que la mer a rabotée, puis le fond qui descend.
            1.6 + (from * 0.02).max(-14.0) + 0.7 * soft.sample(p * 4.0)
        } else {
            DRY + 4.0 * soft.sample(p) + 6.0 * wide.sample(p) - from.min(0.0) * -0.01
        };
        if from > 0.0 {
            return top;
        }
        let stack = (stacks.iter())
            .find(|s| sea && s.at.distance(p) < s.radius * (1.0 + 0.3 * edge.sample(p * 5.0)));
        stack.map_or(foot, |s| s.height)
    }

    /// Dunes : le vent monte une pente douce, le sable retombe de l'autre côté.
    fn dune(&self, p: Vec2, wide: &Fbm) -> f32 {
        let wind = -self.open.dir();
        let across = wind.perp();
        // Une grande dune fait dix fois sa hauteur de long.
        let row = |height: f32, turn: f32, salt: f32| {
            let long = height * 9.0;
            let toward = wind.rotate(Vec2::new(exact::cos(turn), exact::sin(turn)));
            let bend = wide.sample(p * (small_scale(long)) + Vec2::splat(salt)) * long * 0.9;
            let phase = ((p.dot(toward) + bend) / long).rem_euclid(1.0);
            let side = p.dot(across) / (long * 2.2);
            let crest =
                0.65 + 0.45 * wide.sample(Vec2::new(side + salt, p.dot(toward) / long * 0.3));
            // Face au vent sur 78 % du chemin, l'autre glisse à la pente du sable sec.
            let lee = (1.0 / 9.0 / SAND_SLOPE).clamp(0.05, 0.4) * 1.25;
            let up = if phase < 1.0 - lee {
                exact::pow(phase / (1.0 - lee), 1.35)
            } else {
                1.0 - (phase - (1.0 - lee)) / lee
            };
            up * height * crest.max(0.1)
        };
        let big = row(self.relief * 0.62, 0.0, 11.3);
        let mid = row(self.relief * 0.22, 0.5, 47.9);
        let small = row((self.relief * 0.04).clamp(1.0, 7.0), -0.25, 83.1);
        big + mid + small
    }

    /// Dômes, buttes ou aiguilles, au hasard de la graine.
    fn mounts(&self) -> Vec<Mount> {
        let mut rng = Rng::new(u64::from(self.seed) ^ 0x0070_u64);
        let half = self.size * 0.5;
        let small = self.size.min_element();
        let down = self.open.dir();
        let count = match self.landscape {
            Landscape::Domes => 9,
            Landscape::Mesas => 8,
            Landscape::Coast => 4,
            _ => 0,
        };
        (0..count)
            .map(|k| {
                let share = 1.0 - 0.75 * k as f32 / count as f32;
                let spot = Vec2::new(rng.next_f32() - 0.5, rng.next_f32() - 0.5);
                let turn = rng.next_f32() * std::f32::consts::PI;
                let turn = Vec2::new(exact::cos(turn), exact::sin(turn));
                match self.landscape {
                    Landscape::Coast => {
                        // Aiguilles laissées par la falaise qui recule.
                        let out = small * (0.10 + 0.07 * rng.next_f32());
                        Mount {
                            at: spot * half * 1.4 * down.perp().abs() + down * out,
                            long: turn,
                            radius: self.relief * (0.12 + 0.12 * rng.next_f32()),
                            height: self.relief * (0.45 + 0.4 * rng.next_f32()),
                        }
                    }
                    Landscape::Mesas => Mount {
                        at: spot * half * 1.7,
                        long: turn,
                        radius: (self.relief * (0.5 + 2.2 * rng.next_f32() * share))
                            .min(small * 0.22),
                        height: self.relief * (0.75 + 0.25 * rng.next_f32()),
                    },
                    _ => {
                        let height = self.relief * share;
                        Mount {
                            at: spot * half * if k == 0 { 0.5 } else { 1.7 },
                            long: turn,
                            radius: height * (1.0 + 0.6 * rng.next_f32()),
                            height,
                        }
                    }
                }
            })
            .collect()
    }
}

/// Le bruit large suit la longueur de la dune.
fn small_scale(long: f32) -> f32 {
    (900.0 / long).clamp(0.5, 12.0)
}

struct Mount {
    at: Vec2,
    long: Vec2,
    radius: f32,
    height: f32,
}
