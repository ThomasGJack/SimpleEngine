//! Le terrain que l'eau use : ce que [`super::silt`] prend et pose, reporté sur la carte.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec2;
use se_ecs::LiquidFlow;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_terrain::{TerrainSolids, TerrainWear, WearKey};

use super::field::FlowField;
use super::grid::{CELLS, Flowing, TILE};
use super::silt::{BUILT, MURK, Silt, SiltTile, soil_of, talus};

/// Temps entre deux reports d'un même carreau (s).
const EVERY: f32 = 2.0;
/// Changement du sol trop petit pour être reporté (m).
const CRUMB: f32 = 2e-4;

/// Ce qu'un tick d'érosion fait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Task {
    /// Tout.
    All,
    /// Les grains suivent l'eau.
    Grains,
    /// Ce qui a changé passe sur le terrain, les talus trop raides glissent.
    Banks,
}

/// Un tick d'érosion, juste après celui de l'eau. `flow` : l'étendue, et combien de fois plus vite
/// que nature le sol y change. `dt` : durée depuis le dernier tick qui a fait la même chose.
pub(super) fn step(
    world: &mut World,
    field: &mut FlowField,
    flow: (&LiquidFlow, f32),
    flowing: &Flowing,
    (task, dt): (Task, f32),
) {
    let Some(solids) = world.remove_resource::<TerrainSolids>() else {
        return;
    };
    let middle = field.view.origin() + glam::Vec3::new(flow.0.size[0], 0.0, flow.0.size[1]) * 0.5;
    if let Some(land) = land_under(&solids, field, middle) {
        let worn = world.entity_mut(land).take::<TerrainWear>();
        let worn = worn.or_else(|| solids.blank_wear(land));
        if let Some(mut wear) = worn {
            advance(
                field,
                flow,
                flowing,
                (task, dt),
                &Land {
                    solids: &solids,
                    entity: land,
                },
                &mut wear,
            );
            if !wear.is_empty() {
                world.entity_mut(land).insert(wear);
            }
        }
    }
    world.insert_resource(solids);
}

/// Terrain sous l'étendue : au centre, sinon à un coin.
fn land_under(solids: &TerrainSolids, field: &FlowField, middle: glam::Vec3) -> Option<Entity> {
    let low = field.view.origin();
    let far = middle * 2.0 - low;
    [
        (middle.x, middle.z),
        (low.x, low.z),
        (far.x, low.z),
        (low.x, far.z),
        (far.x, far.z),
    ]
    .into_iter()
    .find_map(|(x, z)| solids.terrain_at(x, z))
}

struct Land<'a> {
    solids: &'a TerrainSolids,
    entity: Entity,
}

impl Land<'_> {
    fn soil(&self, flow: &LiquidFlow, x: f32, z: f32) -> u8 {
        match &flow.soil {
            Some(soil) => soil_of(soil),
            None => soil_of(self.solids.layer_of(self.entity, x, z).unwrap_or("dirt")),
        }
    }
}

fn advance(
    field: &mut FlowField,
    flow: (&LiquidFlow, f32),
    flowing: &Flowing,
    (task, dt): (Task, f32),
    land: &Land<'_>,
    wear: &mut TerrainWear,
) {
    let (flow, hurry) = flow;
    let mut silt = std::mem::take(&mut field.silt);
    let outside = wear.revision() != silt.left_at;
    if task != Task::Banks {
        carry(field, &mut silt, (flow, hurry), flowing, dt, land, wear);
    }
    if task != Task::Grains {
        shape_banks(field, &mut silt, flow, dt, land, wear);
    }
    // Une usure venue d'ailleurs reste à lire au prochain tour des grains.
    let unread = outside && task == Task::Banks;
    silt.left_at = if unread { u64::MAX } else { wear.revision() };
    field.silt = silt;
}

/// Les grains suivent l'eau, puis le sol et l'eau échangent.
fn carry(
    field: &mut FlowField,
    silt: &mut Silt,
    (flow, hurry): (&LiquidFlow, f32),
    flowing: &Flowing,
    dt: f32,
    land: &Land<'_>,
    wear: &TerrainWear,
) {
    let busy = silt.busy(field.grid());
    let outside = wear.revision() != silt.left_at;
    // De quoi est fait le sol des carreaux où l'eau arrive.
    let new: Vec<usize> = (busy.iter().copied())
        .filter(|t| silt.tiles[*t].as_ref().is_none_or(|t| t.soil.is_none()))
        .collect();
    let read = se_core::par_map(&new, 1, |_, tile| survey(field, flow, land, *tile));
    let mut stale: BTreeMap<usize, Cells> = new.iter().map(|t| (*t, ALL)).collect();
    for (tile, (soil, first)) in new.into_iter().zip(read) {
        let known = silt.tiles[tile].get_or_insert_with(|| Box::new(SiltTile::clean()));
        known.soil = Some(Box::new(soil));
        known.first = first;
    }
    if outside {
        // Usure rechargée ou effacée : tout le sol connu est à revoir.
        let known = (0..silt.tiles.len()).filter(|t| silt.tiles[*t].is_some());
        stale.extend(known.map(|t| (t, ALL)));
    }
    lay(field, &silt.tiles, wear, &stale);

    silt.step(field.grid(), flowing, (dt, hurry.min(1e5)), &busy);
}

/// Reporte sur le terrain ce que l'eau a pris et posé.
fn shape_banks(
    field: &mut FlowField,
    silt: &mut Silt,
    flow: &LiquidFlow,
    dt: f32,
    land: &Land<'_>,
    wear: &mut TerrainWear,
) {
    // Report sur le terrain : chaque carreau à son tour, pour qu'aucun tick ne paie pour tous.
    silt.clock = silt.clock.wrapping_add(1);
    let every = (EVERY / dt).round().max(1.0) as u32;
    let turn = silt.clock;
    let due = move |t: usize| turn.wrapping_add(t as u32).is_multiple_of(every);
    let cell = field.grid().cell();
    let mut touched: BTreeSet<WearKey> = BTreeSet::new();
    let before = wear.revision();
    for (t, tile) in silt.tiles.iter_mut().enumerate() {
        let Some(tile) = tile else { continue };
        if !due(t) {
            continue;
        }
        let most = tile.owed.iter().fold(0.0f32, |m, o| m.max(o.abs()));
        if most == 0.0 || (most < CRUMB && tile.is_busy()) {
            continue;
        }
        for (c, owed) in std::mem::replace(&mut tile.owed, [0.0; CELLS])
            .into_iter()
            .enumerate()
        {
            if owed != 0.0
                && let Some(at) = place(field, t, c)
            {
                let volume = f64::from(owed) * f64::from(cell) * f64::from(cell);
                wear.pile(at.x, at.y, cell, volume);
            }
        }
    }
    let news = |wear: &TerrainWear, since: u64| -> Vec<WearKey> {
        (wear.tiles().filter(|(_, t)| t.revision > since))
            .map(|(k, _)| k)
            .collect()
    };
    if wear.revision() != before {
        touched.extend(news(wear, before));
        silt.loose.extend(&touched);
    }
    let keys: Vec<WearKey> = (silt.loose.iter().copied())
        .filter(|[x, z]| due((x + 7 * z).unsigned_abs() as usize))
        .collect();
    if !keys.is_empty() {
        for key in &keys {
            silt.loose.remove(key);
        }
        let at = |i: i32, j: i32| wear_point(wear, i, j);
        let points: Vec<Vec2> = vec![at(0, 0), at(1, 1)];
        let step = points[1] - points[0];
        let place = |i: i32, j: i32| points[0] + step * Vec2::new(i as f32, j as f32);
        let slid = wear.slump(
            &keys,
            |i, j| {
                let p = place(i, j);
                land.solids.first_height(land.entity, p.x, p.y)
            },
            |i, j| {
                let p = place(i, j);
                talus(land.soil(flow, p.x, p.y))
            },
        );
        touched.extend(&slid);
        silt.loose.extend(slid);
    }
    if !touched.is_empty() {
        let mut tiles = BTreeMap::new();
        for key in touched {
            let (low, high) = wear.bounds(key);
            mark_under(field, low, high, &mut tiles);
        }
        lay(field, &silt.tiles, wear, &tiles);
    }
    let count = silt.tiles.len();
    let seen: Vec<_> = ((0..count).filter(|t| due(*t)))
        .map(|t| (t, silt.murk(field.grid(), t)))
        .collect();
    let shown = &mut field.grid_mut().murk;
    shown.resize(count, [0; MURK]);
    for (t, murk) in seen {
        shown[t] = murk;
    }
}

fn wear_point(wear: &TerrainWear, i: i32, j: i32) -> Vec2 {
    wear.origin() + Vec2::new(i as f32, j as f32) * wear.spacing()
}

/// Centre d'une case du monde (X, Z).
fn place(field: &FlowField, tile: usize, c: usize) -> Option<Vec2> {
    let (x, z) = field.grid().cell_of(tile, c)?;
    let origin = field.view.origin();
    let cell = field.grid().cell();
    Some(Vec2::new(
        origin.x + (x as f32 + 0.5) * cell,
        origin.z + (z as f32 + 0.5) * cell,
    ))
}

/// Cases d'un carreau, une par bit : une ligne par nombre.
type Cells = [u32; TILE];
const ALL: Cells = [u32::MAX; TILE];

/// Marque les cases de l'étendue dont le centre est dans un rectangle.
fn mark_under(field: &FlowField, low: Vec2, high: Vec2, into: &mut BTreeMap<usize, Cells>) {
    let origin = Vec2::new(field.view.origin().x, field.view.origin().z);
    let (tiles, cell) = (field.grid().tiles, field.grid().cell());
    // La première case suit une rangée de bord ; une case de marge pour l'arrondi.
    let span = |low: f32, high: f32, count: usize| {
        let at = |v: f32| (v / cell).floor() as i64 + 1;
        let (from, to) = ((at(low) - 1).max(0), (at(high) + 2).max(0));
        from as usize..(to as usize).min(count * TILE)
    };
    let (low, high) = (low - origin, high - origin);
    let (xs, zs) = (span(low.x, high.x, tiles[0]), span(low.y, high.y, tiles[1]));
    if xs.is_empty() || zs.is_empty() {
        return;
    }
    for tx in xs.start / TILE..=(xs.end - 1) / TILE {
        let from = xs.start.saturating_sub(tx * TILE);
        let to = (xs.end - tx * TILE).min(TILE);
        let row = (u32::MAX >> (TILE - (to - from))) << from;
        for tz in zs.start / TILE..=(zs.end - 1) / TILE {
            let cells = into.entry(tz * tiles[0] + tx).or_insert([0; TILE]);
            let from = zs.start.saturating_sub(tz * TILE);
            let to = (zs.end - tz * TILE).min(TILE);
            cells[from..to].iter_mut().for_each(|r| *r |= row);
        }
    }
}

fn survey(
    field: &FlowField,
    flow: &LiquidFlow,
    land: &Land<'_>,
    tile: usize,
) -> ([u8; CELLS], [f32; CELLS]) {
    let mut soil = [BUILT; CELLS];
    let mut first = [0.0; CELLS];
    let width = field.grid().size()[0];
    for c in 0..CELLS {
        let bare = (field.grid().cell_of(tile, c))
            .is_some_and(|(x, z)| field.bare.get((z * width + x) as usize) == Some(&true));
        if let Some(at) = place(field, tile, c).filter(|_| bare)
            && let Some(height) = land.solids.first_height(land.entity, at.x, at.y)
        {
            soil[c] = land.soil(flow, at.x, at.y);
            first[c] = height - field.view.origin().y;
        }
    }
    (soil, first)
}

/// Pose le sol usé sous l'eau.
fn lay(
    field: &mut FlowField,
    silt: &[Option<Box<SiltTile>>],
    wear: &TerrainWear,
    tiles: &BTreeMap<usize, Cells>,
) {
    let tiles: Vec<(usize, Cells)> = tiles.iter().map(|(t, c)| (*t, *c)).collect();
    let beds = se_core::par_map(&tiles, 1, |_, (t, cells)| {
        let mut out: Vec<((usize, usize), f32)> = Vec::new();
        let known = silt.get(*t).and_then(|s| s.as_deref());
        if let Some((tile, soil)) = known.and_then(|k| Some((k, k.soil.as_ref()?))) {
            for c in
                (0..CELLS).filter(|c| cells[c / TILE] >> (c % TILE) & 1 == 1 && soil[*c] != BUILT)
            {
                if let Some(at) = place(field, *t, c) {
                    out.push(((*t, c), tile.first[c] + wear.at(at.x, at.y)));
                }
            }
        }
        out
    });
    if beds.iter().any(|b| !b.is_empty()) {
        field.grid_mut().set_beds(beds.into_iter().flatten());
    }
}
