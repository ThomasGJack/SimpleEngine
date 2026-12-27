//! Ce que les objets vivent pendant le jeu : contacts, chocs, roues dans la boue, jets d'eau,
//! averses et jours qui passent.
//!
//! Le composant n'est réécrit que si la différence se voit : la date de l'objet reste alors en
//! arrière et rien n'est perdu. Le réseau et la sauvegarde ne portent donc que de vrais
//! changements.

use std::collections::{BTreeMap, HashMap};

use glam::{DVec2, DVec3, Vec3};
use se_command::MatterLibrary;
use se_core::{Engine, FixedStep, SessionHooks, Tick};
use se_ecs::entity::Entity;
use se_ecs::prelude::{Or, With};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::{Mut, World};
use se_ecs::{
    Climate, ComponentRegistry, EcsError, Environment, LivingSky, RealMaterial, SoilKind, Spray,
    SprayAgent, Tarnish, Transform3d, WEAR_CELLS, WEAR_FACE, WEAR_SIDE, Wear, WearPlace,
    WearSettings,
};
use se_matter::Library;
use se_physics::{
    BodyKind, CharacterController, ContactKnocks, Physics3d, QueryFilter3d, RayQuery3d,
    RigidBody3d, Rub,
};
use se_vehicle::puddles::wheel_places;
use se_vehicle::state::FLAG_GROUNDED;
use se_vehicle::{Ground, LastCrashes, Surface, Vehicle, VehicleState, WorldGround};
use serde::Serialize;

use crate::age::{self, Days, Shelter, Site};
use crate::laws::CAR_PAINT;
use crate::object;
use crate::scratch::{self, Mark};
use crate::{clean, state};

/// Objets dont l'âge est regardé à chaque tick.
const PER_TICK: usize = 4;
/// Ticks entre deux regards sur les pas, les roues et les jets.
const LIVELY: u64 = 10;
/// Ticks entre deux écritures de ce que les contacts ont fait.
const WRITE: u64 = 20;
/// Jours au bout desquels un objet est réécrit même si rien ne se voit.
const LONGEST: f64 = 30.0;
/// Jours entre deux essais sur un même objet.
const SHORTEST: f64 = 0.02;
/// Ticks sans frottement qui terminent une rayure.
const BREATH: u64 = 4;
/// Aspérités qui portent un objet posé sur un autre (choix) : chacune trace avec sa part du
/// poids.
const ASPERITIES: f64 = 5.0;
/// Boue levée par un véhicule sur un sol boueux (g par mètre) : 23 kg pour 650 m de piste
/// boueuse (armée américaine, ERDC/CERL TN-08-1).
const MUD_PER_METER: f32 = 35.0;
/// Poussière qu'un mètre de piste sèche dépose (g/m², choix : 10 g/m² en 10 km).
const TRACK_DUST: f32 = 1e-3;
/// Véhicules et personnages suivis à la fois.
const FOLLOWED: usize = 64;

/// Ce que l'usure sait d'un objet qui touche ou est touché.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Nature {
    /// Porte l'usure (vraie matière ou véhicule).
    wears: bool,
    /// Personnage : il lustre au lieu de rayer.
    body: bool,
    coat: f32,
    /// Dureté sous la peinture (MPa).
    under: Option<f64>,
}

/// Ce que des contacts ont fait à un objet, pas encore écrit.
#[derive(Debug, Clone, Default)]
struct Pending {
    scraped: BTreeMap<usize, f32>,
    passes: BTreeMap<usize, f32>,
    washed: BTreeMap<usize, f32>,
    mud: BTreeMap<usize, f32>,
    dust: f32,
    rain: f32,
    marks: Vec<(Vec3, Vec3, Mark)>,
    since: u64,
}

impl Pending {
    /// Assez pour se voir, ou assez vieux pour être écrit quand même.
    fn ripe(&self, tick: u64) -> bool {
        let sum = |m: &BTreeMap<usize, f32>| m.values().copied().fold(0.0, f32::max);
        !self.marks.is_empty()
            || sum(&self.scraped) > 0.02
            || sum(&self.passes) > 20.0
            || sum(&self.washed) > 0.05
            || sum(&self.mud) > 8.0
            || self.dust > 0.3
            || self.rain > 0.1
            || tick.saturating_sub(self.since) > 600
    }
}

/// Rayure en cours : deux objets qui glissent l'un sur l'autre.
#[derive(Debug, Clone, Copy)]
struct Stroke {
    from: Vec3,
    to: Vec3,
    force: f64,
    tool: f64,
    last: u64,
}

/// Compte rendu du dernier tick.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct WearReport {
    /// Objets suivis.
    pub objects: usize,
    /// Objets réécrits depuis le début de la partie.
    pub writes: u64,
    /// Rayures posées par des contacts depuis le début de la partie.
    pub scratches: u64,
    /// Durée du dernier tick (ms).
    pub ms: f32,
}

/// État de l'usure pendant la partie.
#[derive(Resource, Debug, Default)]
pub struct Wearing {
    days: Option<Days>,
    queue: Vec<Entity>,
    next: usize,
    sites: HashMap<Entity, (Site, Vec3, u64)>,
    natures: HashMap<Entity, (Nature, u64)>,
    strokes: BTreeMap<(Entity, Entity), Stroke>,
    pending: BTreeMap<Entity, Pending>,
    walkers: HashMap<Entity, DVec3>,
    rained: HashMap<Entity, u64>,
    grazed: HashMap<Entity, u64>,
    /// Ce qui s'est passé.
    pub report: WearReport,
}

/// Déclare les composants dans un registre (déjà faits par `se_ecs` : rien d'autre à ajouter).
///
/// # Errors
/// Nom de composant déjà pris.
pub fn register_wear_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("Wear") {
        registry.register::<Wear>("Wear")?;
    }
    if !registry.contains("WearSettings") {
        registry.register::<WearSettings>("WearSettings")?;
    }
    Ok(())
}

/// Branche l'usure sur le moteur, après la physique. Sans effet s'il l'est déjà.
pub fn install_wear(engine: &mut Engine) {
    if engine.world.contains_resource::<Wearing>() {
        return;
    }
    engine.world.insert_resource(Wearing::default());
    engine.world.init_resource::<ContactKnocks>();
    engine
        .world
        .get_resource_or_insert_with(SessionHooks::default)
        .reset("wear", |world, _| {
            world.insert_resource(Wearing::default());
        });
    engine.add_fixed_systems(wear_system.after(se_physics::physics3d_step));
}

/// Un tick de l'usure.
pub fn wear_system(world: &mut World) {
    let settings = object::settings(world);
    if !settings.on || !world.contains_resource::<Wearing>() {
        return;
    }
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    world.resource_scope(|world, mut wearing: Mut<Wearing>| {
        let wearing = &mut *wearing;
        let start = web_time::Instant::now();
        contacts(world, wearing, tick, dt);
        crashes(world, wearing, tick, dt);
        if tick.is_multiple_of(LIVELY) {
            let span = dt * LIVELY as f32;
            steps(world, wearing, tick);
            wheels(world, wearing, tick, span);
            sprays(world, wearing, tick, span);
        }
        days_pass(world, wearing, &settings, tick, dt);
        if tick.is_multiple_of(WRITE) {
            settle(world, wearing, &settings, tick);
        }
        wearing.report.ms = start.elapsed().as_secs_f32() * 1000.0;
    });
}

/// Bibliothèque de matières, sans copie.
fn with_library<T>(world: &World, run: impl FnOnce(&Library) -> T) -> Option<T> {
    match world.get_resource::<MatterLibrary>() {
        Some(l) => Some(run(&l.0)),
        None => Library::builtin().ok().map(run),
    }
}

fn nature(world: &World, wearing: &mut Wearing, entity: Entity, tick: u64) -> Nature {
    if let Some((n, at)) = wearing.natures.get(&entity)
        && tick.saturating_sub(*at) < 200
    {
        return *n;
    }
    let body = world.get::<CharacterController>(entity).is_some()
        || world.get::<se_character::Character>(entity).is_some();
    let vehicle = world.get::<Vehicle>(entity).is_some();
    let real = world.get::<RealMaterial>(entity).is_some();
    let worn = world.get::<Wear>(entity);
    let mut under = with_library(world, |l| object::hardness(world, l, entity)).flatten();
    if !(vehicle || real || body) {
        // Décor sans matière : du sol, du béton, de la pierre, où il y a toujours du quartz.
        let still = world
            .get::<RigidBody3d>(entity)
            .is_none_or(|b| b.kind == BodyKind::Fixed);
        under = still.then_some(crate::scratch::Tool::Stone.hardness());
    }
    let n = Nature {
        wears: vehicle || real || worn.is_some(),
        body,
        coat: worn.map_or(if vehicle { CAR_PAINT } else { 0.0 }, |w| w.coat),
        under,
    };
    if wearing.natures.len() > 4096 {
        wearing.natures.clear();
    }
    wearing.natures.insert(entity, (n, tick));
    n
}

/// Boîte vide aux mesures d'un objet, pour trouver ses cases.
fn frame(world: &World, entity: Entity) -> Option<Wear> {
    if let Some(w) = world.get::<Wear>(entity) {
        return Some(Wear {
            center: w.center,
            size: w.size,
            ..Wear::default()
        });
    }
    let (lo, hi) = object::bounds(world, entity)?;
    Some(Wear {
        center: ((lo + hi) * 0.5).to_array(),
        size: (hi - lo).max(Vec3::splat(1e-3)).to_array(),
        ..Wear::default()
    })
}

fn local(t: &Transform3d, at: DVec3) -> Vec3 {
    let scale = t.scale.abs().max(Vec3::splat(1e-4)) * t.scale.signum();
    t.quat().inverse() * (at - t.position()).as_vec3() / scale
}

/// Frottements du tick : rayures, peinture qui part, lustre.
fn contacts(world: &World, wearing: &mut Wearing, tick: u64, dt: f32) {
    let rubs: Vec<Rub> = world
        .get_resource::<ContactKnocks>()
        .map_or_else(Vec::new, |k| {
            k.rubs()
                .iter()
                .filter(|r| r.slip > 0.05 && r.force > 1.0)
                .copied()
                .collect()
        });
    for rub in &rubs {
        for side in 0..2 {
            let (victim, other) = (rub.between[side], rub.between[1 - side]);
            if rub.parts[side] != 0 {
                continue;
            }
            let own = nature(world, wearing, victim, tick);
            if !own.wears || own.body {
                continue;
            }
            let against = nature(world, wearing, other, tick);
            let (Some(t), Some(frame)) = (
                world.get::<Transform3d>(victim).copied(),
                frame(world, victim),
            ) else {
                continue;
            };
            let at = local(&t, rub.position.as_dvec3());
            let cell = frame.cell(at.to_array(), frame.nearest_normal(at.to_array()));
            let slid = rub.slip * dt;
            if against.body {
                // Une main ou un pied : un passage par demi-mètre.
                *wait(wearing, victim, tick).passes.entry(cell).or_default() += slid / 0.5;
                continue;
            }
            let Some(tool) = against.under else {
                continue;
            };
            let area = scratch::cell_area(&frame, cell, t.scale);
            let work = f64::from(rub.force * slid);
            if let Some(share) = scratch::scuff(own.coat, own.under, tool, work, area) {
                *wait(wearing, victim, tick).scraped.entry(cell).or_default() += share;
            }
            let force = f64::from(rub.force) / ASPERITIES;
            if scratch::mark(own.coat, own.under, tool, force).is_some() {
                stroke(wearing, (victim, other), at, (force, tool), tick);
            }
        }
    }
    let done: Vec<(Entity, Entity)> = wearing
        .strokes
        .iter()
        .filter(|(_, s)| tick.saturating_sub(s.last) > BREATH)
        .map(|(k, _)| *k)
        .collect();
    for key in done {
        end_stroke(world, wearing, key, tick);
    }
}

fn wait(wearing: &mut Wearing, entity: Entity, tick: u64) -> &mut Pending {
    wearing.pending.entry(entity).or_insert_with(|| Pending {
        since: tick,
        ..Pending::default()
    })
}

/// Prolonge la rayure de ce couple, ou en commence une.
fn stroke(
    wearing: &mut Wearing,
    key: (Entity, Entity),
    at: Vec3,
    (force, tool): (f64, f64),
    tick: u64,
) {
    let fresh = Stroke {
        from: at,
        to: at,
        force,
        tool,
        last: tick,
    };
    let s = wearing.strokes.entry(key).or_insert(fresh);
    // Plusieurs points de contact par tick : on suit celui qui prolonge le trait.
    if s.last == tick || (at - s.from).length() >= (s.to - s.from).length() {
        s.to = at;
    }
    s.force = s.force.max(force);
    s.last = tick;
}

fn end_stroke(world: &World, wearing: &mut Wearing, key: (Entity, Entity), tick: u64) {
    let Some(s) = wearing.strokes.remove(&key) else {
        return;
    };
    let scale = world
        .get::<Transform3d>(key.0)
        .map_or(Vec3::ONE, |t| t.scale.abs());
    if ((s.to - s.from) * scale).length() < 0.02 {
        return;
    }
    let n = nature(world, wearing, key.0, tick);
    if let Some(mark) = scratch::mark(n.coat, n.under, s.tool, s.force)
        && mark.width >= 0.05
    {
        wait(wearing, key.0, tick).marks.push((s.from, s.to, mark));
    }
}

/// Chocs des véhicules : la peinture éclate, et un mur frôlé laisse un trait.
fn crashes(world: &World, wearing: &mut Wearing, tick: u64, dt: f32) {
    let Some(last) = world.get_resource::<LastCrashes>() else {
        return;
    };
    if last.tick != tick {
        return;
    }
    for (entity, crash) in &last.crashes {
        let Some(frame) = frame(world, *entity) else {
            continue;
        };
        let normal = -crash.push;
        let cell = frame.cell(crash.at.to_array(), normal.to_array());
        let area = scratch::cell_area(&frame, cell, Vec3::ONE);
        // 5 kJ absorbés craquellent un quart de mètre carré de peinture (choix).
        let share = crash.energy / 20_000.0 / area;
        if share > 0.002 {
            *wait(wearing, *entity, tick)
                .scraped
                .entry(cell)
                .or_default() += share.min(0.6);
        }
        let (Some(state), Some(t)) = (
            world.get::<VehicleState>(*entity),
            world.get::<Transform3d>(*entity),
        ) else {
            continue;
        };
        let along = t.quat().inverse() * state.velocity;
        let along = along - normal * along.dot(normal);
        let recent = wearing
            .grazed
            .get(entity)
            .is_some_and(|at| tick.saturating_sub(*at) < 20);
        if along.length() < 1.5 || recent {
            continue;
        }
        wearing.grazed.insert(*entity, tick);
        let length = (along.length() * dt * 10.0).clamp(0.3, 1.2);
        let from = crash.at + Vec3::Y * 0.1;
        let to = from - along.normalize_or_zero() * length;
        let n = nature(world, wearing, *entity, tick);
        let stone = crate::scratch::Tool::Stone.hardness();
        if let Some(mark) = scratch::mark(n.coat, n.under, stone, 60.0) {
            wait(wearing, *entity, tick).marks.push((from, to, mark));
        }
    }
}

/// Pas des personnages sur un plancher, un escalier, un pont.
fn steps(world: &mut World, wearing: &mut Wearing, tick: u64) {
    let mut q = world.query_filtered::<(Entity, &Transform3d), Or<(
        With<CharacterController>,
        With<se_character::Character>,
    )>>();
    let walkers: Vec<(Entity, DVec3)> = q
        .iter(world)
        .take(FOLLOWED)
        .map(|(e, t)| (e, t.position()))
        .collect();
    if walkers.is_empty() {
        return;
    }
    if wearing.walkers.len() > 4 * FOLLOWED {
        wearing.walkers.clear();
    }
    let mut trod = Vec::new();
    if let Some(physics) = world.get_resource::<Physics3d>() {
        for (entity, at) in walkers {
            let before = *wearing.walkers.entry(entity).or_insert(at);
            let gone = DVec2::new(at.x - before.x, at.z - before.z).length();
            if gone < 0.35 {
                continue;
            }
            wearing.walkers.insert(entity, at);
            let filter = QueryFilter3d {
                exclude: Some(entity),
                origin: at,
                ..QueryFilter3d::default()
            };
            let down = RayQuery3d {
                origin: Vec3::Y * 0.2,
                dir: Vec3::NEG_Y,
                max_distance: 2.0,
            };
            if let Some(hit) = physics.cast_ray(&down, &filter) {
                trod.push((hit.entity, at + hit.point.as_dvec3(), gone));
            }
        }
    }
    for (entity, at, gone) in trod {
        if !nature(world, wearing, entity, tick).wears {
            continue;
        }
        if let (Some(t), Some(frame)) = (world.get::<Transform3d>(entity), frame(world, entity)) {
            let up = t.quat().inverse() * Vec3::Y;
            let cell = frame.cell(local(t, at).to_array(), up.to_array());
            // Un pas tous les 70 cm ; au-delà de 3 m, il a été déplacé, pas marché.
            let passes = if gone > 3.0 { 0.0 } else { gone as f32 / 0.7 };
            *wait(wearing, entity, tick).passes.entry(cell).or_default() += passes;
        }
    }
}

/// Boue et poussière levées par les roues.
fn wheels(world: &mut World, wearing: &mut Wearing, tick: u64, span: f32) {
    let mut q = world.query::<(Entity, &Vehicle, &VehicleState, &Transform3d)>();
    let moving: Vec<_> = q
        .iter(world)
        .filter(|(_, _, s, _)| s.flags & FLAG_GROUNDED != 0 && s.velocity.length_squared() > 4.0)
        .take(FOLLOWED)
        .map(|(e, v, s, t)| (e, wheel_places(&v.params), s.velocity.length(), *t))
        .filter(|(_, wheels, _, _)| !wheels.is_empty())
        .collect();
    for (entity, wheels, speed, t) in moving {
        let (wet, _) = se_vehicle::road::road_weather(world, t.translation, 0.0);
        let mut muddy = 0.0f32;
        let mut dusty = 0.0f32;
        {
            let ground = WorldGround::around(world, Some(entity), t.position());
            let origin = ground.origin();
            for (at, _) in &wheels {
                let p = (t.position() + (t.quat() * *at).as_dvec3() - origin).as_vec3();
                let soft = ground.soft(p).filter(|s| s.deep > 0.01).map(|s| s.kind);
                match soft {
                    Some(SoilKind::Mud) => muddy += 1.0,
                    Some(SoilKind::Sand) => dusty += 1.0,
                    Some(SoilKind::Snow) => {}
                    None => {
                        let wet = ground
                            .puddle(p)
                            .map_or(wet, |w| (w.film + w.depth).min(1.0));
                        match ground.surface_from(p.x, p.z, p.y + 0.5) {
                            Surface::Dirt | Surface::Grass if wet > 0.2 => muddy += 0.6 * wet,
                            Surface::Dirt | Surface::Sand | Surface::Gravel if wet < 0.1 => {
                                dusty += 1.0;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        let count = wheels.len() as f32;
        let gone = speed * span;
        if dusty > 0.0 {
            wait(wearing, entity, tick).dust += TRACK_DUST * gone * dusty / count;
        }
        if muddy <= 0.0 {
            continue;
        }
        let Some(frame) = frame(world, entity) else {
            continue;
        };
        // Une roue lente porte la boue, une roue rapide la jette jusqu'aux portes.
        let thrown = (speed / 8.0).clamp(0.1, 1.0);
        let grams = MUD_PER_METER * gone * thrown * muddy / count;
        let shares: Vec<(usize, f32, f32)> = (0..WEAR_CELLS)
            .filter_map(|i| {
                let (at, normal) = frame.cell_center(i);
                let row = (i % WEAR_FACE) / WEAR_SIDE;
                let place = match normal[1] {
                    n if n < -0.5 => 1.0,
                    n if n > 0.5 => 0.0,
                    _ => [1.0, 0.45, 0.12, 0.02][row],
                };
                let near = wheels
                    .iter()
                    .map(|(w, _)| (*w - Vec3::from(at)).length())
                    .fold(f32::MAX, f32::min);
                let share = place * (-near / 0.8).exp();
                (share > 1e-3).then(|| (i, share, scratch::cell_area(&frame, i, t.scale)))
            })
            .collect();
        let whole: f32 = shares.iter().map(|(_, s, a)| s * a).sum();
        let pending = wait(wearing, entity, tick);
        for (i, share, _) in shares {
            *pending.mud.entry(i).or_default() += grams * share / whole.max(1e-3);
        }
    }
}

/// Jets d'eau (`Spray`) sur ce qui est sale.
fn sprays(world: &mut World, wearing: &mut Wearing, tick: u64, span: f32) {
    let mut q = world.query::<(&Spray, &Transform3d)>();
    let jets: Vec<(DVec3, f32, f32)> = q
        .iter(world)
        .filter(|(s, _)| s.on && s.agent == SprayAgent::Water && s.radius > 0.0)
        .map(|(s, t)| (t.position(), s.radius, s.liters_per_minute))
        .collect();
    if jets.is_empty() {
        return;
    }
    let mut q = world.query::<(Entity, &Wear, &Transform3d)>();
    for (entity, wear, t) in q.iter(world) {
        let reach = f64::from((Vec3::from(wear.size) * t.scale.abs()).length() * 0.5);
        for (at, radius, liters) in &jets {
            let middle = t.position() + (t.quat() * (Vec3::from(wear.center) * t.scale)).as_dvec3();
            if middle.distance(*at) > reach + f64::from(*radius) {
                continue;
            }
            // Un nettoyeur de 10 L/min lave un mètre carré en dix secondes (choix).
            let disc = std::f32::consts::PI * radius * radius;
            let strength = liters / 10.0 * span / 10.0 / disc.max(0.05);
            for i in 0..WEAR_CELLS {
                if wear.map.dust[i] + wear.map.mud[i] <= 0.0 {
                    continue;
                }
                let (p, _) = wear.cell_center(i);
                let p = t.position() + (t.quat() * (Vec3::from(p) * t.scale)).as_dvec3();
                let half = scratch::cell_area(wear, i, t.scale).sqrt() * 0.5;
                if p.distance(*at) < f64::from(radius + half) {
                    *wait(wearing, entity, tick).washed.entry(i).or_default() += strength;
                }
            }
        }
    }
}

/// Objets qui peuvent vieillir.
fn round(world: &mut World) -> Vec<Entity> {
    let mut q = world
        .query_filtered::<(Entity, Option<&se_ecs::EntityId>), Or<(
            With<Wear>,
            With<RealMaterial>,
            With<Vehicle>,
        )>>();
    let mut all: Vec<_> = q
        .iter(world)
        .map(|(e, id)| (id.map_or(u64::MAX, |i| i.0), e))
        .collect();
    all.sort_unstable();
    all.into_iter().map(|(_, e)| e).collect()
}

/// Regarde l'âge de quelques objets.
fn days_pass(
    world: &mut World,
    wearing: &mut Wearing,
    settings: &WearSettings,
    tick: u64,
    dt: f32,
) {
    if wearing.next >= wearing.queue.len() {
        // Un tour fini : la liste est refaite, au plus une fois par seconde.
        if !tick.is_multiple_of(WRITE) {
            return;
        }
        wearing.queue = round(world);
        wearing.next = 0;
        wearing.report.objects = wearing.queue.len();
        if wearing.sites.len() > 2 * wearing.queue.len() + 64 {
            wearing.sites.clear();
            wearing.rained.clear();
        }
    }
    let end = (wearing.next + PER_TICK).min(wearing.queue.len());
    if wearing.next == end {
        return;
    }
    let env = object::first::<Environment>(world).copied();
    let clock = env.and_then(|e| e.year);
    let now = age::running(clock.as_ref());
    let climate = object::first::<Climate>(world).cloned();
    // Le climat fait tomber ses pluies au jour ; sinon, seule celle de la scène lave.
    let own_rain = now.is_none() || climate.as_ref().is_none_or(|c| !c.drives_weather);
    if let (Some(_), Some(clock)) = (now, clock) {
        let climate = climate.unwrap_or_default();
        if !wearing
            .days
            .as_ref()
            .is_some_and(|d| d.matches(&climate, clock.latitude))
        {
            wearing.days = Some(Days::new(climate, clock.latitude));
        }
    }
    for k in wearing.next..end {
        let entity = wearing.queue[k];
        if world.get_entity(entity).is_err() {
            continue;
        }
        if own_rain && let Some(env) = &env {
            shower(world, wearing, entity, env, (tick, dt));
        }
        if let Some(now) = now {
            grow_old(world, wearing, settings, entity, now, tick);
        }
    }
    wearing.next = end;
}

/// Averse de la scène sur un objet sale, depuis le dernier regard.
fn shower(
    world: &World,
    wearing: &mut Wearing,
    entity: Entity,
    env: &Environment,
    (tick, dt): (u64, f32),
) {
    let before = wearing.rained.insert(entity, tick).unwrap_or(tick);
    let hours = tick.saturating_sub(before).min(6000) as f32 * dt / 3600.0;
    let (Some(wear), Some(t)) = (world.get::<Wear>(entity), world.get::<Transform3d>(entity))
    else {
        return;
    };
    let soiled = wear.map.dust.iter().chain(&wear.map.mud).any(|v| *v > 0.0);
    if !soiled || hours <= 0.0 {
        return;
    }
    let at = t.position();
    let rate = match object::first::<LivingSky>(world) {
        Some(sky) => se_sky::SkyNow::new(sky, env).sample(at.x, at.z).rain,
        // Pluie de la scène : 10 mm/h à pleine force.
        None => env.weather.precipitation() * 10.0,
    };
    if rate <= 0.0 {
        return;
    }
    let settings = object::settings(world);
    let site = object::site_of(
        world,
        world.get_resource::<Physics3d>(),
        &settings,
        entity,
        wear,
    );
    if site.shelter == Shelter::Open {
        wait(wearing, entity, tick).rain += rate * hours;
    }
}

/// Lieu d'un objet, relu s'il a bougé ou de temps en temps.
fn site(
    world: &World,
    wearing: &mut Wearing,
    settings: &WearSettings,
    entity: Entity,
    wear: &Wear,
    tick: u64,
) -> (Site, Option<Site>) {
    let t = world
        .get::<Transform3d>(entity)
        .copied()
        .unwrap_or_default();
    let known = wearing.sites.get(&entity).copied();
    if let Some((site, at, seen)) = known
        && tick.saturating_sub(seen) < 1200
        && (at - t.translation).length_squared() < 0.25
        && site.rotation.dot(t.quat()).abs() > 0.999
        && site.speed == f64::from(settings.speed)
    {
        return (site, None);
    }
    let new = object::site_of(
        world,
        world.get_resource::<Physics3d>(),
        settings,
        entity,
        wear,
    );
    wearing.sites.insert(entity, (new, t.translation, tick));
    let moved = known.map(|k| k.0).filter(|old| *old != new);
    (new, moved)
}

fn grow_old(
    world: &mut World,
    wearing: &mut Wearing,
    settings: &WearSettings,
    entity: Entity,
    now: f64,
    tick: u64,
) {
    let known = world.get::<Wear>(entity);
    if known.is_some_and(|w| w.day >= 0.0 && (now - w.day).abs() < SHORTEST) {
        return;
    }
    let Some(old) = known.cloned().or_else(|| newborn(world, entity)) else {
        return;
    };
    let first = known.is_none() || old.day < 0.0;
    let (site, before) = site(world, wearing, settings, entity, &old, tick);
    let Some(days) = wearing.days.as_mut() else {
        return;
    };
    let mut new = old.clone();
    // Déplacé depuis : le temps passé l'a été à l'ancienne place.
    age::advance(&mut new, &before.unwrap_or(site), days, now);
    if first
        || before.is_some()
        || new.day < old.day
        || new.day - old.day > LONGEST
        || shows(&old, &new)
    {
        write(world, wearing, settings, entity, new);
    }
}

/// La différence se voit : 2 % d'une case au moins.
#[must_use]
pub fn shows(old: &Wear, new: &Wear) -> bool {
    let step = 0.02;
    // Cases du haut, du bas et d'un côté d'abord : presque toujours assez pour répondre.
    let cells = [
        3 * WEAR_FACE,
        2 * WEAR_FACE,
        0,
        WEAR_FACE,
        4 * WEAR_FACE,
        5 * WEAR_FACE,
    ];
    cells.into_iter().any(|i| {
        let (a, b) = (state::cell(old, i), state::cell(new, i));
        (a.bare * a.tarnish - b.bare * b.tarnish).abs() > step
            || (a.dust - b.dust).abs() > step
            || (a.mud - b.mud).abs() > step
            || (a.bare - b.bare).abs() > step
    })
}

/// Usure d'un objet qui n'en a pas encore.
fn newborn(world: &World, entity: Entity) -> Option<Wear> {
    let size = object::bounds(world, entity)?;
    with_library(world, |l| object::fresh(world, l, entity, size))
}

fn write(
    world: &mut World,
    wearing: &mut Wearing,
    settings: &WearSettings,
    entity: Entity,
    mut wear: Wear,
) {
    if !settings.effects {
        wear.strength = 1.0;
    }
    let weak = wear.strength;
    let decays = wear.tarnish != Tarnish::None;
    if let Ok(mut e) = world.get_entity_mut(entity) {
        e.insert(wear);
        wearing.report.writes += 1;
    }
    if decays && weak < 0.999 {
        se_destruction::weaken(world, entity, weak);
    }
}

/// Écrit ce que les contacts, les roues et l'eau ont fait.
fn settle(world: &mut World, wearing: &mut Wearing, settings: &WearSettings, tick: u64) {
    let ripe: Vec<Entity> = wearing
        .pending
        .iter()
        .filter(|(_, p)| p.ripe(tick))
        .map(|(e, _)| *e)
        .collect();
    for entity in ripe {
        let Some(done) = wearing.pending.remove(&entity) else {
            continue;
        };
        let Some(mut wear) = world
            .get::<Wear>(entity)
            .cloned()
            .or_else(|| newborn(world, entity))
        else {
            continue;
        };
        let rotation = world
            .get::<Transform3d>(entity)
            .map_or(glam::Quat::IDENTITY, Transform3d::quat);
        for (cell, share) in done.scraped {
            scratch::scrape(&mut wear, cell, share);
        }
        for (cell, passes) in done.passes {
            scratch::polish(&mut wear, cell, passes);
        }
        for (cell, grams) in done.mud {
            let mud = &mut wear.map.mud[cell];
            *mud = (*mud + grams).min(clean::MOST_MUD);
        }
        for (cell, strength) in done.washed {
            clean::hose(&mut wear, cell, strength);
        }
        if done.dust > 0.0 {
            for dust in &mut wear.map.dust {
                *dust = (*dust + done.dust).min(age::MOST_DUST);
            }
        }
        if done.rain > 0.0 {
            clean::rain(&mut wear, rotation, done.rain);
        }
        for (from, to, mark) in done.marks {
            scratch::scratch(&mut wear, from, to, mark);
            wearing.report.scratches += 1;
        }
        state::refresh_strength(&mut wear);
        write(world, wearing, settings, entity, wear);
    }
}

/// Lieu deviné d'un point de la scène, pour les outils.
#[must_use]
pub fn place_of(world: &World, at: DVec3) -> WearPlace {
    object::place_at(world, &object::settings(world), at)
}
