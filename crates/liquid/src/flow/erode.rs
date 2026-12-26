//! Le terrain que l'eau use : ce que [`super::silt`] prend et pose, reporté sur la carte.

use std::collections::BTreeSet;

use glam::Vec2;
use se_ecs::LiquidFlow;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_terrain::{TerrainSolids, TerrainWear, WearKey};

use super::field::FlowField;
use super::grid::{CELLS, Flowing, TILE};
use super::silt::{BUILT, SiltTile, soil_of, talus};

/// Ticks entre deux reports d'un même carreau.
const EVERY: u32 = 20;
/// Changement du sol trop petit pour être reporté (m).
const CRUMB: f32 = 2e-4;

/// Un tick d'érosion, juste après celui de l'eau. `flow` : l'étendue, et combien de fois plus vite
/// que nature le sol y change.
pub(super) fn step(
    world: &mut World,
    field: &mut FlowField,
    flow: (&LiquidFlow, f32),
    flowing: &Flowing,
    dt: f32,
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
                dt,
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
    dt: f32,
    land: &Land<'_>,
    wear: &mut TerrainWear,
) {
    let (flow, hurry) = flow;
    let mut silt = std::mem::take(&mut field.silt);
    let busy = silt.busy(field.grid());
    let outside = wear.revision() != silt.left_at;
    // De quoi est fait le sol des carreaux où l'eau arrive.
    let new: Vec<usize> = (busy.iter().copied())
        .filter(|t| silt.tiles[*t].as_ref().is_none_or(|t| t.soil.is_none()))
        .collect();
    let read = se_core::par_map(&new, 1, |_, tile| survey(field, flow, land, *tile));
    let mut stale: BTreeSet<usize> = new.iter().copied().collect();
    for (tile, (soil, first)) in new.into_iter().zip(read) {
        let known = silt.tiles[tile].get_or_insert_with(|| Box::new(SiltTile::clean()));
        known.soil = Some(Box::new(soil));
        known.first = first;
    }
    if outside {
        // Usure rechargée ou effacée : tout le sol connu est à revoir.
        stale.extend((0..silt.tiles.len()).filter(|t| silt.tiles[*t].is_some()));
    }
    lay(field, &silt.tiles, wear, &stale);

    silt.step(field.grid(), flowing, (dt, hurry.min(1e5)), &busy);

    // Report sur le terrain, un carreau sur vingt à chaque tick.
    silt.clock = silt.clock.wrapping_add(1);
    let cell = field.grid().cell();
    let mut touched: BTreeSet<WearKey> = BTreeSet::new();
    let before = wear.revision();
    for (t, tile) in silt.tiles.iter_mut().enumerate() {
        let Some(tile) = tile else { continue };
        if !(silt.clock + t as u32).is_multiple_of(EVERY) {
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
    if silt.clock.is_multiple_of(EVERY) && !silt.loose.is_empty() {
        let keys: Vec<WearKey> = std::mem::take(&mut silt.loose).into_iter().collect();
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
        let mut tiles = BTreeSet::new();
        for key in touched {
            let (low, high) = wear.bounds(key);
            tiles.extend(under(field, low, high));
        }
        lay(field, &silt.tiles, wear, &tiles);
    }
    if silt.clock.is_multiple_of(EVERY) {
        let murk = (0..silt.tiles.len())
            .map(|t| silt.murk(field.grid(), t))
            .collect();
        field.grid_mut().murk = murk;
    }
    silt.left_at = wear.revision();
    field.silt = silt;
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

/// Carreaux de l'étendue sous un rectangle.
fn under(field: &FlowField, low: Vec2, high: Vec2) -> impl Iterator<Item = usize> + use<> {
    let origin = Vec2::new(field.view.origin().x, field.view.origin().z);
    let side = TILE as f32 * field.grid().cell();
    let tiles = field.grid().tiles;
    // La première case suit une rangée de bord.
    let at = |v: f32| ((v + field.grid().cell()) / side).floor();
    let span = |low: f32, high: f32, count: usize| {
        let last = at(high);
        if last < 0.0 {
            return 0..0;
        }
        at(low).max(0.0) as usize..(last as usize + 1).min(count)
    };
    let (low, high) = (low - origin, high - origin);
    let (xs, zs) = (span(low.x, high.x, tiles[0]), span(low.y, high.y, tiles[1]));
    zs.flat_map(move |z| xs.clone().map(move |x| z * tiles[0] + x))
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
    tiles: &BTreeSet<usize>,
) {
    let mut beds: Vec<((usize, usize), f32)> = Vec::new();
    for t in tiles {
        let Some(tile) = silt.get(*t).and_then(|s| s.as_deref()) else {
            continue;
        };
        let Some(soil) = &tile.soil else { continue };
        for c in (0..CELLS).filter(|c| soil[*c] != BUILT) {
            if let Some(at) = place(field, *t, c) {
                beds.push(((*t, c), tile.first[c] + wear.at(at.x, at.y)));
            }
        }
    }
    if !beds.is_empty() {
        field.grid_mut().set_beds(beds.into_iter());
    }
}
