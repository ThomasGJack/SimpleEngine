//! Relief d'un sol meuble : ce que le serveur garde du sable, de la neige ou de la boue.
//!
//! Une grille de colonnes posées sur un fond dur. La matière est comptée en nombres entiers :
//! une roue, une pelle ou un éboulement la déplacent d'une colonne à l'autre, rien ne se crée ni
//! ne se perd. Les mêmes gestes donnent le même sol sur toutes les machines.

use std::collections::BTreeSet;

use glam::{IVec2, Vec2};
use se_ecs::{Mound, SoilKind};

use crate::soil::{Footing, Soil};

/// Colonnes par côté d'un carreau.
pub const TILE: i32 = 16;
/// Épaisseur de matière fraîche d'une unité (m).
pub const GRAIN: f32 = 1e-5;
/// Tassement d'une matière fraîche, en millièmes.
const FRESH: u32 = 1000;
/// Côté le plus grand (colonnes).
const WIDEST: i32 = 2048;
/// Rayon (colonnes) où la matière chassée se dépose.
const RIM: i32 = 3;

const NEIGHBORS: [(IVec2, f32); 8] = [
    (IVec2::new(1, 0), 1.0),
    (IVec2::new(-1, 0), 1.0),
    (IVec2::new(0, 1), 1.0),
    (IVec2::new(0, -1), 1.0),
    (IVec2::new(1, 1), std::f32::consts::SQRT_2),
    (IVec2::new(-1, 1), std::f32::consts::SQRT_2),
    (IVec2::new(1, -1), std::f32::consts::SQRT_2),
    (IVec2::new(-1, -1), std::f32::consts::SQRT_2),
];

/// Une colonne de matière.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stack {
    /// Matière, en unités de [`GRAIN`] mètres une fois fraîche.
    pub mass: u32,
    /// Tassement, en millièmes de la masse volumique fraîche.
    pub tight: u16,
    /// Enfoncement déjà subi (dixièmes de millimètre).
    pub sunk: u16,
}

impl Stack {
    const EMPTY: Self = Self {
        mass: 0,
        tight: FRESH as u16,
        sunk: 0,
    };

    /// Matière jamais touchée, épaisse de `deep` mètres.
    #[must_use]
    pub fn fresh(deep: f32) -> Self {
        Self::packed(deep, FRESH as u16, 0)
    }

    /// Matière épaisse de `deep` mètres, tassée à `tight` ‰ et enfoncée de `sunk` dixièmes de mm.
    #[must_use]
    pub fn packed(deep: f32, tight: u16, sunk: u16) -> Self {
        let mass = deep.max(0.0) / GRAIN * f32::from(tight) / FRESH as f32;
        Self {
            mass: mass.round() as u32,
            tight,
            sunk,
        }
    }

    /// Épaisseur (m).
    #[must_use]
    pub fn deep(&self) -> f32 {
        self.mass as f32 * GRAIN * FRESH as f32 / f32::from(self.tight)
    }
}

/// Relief d'un sol meuble, dans son propre repère : la colonne (0, 0) est centrée sur l'origine.
#[derive(Debug, Clone, PartialEq)]
pub struct Bed {
    kind: SoilKind,
    cell: f32,
    size: IVec2,
    floor: Vec<f32>,
    stacks: Vec<Stack>,
    /// Révision de chaque carreau, et dernière donnée.
    changed: Vec<u64>,
    revision: u64,
    /// Carreaux où la matière peut encore glisser.
    awake: BTreeSet<(i32, i32)>,
    /// Colonnes sous un pneu, une chenille ou un objet jusqu'au prochain éboulement : rien ne
    /// peut y glisser.
    covered: BTreeSet<(i32, i32)>,
}

impl Bed {
    /// Sol vide de `size` colonnes de `cell` mètres, sur un fond plat à 0.
    #[must_use]
    pub fn new(kind: SoilKind, cell: f32, size: IVec2) -> Self {
        let size = size.clamp(IVec2::splat(2), IVec2::splat(WIDEST));
        let count = (size.x * size.y) as usize;
        let tiles = (size + TILE - 1) / TILE;
        Self {
            kind,
            cell: cell.clamp(0.02, 2.0),
            size,
            floor: vec![0.0; count],
            stacks: vec![Stack::EMPTY; count],
            changed: vec![0; (tiles.x * tiles.y) as usize],
            revision: 0,
            awake: BTreeSet::new(),
            covered: BTreeSet::new(),
        }
    }

    /// Matière.
    #[must_use]
    pub fn kind(&self) -> SoilKind {
        self.kind
    }

    /// Côté d'une colonne (m).
    #[must_use]
    pub fn cell(&self) -> f32 {
        self.cell
    }

    /// Colonnes le long de X et de Z.
    #[must_use]
    pub fn size(&self) -> IVec2 {
        self.size
    }

    /// Carreaux le long de X et de Z.
    #[must_use]
    pub fn tiles(&self) -> IVec2 {
        (self.size + TILE - 1) / TILE
    }

    /// Change à chaque modification.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Révision du carreau `key`.
    #[must_use]
    pub fn tile_revision(&self, key: IVec2) -> u64 {
        let tiles = self.tiles();
        if key.cmplt(IVec2::ZERO).any() || key.cmpge(tiles).any() {
            return 0;
        }
        self.changed[(key.x + key.y * tiles.x) as usize]
    }

    /// Vrai tant que la matière glisse quelque part.
    #[must_use]
    pub fn is_moving(&self) -> bool {
        !self.awake.is_empty()
    }

    fn at(&self, c: IVec2) -> Option<usize> {
        (c.cmpge(IVec2::ZERO).all() && c.cmplt(self.size).all())
            .then(|| (c.x + c.y * self.size.x) as usize)
    }

    /// Colonne `c`.
    #[must_use]
    pub fn stack(&self, c: IVec2) -> Option<Stack> {
        self.at(c).map(|i| self.stacks[i])
    }

    /// Hauteur du fond dur sous la colonne `c`.
    #[must_use]
    pub fn floor(&self, c: IVec2) -> Option<f32> {
        self.at(c).map(|i| self.floor[i])
    }

    /// Hauteur de la surface à la colonne `c`.
    #[must_use]
    pub fn top(&self, c: IVec2) -> Option<f32> {
        self.at(c).map(|i| self.floor[i] + self.stacks[i].deep())
    }

    /// Remplace la colonne `c` (relevé reçu du serveur, partie rechargée).
    pub fn set(&mut self, c: IVec2, stack: Stack) {
        if let Some(i) = self.at(c) {
            self.stacks[i] = Stack {
                tight: stack.tight.max(FRESH as u16),
                ..stack
            };
            self.touch(c);
        }
    }

    /// Pose `deep` mètres de matière fraîche sur la colonne `c`.
    pub fn lay(&mut self, c: IVec2, deep: f32) {
        let mass = (deep.clamp(0.0, 1000.0) / GRAIN).round() as u32;
        self.set(
            c,
            Stack {
                mass,
                ..Stack::EMPTY
            },
        );
    }

    /// Pose le fond dur, colonne par colonne.
    pub fn set_floor(&mut self, height: impl Fn(IVec2) -> f32) {
        for z in 0..self.size.y {
            for x in 0..self.size.x {
                let c = IVec2::new(x, z);
                let h = height(c);
                if let Some(i) = self.at(c) {
                    self.floor[i] = if h.is_finite() { h } else { 0.0 };
                }
                self.touch(c);
            }
        }
    }

    /// Colonne la plus proche de `p`.
    #[must_use]
    pub fn column(&self, p: Vec2) -> IVec2 {
        (p / self.cell).round().as_ivec2()
    }

    /// Lecture entre quatre colonnes ; `None` hors du sol.
    fn between(&self, p: Vec2, read: impl Fn(usize) -> f32) -> Option<f32> {
        let g = p / self.cell;
        if !g.is_finite() || g.cmplt(Vec2::ZERO).any() {
            return None;
        }
        let low = g.floor().as_ivec2().min(self.size - 2);
        let f = g - low.as_vec2();
        if f.cmpgt(Vec2::ONE).any() {
            return None;
        }
        let v = |x, z| self.at(low + IVec2::new(x, z)).map(&read);
        let (a, b, c, d) = (v(0, 0)?, v(1, 0)?, v(0, 1)?, v(1, 1)?);
        Some((a + (b - a) * f.x) * (1.0 - f.y) + (c + (d - c) * f.x) * f.y)
    }

    /// Hauteur de la surface en `p`.
    #[must_use]
    pub fn height(&self, p: Vec2) -> Option<f32> {
        self.between(p, |i| self.floor[i] + self.stacks[i].deep())
    }

    /// Ce qu'une roue trouve en `p`, s'il y a assez de matière pour s'y enfoncer.
    #[must_use]
    pub fn footing(&self, p: Vec2) -> Option<Footing> {
        let deep = self.between(p, |i| self.stacks[i].deep())?;
        let most = (Soil::of(self.kind).packing - 1.0).max(1e-3);
        Some(Footing {
            kind: self.kind,
            deep,
            sunk: self.between(p, |i| f32::from(self.stacks[i].sunk) * 1e-4)?,
            packed: self
                .between(p, |i| (f32::from(self.stacks[i].tight) * 1e-3 - 1.0) / most)?
                .clamp(0.0, 1.0),
        })
        .filter(|f| f.deep > 0.005)
    }

    /// Matière totale, en unités de [`GRAIN`] × la surface d'une colonne.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.stacks.iter().map(|s| u64::from(s.mass)).sum()
    }

    /// Masse totale (kg).
    #[must_use]
    pub fn mass(&self) -> f64 {
        self.total() as f64 * self.unit()
    }

    /// Masse d'une unité dans une colonne (kg).
    #[must_use]
    pub fn unit(&self) -> f64 {
        f64::from(GRAIN) * f64::from(self.cell).powi(2) * f64::from(Soil::of(self.kind).density)
    }

    /// Note que la colonne `c` a changé, et réveille ce qui l'entoure.
    fn touch(&mut self, c: IVec2) {
        self.revision += 1;
        let tiles = self.tiles();
        for step in [IVec2::ZERO, IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y] {
            let near = c + step;
            if self.at(near).is_none() {
                continue;
            }
            let key = near / TILE;
            if step == IVec2::ZERO {
                self.changed[(key.x + key.y * tiles.x) as usize] = self.revision;
            }
            self.awake.insert((key.x, key.y));
        }
    }

    /// Ajoute `mass` unités fraîches à la colonne `i`.
    fn drop_on(&mut self, c: IVec2, mass: u32) {
        let Some(i) = self.at(c) else { return };
        if mass == 0 {
            return;
        }
        let s = &mut self.stacks[i];
        let sum = s.mass.saturating_add(mass);
        // Volume conservé : la matière fraîche garde le sien.
        let volume = f64::from(s.mass) / f64::from(s.tight) + f64::from(mass) / f64::from(FRESH);
        s.tight = (f64::from(sum) / volume).round().clamp(1000.0, 60000.0) as u16;
        // Une ornière comblée redevient molle.
        s.sunk = (u64::from(s.sunk) * u64::from(s.mass) / u64::from(sum.max(1))) as u16;
        if mass > s.mass / 4 {
            s.sunk = 0;
        }
        s.mass = sum;
        self.touch(c);
    }

    /// Verse `volume` m³ de matière fraîche en tas autour de `at`. Renvoie le volume posé.
    pub fn pour(&mut self, at: Vec2, radius: f32, volume: f32) -> f32 {
        let area = self.cell * self.cell;
        let want = (volume.max(0.0) / area / GRAIN).round() as u64;
        self.deposit(&self.disc(at, radius.max(self.cell)), want) as f32 * GRAIN * area
    }

    /// Ajoute une bosse de matière fraîche centrée sur `at`. Renvoie son volume (m³).
    pub fn raise(&mut self, at: Vec2, mound: &Mound) -> f32 {
        let area = self.cell * self.cell;
        let wide = mound.radius[0].max(mound.radius[1]);
        let mut volume = 0.0;
        for (c, _) in self.disc(at, wide) {
            let deep = mound.rise(c.as_vec2() * self.cell - at).max(0.0);
            self.deposit(&[(c, 1.0)], (deep / GRAIN).round() as u64);
            volume += deep * area;
        }
        volume
    }

    /// Plus forte pente (hauteur sur longueur) autour de la colonne `c`.
    #[must_use]
    pub fn slope(&self, c: IVec2) -> f32 {
        let top = |d: IVec2| self.top(c + d).or_else(|| self.top(c)).unwrap_or(0.0);
        let dx = top(IVec2::X) - top(-IVec2::X);
        let dz = top(IVec2::Y) - top(-IVec2::Y);
        dx.hypot(dz) / (2.0 * self.cell)
    }

    /// Colonnes autour de `at` et leur poids, en cloche.
    fn disc(&self, at: Vec2, radius: f32) -> Vec<(IVec2, f32)> {
        let reach = (radius / self.cell).ceil() as i32;
        let middle = self.column(at);
        let mut out = Vec::new();
        for z in -reach..=reach {
            for x in -reach..=reach {
                let c = middle + IVec2::new(x, z);
                let far = (c.as_vec2() * self.cell).distance(at) / radius;
                if far < 1.0 && self.at(c).is_some() {
                    out.push((c, 1.0 - far * far));
                }
            }
        }
        if out.is_empty() && self.at(middle).is_some() {
            out.push((middle, 1.0));
        }
        out
    }

    /// Répartit exactement `units` selon les poids. Renvoie ce qui a été posé.
    fn deposit(&mut self, over: &[(IVec2, f32)], units: u64) -> u64 {
        let sum: f64 = over.iter().map(|o| f64::from(o.1)).sum();
        if sum <= 0.0 {
            return 0;
        }
        let (mut given, mut so_far) = (0u64, 0.0);
        for (c, weight) in over {
            so_far += f64::from(*weight);
            let until = ((so_far / sum) * units as f64).round() as u64;
            let part = until.min(units) - given;
            self.drop_on(*c, u32::try_from(part).unwrap_or(u32::MAX));
            given += part;
        }
        given
    }

    /// Creuse autour de `at` jusqu'à la hauteur `bottom`, au plus `volume` m³. Renvoie le volume
    /// pris, compté en matière fraîche.
    pub fn dig(&mut self, at: Vec2, radius: f32, bottom: f32, volume: f32) -> f32 {
        let area = self.cell * self.cell;
        let mut left = (volume.max(0.0) / area / GRAIN).round() as u64;
        let mut taken = 0u64;
        for (c, _) in self.disc(at, radius.max(self.cell)) {
            let Some(i) = self.at(c) else { continue };
            let s = self.stacks[i];
            let keep = (bottom - self.floor[i]).max(0.0);
            let part = (1.0 - keep / s.deep().max(1e-6)).clamp(0.0, 1.0);
            let mass = ((s.mass as f32 * part) as u64).min(left);
            if mass == 0 {
                continue;
            }
            self.stacks[i].mass -= mass as u32;
            // Plus bas, le sol a été moins pressé que la surface enlevée.
            let removed = (s.deep() - self.stacks[i].deep()) * 1e4;
            self.stacks[i].sunk = s.sunk.saturating_sub(removed as u16);
            self.touch(c);
            taken += mass;
            left -= mass;
        }
        taken as f32 * GRAIN * area
    }

    /// Enfonce une forme dans le sol : `bottom` donne le dessous de la forme au-dessus d'un
    /// point, `None` à côté d'elle. La neige se tasse d'abord ; le reste est chassé sur les
    /// bords. Renvoie vrai si le sol a bougé.
    pub fn press(&mut self, low: Vec2, high: Vec2, bottom: impl Fn(Vec2) -> Option<f32>) -> bool {
        let (from, to) = (
            self.column(low).max(IVec2::ZERO),
            self.column(high).min(self.size - 1),
        );
        let tightest = (Soil::of(self.kind).packing * FRESH as f32) as u16;
        let mut under = Vec::new();
        let mut chased = 0u64;
        for z in from.y..=to.y {
            for x in from.x..=to.x {
                let c = IVec2::new(x, z);
                let (Some(i), Some(down)) = (self.at(c), bottom(c.as_vec2() * self.cell)) else {
                    continue;
                };
                let s = self.stacks[i];
                let deep = s.deep();
                let keep = (down - self.floor[i]).max(0.0);
                if deep - keep < 1e-4 {
                    // Dessous, mais sans la toucher : la matière chassée n'y va pas.
                    if deep - keep > -0.02 {
                        under.push(c);
                    }
                    continue;
                }
                under.push(c);
                let want = f32::from(s.tight) * deep / keep.max(1e-4);
                let tight = want.min(f32::from(tightest.max(s.tight))) as u16;
                let room = (keep / GRAIN * f32::from(tight) / FRESH as f32) as u32;
                let left = s.mass.min(room);
                chased += u64::from(s.mass - left);
                let more = ((deep - keep) * 1e4) as u32;
                self.stacks[i] = Stack {
                    mass: left,
                    tight,
                    sunk: (u32::from(s.sunk) + more).min(60000) as u16,
                };
                self.touch(c);
            }
        }
        self.covered.extend(under.iter().map(|c| (c.x, c.y)));
        if chased > 0 {
            let rim = self.rim(&under);
            let put = self.deposit(&rim, chased);
            // Bac trop petit pour la chasser : elle remonte sous la forme.
            let rest: Vec<_> = under.iter().map(|c| (*c, 1.0)).collect();
            self.deposit(&rest, chased - put);
        }
        chased > 0 || !under.is_empty()
    }

    /// Note que quelque chose est posé sur la colonne `c` sans s'enfoncer davantage.
    pub fn cover(&mut self, c: IVec2) {
        self.covered.insert((c.x, c.y));
    }

    /// Colonnes qui bordent `under`, les plus proches d'abord servies.
    fn rim(&self, under: &[IVec2]) -> Vec<(IVec2, f32)> {
        let inside: BTreeSet<(i32, i32)> = under.iter().map(|c| (c.x, c.y)).collect();
        let mut seen = inside.clone();
        let mut edge: Vec<IVec2> = under.to_vec();
        let mut out = Vec::new();
        for ring in 0..RIM {
            let mut next = Vec::new();
            for c in edge {
                for (step, _) in &NEIGHBORS[..4] {
                    let n = c + *step;
                    if self.at(n).is_some() && seen.insert((n.x, n.y)) {
                        out.push((n, (RIM - ring) as f32));
                        next.push(n);
                    }
                }
            }
            edge = next;
        }
        out
    }

    /// Fait glisser la matière pendant `dt` secondes : le sable jusqu'à son talus, la neige quand
    /// elle ne tient plus, la boue tant qu'elle coule.
    pub fn settle(&mut self, dt: f32) {
        if self.awake.is_empty() {
            self.covered.clear();
            return;
        }
        // Une avalanche avance d'environ un mètre par seconde.
        let rounds = (dt / self.cell).ceil().clamp(1.0, 8.0);
        for _ in 0..rounds as u32 {
            self.slide(dt / rounds);
        }
        self.covered.clear();
    }

    fn slide(&mut self, dt: f32) {
        let soil = Soil::of(self.kind);
        let tiles = std::mem::take(&mut self.awake);
        // Ce qui quitte chaque colonne, calculé sur l'état d'avant : l'ordre ne compte pas.
        let mut moves: Vec<(IVec2, IVec2, u32)> = Vec::new();
        for key in &tiles {
            let first = IVec2::new(key.0, key.1) * TILE;
            let last = (first + TILE).min(self.size);
            for z in first.y..last.y {
                for x in first.x..last.x {
                    let c = IVec2::new(x, z);
                    let Some(i) = self.at(c) else { continue };
                    let s = self.stacks[i];
                    if s.mass == 0 {
                        continue;
                    }
                    let (top, deep) = (self.floor[i] + s.deep(), s.deep());
                    let mut out = [0.0f32; 8];
                    for (n, (step, far)) in NEIGHBORS.iter().enumerate() {
                        let to = c + *step;
                        let Some(low) = self.top(to) else {
                            continue;
                        };
                        if self.covered.contains(&(to.x, to.y)) {
                            continue;
                        }
                        let run = far * self.cell;
                        let drop = top - low;
                        let over = if soil.thickness > 0.0 {
                            // Nappe de Bingham : elle s'arrête quand la pente ne vainc plus son
                            // seuil.
                            let pull = soil.density * 9.81 * deep * drop / run;
                            if pull <= soil.yields {
                                0.0
                            } else {
                                let b = soil.yields / pull;
                                let speed = pull * deep / (3.0 * soil.thickness)
                                    * (1.0 - 1.5 * b + 0.5 * b.powi(3));
                                (speed * deep * dt / self.cell * 0.5).min(0.1 * drop)
                            }
                        } else {
                            // Assez pour revenir au talus en quelques passes.
                            let excess = drop - soil.talus * run;
                            if excess > 0.0 && drop > soil.stands {
                                0.125 * excess
                            } else {
                                0.0
                            }
                        };
                        out[n] = over.min(deep);
                    }
                    let sum: f32 = out.iter().sum();
                    let scale = (deep / sum.max(1e-9)).min(1.0);
                    for (n, over) in out.iter().enumerate() {
                        let mass = (over * scale / GRAIN * f32::from(s.tight) / FRESH as f32)
                            .min(s.mass as f32) as u32;
                        // Moins d'un dixième de millimètre : arrêtée.
                        if mass >= 10 {
                            moves.push((c, c + NEIGHBORS[n].0, mass));
                        }
                    }
                }
            }
        }
        for (from, to, mass) in moves {
            let Some(i) = self.at(from) else { continue };
            let mass = mass.min(self.stacks[i].mass);
            self.stacks[i].mass -= mass;
            self.touch(from);
            self.drop_on(to, mass);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(kind: SoilKind, deep: f32) -> Bed {
        let mut bed = Bed::new(kind, 0.05, IVec2::splat(81));
        for z in 0..81 {
            for x in 0..81 {
                bed.drop_on(IVec2::new(x, z), (deep / GRAIN) as u32);
            }
        }
        bed
    }

    fn rest(bed: &mut Bed) {
        for _ in 0..2000 {
            bed.settle(0.05);
            if !bed.is_moving() {
                return;
            }
        }
        panic!("le sol glisse encore");
    }

    #[test]
    fn a_wheel_at_rest_does_not_dig() {
        let mut bed = flat(SoilKind::Sand, 0.6);
        let mass = bed.total();
        let tyre = |p: Vec2| (p - MIDDLE).abs().cmple(Vec2::splat(0.2)).all();
        bed.press(MIDDLE - 0.3, MIDDLE + 0.3, |p| tyre(p).then_some(0.5));
        for _ in 0..400 {
            // Le bourrelet glisse, mais rien ne repasse sous la roue.
            let load = Soil::of(SoilKind::Sand).sink(40_000.0, 0.4);
            let print = bed.footing(MIDDLE).map_or(0.0, |f| f.sunk);
            let top = bed.height(MIDDLE).unwrap_or(0.0);
            let bottom = top - (load - print).max(0.0);
            bed.press(MIDDLE - 0.3, MIDDLE + 0.3, |p| tyre(p).then_some(bottom));
            bed.settle(0.05);
        }
        let sunk = 0.6 - bed.height(MIDDLE).unwrap_or(0.0);
        assert!((0.09..0.2).contains(&sunk), "{sunk} m");
        assert_eq!(bed.total(), mass);
    }

    const MIDDLE: Vec2 = Vec2::splat(2.0);

    #[test]
    fn a_heap_of_sand_stops_at_its_angle_and_keeps_its_mass() {
        let mut bed = Bed::new(SoilKind::Sand, 0.05, IVec2::splat(81));
        let mut poured = 0.0;
        for _ in 0..100 {
            poured += bed.pour(MIDDLE, 0.1, 0.005);
            bed.settle(0.05);
        }
        rest(&mut bed);
        let height = |d: f32| bed.height(MIDDLE + Vec2::new(d, 0.0)).unwrap_or(0.0);
        let angle = ((height(0.2) - height(0.7)) / 0.5).atan().to_degrees();
        assert!((angle - 34.0).abs() < 2.0, "{angle}°");
        // En diagonale aussi : le tas est rond.
        let slant = |d: f32| {
            bed.height(MIDDLE + Vec2::splat(d * std::f32::consts::FRAC_1_SQRT_2))
                .unwrap_or(0.0)
        };
        let angle = ((slant(0.2) - slant(0.7)) / 0.5).atan().to_degrees();
        assert!((angle - 34.0).abs() < 3.0, "{angle}°");
        assert!((bed.mass() / (f64::from(poured) * 1700.0) - 1.0).abs() < 1e-4);
        let before = bed.total();
        bed.dig(MIDDLE, 0.3, 0.05, 0.02);
        let after = bed.total();
        assert!(after < before);
        rest(&mut bed);
        assert_eq!(bed.total(), after);
    }

    #[test]
    fn a_wheel_leaves_a_rut_between_two_rims() {
        for kind in SoilKind::ALL {
            let mut bed = flat(kind, 0.4);
            let before = bed.total();
            let rut = |p: Vec2| ((p.x - 2.0).abs() <= 0.1).then_some(0.3);
            assert!(bed.press(Vec2::new(1.9, 1.0), Vec2::new(2.1, 3.0), rut));
            assert_eq!(bed.total(), before, "{kind:?}");
            let bottom = bed.height(MIDDLE).unwrap_or(0.0);
            assert!((bottom - 0.3).abs() < 1e-3, "{kind:?} : {bottom}");
            let rim = bed.height(MIDDLE + Vec2::X * 0.2).unwrap_or(0.0);
            // La neige se tasse sans déborder.
            assert_eq!(rim > 0.41, kind != SoilKind::Snow, "{kind:?} : {rim}");
            let under = bed.footing(MIDDLE).unwrap_or_default();
            assert!((under.sunk - 0.1).abs() < 0.002, "{under:?}");
            rest(&mut bed);
            assert_eq!(bed.total(), before);
        }
    }

    #[test]
    fn snow_keeps_its_walls_and_mud_closes_again() {
        let hole = |kind| {
            let mut bed = flat(kind, 0.4);
            bed.dig(MIDDLE, 0.3, 0.1, 1.0);
            for _ in 0..1200 {
                bed.settle(0.05);
            }
            bed.height(MIDDLE).unwrap_or(0.0)
        };
        assert!(hole(SoilKind::Snow) < 0.11);
        assert!(hole(SoilKind::Mud) > 0.25, "{}", hole(SoilKind::Mud));
    }

    #[test]
    fn nothing_happens_outside() {
        let mut bed = flat(SoilKind::Sand, 0.1);
        rest(&mut bed);
        let revision = bed.revision();
        assert_eq!(bed.height(Vec2::new(-0.1, 1.0)), None);
        assert_eq!(bed.height(Vec2::splat(4.01)), None);
        assert_eq!(bed.height(Vec2::NAN), None);
        assert_eq!(bed.dig(Vec2::splat(-9.0), 0.5, 0.0, 1.0), 0.0);
        assert_eq!(bed.pour(Vec2::splat(-9.0), 0.5, 1.0), 0.0);
        assert_eq!(bed.revision(), revision);
    }
}
