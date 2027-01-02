//! Mer réelle (phase 196) : tient l'état des mers de la scène, relève leur fond et les donne à
//! lire à la flottaison, aux bateaux et à l'image.
//!
//! La surface n'est jamais envoyée : le serveur tient [`SeaState`], que chacun lit à la même
//! horloge ([`crate::WaterClock`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{DVec2, DVec3, Vec2};
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{Environment, Sea, SeaMoment, SeaState, SeaTrain, Transform3d, Water};
use se_physics::{Physics3d, Scenery3d};
use se_sea::coast::LAYERS;
use se_sea::{Coast, CoastPlan, Ground, Limits, SeaKey, SeaNow, Spread, Train, WindSea};

use crate::flow::{Bounds, tops};

/// Durée (s) entre deux états de la mer : elle met des heures à se lever.
const STEP: f64 = 10.0;
/// Heure figée : une minute de jeu vaut une heure de mer.
const FROZEN_PACE: f64 = 60.0;
/// Ticks entre un changement du fond et la mer qui en tient compte. Le calcul se fait à côté
/// pendant ce temps ; toutes les machines l'appliquent au même tick.
const SETTLE: u64 = 40;
/// Points par côté du premier relevé, qui cherche où le fond compte.
const COARSE: u32 = 128;
/// Points par côté du relevé final.
const FINE: u32 = 512;
/// Pas le plus fin du relevé (m).
const FINEST: f32 = 1.0;
/// Profondeur (m) au-delà de laquelle le fond ne change plus rien de visible.
const DEEP: f32 = 80.0;
/// Hauteur (m) de terre que l'eau peut encore mouiller.
const DRY: f32 = 8.0;
/// Un décor plus petit (m) ne fait pas de fond.
const SMALL: f32 = 4.0;

/// Fond et vagues déjà calculés de chaque mer. Tout se refait depuis la scène.
#[derive(Resource, Default)]
struct Seas {
    known: BTreeMap<Entity, Known>,
    /// Instant du dernier tick qui les a préparées.
    ran: Option<f64>,
}

#[derive(Default)]
struct Known {
    coast: Option<Arc<Coast>>,
    /// Décor et réglages du fond relevé.
    seen: Option<Seabed>,
    revision: Option<u64>,
    pending: Option<Pending>,
    /// État et houles des deux répartitions gardées.
    state: Option<(SeaState, Vec<SeaTrain>)>,
    spreads: Option<[Spread; 2]>,
}

/// Ce dont dépend le relevé.
#[derive(Debug, Clone, PartialEq)]
struct Seabed {
    center: DVec3,
    half: Vec2,
    depth: f32,
    pieces: Vec<([u32; 6], usize)>,
}

struct Pending {
    due: u64,
    seen: Seabed,
    work: Work,
}

/// Calcul en cours. Le navigateur n'a qu'un fil : il calcule à l'échéance.
enum Work {
    #[cfg(not(target_arch = "wasm32"))]
    Aside(std::thread::JoinHandle<Option<Coast>>),
    Later(Vec<(Bounds, Scenery3d)>),
}

fn train(t: SeaTrain) -> Train {
    let toward = Vec2::from(t.toward);
    Train {
        height: finite(t.height).clamp(0.0, 30.0),
        period: finite(t.period).clamp(0.5, 30.0),
        toward: if toward.is_finite() {
            toward.normalize_or(Vec2::X)
        } else {
            Vec2::X
        },
    }
}

fn finite(x: f32) -> f32 {
    if x.is_finite() { x } else { 0.0 }
}

fn wind_of(wind: [f32; 2]) -> Vec2 {
    let wind = Vec2::from(wind);
    // Au-delà, aucune loi de la mer n'a été relevée.
    if wind.is_finite() {
        wind.clamp_length_max(70.0)
    } else {
        Vec2::ZERO
    }
}

/// Mer d'un instant enregistré.
#[must_use]
pub fn sea_key(m: &SeaMoment) -> SeaKey {
    SeaKey {
        wind: WindSea {
            wind: wind_of(m.wind),
            reach: finite(m.reach).max(0.0),
        },
        old: train(m.old),
    }
}

fn moment(key: &SeaKey) -> SeaMoment {
    SeaMoment {
        wind: key.wind.wind.to_array(),
        reach: key.wind.reach,
        old: SeaTrain {
            height: key.old.height,
            period: key.old.period,
            toward: key.old.toward.to_array(),
        },
    }
}

fn limits(sea: &Sea) -> Limits {
    Limits {
        fetch: sea.fetch_km.map(|km| finite(km).max(0.01) * 1000.0),
        duration: None,
    }
}

/// Mer au début de la partie : établie, sauf si le vent vient de se lever.
pub(crate) fn opening(sea: &Sea, wind: Vec2) -> SeaState {
    let limits = Limits {
        duration: sea.wind_hours.map(|h| finite(h).max(0.0) * 3600.0),
        ..limits(sea)
    };
    let key = moment(&SeaKey::settled(wind, limits));
    SeaState {
        from: key,
        to: key,
        start: 0.0,
        end: 0.0,
    }
}

/// Vent moyen de la scène et secondes de mer par seconde de jeu.
fn weather(world: &mut World) -> (Vec2, f64) {
    world.query::<&Environment>().iter(world).next().map_or(
        (crate::DEFAULT_WIND, FROZEN_PACE),
        |e| {
            let day = f64::from(e.day_length);
            let pace = if day > 0.0 {
                86_400.0 / day
            } else {
                FROZEN_PACE
            };
            (wind_of(e.wind), pace.min(3600.0))
        },
    )
}

/// Serveur : fait vieillir les mers avec le vent.
pub(crate) fn advance(world: &mut World) {
    let mut seas = world.query::<(Entity, &Sea, Option<&SeaState>)>();
    let seas: Vec<(Entity, Sea, Option<SeaState>)> = seas
        .iter(world)
        .map(|(e, sea, state)| (e, sea.clone(), state.copied()))
        .collect();
    if seas.is_empty() {
        return;
    }
    let now = crate::water_seconds(world);
    let (wind, pace) = weather(world);
    for (entity, sea, state) in seas {
        let next = match state {
            None => Some(SeaState {
                start: now,
                end: now + STEP,
                ..opening(&sea, wind)
            }),
            Some(state) => after(&state, &sea, wind, pace, now),
        };
        if let Some(next) = next
            && let Ok(mut entity) = world.get_entity_mut(entity)
        {
            entity.insert(next);
        }
    }
}

/// État suivant, `None` si rien ne change.
fn after(state: &SeaState, sea: &Sea, wind: Vec2, pace: f64, now: f64) -> Option<SeaState> {
    let bounds = limits(sea);
    let key = sea_key(&state.to);
    // Une partie reprise ne repart pas à la même heure.
    let lost = !(state.start - 1.0..=state.end + STEP).contains(&now);
    if now < state.end && !lost {
        return None;
    }
    if key.is_settled(wind, bounds) {
        return (state.from != state.to).then_some(SeaState {
            from: state.to,
            ..*state
        });
    }
    let start = if lost { now } else { state.end };
    Some(SeaState {
        from: state.to,
        to: moment(&key.after(wind, bounds, (STEP * pace) as f32)),
        start,
        end: start + STEP,
    })
}

/// Met à jour le fond et les vagues gardés. Ne coûte presque rien quand rien ne change.
pub(crate) fn prepare(world: &mut World) {
    refresh(world, false);
    let now = crate::water_seconds(world);
    if let Some(mut seas) = world.get_resource_mut::<Seas>() {
        seas.ran = Some(now);
    }
}

/// `still` : le temps du monde est arrêté, le fond suit dès que son calcul est fini.
fn refresh(world: &mut World, still: bool) {
    let mut query = world.query::<(Entity, &Sea, &Water, &Transform3d, Option<&SeaState>)>();
    let found: Vec<_> = query
        .iter(world)
        .map(|(e, sea, water, t, state)| {
            let half = Vec2::from(water.size) / 2.0;
            (
                e,
                sea.clone(),
                (t.position(), half, water.depth),
                state.copied(),
            )
        })
        .collect();
    if found.is_empty() {
        world.remove_resource::<Seas>();
        return;
    }
    let mut seas = world.remove_resource::<Seas>().unwrap_or_default();
    seas.known.retain(|e, _| found.iter().any(|f| f.0 == *e));
    let (wind, _) = weather(world);
    let tick = (crate::water_seconds(world) / 0.05).round().max(0.0) as u64;
    for (entity, sea, place, state) in found {
        let known = seas.known.entry(entity).or_default();
        let state = state.unwrap_or_else(|| opening(&sea, wind));
        let wanted = (state, sea.swells);
        if known.state.as_ref() != Some(&wanted) || known.spreads.is_none() {
            let swells: Vec<Train> = wanted.1.iter().copied().map(train).collect();
            let of = |m: &SeaMoment| Spread::of_key(&sea_key(m), &swells);
            let from = of(&state.from);
            let to = if state.to == state.from {
                from.clone()
            } else {
                of(&state.to)
            };
            known.spreads = Some([from, to]);
            known.state = Some(wanted);
        }
        known.survey(world, place, tick, still);
    }
    world.insert_resource(seas);
}

impl Known {
    /// Relit le fond s'il a changé.
    fn survey(
        &mut self,
        world: &World,
        (center, half, depth): (DVec3, Vec2, f32),
        tick: u64,
        still: bool,
    ) {
        let due = |p: &Pending| {
            if still {
                p.work.is_done()
            } else {
                tick >= p.due || p.due > tick + SETTLE
            }
        };
        if self.pending.as_ref().is_some_and(due)
            && let Some(done) = self.pending.take()
        {
            self.coast = done.work.finish(&done.seen).map(Arc::new);
            self.seen = Some(done.seen);
        }
        let Some(physics) = world.get_resource::<Physics3d>() else {
            return;
        };
        let revision = physics.scenery_revision();
        // Au premier tick, la physique n'a pas encore lu la scène.
        if revision == 0 || self.pending.is_some() {
            return;
        }
        let same = |s: &Seabed| (s.center, s.half, s.depth) == (center, half, depth);
        if self.revision == Some(revision) && self.seen.as_ref().is_some_and(same) {
            return;
        }
        self.revision = Some(revision);
        let level = center.y as f32;
        let middle = Vec2::new(center.x as f32, center.z as f32);
        let mut scenery: Vec<(Bounds, Scenery3d)> = physics
            .scenery(|_| true)
            .into_iter()
            .map(|s| (Bounds::of(&s), s))
            .filter(|(b, _)| {
                let size = b.max - b.min;
                size.x.min(size.z) >= SMALL
                    && b.max.y > level - DEEP
                    && b.min.y < level + DRY
                    && b.max.x >= middle.x - half.x
                    && b.min.x <= middle.x + half.x
                    && b.max.z >= middle.y - half.y
                    && b.min.z <= middle.y + half.y
            })
            .collect();
        scenery.sort_by_key(|(b, _)| b.key());
        let seen = Seabed {
            center,
            half,
            depth,
            pieces: (scenery.iter())
                .map(|(b, s)| (b.key(), Arc::as_ptr(&s.shape.0).cast::<()>().addr()))
                .collect(),
        };
        if self.seen.as_ref() == Some(&seen) {
            return;
        }
        if self.seen.is_none() {
            // Première lecture : la mer doit être juste dès la première image.
            self.coast = solve(&seen, &scenery).map(Arc::new);
            self.seen = Some(seen);
            return;
        }
        self.pending = Some(Pending {
            due: tick + SETTLE,
            work: Work::start(&seen, scenery),
            seen,
        });
    }
}

impl Work {
    fn start(seen: &Seabed, scenery: Vec<(Bounds, Scenery3d)>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let seen = seen.clone();
            let copy = scenery.clone();
            let name = "se-fond-de-mer".to_owned();
            let started = std::thread::Builder::new()
                .name(name)
                .spawn(move || solve(&seen, &copy));
            if let Ok(handle) = started {
                return Self::Aside(handle);
            }
        }
        let _ = seen;
        Self::Later(scenery)
    }

    fn is_done(&self) -> bool {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Aside(handle) => handle.is_finished(),
            Self::Later(_) => true,
        }
    }

    fn finish(self, seen: &Seabed) -> Option<Coast> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Aside(handle) => handle.join().unwrap_or_default(),
            Self::Later(scenery) => solve(seen, &scenery),
        }
    }
}

/// Relève le fond et calcule le trajet des vagues au-dessus. `None` : le large partout.
fn solve(seen: &Seabed, scenery: &[(Bounds, Scenery3d)]) -> Option<Coast> {
    if scenery.is_empty() {
        return None;
    }
    let level = seen.center.y as f32;
    let survey = |low: DVec2, high: DVec2, side: u32, finest: f32| {
        let extent = (high - low).as_vec2();
        let cell = (extent.max_element() / (side - 1) as f32).max(finest);
        let size = [extent.x, extent.y].map(|e| ((e / cell).ceil() as u32 + 1).max(8));
        let rows: Vec<u32> = (0..size[1]).collect();
        let found = se_core::par_map(&rows, 4, |_, z| {
            let at = |i: u32| f64::from(i) * f64::from(cell);
            tops(scenery, low.y + at(*z), (0..size[0]).map(|x| low.x + at(x)))
        });
        (cell, size, found)
    };
    // Là où le fond est proche de la surface, d'abord à grands pas.
    let middle = DVec2::new(seen.center.x, seen.center.z);
    let around = scenery.iter().map(|(b, _)| *b).reduce(Bounds::union)?;
    let half = seen.half.as_dvec2();
    let low = DVec2::new(around.min.x.into(), around.min.z.into()).max(middle - half);
    let high = DVec2::new(around.max.x.into(), around.max.z.into()).min(middle + half);
    if (high - low).min_element() < f64::from(SMALL) {
        return None;
    }
    let (cell, _, found) = survey(low, high, COARSE, FINEST);
    let step = f64::from(cell);
    let mut near: Option<(DVec2, DVec2)> = None;
    // Une île dont tout le dessus est au sec arrête les vagues aussi bien qu'une plage, même posée
    // pile au niveau de la mer ; un pont au-dessus de l'eau, non.
    let mut wet = scenery.iter().any(|(b, _)| b.min.y < level);
    for (z, row) in found.iter().enumerate() {
        for (x, top) in row.iter().enumerate() {
            let Some(top) = top.filter(|t| (level - DEEP..level + DRY).contains(t)) else {
                continue;
            };
            wet |= top < level;
            let p = low + DVec2::new(x as f64, z as f64) * step;
            near = Some(near.map_or((p, p), |(a, b)| (a.min(p), b.max(p))));
        }
    }
    let (from, to) = near.filter(|_| wet)?;
    // Marge où les vagues du large deviennent celles de la côte.
    let margin = ((to - from).max_element() * 0.12).max(60.0);
    let (from, to) = (from - margin, to + margin);
    let (cell, size, found) = survey(from, to, FINE, FINEST);
    let depth = found
        .into_iter()
        .flatten()
        .map(|top| top.map_or(seen.depth.max(0.0), |t| level - t))
        .collect();
    let plan = CoastPlan::new(Ground {
        origin: from,
        cell,
        size,
        depth,
    })?;
    let layers: Vec<usize> = (0..LAYERS).collect();
    let paths = se_core::par_map(&layers, 1, |_, layer| plan.path(*layer));
    Some(plan.finish(&paths))
}

/// La mer portée par `entity`, à l'instant `time` (s) de l'horloge des vagues. `None` si elle
/// n'a pas de [`Sea`].
#[must_use]
pub fn sea_now(world: &World, entity: Entity, time: f64) -> Option<SeaNow> {
    let known = world.get_resource::<Seas>()?.known.get(&entity)?;
    let ([from, to], (state, _)) = (known.spreads.as_ref()?, known.state.as_ref()?);
    let long = state.end - state.start;
    let t = if long > 0.0 {
        ((time - state.start) / long).clamp(0.0, 1.0) as f32
    } else {
        1.0
    };
    let wind = wind_of(state.from.wind).lerp(wind_of(state.to.wind), t);
    let coast = known.coast.clone();
    Some(if state.from == state.to {
        SeaNow::new(to, wind, time, coast)
    } else {
        SeaNow::new(&from.toward(to, t), wind, time, coast)
    })
}

/// Prépare les mers d'un monde qui ne tourne pas (éditeur arrêté) : elles s'affichent établies
/// sous le vent réglé. Sans effet quand les ticks s'en chargent.
pub fn prepare_seas(world: &mut World) {
    // Client en ligne : l'horloge est celle du serveur.
    if world.contains_resource::<crate::WaterClock>() {
        return;
    }
    let now = crate::water_seconds(world);
    if (world.get_resource::<Seas>()).is_some_and(|s| s.ran == Some(now)) {
        return;
    }
    let mut physics = world.remove_resource::<Physics3d>().unwrap_or_default();
    physics.mirror(world);
    world.insert_resource(physics);
    refresh(world, true);
}

/// Attend que les fonds en cours de relevé soient finis : un outil qui décrit la mer ne doit pas
/// répondre avant que la plage qu'on vient de poser existe pour elle.
pub(crate) fn finish_surveys(world: &mut World) {
    let Some(mut seas) = world.get_resource_mut::<Seas>() else {
        return;
    };
    for known in seas.known.values_mut() {
        if let Some(done) = known.pending.take() {
            known.coast = done.work.finish(&done.seen).map(Arc::new);
            known.seen = Some(done.seen);
        }
    }
}

/// Toutes les mers à l'instant des vagues.
pub(crate) fn all(world: &World, time: f64) -> BTreeMap<Entity, Arc<SeaNow>> {
    let Some(seas) = world.get_resource::<Seas>() else {
        return BTreeMap::new();
    };
    seas.known
        .keys()
        .filter_map(|e| Some((*e, Arc::new(sea_now(world, *e, time)?))))
        .collect()
}
