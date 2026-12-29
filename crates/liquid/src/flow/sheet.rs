//! Surface de l'eau vue d'un point : fine tout près, plus grossière au loin.
//!
//! L'étendue est découpée en carrés de 32 × 32 valeurs, quatre fois plus grands à chaque niveau.
//! L'image d'une partie locale et le réseau utilisent les mêmes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{Vec2, Vec3};
use se_ecs::component::Component;

use super::field::{FlowSample, FlowView};
use super::grid::{FlowGrid, TILE};
use super::silt::{MURK, MURK_SIDE, murk_share};

/// Valeurs par côté d'un carré.
pub const PATCH_SIDE: usize = TILE;
pub(super) const VALUES: usize = PATCH_SIDE * PATCH_SIDE;
/// Un carré est coupé en quatre quand on en est plus près que cette part de son côté.
const REACH: f32 = 0.75;
/// Épaisseur en dessous de laquelle le sol passe pour sec (m) : ce qu'une vague ou une chute laisse
/// derrière elle se voit encore.
const FILM: f32 = 5e-4;
/// L'eau qui avance sur du sec rejoint le sol, au plus aussi loin dessous (m).
pub(super) const SUNK: f32 = 0.03;
/// Cases mouillées, sur huit, autour d'une case sèche qui longe un front droit.
const STRAIGHT: f32 = 3.0;

/// Carré de l'étendue : niveau (0 = une valeur par case, puis de deux en deux) et place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PatchKey {
    /// Une valeur couvre `2^level` cases de côté.
    pub level: u8,
    /// Rang vers +X.
    pub x: u16,
    /// Rang vers +Z.
    pub z: u16,
}

impl PatchKey {
    /// Cases par côté.
    fn span(self) -> u32 {
        (PATCH_SIDE as u32) << self.level
    }

    /// `true` si `self` contient `other` (ou est le même).
    pub(super) fn covers(self, other: Self) -> bool {
        other.level <= self.level && {
            let shift = self.level - other.level;
            (other.x >> shift, other.z >> shift) == (self.x, self.z)
        }
    }

    /// `true` si les deux carrés se touchent, même par un coin.
    #[must_use]
    pub fn touches(self, other: Self) -> bool {
        let range = |rank: u16, key: Self| {
            let low = u32::from(rank) * key.span();
            (low, low + key.span())
        };
        let near = |a: (u32, u32), b: (u32, u32)| a.0 <= b.1 && b.0 <= a.1;
        near(range(self.x, self), range(other.x, other))
            && near(range(self.z, self), range(other.z, other))
    }

    fn children(self) -> [Self; 4] {
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, z)| Self {
            level: self.level - 1,
            x: self.x * 2 + x,
            z: self.z * 2 + z,
        })
    }
}

/// Ce qu'une valeur décrit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Wet {
    /// Rien.
    #[default]
    Dry = 0,
    /// Juste après la dernière case mouillée : prolonge la surface sous la rive ou jusqu'au sol.
    Shore = 1,
    /// Liquide.
    Wet = 2,
}

/// Valeurs d'un carré, rangées par Z puis X. Hauteurs à partir de l'origine de l'étendue.
#[derive(Debug, Clone, PartialEq)]
pub struct Patch {
    /// Place.
    pub key: PatchKey,
    /// Surface (m).
    pub height: Vec<f32>,
    /// Sol (m).
    pub bed: Vec<f32>,
    /// Courant (m/s).
    pub flow: Vec<[f32; 2]>,
    /// Nature de chaque valeur.
    pub wet: Vec<Wet>,
    /// Trouble par bloc de 8 × 8 valeurs, rangés par Z puis X : 0 si rien ne le dit, puis de 1
    /// (claire) à 255 (voir [`murk_share`]).
    pub murk: [u8; MURK],
}

/// Carrés à montrer à qui se tient en `eye` (X, Z depuis le coin de l'étendue).
pub(super) fn select(size: [u32; 2], cell: f32, eye: Vec2) -> Vec<PatchKey> {
    let longest = size[0].max(size[1]).max(1);
    let top = longest.div_ceil(PATCH_SIDE as u32).next_power_of_two();
    let mut stack = vec![PatchKey {
        level: top.trailing_zeros() as u8,
        x: 0,
        z: 0,
    }];
    let mut out = Vec::new();
    while let Some(key) = stack.pop() {
        let span = key.span();
        let (x, z) = (u32::from(key.x) * span, u32::from(key.z) * span);
        if x >= size[0] || z >= size[1] {
            continue;
        }
        let side = span as f32 * cell;
        let low = Vec2::new(x as f32, z as f32) * cell;
        let away = eye.distance(eye.clamp(low, low + side));
        if key.level > 0 && away < side * REACH {
            stack.extend(key.children());
        } else {
            out.push(key);
        }
    }
    out
}

/// Cases résumées par une valeur.
#[derive(Clone, Copy, Default)]
struct Block {
    height: f32,
    /// Sol moyen, sous l'eau seulement si le bloc est mouillé : une rue entre deux maisons
    /// garde sa vraie profondeur vue de loin.
    bed: f32,
    flow: Vec2,
    /// Sol le plus bas et le plus haut.
    span: [f32; 2],
    wet: bool,
    inside: bool,
}

fn block(grid: &FlowGrid, key: PatchKey, x: i64, z: i64) -> Block {
    let size = 1_i64 << key.level;
    // Au loin, seize cases suffisent à résumer un bloc.
    let stride = (size / 4).max(1);
    let [w, h] = grid.size().map(i64::from);
    let (mut out, mut count, mut wet) = (Block::default(), 0.0_f32, 0.0_f32);
    let mut under = 0.0;
    out.span = [f32::MAX, f32::MIN];
    let mut dz = stride / 2;
    while dz < size {
        let mut dx = stride / 2;
        while dx < size {
            let (cx, cz) = (x * size + dx, z * size + dz);
            dx += stride;
            if cx < 0 || cz < 0 || cx >= w || cz >= h {
                continue;
            }
            let (cx, cz) = (cx as u32, cz as u32);
            let bed = grid.bed(cx, cz);
            count += 1.0;
            out.bed += bed;
            out.span = [out.span[0].min(bed), out.span[1].max(bed)];
            if grid.depth(cx, cz) > FILM {
                wet += 1.0;
                under += bed;
                out.height += grid.surface(cx, cz);
                out.flow += Vec2::from(grid.velocity(cx, cz));
            }
        }
        dz += stride;
    }
    if count > 0.0 {
        out.inside = true;
        out.bed /= count;
        out.wet = wet >= count * 0.25;
        if out.wet {
            out.bed = under / wet;
        }
        if wet > 0.0 {
            out.height /= wet;
            out.flow /= wet;
        }
    }
    out
}

/// L'eau bouge-t-elle dans ce carré ?
pub(super) fn is_moving(grid: &FlowGrid, key: PatchKey) -> bool {
    let along = |rank: u16| u32::from(rank) * key.span()..(u32::from(rank) + 1) * key.span();
    grid.is_moving(along(key.x), along(key.z))
}

/// Lit un carré. `None` s'il est sec.
pub(super) fn read_patch(grid: &FlowGrid, key: PatchKey) -> Option<Patch> {
    const WIDE: usize = PATCH_SIDE + 2;
    let start = |rank: u16| i64::from(rank) * PATCH_SIDE as i64 - 1;
    let (x0, z0) = (start(key.x), start(key.z));
    let mut blocks = Vec::with_capacity(WIDE * WIDE);
    for z in 0..WIDE as i64 {
        for x in 0..WIDE as i64 {
            blocks.push(block(grid, key, x0 + x, z0 + z));
        }
    }
    if !blocks.iter().any(|b| b.wet) {
        return None;
    }
    let mut patch = Patch {
        key,
        height: vec![0.0; VALUES],
        bed: vec![0.0; VALUES],
        flow: vec![[0.0; 2]; VALUES],
        wet: vec![Wet::Dry; VALUES],
        murk: murk_of(grid, key),
    };
    let spacing = grid.cell() * (1_u32 << key.level) as f32;
    for z in 0..PATCH_SIDE {
        for x in 0..PATCH_SIDE {
            let (i, at) = (z * PATCH_SIDE + x, (z + 1) * WIDE + x + 1);
            let here = blocks[at];
            patch.bed[i] = here.bed;
            if here.wet && key.level > 0 && parts(&blocks, at, WIDE, spacing) {
                patch.wet[i] = Wet::Shore;
                patch.height[i] = here.height;
                patch.bed[i] = here.span[1];
                continue;
            }
            if here.wet {
                patch.wet[i] = Wet::Wet;
                patch.height[i] = here.height;
                patch.flow[i] = here.flow.to_array();
                continue;
            }
            if !here.inside {
                continue;
            }
            let place = (x0 + 1 + x as i64, z0 + 1 + z as i64);
            let near = |dx: i64, dz: i64| {
                let b = blocks[(at as i64 + dz * WIDE as i64 + dx) as usize];
                if !b.wet {
                    return None;
                }
                let stopped = if key.level > 0 {
                    // Une chute plus haute qu'une valeur : un mur mince la retient peut-être.
                    b.height - here.span[0] > spacing
                        && held(grid, key.level, place, (dx, dz), b.height)
                } else {
                    walled(grid, place, (dx, dz))
                };
                (!stopped).then_some((b.height, b.height - b.bed))
            };
            let sides = [(-1, 0), (1, 0), (0, -1), (0, 1)];
            let corners = [(-1, -1), (1, -1), (-1, 1), (1, 1)];
            let mean = |of: [(i64, i64); 4]| {
                let found = of.iter().filter_map(|(x, z)| near(*x, *z));
                let (sum, deep, count) = found.fold((0.0, 0.0, 0.0_f32), |(s, d, n), (h, t)| {
                    (s + h, d + t.max(0.0), n + 1.0)
                });
                (count > 0.0).then(|| (sum / count, deep / count, count))
            };
            let (beside, across) = (mean(sides), mean(corners));
            let around = [beside, across].iter().flatten().map(|m| m.2).sum::<f32>();
            if let Some((surface, deep, _)) = beside.or(across) {
                // Au loin, un mur plus mince qu'une valeur : l'eau ne ressort pas derrière.
                let [low, high] = here.span;
                if low < surface && high > surface && high - low > spacing {
                    continue;
                }
                patch.wet[i] = Wet::Shore;
                patch.height[i] = if here.bed >= surface {
                    surface
                } else {
                    // Aussi loin sous le sol que l'eau est au-dessus : le bord passe entre les deux
                    // cases, plus près d'un creux du front, plus loin d'une pointe. Bien plus bas,
                    // il suivrait chaque case, en marches d'escalier.
                    here.bed - (deep * STRAIGHT / around).min(SUNK)
                };
            }
        }
    }
    Some(patch)
}

/// Trouble des blocs d'un carré : ce qu'on en lit au milieu de quatre quarts mouillés.
fn murk_of(grid: &FlowGrid, key: PatchKey) -> [u8; MURK] {
    let side = (key.span() / MURK_SIDE as u32).max(1);
    std::array::from_fn(|n| {
        let corner = |rank: u16, k: usize| u32::from(rank) * key.span() + k as u32 * side;
        let (x, z) = (corner(key.x, n % MURK_SIDE), corner(key.z, n / MURK_SIDE));
        let (mut sum, mut count) = (0, 0);
        for (dx, dz) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
            let code = grid.murk(x + dx * side / 4, z + dz * side / 4);
            if code > 0 {
                (sum, count) = (sum + u32::from(code), count + 1);
            }
        }
        sum.checked_div(count).unwrap_or(0) as u8
    })
}

/// Au loin, un bloc mouillé contient-il un mur entre deux eaux de hauteurs différentes, ou entre
/// l'eau et un sol bien plus bas ?
fn parts(blocks: &[Block], at: usize, wide: usize, spacing: f32) -> bool {
    let here = blocks[at];
    let sides = [at - 1, at + 1, at - wide, at + wide];
    here.span[1] > here.height
        && sides.iter().any(|n| {
            let next = blocks[*n];
            let level = if next.wet { next.height } else { next.span[0] };
            next.inside && here.span[1] > level && (level - here.height).abs() > spacing * 0.5
        })
}

/// Du bloc `(x, z)` à son voisin mouillé, un mur dépasse-t-il la surface `height` ?
fn held(grid: &FlowGrid, level: u8, (x, z): (i64, i64), (dx, dz): (i64, i64), height: f32) -> bool {
    let size = 1_i64 << level;
    let [w, h] = grid.size().map(i64::from);
    let (cx, cz) = (x * size + size / 2, z * size + size / 2);
    // Jusqu'au bord opposé du voisin : l'eau peut n'en mouiller que le fond.
    let last = size + size / 2;
    let inside = |at: i64, count: i64| (0..count).contains(&at);
    (0..=last).any(|n| {
        let (px, pz) = (cx + dx * n, cz + dz * n);
        // En biais au bord de l'étendue, on finit tout droit.
        let next = (
            if inside(px + dx, w) { dx } else { 0 },
            if inside(pz + dz, h) { dz } else { 0 },
        );
        inside(px, w)
            && inside(pz, h)
            && (grid.bed(px as u32, pz as u32) > height
                || (n < last && walled(grid, (px, pz), next)))
    })
}

/// Un muret sépare-t-il deux cases voisines ? En biais, un des deux chemins doit être libre.
fn walled(grid: &FlowGrid, (x, z): (i64, i64), (dx, dz): (i64, i64)) -> bool {
    let closed =
        |x: i64, z: i64, axis: usize| x >= 0 && z >= 0 && grid.is_walled(x as u32, z as u32, axis);
    let along_x = |z: i64| dx != 0 && closed(x + dx.min(0), z, 0);
    let along_z = |x: i64| dz != 0 && closed(x, z + dz.min(0), 1);
    if dx != 0 && dz != 0 {
        (along_x(z) || along_z(x + dx)) && (along_z(x) || along_x(z + dz))
    } else {
        along_x(z) || along_z(x)
    }
}

/// Surface d'une étendue qui coule, prête à dessiner. Reçue du serveur, ou lue sur place.
#[derive(Component, Debug, Clone, Default)]
pub struct FlowSheet {
    /// Coin le plus petit.
    pub origin: Vec3,
    /// Côté d'une case (m).
    pub cell: f32,
    /// Cases (X, Z).
    pub size: [u32; 2],
    /// Nom du liquide.
    pub liquid: String,
    /// Carrés mouillés, sans recouvrement.
    pub patches: BTreeMap<PatchKey, Arc<Patch>>,
    /// Carrés où l'eau bougeait à la dernière lecture.
    pub(super) moving: BTreeSet<PatchKey>,
}

impl FlowSheet {
    /// Surface de `view` pour qui regarde depuis `eye`.
    #[must_use]
    pub fn of(view: &FlowView, liquid: &str, eye: Vec3) -> Self {
        let mut sheet = Self::default();
        sheet.refresh(view, liquid, eye, true);
        sheet
    }

    /// Relit `view` ; un carré dont l'eau n'a pas changé garde ses valeurs (le même `Arc`).
    /// `all` : relit aussi les carrés endormis, si des ticks n'ont pas été lus.
    pub fn refresh(&mut self, view: &FlowView, liquid: &str, eye: Vec3, all: bool) {
        let grid = view.grid();
        let corner = eye - view.origin();
        let keys = select(grid.size(), grid.cell(), Vec2::new(corner.x, corner.z));
        let same = self.origin == view.origin()
            && (self.cell, self.size) == (grid.cell(), grid.size())
            && self.liquid == liquid;
        let (old, moved) = (&self.patches, &self.moving);
        let moving: BTreeSet<PatchKey> = keys
            .iter()
            .copied()
            .filter(|k| is_moving(grid, *k))
            .collect();
        let asleep = |key: &PatchKey| {
            same && !all && !moving.contains(key) && !moved.contains(key) && old.contains_key(key)
        };
        let read = se_core::par_map(&keys, 4, |_, key| {
            if asleep(key) {
                return old.get(key).map(Arc::clone);
            }
            let new = read_patch(grid, *key)?;
            match old.get(key) {
                Some(known) if same && **known == new => Some(Arc::clone(known)),
                _ => Some(Arc::new(new)),
            }
        });
        *self = Self {
            origin: view.origin(),
            cell: grid.cell(),
            size: grid.size(),
            liquid: liquid.to_owned(),
            patches: keys
                .into_iter()
                .zip(read)
                .filter_map(|(key, patch)| Some((key, patch?)))
                .collect(),
            moving,
        };
    }

    /// Valeur du bloc (`x`, `z`) du niveau `level`, au plus fin connu à cet endroit.
    #[must_use]
    pub fn value(&self, level: u8, x: i64, z: i64) -> Option<(&Patch, usize)> {
        if x < 0 || z < 0 {
            return None;
        }
        // Centre du bloc, en demi-cases, pour le retrouver à un autre niveau.
        let (cx, cz) = (((2 * x + 1) << level) / 2, ((2 * z + 1) << level) / 2);
        (0..=u8::try_from(MAX_LEVEL).unwrap_or(7)).find_map(|l| {
            let side = PATCH_SIDE as i64;
            let (bx, bz) = (cx >> l, cz >> l);
            let key = PatchKey {
                level: l,
                x: u16::try_from(bx / side).ok()?,
                z: u16::try_from(bz / side).ok()?,
            };
            let patch = self.patches.get(&key)?;
            Some((&**patch, (bz % side * side + bx % side) as usize))
        })
    }

    /// Part de grains de l'eau au coin (`x`, `z`) des valeurs du niveau `level`, sans marche d'un
    /// bloc à l'autre.
    #[must_use]
    pub fn murk(&self, level: u8, x: i64, z: i64) -> f32 {
        const BLOCK: i64 = (PATCH_SIDE / MURK_SIDE) as i64;
        let split = |v: i64| {
            let low = (v - BLOCK / 2).div_euclid(BLOCK);
            let along = (v - BLOCK / 2).rem_euclid(BLOCK) as f32 / BLOCK as f32;
            (low * BLOCK + BLOCK / 2, along)
        };
        let ((x0, tx), (z0, tz)) = (split(x), split(z));
        let (mut sum, mut all) = (0.0, 0.0);
        for (dx, dz, part) in [
            (0, 0, (1.0 - tx) * (1.0 - tz)),
            (BLOCK, 0, tx * (1.0 - tz)),
            (0, BLOCK, (1.0 - tx) * tz),
            (BLOCK, BLOCK, tx * tz),
        ] {
            let Some((patch, i)) = self.value(level, x0 + dx, z0 + dz) else {
                continue;
            };
            let block = PATCH_SIDE / MURK_SIDE;
            let code = patch.murk[i / PATCH_SIDE / block * MURK_SIDE + i % PATCH_SIDE / block];
            if code > 0 {
                sum += part * murk_share(code);
                all += part;
            }
        }
        if all > 1e-4 { sum / all } else { 0.0 }
    }

    /// Surface et courant en un point. `None` au sec.
    #[must_use]
    pub fn sample(&self, p: Vec3) -> Option<FlowSample> {
        let at = Vec2::new(p.x - self.origin.x, p.z - self.origin.z) / self.cell;
        let (patch, i) = self.value(0, at.x.floor() as i64, at.y.floor() as i64)?;
        if patch.wet[i] != Wet::Wet {
            return None;
        }
        let level = patch.key.level;
        let step = (1_u32 << level) as f32;
        let f = at / step - 0.5;
        let base = f.floor();
        let t = f - base;
        let (mut surface, mut velocity, mut slope, mut total) = (0.0, Vec2::ZERO, Vec2::ZERO, 0.0);
        let mut corner = [None; 4];
        for (n, slot) in corner.iter_mut().enumerate() {
            let (dx, dz) = (n % 2, n / 2);
            let Some((q, j)) =
                self.value(level, base.x as i64 + dx as i64, base.y as i64 + dz as i64)
            else {
                continue;
            };
            if q.wet[j] != Wet::Wet {
                continue;
            }
            *slot = Some(q.height[j]);
            let weight =
                (if dx == 1 { t.x } else { 1.0 - t.x }) * (if dz == 1 { t.y } else { 1.0 - t.y });
            surface += weight * q.height[j];
            velocity += weight * Vec2::from(q.flow[j]);
            total += weight;
        }
        if total <= 1e-6 {
            (surface, velocity, total) = (patch.height[i], Vec2::from(patch.flow[i]), 1.0);
        }
        let spacing = step * self.cell;
        for (axis, pairs) in [[(0, 1), (2, 3)], [(0, 2), (1, 3)]].into_iter().enumerate() {
            let steps: Vec<f32> = pairs
                .iter()
                .filter_map(|(a, b)| Some((corner[*b]? - corner[*a]?) / spacing))
                .collect();
            if !steps.is_empty() {
                slope[axis] = steps.iter().sum::<f32>() / steps.len() as f32;
            }
        }
        Some(FlowSample {
            surface: self.origin.y + surface / total,
            bed: self.origin.y + patch.bed[i],
            velocity: velocity / total,
            slope,
        })
    }
}

/// Niveau le plus grossier d'une grille de côté maximal.
const MAX_LEVEL: u32 = (super::grid::MAX_SIDE / PATCH_SIDE as u32).trailing_zeros();

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Un barrage d'une seule case retient 2,8 m d'eau : à aucun niveau l'image ne montre d'eau
    /// de l'autre côté.
    #[test]
    fn thin_dam_leaks_at_no_level() {
        for (thin, film) in [(false, 0.0), (true, 0.0), (false, 0.05)] {
            for dam in 60..64_u32 {
                let mut grid = FlowGrid::new([128, 128], 0.4).unwrap();
                for x in 0..128 {
                    if thin {
                        grid.set_wall(x, dam - 1, 1, Some(3.6), None);
                    } else {
                        grid.set_bed(x, dam, 3.6);
                    }
                    for z in 0..dam {
                        grid.pour(x, z, 2.8 * 0.4 * 0.4);
                    }
                }
                for x in 0..128 {
                    for z in dam + 1..128 {
                        grid.pour(x, z, film * 0.16);
                    }
                }
                for level in 1..=2_u8 {
                    let side = (128 / PATCH_SIDE as u16) >> level;
                    for (x, z) in (0..side).flat_map(|x| (0..side).map(move |z| (x, z))) {
                        let Some(patch) = read_patch(&grid, PatchKey { level, x, z }) else {
                            continue;
                        };
                        if film > 0.0 {
                            // Une flaque derrière : jamais deux eaux voisines sans le mur.
                            for i in (0..VALUES - PATCH_SIDE).filter(|i| {
                                [*i, i + PATCH_SIDE].map(|n| patch.wet[n]) == [Wet::Wet; 2]
                            }) {
                                let fall = patch.height[i] - patch.height[i + PATCH_SIDE];
                                assert!(fall.abs() < 0.5, "niveau {level}, mur {dam} : {fall}");
                            }
                            continue;
                        }
                        let low = (0..VALUES)
                            .filter(|i| patch.wet[*i] != Wet::Dry)
                            .map(|i| patch.height[i])
                            .fold(f32::MAX, f32::min);
                        assert!(
                            low > 2.7,
                            "niveau {level}, mur {dam} (mince : {thin}) : {low}"
                        );
                    }
                }
            }
        }
    }

    /// Un filet d'eau avance en biais sur un sol plat : son bord dessiné suit la ligne du front, pas
    /// les cases une à une.
    #[test]
    fn a_slanted_front_is_not_a_staircase() {
        let mut grid = FlowGrid::new([32, 32], 0.05).unwrap();
        // Le front passe par x + z / 2 = 20 cases.
        let front = |z: f32| 20.0 - z / 2.0;
        for (x, z) in (0..32).flat_map(|x| (0..32).map(move |z| (x, z))) {
            if (x as f32 + 0.5) < front(z as f32 + 0.5) {
                grid.pour(x, z, 0.004 * 0.05 * 0.05);
            }
        }
        let key = PatchKey {
            level: 0,
            x: 0,
            z: 0,
        };
        let patch = read_patch(&grid, key).unwrap();
        // Un coin vaut la moyenne des cases autour, comme dans le maillage.
        let corner = |x: usize, z: usize| {
            let around = [(1, 1), (0, 1), (1, 0), (0, 0)]
                .map(|(dx, dz)| (z - dz) * PATCH_SIDE + x - dx)
                .map(|i| (patch.wet[i] != Wet::Dry).then_some(patch.height[i]));
            let count = around.iter().flatten().count();
            (count > 0).then(|| around.iter().flatten().sum::<f32>() / count as f32)
        };
        let gaps: Vec<f32> = (2..30)
            .map(|z| {
                let (x, a, b) = (1..31)
                    .find_map(|x| match (corner(x, z)?, corner(x + 1, z)?) {
                        (a, b) if a > 0.0 && b <= 0.0 => Some((x, a, b)),
                        _ => None,
                    })
                    .unwrap();
                x as f32 + a / (a - b) - front(z as f32)
            })
            .collect();
        let spread = gaps.iter().copied().fold(f32::MIN, f32::max)
            - gaps.iter().copied().fold(f32::MAX, f32::min);
        assert!(
            spread < 0.35,
            "le bord s'écarte de {spread} case : {gaps:?}"
        );
        assert!(gaps.iter().all(|g| g.abs() < 0.35), "{gaps:?}");
    }
}
