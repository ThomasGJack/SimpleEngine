//! Cuves : couches rangées par densité, niveaux avec les objets plongés, écoulement.

use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{EntityId, LiquidLayer, LiquidTank, Transform3d};
use se_matter::{Fluid, PipeFlow, pipe_flow};

use crate::{Cache, Candidate, LiquidReport, TankFlow};

/// Sous ce volume (un millième de millilitre), une couche est vide.
const EMPTY: f64 = 1e-9;
/// Un niveau n'est réécrit que s'il bouge de plus d'un dixième de millimètre.
const LEVEL_STEP: f32 = 1e-4;

/// Ce qui est sorti d'une cuve pendant un pas.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TankChange {
    /// Écoulement dans le tube, avec le liquide.
    pub flow: Option<(String, PipeFlow)>,
    /// Volume passé par le tube.
    pub drained: Option<LiquidLayer>,
}

/// Fait couler une cuve pendant `dt` secondes. `fluids` suit l'ordre de `tank.layers`, déjà
/// rangées de la plus dense à la plus légère.
///
/// La pression au tube est le poids de tout ce qui se trouve au-dessus ; il laisse passer le
/// liquide qui est à sa hauteur.
#[must_use]
pub fn step_tank(tank: &mut LiquidTank, fluids: &[Fluid], gravity: f64, dt: f64) -> TankChange {
    let Some(outlet) = tank.outlet.filter(|o| o.open) else {
        return TankChange::default();
    };
    let area = tank.base_area();
    let tops = tank.tops();
    let height = f64::from(outlet.height.max(0.0));
    let mut pressure = 0.0;
    let mut open = None;
    let mut bottom = 0.0_f64;
    for (i, (top, fluid)) in tops.iter().zip(fluids).enumerate() {
        let top = f64::from(*top);
        let head = (top - bottom.max(height)).max(0.0);
        if head > 0.0 {
            open.get_or_insert((i, head));
            pressure += fluid.density * gravity * head;
        }
        bottom = top;
    }
    let Some((index, head)) = open else {
        return TankChange::default();
    };
    let (fluid, layer) = (&fluids[index], &mut tank.layers[index]);
    let flow = pipe_flow(
        fluid.density,
        fluid.viscosity.value,
        pressure,
        f64::from(outlet.length),
        f64::from(outlet.diameter),
    );
    // Pas plus que ce qui est au-dessus du tube.
    let volume = (flow.volume_per_second * dt)
        .min(layer.volume)
        .min(head * area);
    layer.volume -= volume;
    TankChange {
        flow: Some((layer.liquid.clone(), flow)),
        drained: (volume > 0.0).then(|| LiquidLayer {
            liquid: layer.liquid.clone(),
            volume,
        }),
    }
}

/// Un pas de toutes les cuves.
pub(crate) fn step_all(
    world: &mut World,
    cache: &mut Cache,
    bodies: &[Candidate],
    dt: f32,
    gravity: f32,
    report: &mut LiquidReport,
) {
    let mut query = world.query::<(Entity, Option<&EntityId>, &LiquidTank, &Transform3d)>();
    let mut tanks: Vec<(Entity, Option<EntityId>, LiquidTank, Transform3d)> = query
        .iter(world)
        .map(|(e, id, tank, t)| (e, id.copied(), tank.clone(), *t))
        .collect();
    tanks.sort_by_key(|(e, id, ..)| (id.map_or(u64::MAX, |i| i.0), *e));

    let mut poured: Vec<(EntityId, LiquidLayer)> = Vec::new();
    let before: Vec<LiquidTank> = tanks.iter().map(|t| t.2.clone()).collect();
    for (_, id, tank, _) in &mut tanks {
        let Some(fluids) = sort_layers(tank, cache, report) else {
            continue;
        };
        let change = step_tank(tank, &fluids, f64::from(gravity.max(0.0)), f64::from(dt));
        if let Some((liquid, flow)) = change.flow {
            report.flows.push(TankFlow {
                id: *id,
                liquid,
                flow,
            });
        }
        if let (Some(target), Some(layer)) = (tank.outlet.and_then(|o| o.into), change.drained) {
            poured.push((target, layer));
        }
    }
    for (target, layer) in poured {
        match tanks.iter_mut().find(|(_, id, ..)| *id == Some(target)) {
            Some((_, _, tank, _)) => add_layer(tank, layer),
            None => report.problems.push(format!(
                "la cuve {target} où verser est introuvable : le liquide est perdu"
            )),
        }
    }
    for ((entity, _, mut tank, t), old) in tanks.into_iter().zip(before) {
        if sort_layers(&mut tank, cache, report).is_none() {
            continue;
        }
        tank.layers.retain(|l| l.volume > EMPTY);
        settle(&mut tank, &t, bodies, entity);
        let still = tank.layers == old.layers
            && tank.levels.len() == old.levels.len()
            && tank
                .levels
                .iter()
                .zip(&old.levels)
                .all(|(a, b)| (a - b).abs() < LEVEL_STEP);
        if !still && let Some(mut slot) = world.get_mut::<LiquidTank>(entity) {
            *slot = tank;
        }
    }
}

/// Verse un liquide : il rejoint sa couche si elle existe.
fn add_layer(tank: &mut LiquidTank, layer: LiquidLayer) {
    tank.levels.clear();
    match tank.layers.iter_mut().find(|l| l.liquid == layer.liquid) {
        Some(same) => same.volume += layer.volume,
        None => tank.layers.push(layer),
    }
}

/// Ajoute `volume` m³ de `liquid` dans une cuve.
pub(crate) fn pour_into(tank: &mut LiquidTank, liquid: &str, volume: f64) {
    let liquid = liquid.to_owned();
    add_layer(tank, LiquidLayer { liquid, volume });
}

/// Range les couches de la plus dense à la plus légère. `None` si un liquide est inconnu.
fn sort_layers(
    tank: &mut LiquidTank,
    cache: &mut Cache,
    report: &mut LiquidReport,
) -> Option<Vec<Fluid>> {
    let mut fluids = Vec::with_capacity(tank.layers.len());
    for layer in &tank.layers {
        match cache.fluid(&layer.liquid) {
            Ok(fluid) => fluids.push(fluid),
            Err(e) => {
                report.problems.push(e);
                return None;
            }
        }
    }
    if !fluids.windows(2).all(|w| w[0].density >= w[1].density) {
        let mut pairs: Vec<_> = std::mem::take(&mut tank.layers)
            .into_iter()
            .zip(fluids)
            .collect();
        pairs.sort_by(|a, b| b.1.density.total_cmp(&a.1.density));
        (tank.layers, fluids) = pairs.into_iter().unzip();
        tank.levels.clear();
    }
    Some(fluids)
}

/// Calcule le haut de chaque couche en comptant le volume des objets plongés, puis fait
/// déborder ce qui dépasse, le plus léger d'abord.
fn settle(tank: &mut LiquidTank, t: &Transform3d, bodies: &[Candidate], own: Entity) {
    let area = tank.base_area();
    if area <= 0.0 {
        return;
    }
    let (base, half) = (t.translation, [tank.size[0] / 2.0, tank.size[2] / 2.0]);
    let inside: Vec<&Candidate> = bodies
        .iter()
        .filter(|b| {
            // Le récipient lui-même n'est pas plongé dans ce qu'il contient.
            let d = b.solid.center - base;
            b.entity != own
                && d.x.abs() <= half[0]
                && d.z.abs() <= half[1]
                && (0.0..=tank.size[1]).contains(&d.y)
        })
        .collect();
    // Volume libre sous une hauteur donnée.
    let room = |height: f32| {
        let displaced: f32 = inside
            .iter()
            .map(|b| b.solid.below(base.y + height).volume)
            .sum();
        area * f64::from(height) - f64::from(displaced)
    };
    let mut capacity = room(tank.size[1]).max(0.0);
    for layer in &mut tank.layers {
        layer.volume = layer.volume.min(capacity);
        capacity -= layer.volume;
    }
    tank.layers.retain(|l| l.volume > EMPTY);
    let mut volume = 0.0;
    let mut low = 0.0_f32;
    tank.levels.clear();
    for layer in &tank.layers {
        volume += layer.volume;
        let direct = (volume / area) as f32;
        let level = if inside.is_empty() {
            direct
        } else {
            let mut high = tank.size[1];
            for _ in 0..24 {
                let middle = f32::midpoint(low, high);
                if room(middle) < volume {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            high
        };
        tank.levels.push(level.min(tank.size[1]));
        low = level;
    }
}
