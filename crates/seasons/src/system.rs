//! Tout faire avancer dans le monde : le climat une fois par jour de calendrier, les zones de
//! végétation proches d'un joueur ou d'un troupeau, et les autres quand on y revient.

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::Tick;
use se_ecs::{
    Climate, Environment, Herd, IceCover, LivingSky, PlantLife, PlantView, PlantZone, Planting,
    Transform3d, Water, WaterKind, Weather, YearClock,
};
use se_sky::SkyNow;

use crate::animals::{self, animal};
use crate::climate::{DayWeather, weather_of};
use crate::place::{distance, zones_near};
use crate::plants::Ground;
use crate::view::encode;
use crate::water::{frozen_share, ice_day, snow_day};
use crate::{smooth, unit};

/// Jours de zone calculés au plus par tick : au-delà, la suite attend le tick suivant.
const BUDGET: usize = 6000;
/// Ticks entre deux envois de l'état visible d'une plantation.
const VIEW_EVERY: u64 = 20;
/// Ticks entre deux relevés de la pluie de la scène.
const RAIN_EVERY: u64 = 100;
/// Jours rattrapés au plus par le climat et les troupeaux (20 ans).
const LONGEST: i64 = 365 * 20;
/// Jours déroulés pour connaître l'état d'une plantation neuve.
const SPIN_UP: i64 = 420;
/// Durée réelle d'un jour (s) sous laquelle la météo affichée ne suit plus chaque jour.
const TOO_FAST: f32 = 60.0;
/// Part de l'herbe d'une zone qu'un troupeau peut manger en un jour.
const BITE: f32 = 0.05;
/// Herbe ordinaire hors des plantations (g/m²).
const WILD: f32 = 90.0;

/// Joueurs autour desquels la végétation est calculée chaque jour. Vide : partout.
#[derive(Resource, Debug, Clone, Default)]
pub struct SeasonViewers(pub Vec<Vec3>);

/// Travail du dernier tick.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub struct SeasonStats {
    /// Plantes suivies.
    pub plants: u64,
    /// Zones de végétation.
    pub zones: usize,
    /// Zones en attente d'un joueur.
    pub waiting: usize,
    /// Jours de zone calculés depuis le début.
    pub zone_days: u64,
    /// Animaux.
    pub animals: u32,
}

/// Temps des jours demandés, à une hauteur donnée.
#[derive(Debug, Clone)]
pub struct Forecast<'a> {
    climate: &'a Climate,
    latitude: f32,
    altitude: f32,
    known: Vec<DayWeather>,
    first: i64,
}

impl<'a> Forecast<'a> {
    /// Temps du jour `first` au jour `last`.
    #[must_use]
    pub fn new(climate: &'a Climate, latitude: f32, altitude: f32, first: i64, last: i64) -> Self {
        let mut all = Self {
            climate,
            latitude,
            altitude,
            known: Vec::new(),
            first,
        };
        all.known = (first..=last).map(|d| all.compute(d)).collect();
        all
    }

    fn compute(&self, day: i64) -> DayWeather {
        let mut w = weather_of(self.climate, self.latitude, day, self.altitude);
        if !self.climate.drives_weather {
            w.rain = 0.0;
        }
        w
    }

    /// Temps du jour `day`.
    #[must_use]
    pub fn day(&self, day: i64) -> DayWeather {
        usize::try_from(day - self.first)
            .ok()
            .and_then(|i| self.known.get(i).copied())
            .unwrap_or_else(|| self.compute(day))
    }
}

/// Date et climat de la scène ; une scène sans date est figée au début de l'été.
#[must_use]
pub fn scene_climate(world: &mut World) -> (YearClock, Climate) {
    let mut q = world.query::<(&Environment, Option<&Climate>)>();
    let found = q.iter(world).next();
    let clock = found.and_then(|(e, _)| e.year).unwrap_or(YearClock {
        day: 172.0,
        seconds_per_day: 0.0,
        ..YearClock::default()
    });
    let climate = found.and_then(|(_, c)| c).cloned().unwrap_or_default();
    (clock, climate)
}

fn today(clock: &YearClock) -> i64 {
    clock.day.floor() as i64
}

/// Un tick des saisons.
pub fn seasons_system(world: &mut World) {
    let mut q = world.query::<(Entity, &Planting)>();
    let has_plants = q.iter(world).next().is_some();
    let dated = climate_step(world);
    if !(has_plants || dated) {
        return;
    }
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let (clock, climate) = scene_climate(world);
    let mut stats = SeasonStats {
        zone_days: world
            .get_resource::<SeasonStats>()
            .map_or(0, |s| s.zone_days),
        ..SeasonStats::default()
    };
    if has_plants {
        plants_step(world, &clock, &climate, tick, &mut stats);
    }
    herds_step(world, &clock, &climate, &mut stats);
    world.insert_resource(stats);
}

/// Neige, glace et météo du jour. Renvoie `false` si la scène n'a pas de date.
fn climate_step(world: &mut World) -> bool {
    let mut q = world.query::<(
        &mut Environment,
        Option<&mut Climate>,
        Option<&mut LivingSky>,
    )>();
    let Some((mut env, climate, sky)) = q.iter_mut(world).next() else {
        return false;
    };
    let (Some(clock), Some(mut climate)) = (env.year, climate) else {
        return false;
    };
    let now = today(&clock);
    let mut days = Vec::new();
    if climate.day == 0 || climate.day > now + 1 || now - climate.day > LONGEST {
        climate.day = now - 60;
        climate.snowpack = se_ecs::Snowpack::default();
    }
    if climate.day <= now {
        for day in climate.day..=now {
            let mut w = weather_of(&climate, clock.latitude, day, climate.altitude);
            if !climate.drives_weather {
                w.rain = if env.weather.precipitation() > 0.0 {
                    5.0
                } else {
                    0.0
                };
            }
            let mut snow = climate.snowpack;
            climate.runoff = snow_day(&mut snow, w.mean, w.rain);
            climate.melt = (climate.runoff - w.rain * (1.0 - frozen_share(w.mean))).max(0.0);
            climate.snowpack = snow;
            days.push((w, snow));
        }
        climate.day = now + 1;
    }
    // Date avancée à la main : la neige est tout de suite celle du jour.
    let step = if days.len() > 1 {
        1.0
    } else {
        world_step(clock.seconds_per_day)
    };
    let climate = climate.clone();
    if let Some((w, _)) = days.last()
        && climate.drives_weather
        && let Some(mut sky) = sky
    {
        sky.temperature = w.mean.clamp(-40.0, 45.0);
    }
    if climate.drives_weather {
        let w = weather_of(&climate, clock.latitude, now, climate.altitude);
        let wanted = shown_weather(
            &climate,
            &w,
            clock.day.fract() as f32,
            clock.seconds_per_day,
        );
        if env.weather != wanted {
            env.weather = wanted;
        }
    }
    // La couche de neige affichée rejoint celle du calcul sans saut.
    let goal = climate.snowpack.cover();
    if (env.snow - goal).abs() > 1e-4 {
        // Cinq secondes au moins pour blanchir ou découvrir tout le sol.
        let most = if step < 1.0 { 0.01 } else { 1.0 };
        env.snow += ((goal - env.snow) * step).clamp(-most, most);
    }
    if !days.is_empty() {
        freeze(world, &days);
    }
    true
}

/// Part du chemin faite en un tick vers la valeur du jour (un demi-jour environ).
fn world_step(seconds_per_day: f32) -> f32 {
    if seconds_per_day <= 0.0 {
        return 1.0;
    }
    (0.05 / (seconds_per_day * 0.4)).clamp(0.002, 0.12)
}

/// Météo affichée à la fraction `at` du jour : la pluie tombe en une fois, plus longtemps
/// quand il en tombe plus.
fn shown_weather(climate: &Climate, w: &DayWeather, at: f32, seconds_per_day: f32) -> Weather {
    let roll = |channel| unit(climate.seed, w.day as u64, channel);
    if seconds_per_day > 0.0 && seconds_per_day < TOO_FAST {
        return Weather::Clear;
    }
    if w.rain <= 0.0 {
        return if roll(31) < 0.25 {
            Weather::Cloudy
        } else if roll(32) < 0.06 && at < 0.35 && w.mean < 12.0 {
            Weather::Fog
        } else {
            Weather::Clear
        };
    }
    let long = (w.rain / 24.0).clamp(0.12, 0.8);
    let start = roll(33) * (1.0 - long);
    if !(start..start + long).contains(&at) {
        Weather::Cloudy
    } else if w.mean < 0.5 {
        Weather::Snow
    } else if w.rain > 18.0 && w.high > 20.0 {
        Weather::Storm
    } else {
        Weather::Rain
    }
}

/// Gel et dégel des étendues d'eau.
fn freeze(world: &mut World, days: &[(DayWeather, se_ecs::Snowpack)]) {
    let mut q = world.query::<(Entity, &Water, Option<&IceCover>)>();
    let mut changed = Vec::new();
    for (entity, water, ice) in q.iter(world) {
        let current = water.flow[0].hypot(water.flow[1]);
        let freezing = match water.liquid.as_str() {
            "water" => 0.0,
            "seawater" => -1.9,
            _ => continue,
        };
        // Le courant remue l'eau et retarde la glace.
        let stirred = if water.kind == WaterKind::River {
            current * 6.0
        } else {
            0.0
        };
        let before = ice.map_or(0.0, |i| i.thickness);
        let after = days.iter().fold(before, |t, (w, snow)| {
            ice_day(t, w.mean, freezing - stirred, snow, water.depth)
        });
        if (after - before).abs() > 1e-5 {
            changed.push((entity, after));
        }
    }
    for (entity, thickness) in changed {
        if thickness > 0.0 {
            world.entity_mut(entity).insert(IceCover { thickness });
        } else {
            world.entity_mut(entity).remove::<IceCover>();
        }
    }
}

/// Zones neuves d'une plantation, dans l'état où la saison les a mises.
#[must_use]
pub fn new_life(
    planting: &Planting,
    ground: &Ground,
    climate: &Climate,
    latitude: f32,
    day: i64,
) -> PlantLife {
    let forecast = Forecast::new(climate, latitude, ground.altitude, day - SPIN_UP, day - 1);
    let start = ground.start(planting.maturity, &forecast.known);
    let grid = planting.grid();
    PlantLife {
        zones: (0..grid[0] * grid[1])
            .map(|i| ground.settle(i, &start, day))
            .collect(),
    }
}

/// Calcule jusqu'à `now` les zones `due` et renvoie le nombre de jours de zone faits.
fn advance(
    ground: &Ground,
    zones: &mut [PlantZone],
    due: &[usize],
    climate: &Climate,
    latitude: f32,
    now: i64,
) -> usize {
    let Some(first) = due.iter().map(|i| zones[*i].day).min() else {
        return 0;
    };
    let forecast = Forecast::new(climate, latitude, ground.altitude, first, now);
    let mut jobs: Vec<(usize, PlantZone)> = due
        .iter()
        .map(|i| (*i, std::mem::take(&mut zones[*i])))
        .collect();
    let days = jobs.iter().map(|(_, z)| (now + 1 - z.day) as usize).sum();
    se_core::par_for_each_mut(&mut jobs, 32, |_, (index, zone)| {
        ground.advance(*index, zone, now, |d| forecast.day(d));
    });
    for (i, zone) in jobs {
        zones[i] = zone;
    }
    days
}

/// Rattrape tout de suite des zones d'une plantation (`only` vide : toutes) : à appeler avant
/// de lire ou de récolter.
///
/// # Errors
/// Plantation absente ou mal réglée.
pub fn catch_up(world: &mut World, entity: Entity, only: &[usize]) -> Result<PlantLife, String> {
    let (clock, climate) = scene_climate(world);
    let now = today(&clock);
    let planting = world
        .get::<Planting>(entity)
        .cloned()
        .ok_or("cette entité n'est pas une plantation (plants.create en crée une)")?;
    let altitude = world
        .get::<Transform3d>(entity)
        .map_or(0.0, |t| t.translation.y);
    let ground = Ground::new(&planting, altitude)?;
    let grid = planting.grid();
    let mut life = match world.get::<PlantLife>(entity) {
        Some(life) if life.zones.len() == grid[0] * grid[1] => life.clone(),
        _ => new_life(&planting, &ground, &climate, clock.latitude, now),
    };
    let due: Vec<usize> = (0..life.zones.len())
        .filter(|i| life.zones[*i].day <= now && (only.is_empty() || only.contains(i)))
        .collect();
    advance(
        &ground,
        &mut life.zones,
        &due,
        &climate,
        clock.latitude,
        now,
    );
    Ok(life)
}

fn plants_step(
    world: &mut World,
    clock: &YearClock,
    climate: &Climate,
    tick: u64,
    stats: &mut SeasonStats,
) {
    let now = today(clock);
    let mut q = world.query::<(Entity, Option<&EntityId>, &Planting, Option<&Transform3d>)>();
    let mut plantings: Vec<(u64, Entity, Planting, Vec3)> = q
        .iter(world)
        .map(|(e, id, p, t)| {
            (
                id.map_or(u64::MAX, |i| i.0),
                e,
                p.clone(),
                t.map_or(Vec3::ZERO, |t| t.translation),
            )
        })
        .collect();
    plantings.sort_unstable_by_key(|p| (p.0, p.1));

    let mut watchers: Vec<(Vec2, f32)> = world
        .get_resource::<SeasonViewers>()
        .map(|v| {
            v.0.iter()
                .map(|p| (Vec2::new(p.x, p.z), climate.active_radius))
                .collect()
        })
        .unwrap_or_default();
    let everywhere = watchers.is_empty();
    // Un troupeau mange l'herbe autour de lui : elle doit être à jour.
    let mut q = world.query::<(&Herd, &Transform3d)>();
    watchers.extend(q.iter(world).map(|(h, t)| {
        (
            Vec2::new(t.translation.x, t.translation.z),
            grazing_radius(h),
        )
    }));

    let mut budget = BUDGET;
    for (order, (id, entity, planting, center)) in plantings.into_iter().enumerate() {
        let Ok(ground) = Ground::new(&planting, center.y) else {
            continue;
        };
        let grid = planting.grid();
        let expected = grid[0] * grid[1];
        let mut life = match world.get_mut::<PlantLife>(entity) {
            Some(mut life) if life.zones.len() == expected => std::mem::take(&mut *life),
            _ => new_life(&planting, &ground, climate, clock.latitude, now),
        };
        // Date reculée à la main : on repart de là.
        for zone in &mut life.zones {
            zone.day = zone.day.min(now + 1);
        }

        let slot = tick + order as u64;
        if slot.is_multiple_of(RAIN_EVERY) {
            scene_rain(world, clock, climate, &planting, center, &mut life, now);
        }

        let near: Vec<bool> = if everywhere {
            Vec::new()
        } else {
            (0..expected)
                .map(|i| {
                    watchers.iter().any(|(at, radius)| {
                        distance(&planting, i, at.x - center.x, at.y - center.z) <= *radius
                    })
                })
                .collect()
        };
        let mut due = Vec::new();
        let mut jumped = false;
        for (i, zone) in life.zones.iter().enumerate() {
            let late = (now + 1 - zone.day).max(0) as usize;
            if late == 0 {
                continue;
            }
            if !everywhere && !near[i] {
                stats.waiting += 1;
            } else if budget > 0 {
                budget = budget.saturating_sub(late);
                jumped |= late > 1;
                due.push(i);
            }
        }
        let days = advance(&ground, &mut life.zones, &due, climate, clock.latitude, now);
        stats.zone_days += days as u64;
        stats.zones += expected;
        stats.plants += life
            .zones
            .iter()
            .flat_map(|z| &z.cohorts)
            .map(|c| (f64::from(c.count) * f64::from(c.alive)) as u64)
            .sum::<u64>();

        let first = world.get::<PlantView>(entity).is_none();
        if first || jumped || (tick + id % VIEW_EVERY).is_multiple_of(VIEW_EVERY) {
            publish(world, entity, &life, |i| first || everywhere || near[i]);
        }
        match world.get_mut::<PlantLife>(entity) {
            Some(mut kept) => *kept = life,
            None => {
                world.entity_mut(entity).insert(life);
            }
        }
    }
}

/// Met à jour l'état visible des zones qui ont changé.
fn publish(world: &mut World, entity: Entity, life: &PlantLife, seen: impl Fn(usize) -> bool) {
    let old = world.get::<PlantView>(entity);
    let mut fresh = Vec::new();
    for (i, zone) in life.zones.iter().enumerate() {
        if !seen(i) {
            continue;
        }
        let text = encode(zone);
        if old.and_then(|v| v.zones.get(&(i as u32))) != Some(&text) {
            fresh.push((i as u32, text));
        }
    }
    if fresh.is_empty() && old.is_some() {
        return;
    }
    match world.get_mut::<PlantView>(entity) {
        Some(mut view) => {
            view.zones.extend(fresh);
        }
        None => {
            world.entity_mut(entity).insert(PlantView {
                zones: fresh.into_iter().collect(),
            });
        }
    }
}

/// Note l'eau qui tombe vraiment dans la scène depuis le dernier relevé : averses et orages
/// posés à la main, ou toute la pluie si le climat ne choisit pas la météo.
fn scene_rain(
    world: &mut World,
    clock: &YearClock,
    climate: &Climate,
    planting: &Planting,
    center: Vec3,
    life: &mut PlantLife,
    now: i64,
) {
    if clock.seconds_per_day <= 0.0 {
        return;
    }
    let step = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| s.0);
    let hours = RAIN_EVERY as f32 * step / clock.seconds_per_day * 24.0;
    let mut q = world.query::<(&Environment, Option<&LivingSky>)>();
    let Some((env, sky)) = q.iter(world).next() else {
        return;
    };
    let everywhere = if climate.drives_weather {
        0.0
    } else {
        // Pluie moyenne : 6 mm/h ; orage : 10 mm/h.
        env.weather.precipitation() * 10.0
    };
    let local = sky.filter(|s| !s.systems.is_empty() || !climate.drives_weather);
    if everywhere <= 0.0 && local.is_none() {
        return;
    }
    let now_sky = local.map(|s| SkyNow::new(s, env));
    let grid = planting.grid();
    let size = planting.zone_size();
    // Un relevé tous les 250 m suffit : une averse en fait dix fois plus.
    let every = size.map(|s| ((250.0 / s) as usize).max(1));
    let mut known = std::collections::HashMap::new();
    for (i, zone) in life.zones.iter_mut().enumerate() {
        let block = ((i % grid[0]) / every[0], (i / grid[0]) / every[1]);
        let mm = *known.entry(block).or_insert_with(|| {
            let Some(sky) = &now_sky else {
                return everywhere * hours;
            };
            let x = center.x - planting.area[0] / 2.0
                + ((block.0 as f32 + 0.5) * every[0] as f32 * size[0]).min(planting.area[0]);
            let z = center.z - planting.area[1] / 2.0
                + ((block.1 as f32 + 0.5) * every[1] as f32 * size[1]).min(planting.area[1]);
            let rain = sky.sample(f64::from(x), f64::from(z)).rain;
            let rain = if climate.drives_weather {
                rain - sky.layer_rain()
            } else {
                rain
            };
            rain.max(0.0) * hours
        });
        if mm > 0.001 {
            pour(zone, now, mm);
        }
    }
}

/// Verse `mm` d'eau sur la zone le jour `day` (ou le prochain jour calculé).
pub fn pour(zone: &mut PlantZone, day: i64, mm: f32) {
    let day = day.max(zone.day);
    match zone.showers.last_mut() {
        Some((d, total)) if *d == day => *total += mm,
        _ => zone.showers.push((day, mm)),
    }
}

/// Rayon (m) où un groupe cherche à manger.
fn grazing_radius(herd: &Herd) -> f32 {
    (herd.range * 0.35).clamp(30.0, 250.0)
}

/// Groupe pendant le calcul d'un jour.
struct Band {
    entity: Entity,
    herd: Herd,
    kind: &'static animals::Animal,
    at: Vec2,
    y: f32,
}

fn herds_step(world: &mut World, clock: &YearClock, climate: &Climate, stats: &mut SeasonStats) {
    let now = today(clock);
    let mut q = world.query::<(Entity, Option<&EntityId>, &Herd, &Transform3d)>();
    let mut bands: Vec<(u64, Band)> = q
        .iter(world)
        .filter_map(|(entity, id, herd, t)| {
            Some((
                id.map_or(u64::MAX, |i| i.0),
                Band {
                    entity,
                    herd: herd.clone(),
                    kind: animal(&herd.species).ok()?,
                    at: Vec2::new(t.translation.x, t.translation.z),
                    y: t.translation.y,
                },
            ))
        })
        .collect();
    if bands.is_empty() {
        return;
    }
    bands.sort_unstable_by_key(|b| (b.0, b.1.entity));
    let mut bands: Vec<Band> = bands.into_iter().map(|b| b.1).collect();
    for band in &mut bands {
        let day = &mut band.herd.day;
        if *day == 0 || *day > now + 1 || now - *day > LONGEST {
            *day = now;
        }
    }
    let first = bands.iter().map(|b| b.herd.day).min().unwrap_or(now + 1);
    if first <= now {
        let mut q = world.query::<(Entity, &Planting, Option<&Transform3d>)>();
        let mut plantings: Vec<(Entity, Planting, Vec2)> = q
            .iter(world)
            .map(|(e, p, t)| {
                let c = t.map_or(Vec3::ZERO, |t| t.translation);
                (e, p.clone(), Vec2::new(c.x, c.z))
            })
            .collect();
        plantings.sort_unstable_by_key(|p| p.0);
        let mut lives: Vec<PlantLife> = plantings
            .iter()
            .map(|(e, ..)| {
                world
                    .get_mut::<PlantLife>(*e)
                    .map(|mut l| std::mem::take(&mut *l))
                    .unwrap_or_default()
            })
            .collect();
        for day in first..=now {
            let w = weather_of(climate, clock.latitude, day, climate.altitude);
            for i in 0..bands.len() {
                if bands[i].herd.day == day {
                    band_day(&mut bands, i, &w, &plantings, &mut lives);
                    bands[i].herd.day += 1;
                }
            }
        }
        for ((entity, ..), life) in plantings.iter().zip(lives) {
            if let Some(mut kept) = world.get_mut::<PlantLife>(*entity) {
                *kept = life;
            }
        }
    }
    for band in bands {
        stats.animals += band.herd.count();
        if world.get::<Herd>(band.entity) != Some(&band.herd) {
            world.entity_mut(band.entity).insert(band.herd);
        }
        if let Some(mut t) = world.get_mut::<Transform3d>(band.entity)
            && (t.translation.x != band.at.x || t.translation.z != band.at.y)
        {
            t.translation = Vec3::new(band.at.x, band.y, band.at.y);
        }
    }
}

/// Un jour du groupe `i` : manger, naître, mourir, marcher.
fn band_day(
    bands: &mut [Band],
    i: usize,
    w: &DayWeather,
    plantings: &[(Entity, Planting, Vec2)],
    lives: &mut [PlantLife],
) {
    let (kind, at) = (bands[i].kind, bands[i].at);
    let need = bands[i].herd.count() as f32 * kind.food;
    let reach = grazing_radius(&bands[i].herd);
    let mut best_grass = None;
    let fed = if kind.hunts {
        hunt(bands, i, w, need)
    } else {
        let mut places = Vec::new();
        for (p, (_, planting, center)) in plantings.iter().enumerate() {
            for zone in zones_near(planting, at.x - center.x, at.y - center.y, reach) {
                if zone < lives[p].zones.len() {
                    places.push((p, zone));
                }
            }
        }
        if places.is_empty() {
            // Hors de toute plantation : l'herbe de son domaine, plus juste en hiver. Elle
            // nourrit un nombre limité d'animaux, sinon des lapins se multiplieraient sans fin.
            let range = bands[i].herd.range;
            let offered = std::f32::consts::PI * range * range * WILD * BITE / 1000.0;
            let season = smooth(-6.0, 9.0, w.mean).max(0.75);
            season * (offered / need.max(1e-6)).min(1.0)
        } else {
            let area = |p: usize| {
                let size = plantings[p].1.zone_size();
                size[0] * size[1]
            };
            let offered: f32 = places
                .iter()
                .map(|(p, z)| {
                    let zone = &lives[*p].zones[*z];
                    // Sous une neige épaisse, on n'atteint que les jeunes pousses.
                    let reach = 1.0 - 0.7 * zone.snow.cover();
                    zone.grass * reach * BITE * area(*p) / 1000.0
                })
                .sum();
            // Autour des plantations, une herbe ordinaire, moins haute en hiver.
            let planted: f32 = places.iter().map(|(p, _)| area(*p)).sum();
            let around = (std::f32::consts::PI * reach * reach - planted).max(0.0);
            let wild = WILD * smooth(-6.0, 9.0, w.mean).max(0.4);
            let offered = offered + around * wild * BITE / 1000.0;
            let share = (need / offered.max(1e-6)).min(1.0);
            for (p, z) in &places {
                let zone = &mut lives[*p].zones[*z];
                zone.grass *= 1.0 - share * BITE;
            }
            // Un coin trop mangé fait partir le groupe vers le plus vert de son domaine.
            if offered < need * 1.5 {
                best_grass = greenest(&bands[i].herd, plantings, lives);
            }
            (offered / need.max(1e-6)).min(1.0)
        }
    };
    let band = &mut bands[i];
    animals::live(&mut band.herd, kind, w, fed);
    let way = animals::goal(&band.herd, w, best_grass) - band.at;
    let far = band.herd.winter_home.is_some() && way.length() > band.herd.range * 2.0;
    let step = if far {
        kind.travel
    } else {
        band.herd.range * 0.25
    };
    band.at += way.clamp_length_max(step);
}

/// Zone la plus herbue du domaine.
fn greenest(
    herd: &Herd,
    plantings: &[(Entity, Planting, Vec2)],
    lives: &[PlantLife],
) -> Option<Vec2> {
    let home = Vec2::from(herd.home);
    let mut best: Option<(f32, Vec2)> = None;
    for ((_, planting, center), life) in plantings.iter().zip(lives) {
        let (grid, size) = (planting.grid(), planting.zone_size());
        for z in zones_near(planting, home.x - center.x, home.y - center.y, herd.range) {
            let Some(zone) = life.zones.get(z) else {
                continue;
            };
            let at = *center
                + Vec2::new(
                    ((z % grid[0]) as f32 + 0.5) * size[0] - planting.area[0] / 2.0,
                    ((z / grid[0]) as f32 + 0.5) * size[1] - planting.area[1] / 2.0,
                );
            if best.is_none_or(|(g, _)| zone.grass > g + 1.0) {
                best = Some((zone.grass, at));
            }
        }
    }
    best.map(|b| b.1)
}

/// La meute cherche une proie dans son domaine. Renvoie la part de ses besoins trouvée.
fn hunt(bands: &mut [Band], i: usize, w: &DayWeather, need: f32) -> f32 {
    let (at, range, seed) = (bands[i].at, bands[i].herd.range, bands[i].herd.seed);
    let prey = (0..bands.len())
        .filter(|j| *j != i && !bands[*j].kind.hunts && bands[*j].herd.count() > 0)
        .filter(|j| bands[*j].at.distance(at) < range + bands[*j].herd.range)
        // Le plus de viande pour le moins de chemin.
        .max_by(|a, b| {
            let worth = |j: usize| {
                bands[j].kind.meat.min(80.0) * (bands[j].herd.count() as f32).sqrt()
                    / (100.0 + bands[j].at.distance(at))
            };
            worth(*a).total_cmp(&worth(*b))
        });
    let Some(j) = prey else { return 0.0 };
    // Plus il y a de proies, plus la chasse réussit, et les dernières savent se cacher (réponse
    // de type III, Holling, 1959).
    let count = (bands[j].herd.count() as f32).powi(2);
    let success = count / (count + 25.0 * 25.0);
    let wanted = need * success / bands[j].kind.meat;
    let kills = (wanted + unit(seed, w.day as u64, 41)) as u32;
    animals::take(&mut bands[j].herd, kills);
    // En moyenne sur plusieurs jours : une grosse proie nourrit longtemps.
    (1.2 * success).min(1.0)
}
