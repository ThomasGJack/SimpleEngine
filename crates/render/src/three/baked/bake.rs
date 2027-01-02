//! Déroulé du calcul : quels points mesurer, où affiner, et le rangement final. Rien ici ne touche
//! la carte graphique : [`Baker`] demande des mesures ([`Baker::next`]) et reçoit les réponses
//! ([`Baker::accept`]), d'une traite ou quelques-unes par image.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use glam::{DVec3, IVec3, UVec3, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use super::surfaces::{Spot, TileKey, spot, tiles_of};
use super::{
    AIR_TEXELS, AirGrid, BakeStats, BakedLight, ENTRIES, LightKey, MOST, SIDE, Solids, WIDTH,
    packed, packed_whole,
};
use crate::three::reference::meter::{self, LightProbe, ProbeLight};

/// Mesures par demande.
const BATCH: usize = meter::MAX_PROBES;
/// Niveau le plus fin d'une tuile : 33 × 33 texels, un tous les 3 cm avec un voxel de 25 cm.
const FINEST: u32 = 5;
/// Part de rayons dans la matière au-delà de laquelle un point de surface est enfoui. Posé juste sur
/// la face d'un mur, il voit la moitié du dedans : ce n'est pas une place où mesurer.
const BURIED: f32 = 0.05;
/// Cases de la grille au plus.
const MOST_BRICKS: f32 = 500_000.0;

/// Réglages du calcul.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BakeSettings {
    /// Rebonds suivis.
    pub bounces: u32,
    /// Erreur type visée pour chaque point (0,015 : 1,5 %).
    pub precision: f32,
    /// Écart accepté entre la lumière mesurée et celle que rend la tuile, avant d'affiner.
    pub tolerance: f32,
    /// Finesse des tuiles là où la lumière change vite, de 1 à 5 : chaque cran double les points
    /// (4 : un tous les 6 cm avec un voxel de 25 cm).
    pub detail: u32,
    /// Côté d'un voxel (m) ; 0 : choisi selon la taille de la scène, 25 cm au plus fin.
    pub voxel: f32,
    /// Mémoire visée au plus (Mo).
    pub max_megabytes: f32,
    /// Points dans l'air au plus, pour ce qui bouge.
    pub air_points: u32,
}

impl Default for BakeSettings {
    fn default() -> Self {
        Self {
            // Dans une pièce claire éclairée par une fenêtre, s'arrêter à 5 rebonds perd la moitié de la
            // lumière des murs du fond, et à 8 encore le quart.
            bounces: 24,
            precision: 0.015,
            tolerance: 0.06,
            detail: 4,
            voxel: 0.0,
            max_megabytes: 16.0,
            air_points: 6000,
        }
    }
}

/// Mesures demandées par [`Baker::next`].
#[derive(Debug, Clone, PartialEq)]
pub struct BakeRequest {
    /// Points à mesurer, depuis l'origine du décor ([`Solids::new`]).
    pub probes: Vec<LightProbe>,
    /// Vrai : un seul envoi suffit, la mesure dit seulement ce qui entoure les points.
    pub rough: bool,
}

/// Où en est un calcul.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BakeProgress {
    /// De 0 à 1.
    pub done: f32,
    /// Points mesurés.
    pub points: u32,
    /// Tuiles de surface.
    pub tiles: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Known {
    /// Pas encore mesuré.
    No,
    /// Dans un objet : personne ne le voit.
    Buried,
    Light(Vec3),
}

struct Point {
    at: Vec3,
    normal: Vec3,
    known: Known,
}

/// Texel d'une tuile en cours.
#[derive(Clone, Copy)]
enum Texel {
    /// Point mesuré (son numéro) et sa place dans la tuile.
    Measured(u32, Vec2),
    /// Repris du niveau d'avant.
    Kept,
    /// Aucune surface.
    Empty,
}

struct Tile {
    key: TileKey,
    triangles: Vec<u32>,
    level: u32,
    texels: Vec<Texel>,
    /// Lumière de chaque texel du niveau en cours ; `None` : enfoui ou vide.
    known: Vec<Option<Vec3>>,
    /// La même, trous comblés.
    filled: Vec<Vec3>,
    /// Cases à affiner.
    flagged: Vec<bool>,
    /// Ce qui sera rangé : niveau et lumière.
    kept: Option<(u32, Vec<Vec3>)>,
    done: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Points enfouis des surfaces, au niveau donné.
    Around(u32),
    /// Lumière des surfaces.
    Light(u32),
    /// Distances libres autour des points dans l'air.
    Reach,
    /// Lumière des points dans l'air.
    Air,
    Over,
}

/// Calcul en cours.
pub struct Baker {
    solids: Solids,
    settings: BakeSettings,
    corner: Vec3,
    voxel: f32,
    bricks: UVec3,
    tiles: Vec<Tile>,
    points: Vec<Point>,
    index: HashMap<[i32; 6], u32>,
    stage: Stage,
    /// Points à mesurer à cette étape, et combien l'ont été.
    wanted: Vec<u32>,
    cursor: usize,
    asked: usize,
    air: AirGrid,
    reach: Vec<f32>,
    alive: Vec<bool>,
    air_light: Vec<Vec3>,
    measured: u32,
}

const AXES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

impl Baker {
    /// Prépare le calcul de `solids`.
    ///
    /// # Errors
    /// Décor sans aucune surface.
    pub fn new(solids: Solids, settings: BakeSettings) -> Result<Self, String> {
        if solids.is_empty() {
            return Err(
                "aucun décor immobile à éclairer : il faut au moins un modèle 3D qui ne bouge pas"
                    .to_owned(),
            );
        }
        let (low, high) = solids.bounds();
        let size = high - low;
        let budget = settings.max_megabytes.clamp(0.5, 120.0) * 1e6 / 4.0;
        let tiles_at_most = budget / 20.0;
        let mut voxel = if settings.voxel > 0.0 {
            settings.voxel.clamp(0.05, 16.0)
        } else {
            0.25
        };
        let (mut corner, mut bricks, mut list);
        loop {
            let side = voxel * SIDE as f32;
            // Coin calé sur le monde : deux calculs d'un décor agrandi gardent les mêmes briques.
            let world = solids.origin + low.as_dvec3();
            let snapped = (world / f64::from(side) - 0.01).floor() * f64::from(side);
            corner = (snapped - solids.origin).as_vec3();
            let count = ((high - corner) / side + 0.5).ceil().max(Vec3::ONE);
            bricks = count.as_uvec3();
            let fits = count.element_product() < MOST_BRICKS
                && solids.area() / (side * side) < tiles_at_most * 2.0;
            if fits {
                list = tiles_of(&solids, corner, voxel);
                if (list.len() as f32) < tiles_at_most {
                    break;
                }
            }
            voxel *= 2.0;
        }
        let tiles = std::mem::take(&mut list)
            .into_iter()
            .map(|(key, triangles)| Tile {
                key,
                triangles,
                level: 0,
                texels: Vec::new(),
                known: Vec::new(),
                filled: Vec::new(),
                flagged: vec![true],
                kept: None,
                done: false,
            })
            .collect();
        let room = size + Vec3::new(0.0, 2.0, 0.0);
        let most = settings.air_points.clamp(8, 100_000) as f32;
        let mut spacing = (room.max(Vec3::ONE).element_product() / most)
            .cbrt()
            .max(1.0);
        let counts = loop {
            let c = (room / spacing).ceil().max(Vec3::ONE) + 1.0;
            if c.element_product() <= most.max(8.0) {
                break c.as_uvec3();
            }
            spacing *= 1.1;
        };
        let spare = (counts.as_vec3() - 1.0) * spacing - room;
        let air = AirGrid {
            // Loin des hauteurs rondes, où sont posés les sols.
            start: (low - corner - spare * 0.5 + Vec3::new(0.0, 0.31, 0.0)).to_array(),
            spacing,
            counts: counts.to_array(),
            first: 0,
        };
        let count = counts.element_product() as usize;
        let mut baker = Self {
            solids,
            settings,
            corner,
            voxel,
            bricks,
            tiles,
            points: Vec::new(),
            index: HashMap::new(),
            stage: Stage::Around(1),
            wanted: Vec::new(),
            cursor: 0,
            asked: 0,
            air,
            reach: vec![0.0; count * 6],
            alive: vec![false; count],
            air_light: vec![Vec3::ZERO; count * 6],
            measured: 0,
        };
        baker.refine(1);
        Ok(baker)
    }

    /// Point d'où sont mesurées les positions des demandes.
    #[must_use]
    pub fn origin(&self) -> DVec3 {
        self.solids.origin
    }

    /// Réglages.
    #[must_use]
    pub fn settings(&self) -> &BakeSettings {
        &self.settings
    }

    /// Où en est le calcul.
    #[must_use]
    pub fn progress(&self) -> BakeProgress {
        let (start, span) = match self.stage {
            Stage::Around(1) => (0.0, 0.02),
            Stage::Light(1) => (0.02, 0.18),
            Stage::Around(2) => (0.2, 0.02),
            Stage::Light(2) => (0.22, 0.28),
            Stage::Around(l) => (0.5 + 0.1 * (l as f32 - 3.0), 0.01),
            Stage::Light(l) => (0.51 + 0.1 * (l as f32 - 3.0), 0.09),
            Stage::Reach => (0.8, 0.02),
            Stage::Air => (0.82, 0.18),
            Stage::Over => (1.0, 0.0),
        };
        let part = self.cursor as f32 / self.wanted.len().max(1) as f32;
        BakeProgress {
            done: start + span * part.min(1.0),
            points: self.measured,
            tiles: self.tiles.len() as u32,
        }
    }

    /// Prochaines mesures, ou `None` quand tout est connu. La réponse va à [`Self::accept`].
    pub fn next_batch(&mut self) -> Option<BakeRequest> {
        while self.cursor >= self.wanted.len() {
            if self.stage == Stage::Over {
                return None;
            }
            self.advance();
        }
        let end = (self.cursor + BATCH).min(self.wanted.len());
        self.asked = end - self.cursor;
        let some = &self.wanted[self.cursor..end];
        let probes = some
            .iter()
            .map(|&i| match self.stage {
                Stage::Around(_) => {
                    let p = &self.points[i as usize];
                    LightProbe::Around {
                        position: p.at,
                        normal: p.normal,
                    }
                }
                Stage::Light(_) => {
                    let p = &self.points[i as usize];
                    LightProbe::Bounced {
                        position: p.at,
                        normal: p.normal,
                    }
                }
                Stage::Reach | Stage::Over => LightProbe::Around {
                    position: self.air_place(i / 6),
                    normal: AXES[i as usize % 6],
                },
                Stage::Air => LightProbe::Bounced {
                    position: self.air_place(i / 6),
                    normal: AXES[i as usize % 6],
                },
            })
            .collect();
        Some(BakeRequest {
            probes,
            rough: matches!(self.stage, Stage::Around(_) | Stage::Reach),
        })
    }

    /// Réponses à la dernière demande, dans le même ordre.
    pub fn accept(&mut self, lights: &[ProbeLight]) {
        for (k, light) in lights.iter().take(self.asked).enumerate() {
            let i = self.wanted[self.cursor + k] as usize;
            let c = Vec3::from(light.color).max(Vec3::ZERO);
            let c = if c.is_finite() { c } else { Vec3::ZERO };
            match self.stage {
                Stage::Around(_) => {
                    if c.x > BURIED {
                        self.points[i].known = Known::Buried;
                    }
                }
                Stage::Light(_) => {
                    self.points[i].known = Known::Light(c);
                    self.measured += 1;
                }
                Stage::Reach => {
                    self.reach[i] = if c.x > 0.5 {
                        -1.0
                    } else {
                        c.y.powf(0.125) * meter::REACH
                    };
                }
                Stage::Air => {
                    self.air_light[i] = c;
                    self.measured += 1;
                }
                Stage::Over => {}
            }
        }
        self.cursor += self.asked;
        self.asked = 0;
    }

    fn finest(&self) -> u32 {
        self.settings.detail.clamp(1, FINEST)
    }

    fn air_place(&self, i: u32) -> Vec3 {
        let [x, y, z] = self.air.counts;
        let c = UVec3::new(i % x, i / (x * z) % y, i / x % z);
        self.corner + Vec3::from(self.air.start) + c.as_vec3() * self.air.spacing
    }

    /// Passe à l'étape suivante.
    fn advance(&mut self) {
        self.cursor = 0;
        match self.stage {
            Stage::Around(level) => {
                self.wanted
                    .retain(|&i| self.points[i as usize].known == Known::No);
                self.stage = Stage::Light(level);
            }
            Stage::Light(level) => {
                self.learn();
                if level < self.finest() && self.tiles.iter().any(|t| !t.done) {
                    self.stage = Stage::Around(level + 1);
                    self.refine(level + 1);
                } else {
                    self.stage = Stage::Reach;
                    self.wanted = (0..self.reach.len() as u32).collect();
                }
            }
            Stage::Reach => {
                for (alive, reach) in self.alive.iter_mut().zip(self.reach.as_chunks_mut::<6>().0) {
                    *alive = reach.iter().filter(|r| **r < 0.0).count() < 4;
                    for r in reach {
                        *r = if *alive { r.max(0.0) } else { 0.0 };
                    }
                }
                self.wanted = (0..self.reach.len() as u32)
                    .filter(|i| self.alive[*i as usize / 6])
                    .collect();
                self.stage = Stage::Air;
            }
            Stage::Air | Stage::Over => {
                self.wanted.clear();
                self.stage = Stage::Over;
            }
        }
    }

    fn point(&mut self, s: &Spot) -> u32 {
        let p = (s.at * 1000.0).round().as_ivec3();
        let n = (s.normal * 50.0).round().as_ivec3();
        let key = [p.x, p.y, p.z, n.x, n.y, n.z];
        *self.index.entry(key).or_insert_with(|| {
            self.points.push(Point {
                at: s.at,
                normal: s.normal,
                known: Known::No,
            });
            self.points.len() as u32 - 1
        })
    }

    /// Place les points du niveau `level` dans les tuiles à affiner.
    fn refine(&mut self, level: u32) {
        let mut tiles = std::mem::take(&mut self.tiles);
        let n = (1_usize << level) + 1;
        let mut wanted = Vec::new();
        for tile in tiles.iter_mut().filter(|t| !t.done) {
            let mut texels = Vec::with_capacity(n * n);
            for j in 0..n {
                for i in 0..n {
                    let old = level > 1 && i % 2 == 0 && j % 2 == 0;
                    if old || !(level == 1 || tile.touches_flag(i, j, n)) {
                        texels.push(Texel::Kept);
                        continue;
                    }
                    let uv = Vec2::new(i as f32, j as f32) / (n - 1) as f32;
                    let grid = (self.corner, self.voxel);
                    texels.push(
                        match spot(&self.solids, &tile.triangles, tile.key, grid, uv) {
                            Some(s) => {
                                let point = self.point(&s);
                                if self.points[point as usize].known == Known::No {
                                    wanted.push(point);
                                }
                                Texel::Measured(point, s.uv)
                            }
                            None => Texel::Empty,
                        },
                    );
                }
            }
            tile.texels = texels;
            tile.level = level;
        }
        wanted.sort_unstable();
        wanted.dedup();
        self.wanted = wanted;
        self.cursor = 0;
        self.tiles = tiles;
    }

    /// Range les mesures dans les tuiles et décide où affiner.
    fn learn(&mut self) {
        // Une lumière très faible devant le reste de la scène n'a pas à être fine.
        let mut all: Vec<f32> = (self.points.iter())
            .filter_map(|p| match p.known {
                Known::Light(l) => Some(l.max_element()),
                _ => None,
            })
            .collect();
        let middle = all.len() / 2;
        let faint = if all.is_empty() {
            1e-6
        } else {
            *all.select_nth_unstable_by(middle, f32::total_cmp).1 * 0.1 + 1e-6
        };
        for tile in self.tiles.iter_mut().filter(|t| !t.done) {
            tile.learn(&self.points, faint, self.settings.tolerance);
        }
    }

    /// Range la lumière, une fois toutes les mesures faites.
    #[must_use]
    pub fn finish(self, key: LightKey) -> BakedLight {
        let mut tiles: BTreeMap<TileKey, (u32, Vec<Vec3>)> = (self.tiles.into_iter())
            .filter_map(|t| Some((t.key, t.kept?)))
            .collect();
        sew(&mut tiles);
        let air_top = self.air_light.iter().map(|l| l.max_element());
        let top = (tiles.values().flat_map(|(_, l)| l))
            .map(|l| l.max_element())
            .chain(air_top)
            .fold(0.0, f32::max);
        let scale = (top / MOST).max(1.0);

        let bricks = self.bricks;
        let cells = bricks.element_product();
        let cell = |b: IVec3| b.x as u32 + (b.z as u32 + b.y as u32 * bricks.z) * bricks.x;
        let mut texels = vec![0_u32; cells as usize];
        for key in tiles.keys() {
            let at = cell(key.brick()) as usize;
            if texels[at] == 0 {
                texels[at] = packed_whole(texels.len() as u32);
                texels.resize(texels.len() + ENTRIES as usize, 0);
            }
        }
        let row = |t: &mut Vec<u32>| {
            let rows = (t.len() as u32).div_ceil(WIDTH);
            t.resize((rows * WIDTH) as usize, 0);
            rows
        };
        for level in 0..=FINEST {
            let side = (1_u32 << level) + 1;
            let mut x = WIDTH;
            let mut y = 0;
            for (key, (_, light)) in tiles.iter().filter(|(_, (l, _))| *l == level) {
                if x + side > WIDTH {
                    y = row(&mut texels);
                    texels.resize(texels.len() + (side * WIDTH) as usize, 0);
                    x = 0;
                }
                for (i, l) in light.iter().enumerate() {
                    let (dx, dy) = (i as u32 % side, i as u32 / side);
                    texels[(x + dx + (y + dy) * WIDTH) as usize] = packed(*l / scale);
                }
                let block = super::whole(texels[cell(key.brick()) as usize]);
                texels[(block + key.entry()) as usize] =
                    packed_whole(x | (y << 11) | (level << 24));
                x += side;
            }
        }
        let first = row(&mut texels) * WIDTH;
        for (light, reach) in self
            .air_light
            .as_chunks::<6>()
            .0
            .iter()
            .zip(self.reach.as_chunks::<6>().0)
        {
            texels.extend(light.iter().map(|l| packed(*l / scale)));
            texels.push(packed(Vec3::new(reach[0], reach[2], reach[4])));
            texels.push(packed(Vec3::new(reach[1], reach[3], reach[5])));
        }
        debug_assert_eq!(AIR_TEXELS, 8);
        row(&mut texels);
        let side = self.voxel * SIDE as f32;
        let mut out = BakedLight {
            corner: self.solids.origin + self.corner.as_dvec3(),
            voxel: self.voxel,
            bricks,
            air: AirGrid { first, ..self.air },
            scale,
            texels,
            id: 0,
            key,
            stats: BakeStats {
                tiles: tiles.len() as u32,
                points: self.measured,
                air_points: self.alive.iter().filter(|a| **a).count() as u32,
                area: tiles.len() as f32 * side * side,
            },
        };
        out.stamp();
        out
    }
}

impl BakedLight {
    /// Calcule l'empreinte du contenu.
    pub(super) fn stamp(&mut self) {
        let mut h = DefaultHasher::new();
        self.texels.hash(&mut h);
        self.scale.to_bits().hash(&mut h);
        self.voxel.to_bits().hash(&mut h);
        self.corner.to_array().map(f64::to_bits).hash(&mut h);
        self.id = h.finish();
    }
}

impl Tile {
    /// Vrai si le texel (`i`, `j`) du niveau suivant est au bord ou au milieu d'une case à affiner.
    fn touches_flag(&self, i: usize, j: usize, n: usize) -> bool {
        let cells = (n - 1) / 2;
        let near = |k: usize| {
            let c = k / 2;
            // Un texel pair est sur la limite de deux cases.
            let low = if k.is_multiple_of(2) {
                c.saturating_sub(1)
            } else {
                c
            };
            low..=c.min(cells - 1)
        };
        near(j).any(|y| near(i).any(|x| self.flagged[x + y * cells]))
    }

    fn learn(&mut self, points: &[Point], faint: f32, tolerance: f32) {
        let n = (1_usize << self.level) + 1;
        let cells = n - 1;
        let old = (cells / 2) + 1;
        let first = self.level == 1;
        let mut known = vec![None; n * n];
        let mut buried = vec![false; n * n];
        for (at, texel) in self.texels.iter().enumerate() {
            let (i, j) = (at % n, at / n);
            match texel {
                Texel::Measured(p, _) => match points[*p as usize].known {
                    Known::Light(l) => known[at] = Some(l),
                    _ => buried[at] = true,
                },
                Texel::Kept if i % 2 == 0 && j % 2 == 0 => {
                    known[at] = self.known[i / 2 + j / 2 * old];
                    buried[at] = known[at].is_none();
                }
                Texel::Kept => {
                    let uv = Vec2::new(i as f32, j as f32) / cells as f32;
                    known[at] = Some(blend(&self.filled, old, uv));
                }
                Texel::Empty => {}
            }
        }
        if known.iter().all(Option::is_none) {
            // Rien de visible : on insiste un niveau, pour une bande étroite au pied d'un mur.
            self.done = self.level >= 2;
            self.known = known;
            self.filled = vec![Vec3::ZERO; n * n];
            self.flagged = vec![true; cells * cells];
            return;
        }
        // Le niveau d'avant ; au départ, les quatre coins seuls.
        let before = if first {
            let corners = [0, 2, 6, 8].map(|k| known[k]);
            fill(&corners, 2)
        } else {
            self.filled.clone()
        };
        let mut flagged = vec![false; cells * cells];
        let mut needed = first && self.kept.is_none();
        let mut coarse_enough = true;
        for (at, texel) in self.texels.iter().enumerate() {
            let (Texel::Measured(_, uv), Some(light)) = (texel, known[at]) else {
                continue;
            };
            let guess = blend(&before, old, *uv);
            let gap = (guess - light).abs().max_element();
            if gap <= light.max_element().max(faint) * tolerance {
                continue;
            }
            coarse_enough = false;
            let (i, j) = (at % n, at / n);
            for y in j.saturating_sub(1)..=j.min(cells - 1) {
                for x in i.saturating_sub(1)..=i.min(cells - 1) {
                    flagged[x + y * cells] = true;
                }
            }
        }
        for y in 0..cells {
            for x in 0..cells {
                let corner = [
                    x + y * n,
                    x + 1 + y * n,
                    x + (y + 1) * n,
                    x + 1 + (y + 1) * n,
                ];
                let hidden = corner.iter().filter(|c| buried[**c]).count();
                let seen = corner.iter().filter(|c| known[**c].is_some()).count();
                flagged[x + y * cells] |= first || (hidden > 0 && seen > 0);
            }
        }
        let filled = fill(&known, n);
        needed |= !coarse_enough;
        if needed {
            self.kept = Some(if first && coarse_enough {
                (0, before)
            } else {
                (self.level, filled.clone())
            });
        } else if self.kept.is_none() {
            self.kept = Some((self.level, filled.clone()));
        }
        self.done = self.level >= FINEST || !flagged.contains(&true);
        self.known = known;
        self.filled = filled;
        self.flagged = flagged;
    }
}

/// Lumière en `uv` d'une tuile de `n` texels de côté.
fn blend(light: &[Vec3], n: usize, uv: Vec2) -> Vec3 {
    let t = uv * (n - 1) as f32;
    let low = t.floor().min(Vec2::splat(n as f32 - 2.0)).max(Vec2::ZERO);
    let f = t - low;
    let at = low.x as usize + low.y as usize * n;
    light[at]
        .lerp(light[at + 1], f.x)
        .lerp(light[at + n].lerp(light[at + n + 1], f.x), f.y)
}

/// Comble les trous avec la moyenne des voisins connus, de proche en proche.
fn fill(known: &[Option<Vec3>], n: usize) -> Vec<Vec3> {
    let mut now = known.to_vec();
    while now.iter().any(Option::is_none) {
        let mut next = now.clone();
        let mut moved = false;
        for (at, slot) in next.iter_mut().enumerate().filter(|(_, l)| l.is_none()) {
            let (i, j) = (at % n, at / n);
            let mut sum = Vec3::ZERO;
            let mut count = 0.0;
            for y in j.saturating_sub(1)..=(j + 1).min(n - 1) {
                for x in i.saturating_sub(1)..=(i + 1).min(n - 1) {
                    if let Some(l) = now[x + y * n] {
                        let w = if x == i || y == j { 2.0 } else { 1.0 };
                        sum += l * w;
                        count += w;
                    }
                }
            }
            if count > 0.0 {
                *slot = Some(sum / count);
                moved = true;
            }
        }
        now = next;
        if !moved {
            break;
        }
    }
    now.into_iter().map(Option::unwrap_or_default).collect()
}

/// Ajuste le bord d'une tuile fine à celui de sa voisine plus grossière : aucune couture visible.
fn sew(tiles: &mut BTreeMap<TileKey, (u32, Vec<Vec3>)>) {
    let keys: Vec<TileKey> = tiles.keys().copied().collect();
    for key in keys {
        let Some(level) = tiles.get(&key).map(|t| t.0) else {
            continue;
        };
        let n = (1_usize << level) + 1;
        for (du, dv) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let beside = TileKey {
                u: key.u + du,
                v: key.v + dv,
                ..key
            };
            let Some((other, light)) = tiles.get(&beside).filter(|t| t.0 < level) else {
                continue;
            };
            let m = (1_usize << other) + 1;
            let edge: Vec<(usize, Vec3)> = (0..n)
                .map(|k| {
                    let t = k as f32 / (n - 1) as f32;
                    let (at, uv) = match (du, dv) {
                        (-1, _) => (k * n, Vec2::new(1.0, t)),
                        (1, _) => (k * n + n - 1, Vec2::new(0.0, t)),
                        (_, -1) => (k, Vec2::new(t, 1.0)),
                        _ => (k + (n - 1) * n, Vec2::new(t, 0.0)),
                    };
                    (at, blend(light, m, uv))
                })
                .collect();
            if let Some((_, mine)) = tiles.get_mut(&key) {
                for (at, l) in edge {
                    mine[at] = l;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::three::ModelData;
    use glam::Mat4;

    /// Répond comme une scène où la lumière suit `light`, avec des points enfouis dans `inside`.
    fn bake(
        solids: Solids,
        settings: BakeSettings,
        light: impl Fn(Vec3, Vec3) -> Vec3,
        inside: impl Fn(Vec3) -> bool,
    ) -> BakedLight {
        let mut baker = Baker::new(solids, settings).unwrap();
        let mut last = 0.0;
        while let Some(request) = baker.next_batch() {
            let answers: Vec<ProbeLight> = (request.probes.iter())
                .map(|p| {
                    let color = match *p {
                        LightProbe::Around { position, normal } => {
                            let buried = inside(position + normal * 1e-3);
                            Vec3::new(f32::from(u8::from(buried)), 1.0, 0.0)
                        }
                        LightProbe::Bounced { position, normal } => light(position, normal),
                        _ => unreachable!(),
                    };
                    ProbeLight {
                        color: color.to_array(),
                        error: 0.0,
                    }
                })
                .collect();
            baker.accept(&answers);
            let done = baker.progress().done;
            assert!(done >= last && done <= 1.0, "{last} {done}");
            last = done;
        }
        baker.finish(LightKey::default())
    }

    fn cube(solids: &mut Solids, low: Vec3, high: Vec3) {
        let m = Mat4::from_translation((low + high) * 0.5) * Mat4::from_scale(high - low);
        solids.add(&ModelData::builtin("@cube").unwrap(), m);
    }

    #[test]
    fn two_rooms_keep_their_own_light() {
        // Une cloison de 10 cm en x = 2, sur un sol commun : clair à gauche, rouge à droite.
        let origin = DVec3::new(4096.0, 0.0, -2048.0);
        let mut solids = Solids::new(origin);
        cube(
            &mut solids,
            Vec3::new(0.0, -0.2, 0.0),
            Vec3::new(4.0, 0.0, 4.0),
        );
        cube(
            &mut solids,
            Vec3::new(1.95, 0.0, 0.0),
            Vec3::new(2.05, 2.5, 4.0),
        );
        let light = |p: Vec3, n: Vec3| {
            let soft = 1.0 + 0.2 * (p.z * 0.8).sin() + 0.1 * n.y;
            if p.x < 2.0 {
                Vec3::splat(2.0) * soft
            } else {
                Vec3::new(0.5, 0.05, 0.02) * soft
            }
        };
        let wall = |p: Vec3| p.x > 1.95 && p.x < 2.05 && p.y > 0.0 && p.y < 2.5;
        let b = bake(solids, BakeSettings::default(), light, wall);
        for (p, n) in [
            (Vec3::new(1.0, 0.0, 1.3), Vec3::Y),
            (Vec3::new(1.9, 0.0, 2.7), Vec3::Y),
            (Vec3::new(2.1, 0.0, 2.7), Vec3::Y),
            (Vec3::new(3.7, 0.0, 0.2), Vec3::Y),
            (Vec3::new(1.95, 1.1, 2.0), Vec3::NEG_X),
            (Vec3::new(2.05, 1.1, 2.0), Vec3::X),
        ] {
            let (found, known) = b.light_at(origin + p.as_dvec3(), n);
            let wanted = light(p, n);
            assert!(known > 0.99, "{p} {known}");
            let gap = (found - wanted).abs().max_element() / wanted.max_element();
            assert!(gap < 0.08, "{p} : {found} au lieu de {wanted}");
        }
        // Un objet de travers, dans l'air de la pièce claire : lumière de l'air.
        let (air, known) = b.light_at(origin + DVec3::new(0.9, 1.2, 2.0), Vec3::Y);
        assert!(known < 0.01 && air.x > 0.5, "{air} {known}");
        assert!(b.bytes() < 2_000_000, "{} octets", b.bytes());
    }

    #[test]
    fn a_slope_and_a_ball_read_their_own_light() {
        let mut solids = Solids::new(DVec3::ZERO);
        let slope = Mat4::from_rotation_z(0.5) * Mat4::from_scale(Vec3::new(6.0, 0.2, 6.0));
        solids.add(&ModelData::builtin("@cube").unwrap(), slope);
        let ball = Mat4::from_translation(Vec3::new(0.0, 4.0, 0.0));
        solids.add(&ModelData::builtin("@sphere").unwrap(), ball);
        let light = |p: Vec3, n: Vec3| Vec3::splat(1.0 + 0.1 * p.x + 0.3 * n.y);
        let b = bake(solids, BakeSettings::default(), light, |_| false);
        let turn = Mat4::from_rotation_z(0.5);
        let n = turn.transform_vector3(Vec3::Y);
        let mut worst = 0.0_f32;
        for i in 0..200 {
            let (x, z) = ((i % 20) as f32 * 0.27 - 2.6, (i / 20) as f32 * 0.5 - 2.4);
            let p = turn.transform_point3(Vec3::new(x, 0.1, z));
            let (found, known) = b.light_at(p.as_dvec3(), n);
            assert!(known > 0.99, "{p} {known}");
            worst = worst.max((found.x - light(p, n).x).abs() / light(p, n).x);
        }
        assert!(worst < 0.08, "pente : {worst}");
        let (top, known) = b.light_at(DVec3::new(0.0, 4.5, 0.0), Vec3::Y);
        assert!(known > 0.99 && (top.x - 1.3).abs() < 0.12, "{top} {known}");
    }

    #[test]
    fn flat_light_costs_almost_nothing() {
        let mut solids = Solids::new(DVec3::ZERO);
        cube(
            &mut solids,
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(40.0, 0.0, 40.0),
        );
        let b = bake(solids, BakeSettings::default(), |_, _| Vec3::ONE, |_| false);
        // 1 600 m² de dessus, autant de dessous : quatre texels par tuile, une adresse par face.
        assert!(b.bytes() < 700_000, "{} octets, {:?}", b.bytes(), b.stats);
        assert!(Baker::new(Solids::default(), BakeSettings::default()).is_err());
    }

    #[test]
    fn a_large_ground_stays_in_its_budget() {
        let mut solids = Solids::new(DVec3::ZERO);
        cube(
            &mut solids,
            Vec3::new(-500.0, -1.0, -500.0),
            Vec3::new(500.0, 0.0, 500.0),
        );
        let small = BakeSettings {
            max_megabytes: 2.0,
            ..BakeSettings::default()
        };
        let b = bake(
            solids,
            small,
            |p, _| Vec3::splat(2.0 + (p.x * 0.01).sin()),
            |_| false,
        );
        assert!(b.bytes() < 4_000_000, "{} octets", b.bytes());
        let (l, known) = b.light_at(DVec3::new(120.0, 0.0, -300.0), Vec3::Y);
        assert!(known > 0.99 && (l.x - 2.932).abs() < 0.15, "{l}");
    }
}
