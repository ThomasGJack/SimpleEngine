//! Sillages : un corps plongé prend la place de l'eau. En avançant, il la pousse devant lui et
//! laisse un creux derrière : la vague d'étrave et le sillage viennent du calcul lui-même.
//!
//! La grille contient alors l'eau et la place prise par les corps ([`FlowGrid::displaced`]) : le
//! niveau monte quand un corps est posé dans l'eau, et redescend quand on l'en sort.

use std::collections::BTreeMap;

use bevy_ecs::entity::Entity;
use glam::{Vec2, Vec3};

use super::field::{FlowSample, FlowView};
use super::grid::{FlowGrid, UNITS};
use crate::Solid;

/// Écart trop petit pour réveiller l'eau (unités de hauteur) : un demi-millimètre.
const STILL: i32 = (UNITS * 0.0005) as i32;
/// Temps que met l'eau à se ranger autour d'un corps (s). Plus court, la vague d'un corps qui se
/// balance reviendrait l'entretenir.
const SETTLING: f32 = 1.0;
/// Tirant d'eau le plus grand (m).
const DEEPEST: f32 = 64.0;
/// Au-delà, un corps ne suit plus la forme des cases (cases).
const WIDEST: u32 = 512;

/// Case couverte par un corps, avec l'altitude du dessous et du dessus du corps à cet endroit,
/// depuis la base de la grille.
type Covered = ((u32, u32), [f32; 2]);

/// Cases mouillées sous un corps ; celle de son centre s'il est plus petit qu'une case.
fn footprint(view: &FlowView, solid: &Solid) -> Vec<Covered> {
    let grid = view.grid();
    let (cell, size) = (grid.cell(), grid.size());
    let reach = solid.reach();
    let local = solid.center - view.origin();
    let range = |center: f32, half: f32, count: u32| {
        let low = ((center - half) / cell).floor().max(0.0) as u32;
        let high = ((center + half) / cell).ceil().max(0.0) as u32;
        low.min(count)..high.min(count)
    };
    let (xs, zs) = (
        range(local.x, reach.x, size[0]),
        range(local.z, reach.z, size[1]),
    );
    let mut out = Vec::new();
    if xs.is_empty() || zs.is_empty() || xs.len() as u32 > WIDEST || zs.len() as u32 > WIDEST {
        return out;
    }
    let turn = solid.rotation.inverse();
    let up = turn * Vec3::Y;
    for z in zs {
        for x in xs.clone() {
            if grid.depth(x, z) <= 0.0 {
                continue;
            }
            let middle = Vec2::new(x as f32 + 0.5, z as f32 + 0.5) * cell;
            let from = turn * Vec3::new(middle.x - local.x, 0.0, middle.y - local.z);
            if let Some((low, high)) = column(from, up, solid.half) {
                out.push(((x, z), [local.y + low, local.y + high]));
            }
        }
    }
    if out.is_empty()
        && let Some((x, z)) = view.cell_at(solid.center)
        && grid.depth(x, z) > 0.0
    {
        out.push(((x, z), [local.y - reach.y, local.y + reach.y]));
    }
    out
}

/// Corps qui vient d'entrer dans l'eau.
pub(super) struct Entry {
    pub entity: Entity,
    /// Point d'entrée, à la surface.
    pub at: Vec3,
    /// Rayon du corps vu de dessus (m).
    pub radius: f32,
    /// Volume déjà plongé (m³).
    pub volume: f32,
}

/// Volume pris par chaque corps, lissé dans le temps.
pub(super) type Afloat = BTreeMap<Entity, f32>;

/// Épaisseur prise par les corps `solids` dans chaque case mouillée, en unités de hauteur.
fn wanted(
    view: &FlowView,
    solids: &[(Entity, &Solid)],
    afloat: &mut Afloat,
    entries: &mut Vec<Entry>,
    dt: f32,
) -> BTreeMap<(u32, u32), i32> {
    let mut out = BTreeMap::new();
    let mut now = Afloat::new();
    let area = view.grid().cell() * view.grid().cell();
    for (entity, solid) in solids {
        let Some(around) = view.around(solid) else {
            continue;
        };
        let volume = solid.below(around.surface).volume;
        let cells = footprint(view, solid);
        if cells.is_empty() || (volume <= 0.0 && !afloat.contains_key(entity)) {
            continue;
        }
        let known = afloat.get(entity).copied().unwrap_or_else(|| {
            // Une partie rechargée : le corps était déjà dans l'eau.
            let soaked = cells
                .iter()
                .any(|(at, _)| view.grid().taken.contains_key(at));
            if soaked {
                return volume;
            }
            entries.push(Entry {
                entity: *entity,
                at: solid.center.with_y(around.surface),
                radius: (solid.projected_area(Vec3::Y) / std::f32::consts::PI).sqrt(),
                volume,
            });
            0.0
        });
        let volume = known + (volume - known) * (dt / SETTLING).min(1.0);
        now.insert(*entity, volume);
        // Tirant d'eau de chaque case : la hauteur du corps à cet endroit.
        let level = around.surface - view.origin().y;
        let drawn = |[low, high]: [f32; 2]| (level.min(high) - low).max(1e-3);
        let total: f32 = cells.iter().map(|(_, span)| drawn(*span)).sum();
        for (at, span) in cells {
            let depth = (volume / area * drawn(span) / total).min(DEEPEST);
            *out.entry(at).or_insert(0) += (depth * UNITS) as i32;
        }
    }
    *afloat = now;
    out
}

/// Entrée et sortie d'une droite dans une boîte centrée à l'origine, le long de `dir`.
fn column(from: Vec3, dir: Vec3, half: Vec3) -> Option<(f32, f32)> {
    let (mut low, mut high) = (f32::MIN, f32::MAX);
    for axis in 0..3 {
        let (p, d, h) = (from[axis], dir[axis], half[axis]);
        if d.abs() < 1e-6 {
            if p.abs() > h {
                return None;
            }
            continue;
        }
        let (a, b) = ((-h - p) / d, (h - p) / d);
        low = low.max(a.min(b));
        high = high.min(a.max(b));
    }
    (high > low).then_some((low, high))
}

impl FlowView {
    /// L'eau autour d'un corps : niveau, pente et courant moyens, à quelque distance de la place
    /// qu'il prend. Au ras de la coque, sa propre vague fausserait le niveau ; l'énergie qu'elle
    /// emporte est comptée à part ([`radiation`]).
    pub(crate) fn around(&self, solid: &Solid) -> Option<FlowSample> {
        const SIDES: usize = 8;
        let center = solid.center;
        let found: Vec<(Vec2, FlowSample)> = (0..SIDES)
            .filter_map(|i| {
                let dir = Vec2::from_angle(i as f32 * std::f32::consts::TAU / SIDES as f32);
                let away = dir * (edge(solid, dir) * 1.5 + 1.5 * self.grid().cell());
                Some((away, self.sample(center + Vec3::new(away.x, 0.0, away.y))?))
            })
            .collect();
        let here = self.sample(center);
        if found.is_empty() {
            return here;
        }
        let count = found.len() as f32;
        let mut mean = FlowSample {
            surface: found.iter().map(|(_, s)| s.surface).sum::<f32>() / count,
            bed: here.map_or_else(
                || found.iter().map(|(_, s)| s.bed).fold(f32::MAX, f32::min),
                |s| s.bed,
            ),
            velocity: found.iter().map(|(_, s)| s.velocity).sum::<Vec2>() / count,
            slope: here.map_or(Vec2::ZERO, |s| s.slope),
        };
        if found.len() == SIDES {
            // Plan le plus proche des huit points.
            for axis in 0..2 {
                let (rise, run) = found.iter().fold((0.0, 0.0), |(rise, run), (at, s)| {
                    (
                        rise + at[axis] * (s.surface - mean.surface),
                        run + at[axis] * at[axis],
                    )
                });
                mean.slope[axis] = rise / run;
            }
        }
        Some(mean)
    }
}

/// Freinage d'un corps qui monte et descend, par la vague qu'il fait (N par m/s).
///
/// En eau peu profonde, un corps de section `area` qui s'enfonce à la vitesse `w` chasse
/// `area × w` d'eau par son pourtour : elle y monte de `area × w / (pourtour × célérité)`, et
/// cette surpression s'oppose au mouvement.
pub(crate) fn radiation(solid: &Solid, density: f32, depth: f32, gravity: f32) -> f32 {
    let area = solid.projected_area(Vec3::Y);
    let around = 4.0 * area.sqrt();
    let celerity = (gravity * depth.max(0.05)).sqrt();
    density * gravity * area * area / (around * celerity).max(1e-6)
}

/// Distance du centre au bord du corps vu de dessus, dans la direction `dir`.
fn edge(solid: &Solid, dir: Vec2) -> f32 {
    let turn = solid.rotation.inverse();
    let (flat, up) = (turn * Vec3::new(dir.x, 0.0, dir.y), turn * Vec3::Y);
    let (mut inside, mut outside) = (0.0, solid.half.length());
    for _ in 0..8 {
        let middle = (inside + outside) / 2.0;
        if column(flat * middle, up, solid.half).is_some() {
            inside = middle;
        } else {
            outside = middle;
        }
    }
    inside
}

/// Tient à jour la place prise par les corps plongés.
pub(super) fn displace(grid: &mut FlowGrid, wanted: &BTreeMap<(u32, u32), i32>) {
    let mut taken = std::mem::take(&mut grid.taken);
    let cells: Vec<(u32, u32)> = taken
        .keys()
        .chain(wanted.keys().filter(|c| !taken.contains_key(c)))
        .copied()
        .collect();
    for (x, z) in cells {
        let old = taken.get(&(x, z)).copied().unwrap_or(0);
        let goal = wanted.get(&(x, z)).copied().unwrap_or(0);
        let gap = goal - old;
        if gap == 0 || (gap.abs() < STILL && goal != 0) {
            continue;
        }
        // L'eau partie, la place se rend dès qu'il en revient.
        let new = old + grid.shift(x, z, gap);
        if new == 0 {
            taken.remove(&(x, z));
        } else {
            taken.insert((x, z), new);
        }
    }
    grid.taken = taken;
}

/// Place que prendraient `solids`, ou `None` si rien ne change.
pub(super) fn survey(
    view: &FlowView,
    solids: &[(Entity, &Solid)],
    afloat: &mut Afloat,
    entries: &mut Vec<Entry>,
    dt: f32,
) -> Option<BTreeMap<(u32, u32), i32>> {
    let wanted = wanted(view, solids, afloat, entries, dt);
    (!wanted.is_empty() || !view.grid().taken.is_empty()).then_some(wanted)
}
