//! Eau au sol (phase 194) : ce qu'un sol retient, ce qu'il boit, ce qui ruisselle, et où se
//! forment les flaques.
//!
//! Deux échelles. Les creux que le décor dessine se remplissent comme des bassins : chacun a son
//! seuil, sa surface et le terrain qui coule vers lui ([`Basins`]). Un sol que le décor montre
//! plat garde ses défauts de quelques millimètres, d'après les relevés de route de la norme
//! ISO 8608 ([`relief`]) ; le niveau de l'eau s'y déduit du volume retenu, donc rien ne se crée ni
//! ne se perd. Toute l'eau est comptée ([`Budget`]).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::DVec2;

use crate::wet::FILM;

/// Longueurs d'onde (m) des défauts du sol, et période du motif : entière pour chacune.
const WAVES: [u32; 4] = [8, 4, 2, 1];
/// Côté (m) après lequel le motif se répète.
pub(crate) const RELIEF_PERIOD: f64 = 4096.0;
/// Écart type d'une case de bruit, interpolation comprise.
const GRAIN: f32 = 0.2145;
/// Niveau (en écarts types) au-dessus duquel l'eau passe d'un creux au suivant et s'en va.
const SPILL: f64 = -0.5;
/// Un creux du décor moins profond (m) se confond avec les défauts du sol.
const SHALLOW: f32 = 0.002;
/// Sorte de sol absente.
const NONE: u16 = u16::MAX;

/// Sol, du point de vue de l'eau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroundKind {
    /// Route, béton, roche, bois, métal : rien n'y entre.
    #[default]
    Hard,
    /// Gravier.
    Gravel,
    /// Terre nue.
    Dirt,
    /// Herbe.
    Grass,
    /// Sable.
    Sand,
}

impl GroundKind {
    /// Toutes les sortes, dans l'ordre de leurs numéros.
    pub const ALL: [Self; 5] = [
        Self::Hard,
        Self::Gravel,
        Self::Dirt,
        Self::Grass,
        Self::Sand,
    ];

    /// Écart type (mm) des défauts de 1 à 8 m : classes B, D, D, C et C de la norme ISO 8608.
    #[must_use]
    pub fn roughness(self) -> f32 {
        match self {
            Self::Hard => 2.2,
            Self::Gravel | Self::Dirt => 8.8,
            Self::Grass | Self::Sand => 4.4,
        }
    }

    /// Eau (mm/h) que le sol boit une fois mouillé : conductivités de Rawls, Brakensiek et Miller
    /// (1983), limon pour la terre, limon sableux pour l'herbe.
    #[must_use]
    pub fn soak(self) -> f32 {
        match self {
            Self::Hard => 0.0,
            Self::Gravel | Self::Sand => 117.8,
            Self::Dirt => 3.4,
            Self::Grass => 10.9,
        }
    }
}

/// Hauteur d'un défaut du sol en (`x`, `z`), en écarts types : la même formule que `ground_relief` de
/// `clouds/data.wgsl`.
#[must_use]
pub fn relief(x: f64, z: f64) -> f32 {
    let (x, z) = (x.rem_euclid(RELIEF_PERIOD), z.rem_euclid(RELIEF_PERIOD));
    let total: u32 = WAVES.iter().sum();
    let mut sum = 0.0;
    for wave in WAVES {
        let (u, v) = (x / f64::from(wave), z / f64::from(wave));
        let (i, j) = (u.floor(), v.floor());
        let smooth = |t: f64| (t * t * (3.0 - 2.0 * t)) as f32;
        let (fu, fv) = (smooth(u - i), smooth(v - j));
        let mask = RELIEF_PERIOD as u32 / wave - 1;
        let at = |di: u32, dj: u32| {
            corner(
                (i as u32).wrapping_add(di) & mask,
                (j as u32).wrapping_add(dj) & mask,
                wave,
            )
        };
        let low = at(0, 0) + (at(1, 0) - at(0, 0)) * fu;
        let high = at(0, 1) + (at(1, 1) - at(0, 1)) * fu;
        sum += (low + (high - low) * fv) * (wave as f32 / total as f32).sqrt();
    }
    sum / GRAIN
}

fn corner(i: u32, j: u32, wave: u32) -> f32 {
    let mut h =
        i.wrapping_mul(0x9e37_79b1) ^ j.wrapping_mul(0x85eb_ca77) ^ wave.wrapping_mul(0xc2b2_ae3d);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0 - 0.5
}

/// Part d'un relief normal sous le niveau `z`, et volume d'eau par unité de surface à ce niveau
/// (en écarts types).
fn flooded(z: f64) -> (f64, f64) {
    let density = (-0.5 * z * z).exp() / std::f64::consts::TAU.sqrt();
    // Abramowitz et Stegun 26.2.17 : sept décimales exactes.
    let t = 1.0 / (1.0 + 0.231_641_9 * z.abs());
    let tail = density
        * t
        * (0.319_381_530
            + t * (-0.356_563_782
                + t * (1.781_477_937 + t * (-1.821_255_978 + t * 1.330_274_429))));
    let part = if z < 0.0 { tail } else { 1.0 - tail };
    (part, (density + z * part).max(0.0))
}

/// Niveau (en écarts types) où un relief normal retient `held`.
fn level_of(held: f64) -> f64 {
    let (mut low, mut high) = (-5.0, 5.0);
    if held <= flooded(low).1 {
        return low;
    }
    for _ in 0..24 {
        let mid = 0.5 * (low + high);
        if flooded(mid).1 < held {
            low = mid;
        } else {
            high = mid;
        }
    }
    0.5 * (low + high)
}

/// Où est passée l'eau, en litres (mm sur 1 m²).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Budget {
    /// Tombée du ciel.
    pub fallen: f64,
    /// Partie plus loin en ruisselant.
    pub run_off: f64,
    /// Bue par le sol.
    pub soaked: f64,
    /// Rendue à l'air.
    pub evaporated: f64,
}

/// Eau d'un sol sans creux visible.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Soil {
    /// Sorte de sol.
    pub kind: GroundKind,
    /// Film qui le recouvre (mm).
    pub film: f64,
    /// Eau retenue dans ses défauts (mm en moyenne).
    pub pond: f64,
}

impl Soil {
    /// Sol sec.
    #[must_use]
    pub fn new(kind: GroundKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    /// Niveau de l'eau (mm) par rapport à la hauteur moyenne du sol ; négatif : seuls les creux
    /// en ont.
    #[must_use]
    pub fn level(&self) -> f64 {
        let rough = f64::from(self.kind.roughness());
        level_of(self.pond / rough) * rough
    }

    /// Part du sol sous une flaque (0 à 1).
    #[must_use]
    pub fn flooded(&self) -> f64 {
        if self.pond <= 0.0 {
            return 0.0;
        }
        flooded(level_of(self.pond / f64::from(self.kind.roughness()))).0
    }

    /// `seconds` sous `rain` mm/h, l'air reprenant `drying` mm/h quand il ne pleut pas. Compte
    /// l'eau dans `budget`, pour 1 m², et renvoie ce qui ruisselle (mm).
    pub fn step(&mut self, rain: f32, drying: f32, seconds: f32, budget: &mut Budget) -> f64 {
        let hours = f64::from(seconds) / 3600.0;
        let fallen = f64::from(rain.max(0.0)) * hours;
        budget.fallen += fallen;
        if rain <= 0.1 {
            let air = f64::from(drying.max(0.0)) * hours;
            let under = self.flooded();
            let from_pond = (air * under).min(self.pond);
            let from_film = (air * (1.0 - under)).min(self.film);
            self.pond -= from_pond;
            self.film -= from_film;
            budget.evaporated += from_pond + from_film;
        }
        self.film += fallen;
        let excess = (self.film - f64::from(FILM)).max(0.0);
        self.film -= excess;
        let room = f64::from(self.kind.soak()) * hours;
        let drunk = excess.min(room);
        self.pond += excess - drunk;
        let sunk = self.pond.min((room - drunk) * self.flooded());
        self.pond -= sunk;
        budget.soaked += drunk + sunk;
        let most = f64::from(self.kind.roughness()) * flooded(SPILL).1;
        let over = (self.pond - most).max(0.0);
        self.pond -= over;
        over
    }
}

/// Un creux du décor.
#[derive(Debug, Clone, PartialEq)]
struct Basin {
    /// Hauteurs (m) de ses cases, de la plus basse à la plus haute.
    heights: Vec<f32>,
    /// Hauteur (m) où il déborde.
    spill: f32,
    /// Cases, hors du creux, dont l'eau coule vers lui, par sorte de sol.
    catchment: [u32; 5],
    /// Sol du fond.
    kind: GroundKind,
    /// Case de l'autre bassin où il déborde, sinon l'eau quitte la carte.
    next: u16,
}

impl Basin {
    /// Eau (mm × cases) qu'il contient au niveau `level` (m).
    fn volume(&self, level: f32) -> f64 {
        (self.heights.iter())
            .take_while(|h| **h < level)
            .map(|h| f64::from(level - h) * 1000.0)
            .sum()
    }

    /// Niveau (m) et cases mouillées pour un volume (mm × cases).
    fn level(&self, volume: f64) -> (f32, usize) {
        let first = self.heights.first().copied().unwrap_or_default();
        let mut under = 0.0;
        for (i, h) in self.heights.iter().enumerate() {
            let wet = (i + 1) as f64;
            under += f64::from(h - first) * 1000.0;
            let level = (volume + under) / wet;
            let next = self
                .heights
                .get(i + 1)
                .map(|h| f64::from(h - first) * 1000.0);
            if next.is_none_or(|n| level <= n) {
                return (first + (level / 1000.0) as f32, i + 1);
            }
        }
        (first, 0)
    }
}

/// Creux d'un morceau carré de décor, trouvés en le remplissant par ses bords (Barnes, Lehman et
/// Mulla, 2014).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Basins {
    side: usize,
    cell: f32,
    heights: Vec<f32>,
    kinds: Vec<GroundKind>,
    /// Creux de chaque case, ou celui qu'elle borde.
    around: Vec<u16>,
    /// `true` : la case est dans ce creux.
    inside: Vec<bool>,
    /// Pente de chaque case.
    slopes: Vec<f32>,
    basins: Vec<Basin>,
    /// Cases sans creux, par sorte de sol.
    bare: [u32; 5],
}

impl Basins {
    /// Creux d'une grille de `side` × `side` cases de `cell` mètres (X d'abord, puis Z).
    #[must_use]
    pub fn new(side: usize, cell: f32, heights: Vec<f32>, kinds: Vec<GroundKind>) -> Self {
        let count = side * side;
        if side < 3 || heights.len() != count || kinds.len() != count {
            return Self::default();
        }
        let heights: Vec<f32> = (heights.into_iter())
            .map(|h| if h.is_finite() { h } else { 0.0 })
            .collect();
        let (filled, parent, order) = flood(side, &heights);
        let mut out = Self {
            side,
            cell,
            around: vec![NONE; count],
            inside: vec![false; count],
            slopes: slopes(side, cell, &heights),
            basins: Vec::new(),
            bare: [0; 5],
            heights,
            kinds,
        };
        out.gather(&filled);
        // Du bord vers l'intérieur : l'eau d'une case va où va celle de son issue.
        let mut toward = vec![NONE; count];
        for i in order {
            let own = if out.inside[i] { out.around[i] } else { NONE };
            let from = parent[i];
            let onward = if from == usize::MAX {
                NONE
            } else {
                toward[from]
            };
            toward[i] = if own == NONE { onward } else { own };
            let kind = out.kinds[i] as usize;
            if own == NONE {
                match out.basins.get_mut(onward as usize) {
                    Some(basin) => basin.catchment[kind] += 1,
                    None => out.bare[kind] += 1,
                }
            } else if onward != own
                && let Some(basin) = out.basins.get_mut(own as usize)
            {
                basin.next = onward;
            }
        }
        out.reach_edges();
        out
    }

    /// Réunit les cases d'un même creux.
    fn gather(&mut self, filled: &[f32]) {
        let mut stack = Vec::new();
        for start in 0..filled.len() {
            let deep = |i: usize| filled[i] - self.heights[i];
            if self.inside[start] || deep(start) <= 0.0 {
                continue;
            }
            let (spill, id) = (filled[start], self.basins.len());
            if id >= NONE as usize {
                return;
            }
            let mut cells = vec![start];
            self.inside[start] = true;
            stack.push(start);
            while let Some(i) = stack.pop() {
                for j in neighbours(self.side, i) {
                    if !self.inside[j] && filled[j] == spill && filled[j] - self.heights[j] > 0.0 {
                        self.inside[j] = true;
                        cells.push(j);
                        stack.push(j);
                    }
                }
            }
            let deepest = (cells.iter())
                .map(|i| spill - self.heights[*i])
                .fold(0.0, f32::max);
            if deepest < SHALLOW {
                // Marque provisoire, retirée plus bas.
                for i in &cells {
                    self.around[*i] = NONE;
                }
                continue;
            }
            let mut votes = [0u32; 5];
            for i in &cells {
                self.around[*i] = id as u16;
                votes[self.kinds[*i] as usize] += 1;
            }
            let most = (0..5).rev().max_by_key(|k| votes[*k]).unwrap_or_default();
            let mut heights: Vec<f32> = cells.iter().map(|i| self.heights[*i]).collect();
            heights.sort_unstable_by(f32::total_cmp);
            self.basins.push(Basin {
                heights,
                spill,
                catchment: [0; 5],
                kind: GroundKind::ALL[most],
                next: NONE,
            });
        }
        for (inside, around) in self.inside.iter_mut().zip(&self.around) {
            *inside = *around != NONE;
        }
    }

    /// Les cases qui touchent un creux connaissent son niveau : la rive tombe entre deux cases.
    fn reach_edges(&mut self) {
        let known = self.around.clone();
        for i in 0..known.len() {
            if known[i] == NONE {
                self.around[i] = neighbours(self.side, i)
                    .map(|j| known[j])
                    .find(|b| *b != NONE)
                    .unwrap_or(NONE);
            }
        }
    }

    /// Nombre de creux.
    #[must_use]
    pub fn len(&self) -> usize {
        self.basins.len()
    }

    /// Aucun creux ?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.basins.is_empty()
    }
}

fn neighbours(side: usize, i: usize) -> impl Iterator<Item = usize> {
    let (x, z) = ((i % side) as i64, (i / side) as i64);
    const AROUND: [(i64, i64); 8] = [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ];
    AROUND.into_iter().filter_map(move |(dx, dz)| {
        let (x, z, side) = (x + dx, z + dz, side as i64);
        ((0..side).contains(&x) && (0..side).contains(&z)).then_some((z * side + x) as usize)
    })
}

/// Hauteur de débordement de chaque case, case par où sort son eau, et ordre de visite.
fn flood(side: usize, heights: &[f32]) -> (Vec<f32>, Vec<usize>, Vec<usize>) {
    /// Rang d'une hauteur dans l'ordre des nombres.
    fn rank(h: f32) -> i32 {
        let bits = h.to_bits() as i32;
        bits ^ ((bits >> 31) as u32 >> 1) as i32
    }
    let count = heights.len();
    let mut filled = heights.to_vec();
    let mut parent = vec![usize::MAX; count];
    let mut seen = vec![false; count];
    let mut order = Vec::with_capacity(count);
    let mut heap = BinaryHeap::with_capacity(4 * side);
    for i in 0..count {
        let (x, z) = (i % side, i / side);
        if x == 0 || z == 0 || x + 1 == side || z + 1 == side {
            seen[i] = true;
            heap.push(Reverse((rank(heights[i]), i)));
        }
    }
    while let Some(Reverse((_, i))) = heap.pop() {
        order.push(i);
        for j in neighbours(side, i) {
            if !seen[j] {
                seen[j] = true;
                parent[j] = i;
                filled[j] = heights[j].max(filled[i]);
                heap.push(Reverse((rank(filled[j]), j)));
            }
        }
    }
    (filled, parent, order)
}

fn slopes(side: usize, cell: f32, heights: &[f32]) -> Vec<f32> {
    let at = |x: usize, z: usize| heights[z.min(side - 1) * side + x.min(side - 1)];
    (0..heights.len())
        .map(|i| {
            let (x, z) = (i % side, i / side);
            let run = |a: usize, b: usize| (b - a).max(1) as f32 * cell;
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(side - 1));
            let (z0, z1) = (z.saturating_sub(1), (z + 1).min(side - 1));
            let dx = (at(x1, z) - at(x0, z)) / run(x0, x1);
            let dz = (at(x, z1) - at(x, z0)) / run(z0, z1);
            dx.hypot(dz)
        })
        .collect()
}

/// Morceau de sol et son eau.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ground {
    /// Coin le plus petit (X, Z) dans le monde.
    pub corner: DVec2,
    /// Creux du décor.
    pub basins: Basins,
    soils: [Soil; 5],
    /// Eau de chaque creux (mm × cases).
    volumes: Vec<f64>,
    /// Niveau (m) de chaque creux qui contient de l'eau.
    levels: Vec<Option<f32>>,
    /// Niveau (mm) de l'eau dans les défauts de chaque sorte de sol.
    ponds: [f32; 5],
    /// Où est passée l'eau (L).
    pub budget: Budget,
}

/// Eau au sol en un point.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Puddle {
    /// Film (mm).
    pub film: f32,
    /// Profondeur de la flaque (mm), 0 hors d'une flaque.
    pub depth: f32,
}

impl Ground {
    /// Sol sec, posé en `corner`.
    #[must_use]
    pub fn new(corner: DVec2, basins: Basins) -> Self {
        let mut out = Self {
            corner,
            volumes: vec![0.0; basins.len()],
            soils: GroundKind::ALL.map(Soil::new),
            basins,
            ..Self::default()
        };
        out.read_levels();
        out
    }

    /// Surface d'une case (m²).
    fn area(&self) -> f64 {
        f64::from(self.basins.cell).powi(2)
    }

    /// `seconds` sous `rain` mm/h ; `drying` : ce que l'air reprend quand il ne pleut pas.
    pub fn step(&mut self, rain: f32, drying: f32, seconds: f32) {
        if !(rain.is_finite() && drying.is_finite() && seconds.is_finite()) || seconds <= 0.0 {
            return;
        }
        let area = self.area();
        let hours = f64::from(seconds) / 3600.0;
        let mut own = [Budget::default(); 5];
        let mut run = [0.0; 5];
        for ((soil, budget), run) in self.soils.iter_mut().zip(&mut own).zip(&mut run) {
            *run = soil.step(rain, drying, seconds, budget);
        }
        // Chaque sorte de sol compte pour ses cases.
        let mut cells = self.basins.bare.map(f64::from);
        let mut left = 0.0;
        for (bare, run) in self.basins.bare.iter().zip(run) {
            left += f64::from(*bare) * run;
        }
        let fallen = f64::from(rain.max(0.0)) * hours;
        let air = if rain > 0.1 {
            0.0
        } else {
            f64::from(drying.max(0.0)) * hours
        };
        let mut spilled = vec![0.0; self.volumes.len()];
        let (mut fell, mut drunk, mut dried) = (0.0, 0.0, 0.0);
        for (basin, volume) in self.basins.basins.iter().zip(&mut self.volumes) {
            let wide = basin.heights.len() as f64;
            for ((n, run), all) in basin.catchment.iter().zip(run).zip(&mut cells) {
                *volume += f64::from(*n) * run;
                *all += f64::from(*n);
            }
            *volume += wide * fallen;
            fell += wide * fallen;
            if *volume <= 0.0 {
                continue;
            }
            let wet = basin.level(*volume).1 as f64;
            let sunk = (wet * f64::from(basin.kind.soak()) * hours).min(*volume);
            *volume -= sunk;
            drunk += sunk;
            let gone = (wet * air).min(*volume);
            *volume -= gone;
            dried += gone;
        }
        // Un creux plein déborde dans le suivant, jusqu'au bord.
        for i in 0..self.volumes.len() {
            let Some(mut over) = self.overflow(i) else {
                continue;
            };
            let mut to = self.basins.basins[i].next;
            let mut hops = 0;
            while let Some(volume) = self.volumes.get_mut(to as usize) {
                *volume += over;
                match self.overflow(to as usize) {
                    Some(more) => over = more,
                    None => {
                        over = 0.0;
                        break;
                    }
                }
                to = self.basins.basins[to as usize].next;
                hops += 1;
                if hops > self.volumes.len() {
                    break;
                }
            }
            spilled[i] = over;
        }
        left += spilled.iter().sum::<f64>();
        for (budget, cells) in own.iter().zip(cells) {
            fell += budget.fallen * cells;
            drunk += budget.soaked * cells;
            dried += budget.evaporated * cells;
        }
        self.budget.fallen += fell * area;
        self.budget.soaked += drunk * area;
        self.budget.evaporated += dried * area;
        self.budget.run_off += left * area;
        self.read_levels();
    }

    /// Ce que le creux `i` a en trop, retiré.
    fn overflow(&mut self, i: usize) -> Option<f64> {
        let (basin, volume) = (self.basins.basins.get(i)?, self.volumes.get_mut(i)?);
        let most = basin.volume(basin.spill);
        let over = *volume - most;
        if over <= 0.0 {
            return None;
        }
        *volume = most;
        Some(over)
    }

    fn read_levels(&mut self) {
        self.levels = (self.basins.basins.iter().zip(&self.volumes))
            .map(|(b, v)| (*v > 1e-6).then(|| b.level(*v).0))
            .collect();
        self.ponds = self.soils.map(|s| s.level() as f32);
    }

    /// Eau (L) encore au sol.
    #[must_use]
    pub fn held(&self) -> f64 {
        let mut cells = self.basins.bare.map(f64::from);
        for basin in &self.basins.basins {
            for (all, n) in cells.iter_mut().zip(basin.catchment) {
                *all += f64::from(n);
            }
        }
        let soils: f64 = (self.soils.iter().zip(cells))
            .map(|(s, n)| (s.film + s.pond) * n)
            .sum();
        (soils + self.volumes.iter().sum::<f64>()) * self.area()
    }

    /// Film (mm) d'une sorte de sol.
    #[must_use]
    pub fn film(&self, kind: GroundKind) -> f32 {
        self.soils[kind as usize].film as f32
    }

    /// Plus rien à sécher ?
    #[must_use]
    pub fn is_dry(&self) -> bool {
        self.soils.iter().all(|s| s.film <= 0.0 && s.pond <= 0.0)
            && self.volumes.iter().all(|v| *v <= 1e-6)
    }

    /// Cases par côté, et taille d'une case (m).
    #[must_use]
    pub fn grid(&self) -> (usize, f32) {
        (self.basins.side, self.basins.cell)
    }

    /// Niveau de l'eau (mm) au-dessus du sol moyen de la case (`x`, `z`), et sorte de sol.
    #[must_use]
    pub fn level(&self, x: usize, z: usize) -> (f32, GroundKind) {
        let i = z * self.basins.side + x;
        let kind = self.basins.kinds.get(i).copied().unwrap_or_default();
        // Un sol en pente ne garde rien dans des défauts de quelques millimètres.
        let slope = self.basins.slopes.get(i).copied().unwrap_or_default();
        let pond = self.ponds[kind as usize] - 500.0 * slope;
        let basin = (self.basins.around.get(i))
            .and_then(|b| self.levels.get(*b as usize).copied().flatten())
            .zip(self.basins.heights.get(i))
            .map_or(f32::MIN, |(level, h)| (level - h) * 1000.0);
        (pond.max(basin).max(-1000.0), kind)
    }

    /// Eau au sol en un point du monde (X, Z).
    #[must_use]
    pub fn at(&self, place: DVec2) -> Puddle {
        let (side, cell) = self.grid();
        if side < 2 {
            return Puddle::default();
        }
        let q = (place - self.corner) / f64::from(cell) - 0.5;
        let clamp = |v: f64| v.clamp(0.0, side as f64 - 1.001);
        let q = DVec2::new(clamp(q.x), clamp(q.y));
        let (x, z) = (q.x as usize, q.y as usize);
        let (u, v) = (q.x.fract() as f32, q.y.fract() as f32);
        let read = |dx, dz| self.level(x + dx, z + dz).0;
        let near = read(0, 0) + (read(1, 0) - read(0, 0)) * u;
        let far = read(0, 1) + (read(1, 1) - read(0, 1)) * u;
        let kind = self.level(q.x.round() as usize, q.y.round() as usize).1;
        let level = near + (far - near) * v;
        Puddle {
            film: self.film(kind),
            depth: (level - kind.roughness() * relief(place.x, place.y)).max(0.0),
        }
    }
}

/// Pluie (mm/h) que reçoit un mur face à un vent de `wind` m/s : relation de Lacy (1965).
#[must_use]
pub fn wall_rain(rain: f32, wind: f32) -> f32 {
    0.222 * wind.max(0.0) * rain.max(0.0).powf(0.88)
}

/// Couleur d'une matière poreuse mouillée : l'eau entre les grains renvoie la lumière vers
/// l'avant, qui s'enfonce et ressort moins (Twomey, Bohren et Mergenthaler, 1986). La part de
/// diffusion restante, 0,45, est réglée sur les albédos d'Ångström. Même formule que
/// `soaked_color` de `clouds/data.wgsl`.
#[must_use]
pub fn wet_color(dry: f32) -> f32 {
    let depth = (1.0 - dry) / (1.0 + dry);
    let absorbed = depth * depth;
    let wet = (absorbed / (0.45 + 0.55 * absorbed)).sqrt();
    (1.0 - wet) / (1.0 + wet)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cuvette de 6 m de large et 4 cm de profondeur au milieu d'une place plate de 32 m.
    fn hollow() -> Ground {
        let side = 32;
        let heights = (0..side * side)
            .map(|i| {
                let (x, z) = ((i % side) as f32 - 15.5, (i / side) as f32 - 15.5);
                // La place penche vers la cuvette.
                let r = x.hypot(z);
                0.002 * r - 0.04 * (1.0 - (r / 3.0).powi(2)).max(0.0)
            })
            .collect();
        let kinds = vec![GroundKind::Hard; side * side];
        Ground::new(DVec2::ZERO, Basins::new(side, 1.0, heights, kinds))
    }

    #[test]
    fn the_noise_is_a_normal_relief() {
        let n = 400;
        let values: Vec<f32> = (0..n * n)
            .map(|i| relief(f64::from(i % n) * 0.73 - 900.0, f64::from(i / n) * 0.73))
            .collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        let spread = values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32;
        assert!(
            mean.abs() < 0.06 && (spread.sqrt() - 1.0).abs() < 0.06,
            "{mean} {spread}"
        );
        // La part sous un niveau est bien celle du calcul de volume.
        for z in [-1.5f32, -1.0, -0.5, 0.0] {
            let part = values.iter().filter(|v| **v < z).count() as f64 / values.len() as f64;
            assert!(
                (part - flooded(f64::from(z)).0).abs() < 0.03,
                "{z} : {part}"
            );
        }
        assert_eq!(relief(-3.2, 5.0), relief(-3.2 + RELIEF_PERIOD, 5.0));
    }

    #[test]
    fn an_hour_of_rain_is_all_accounted_for() {
        for kind in GroundKind::ALL {
            let mut ground = hollow();
            ground.basins.kinds.fill(kind);
            let basins = Basins::new(
                32,
                1.0,
                ground.basins.heights.clone(),
                ground.basins.kinds.clone(),
            );
            let mut ground = Ground::new(DVec2::ZERO, basins);
            for i in 0..720 {
                let rain = if i < 360 { 20.0 } else { 0.0 };
                ground.step(rain, 0.6, 10.0);
            }
            let b = ground.budget;
            let out = b.run_off + b.soaked + b.evaporated + ground.held();
            assert!((b.fallen - 20.0 * 1024.0).abs() < 1.0, "{kind:?} {b:?}");
            assert!(
                (out / b.fallen - 1.0).abs() < 0.001,
                "{kind:?} : {out} L, {b:?}"
            );
        }
    }

    #[test]
    fn water_gathers_in_the_hollow_and_dries_from_its_edge() {
        let mut ground = hollow();
        assert_eq!(ground.basins.len(), 1);
        let center = DVec2::splat(16.0);
        for _ in 0..60 {
            ground.step(10.0, 0.0, 10.0);
        }
        let deep = ground.at(center).depth;
        assert!((10.0..60.0).contains(&deep), "{deep} mm");
        assert!(ground.at(DVec2::new(3.0, 16.0)).depth < 3.0);
        let wide = |g: &Ground| {
            (0..64)
                .filter(|i| g.at(DVec2::new(f64::from(*i) * 0.5, 16.0)).depth > 1.0)
                .count()
        };
        let before = wide(&ground);
        // La surface sèche en premier, la cuvette garde de l'eau, plus étroite.
        for _ in 0..1080 {
            ground.step(0.0, 0.8, 20.0);
        }
        assert_eq!(ground.film(GroundKind::Hard), 0.0);
        let after = wide(&ground);
        assert!(after > 0 && after < before, "{after} contre {before}");
        assert!(ground.at(center).depth < deep);
    }

    #[test]
    fn replaying_with_longer_steps_gives_the_same_puddles() {
        let (mut fine, mut coarse) = (hollow(), hollow());
        for _ in 0..600 {
            fine.step(12.0, 0.0, 2.0);
        }
        for _ in 0..1800 {
            fine.step(0.0, 0.5, 2.0);
        }
        (0..13).for_each(|_| coarse.step(12.0, 0.0, 1200.0 / 13.0));
        (0..40).for_each(|_| coarse.step(0.0, 0.5, 90.0));
        for x in [4.0, 13.0, 16.0, 18.5] {
            let place = DVec2::new(x, 16.2);
            let (a, b) = (fine.at(place), coarse.at(place));
            assert!((a.depth - b.depth).abs() < 0.3, "{a:?} contre {b:?}");
            assert!((a.film - b.film).abs() < 0.02, "{a:?} contre {b:?}");
        }
    }

    #[test]
    fn wet_sand_and_loam_darken_as_angstrom_measured() {
        for (dry, wet) in [(0.182, 0.091), (0.141, 0.084)] {
            let got = wet_color(dry);
            assert!((got / wet - 1.0).abs() < 0.15, "{dry} : {got} contre {wet}");
        }
    }
}
