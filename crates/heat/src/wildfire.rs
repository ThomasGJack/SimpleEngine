//! Incendies de forêt, de prairie et de champ : le lien entre un vrai feu et la végétation
//! vivante (phases 154 et 162).
//!
//! Un objet en flammes, de la lave ou la foudre allume les plantes ; le feu avance de case en
//! case selon [`se_seasons::wildfire`], et ses foyers chauffent à leur tour les objets
//! ([`crate::flames`]). La pluie, un lac, la neige, un jet d'eau ou un coupe-feu l'arrêtent.

use std::collections::BTreeMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::{FixedStep, Tick};
use se_ecs::{
    BurningCell, Climate, Environment, LivingSky, PlantLife, PlantView, Planting, Spray,
    Transform3d, VegetationFire, Wildfire, WildfireView,
};
use se_liquid::Basins;
use se_physics::{CollisionLayer, CollisionMask, Physics3d, QueryFilter3d};
use se_seasons::Ground;
use se_seasons::view::encode;
use se_seasons::wildfire::{
    AROUND, Blaze, Cells, FireWeather, ZoneFuel, burnt_cells, part, scorch, zone_fuel,
};

use crate::{Rooms, flames};

/// Temps (s) entre deux pas d'incendie.
const STEP: f32 = 0.5;
/// Chaleur reçue (W/m²) qui enflamme une herbe sèche, et temps qu'elle y met (s).
const LIGHTS: f64 = 15_000.0;
const LIGHTING: f32 = 4.0;
/// Un foyer montré réunit des cases sur cette longueur (m).
const BLOCK: f32 = 12.0;
/// Durée (s) après laquelle une case consumée ne rallume plus ses voisines.
const EMBERS: f32 = 600.0;
/// Les joueurs reçoivent les arbres brûlés tous les tant de pas.
const SHOWN_EVERY: u64 = 4;
/// Chaleur prise par un kg d'eau qui s'évapore (kJ), et part de l'eau versée qui sert.
const QUENCH: f32 = 2600.0 * 0.3;

/// Hauteur du terrain sous (`x`, `z`), près de `level`.
fn ground_at(world: &World, x: f32, z: f32, level: f32) -> f32 {
    let filter = QueryFilter3d {
        layers: CollisionMask::of(&[CollisionLayer::Terrain]),
        fixed_only: true,
        ..QueryFilter3d::default()
    };
    world
        .get_resource::<Physics3d>()
        .and_then(|p| p.ground_below(Vec3::new(x, level + 500.0, z), 1000.0, &filter))
        .map_or(level, |h| h.point.y)
}

/// Met le feu aux plantes à moins de `radius` m de `at`. Renvoie les plantations touchées.
pub fn light_plants(world: &mut World, at: Vec3, radius: f32) -> Vec<Entity> {
    let mut lit = Vec::new();
    for (_, entity, planting, center) in plantings(world) {
        let cells = Cells::new(&planting);
        let near = cells.within(at.x - center.x, at.z - center.z, radius);
        if near.is_empty() {
            continue;
        }
        let mut fire = world.get::<Wildfire>(entity).cloned().unwrap_or_default();
        for cell in near {
            fire.approach(cell, 1.0);
        }
        world.entity_mut(entity).insert(fire);
        lit.push(entity);
    }
    lit
}

/// Cases en feu, une par une : ce qui touche un objet est la flamme voisine, pas la moyenne du
/// front. Mêmes valeurs que [`hearths`], dans un ordre stable.
pub(crate) fn cells_alight(world: &mut World) -> Vec<(Entity, Vec3, f32, f64)> {
    let mut plants = world.query::<(Entity, &Wildfire, &Planting, Option<&Transform3d>)>();
    let mut found: Vec<_> = plants
        .iter(world)
        .flat_map(|(entity, fire, planting, t)| {
            let cells = Cells::new(planting);
            let center = t.map_or(Vec3::ZERO, |t| t.translation);
            let area = cells.size[0] * cells.size[1];
            let radius = (area / std::f32::consts::PI).sqrt();
            fire.burning.iter().filter(|b| b.power > 0.0).map(move |b| {
                let [x, z] = cells.center(b.cell);
                let at = Vec3::new(center.x + x, b.ground, center.z + z);
                (entity, at, radius, f64::from(b.power * area) * 1000.0)
            })
        })
        .collect();
    found.sort_by_key(|f| f.0);
    found
}

/// Foyers des incendies en cours : plantation, pied des flammes, rayon (m) et puissance (W).
pub(crate) fn hearths(world: &mut World) -> Vec<(Entity, Vec3, f32, f64)> {
    let mut plants = world.query::<(Entity, &WildfireView)>();
    plants
        .iter(world)
        .flat_map(|(entity, view)| {
            view.fires.iter().map(move |f| {
                let power = f64::from(f.power) * 1000.0;
                (entity, Vec3::from(f.at), f.radius.max(0.5), power)
            })
        })
        .collect()
}

/// Plantations dans un ordre stable.
fn plantings(world: &mut World) -> Vec<(u64, Entity, Planting, Vec3)> {
    let mut q = world.query_filtered::<(
        Entity,
        Option<&EntityId>,
        &Planting,
        Option<&Transform3d>,
    ), With<PlantLife>>();
    let mut found: Vec<_> = q
        .iter(world)
        .map(|(e, id, p, t)| {
            let at = t.map_or(Vec3::ZERO, |t| t.translation);
            (id.map_or(u64::MAX, |i| i.0), e, p.clone(), at)
        })
        .collect();
    found.sort_unstable_by_key(|p| (p.0, p.1));
    found
}

/// Une source qui peut allumer des plantes : place, hauteur et portée.
struct Spark {
    from: Entity,
    at: Vec3,
    reach: f32,
}

/// Système exclusif : un pas d'incendie. Sans plantation ou sans flamme, il ne coûte rien.
pub fn wildfire_step(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let every = (STEP / dt).round().max(1.0) as u64;
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    if !tick.is_multiple_of(every) {
        return;
    }
    let mut any = world.query_filtered::<(), With<PlantLife>>();
    if any.iter(world).next().is_none() {
        return;
    }
    let sparks: Vec<Spark> = flames(world)
        .into_iter()
        .filter(|e| e.flame)
        .map(|e| Spark {
            from: e.entity,
            at: e.base,
            reach: e
                .radius
                .max((e.radiated / (4.0 * std::f64::consts::PI * LIGHTS)).sqrt() as f32),
        })
        .collect();
    let mut burning = world.query_filtered::<(), With<Wildfire>>();
    if sparks.is_empty() && burning.iter(world).next().is_none() {
        return;
    }
    let step = every as f32 * dt;
    let rooms = Rooms::read(world);
    let jets: Vec<(Vec3, f32, f32)> = world
        .query::<(&Spray, &Transform3d)>()
        .iter(world)
        .filter(|(s, _)| s.on && s.liters_per_minute > 0.0)
        .map(|(s, t)| {
            let ground = std::f32::consts::PI * s.radius.max(0.1).powi(2);
            // kg d'eau par m² et par seconde.
            (t.translation, s.radius, s.liters_per_minute / 60.0 / ground)
        })
        .collect();
    let calm = world
        .query::<(&Environment, Option<&Climate>, Option<&LivingSky>)>()
        .iter(world)
        .next()
        .map_or_else(FireWeather::default, |(env, climate, sky)| {
            FireWeather::now(env, climate, sky)
        });
    for (_, entity, planting, center) in plantings(world) {
        let cells = Cells::new(&planting);
        let mut fire = world.get::<Wildfire>(entity).cloned().unwrap_or_default();
        for s in sparks.iter().filter(|s| s.from != entity) {
            let near = cells.within(s.at.x - center.x, s.at.z - center.z, s.reach);
            if near.is_empty() {
                continue;
            }
            // Un feu au troisième étage n'allume pas l'herbe de la cour.
            let ground = ground_at(world, s.at.x, s.at.z, center.y);
            if (s.at.y - ground).abs() < 1.5 + s.reach {
                for cell in near {
                    fire.approach(cell, step / LIGHTING);
                }
            }
        }
        if fire == Wildfire::default() {
            continue;
        }
        let weather = FireWeather {
            raining: rooms.rain(center + Vec3::Y * 2.0) > 1e-5,
            ..calm
        };
        let mut run = Run {
            planting: &planting,
            cells,
            center,
            weather,
            rooms: &rooms,
            jets: &jets,
            step,
            fuels: BTreeMap::new(),
        };
        if run.advance(world, entity, &mut fire).is_none() {
            continue;
        }
        if tick.is_multiple_of(every * SHOWN_EVERY) || fire.burning.is_empty() {
            run.show_plants(world, entity, &fire);
        }
        let view = run.view(world.get::<WildfireView>(entity), &fire);
        let mut e = world.entity_mut(entity);
        // Une étincelle qui n'a pas pris refroidit ; un incendie fini laisse la place.
        if fire.burning.is_empty() && fire.warming.is_empty() {
            e.remove::<(Wildfire, WildfireView)>();
            continue;
        }
        e.insert(fire);
        match view {
            Some(view) if view.fires.is_empty() => {
                e.remove::<WildfireView>();
            }
            Some(view) => {
                e.insert(view);
            }
            None => {}
        }
    }
}

/// Un pas de l'incendie d'une plantation.
struct Run<'a> {
    planting: &'a Planting,
    cells: Cells,
    center: Vec3,
    weather: FireWeather,
    rooms: &'a Rooms,
    jets: &'a [(Vec3, f32, f32)],
    step: f32,
    fuels: BTreeMap<usize, Option<ZoneFuel>>,
}

impl Run<'_> {
    fn place(&self, cell: u32) -> Vec2 {
        Vec2::from(self.cells.center(cell)) + Vec2::new(self.center.x, self.center.z)
    }

    /// Eau versée sur une case (kg/m²/s).
    fn watered(&self, at: Vec3) -> f32 {
        self.jets
            .iter()
            .filter(|(p, r, _)| (*p - at).length() <= r + self.cells.size[0] / 2.0)
            .map(|j| j.2)
            .sum()
    }

    fn advance(&mut self, world: &mut World, entity: Entity, fire: &mut Wildfire) -> Option<()> {
        let ground = Ground::new(self.planting, self.center.y).ok()?;
        let mut burnt = burnt_cells(&self.cells, fire);
        // Zones touchées, à la date du jour même loin des joueurs.
        let cells = self.cells;
        let mut zones: Vec<usize> = (fire.burning.iter().map(|b| b.cell))
            .flat_map(|c| {
                AROUND
                    .iter()
                    .filter_map(move |d| cells.beside(c, *d))
                    .chain([c])
            })
            .chain(fire.warming.iter().map(|w| w.0))
            .map(|c| self.cells.zone(c))
            .collect();
        zones.sort_unstable();
        zones.dedup();
        let mut life = se_seasons::catch_up(world, entity, &zones).ok()?;
        for z in &zones {
            let done = part(&self.cells, burnt.get(z).copied().unwrap_or(0));
            let zone = life.zones.get(*z)?;
            self.fuels
                .insert(*z, zone_fuel(&ground, zone, done, &self.weather));
        }

        // Ce que chaque case en feu envoie à ses voisines.
        let mut reached: BTreeMap<u32, f32> = BTreeMap::new();
        let size = Vec2::from(self.cells.size);
        let mut kept = Vec::with_capacity(fire.burning.len());
        for mut b in std::mem::take(&mut fire.burning) {
            let at = self.place(b.cell);
            let place = Vec3::new(at.x, b.ground, at.y);
            b.age += self.step;
            let used = (b.power * self.step).min(b.fuel);
            b.fuel -= used;
            if b.fuel <= 0.0 {
                b.power = 0.0;
            }
            let water = self.watered(place);
            let blaze = self.blaze(b.cell, place, b.slope);
            // Noyée, ou plus rien autour ne brûle assez pour l'entretenir.
            if water * QUENCH >= b.power.max(20.0) || (blaze.is_none() && self.weather.raining) {
                continue;
            }
            let mut waiting = false;
            if let Some(blaze) = blaze {
                for d in AROUND {
                    let Some(next) = self.cells.beside(b.cell, d) else {
                        continue;
                    };
                    let burnable = || {
                        self.fuels
                            .get(&self.cells.zone(next))
                            .is_some_and(Option::is_some)
                    };
                    if fire.has_reached(next) || !burnable() {
                        continue;
                    }
                    waiting = true;
                    let way = Vec2::new(d.0 as f32, d.1 as f32) * size;
                    let far = way.length();
                    let toward = way / far;
                    let rate = blaze.front.speed_toward(toward.x, toward.y) / far;
                    let most = reached.entry(next).or_insert(0.0);
                    *most = most.max(rate * self.step);
                }
            }
            if b.fuel > 0.0 || (waiting && b.age < EMBERS) {
                kept.push(b);
            }
        }
        fire.burning = kept;
        for (cell, by) in &reached {
            fire.approach(*cell, *by);
        }

        // Cases qui prennent feu ; les autres refroidissent si plus rien ne les chauffe.
        let mut lit = Vec::new();
        let step = self.step;
        fire.warming.retain_mut(|(cell, done)| {
            if *done >= 1.0 {
                lit.push(*cell);
                return false;
            }
            if !reached.contains_key(cell) {
                *done -= step / (4.0 * LIGHTING);
            }
            *done > 0.0
        });
        let mut changed = false;
        for cell in lit {
            let zone = self.cells.zone(cell);
            let at = self.place(cell);
            let level = ground_at(world, at.x, at.y, self.center.y);
            let place = Vec3::new(at.x, level, at.y);
            let flooded = world
                .get_resource::<Basins>()
                .and_then(|b| b.surface_at(place + Vec3::Y * 0.02))
                .is_some_and(|s| s.surface > level + 0.02);
            if flooded || self.watered(place) > 0.0 {
                continue;
            }
            let reach = size.max_element();
            let height = |x: f32, z: f32| ground_at(world, at.x + x, at.y + z, self.center.y);
            let slope = [
                (height(reach, 0.0) - height(-reach, 0.0)) / (2.0 * reach),
                (height(0.0, reach) - height(0.0, -reach)) / (2.0 * reach),
            ];
            let Some(blaze) = self.blaze(cell, place, slope) else {
                continue;
            };
            if !fire.reach(cell) {
                continue;
            }
            let wind = Vec2::from(self.rooms.wind(place)).length();
            let done = burnt.entry(zone).or_insert(0);
            fire.killed += scorch(
                self.planting,
                &ground,
                &self.cells,
                life.zones.get_mut(zone)?,
                (cell, part(&self.cells, *done)),
                &blaze,
                (self.weather.air, wind),
            );
            *done += 1;
            changed = true;
            let lasts = size.min_element() / blaze.front.speed.max(1e-3) + blaze.front.flaming;
            fire.burning.push(BurningCell {
                cell,
                age: 0.0,
                fuel: blaze.front.heat,
                power: blaze.front.heat / lasts,
                slope,
                ground: level,
                crown: blaze.crown,
                lift: blaze.lift,
            });
        }
        if changed {
            world.entity_mut(entity).insert(life);
        }
        Some(())
    }

    fn blaze(&self, cell: u32, place: Vec3, slope: [f32; 2]) -> Option<Blaze> {
        let fuel = self.fuels.get(&self.cells.zone(cell))?.as_ref()?;
        fuel.blaze(self.rooms.wind(place), slope)
    }

    /// Met à jour ce que les joueurs voient des zones où le feu vient de passer.
    fn show_plants(&self, world: &mut World, entity: Entity, fire: &Wildfire) {
        let recent = self.step * (SHOWN_EVERY + 1) as f32;
        let mut zones: Vec<usize> = (fire.burning.iter())
            .filter(|b| b.age <= recent)
            .map(|b| self.cells.zone(b.cell))
            .collect();
        zones.sort_unstable();
        zones.dedup();
        let Some(life) = world.get::<PlantLife>(entity) else {
            return;
        };
        let fresh: Vec<(u32, String)> = (zones.iter())
            .filter_map(|z| Some((*z as u32, encode(life.zones.get(*z)?))))
            .collect();
        if fresh.is_empty() {
            return;
        }
        if let Some(mut view) = world.get_mut::<PlantView>(entity) {
            view.zones.extend(fresh);
        }
    }

    /// Foyers à montrer ; `None` si rien n'a assez changé pour le renvoyer aux joueurs.
    fn view(&self, old: Option<&WildfireView>, fire: &Wildfire) -> Option<WildfireView> {
        let wide = self.cells.size.map(|s| (BLOCK / s).round().max(1.0) as u32);
        let columns = self.cells.count[0].div_ceil(wide[0]);
        let area = self.cells.size[0] * self.cells.size[1];
        let mut blocks: BTreeMap<u32, (Vec3, f32, f32)> = BTreeMap::new();
        for b in fire.burning.iter().filter(|b| b.power > 0.0) {
            let (i, k) = (b.cell % self.cells.count[0], b.cell / self.cells.count[0]);
            let at = self.place(b.cell);
            let power = b.power * area;
            let block = blocks
                .entry(k / wide[1] * columns + i / wide[0])
                .or_default();
            block.0 += Vec3::new(at.x, b.ground + b.lift, at.y) * power;
            block.1 += power;
            block.2 += area;
        }
        let fires: Vec<VegetationFire> = blocks
            .into_iter()
            .map(|(block, (sum, power, area))| VegetationFire {
                block,
                at: (sum / power).to_array().map(|v| (v * 10.0).round() / 10.0),
                radius: ((area / std::f32::consts::PI).sqrt() * 10.0).round() / 10.0,
                power: power.round(),
            })
            .collect();
        let close = |a: &VegetationFire, b: &VegetationFire| {
            a.block == b.block
                && (a.power - b.power).abs() < 0.2 * b.power
                && Vec3::from(a.at).distance(Vec3::from(b.at)) < 1.0
        };
        let same = old.is_some_and(|o| {
            o.fires.len() == fires.len() && o.fires.iter().zip(&fires).all(|(a, b)| close(a, b))
        });
        (!same).then_some(WildfireView { fires })
    }
}
