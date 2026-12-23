//! Ce qui entoure les circuits : eau, gens, objets en métal, matières qui brûlent.

use std::collections::{BTreeMap, HashMap, HashSet};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Vec3};
use se_combat::Health;
use se_command::{EntityId, Signal, Signals};
use se_ecs::{
    Cable, Device, Heat, HeatSource, Magnet, MoveLock, RealMaterial, Shock, Transform3d, WetFilm,
};
use se_heat::Block;
use se_liquid::Basins;
use se_matter::{Library, electrode};
use se_physics::{BodyKind, Collider3d, Physics3d, RigidBody3d};

use crate::circuit::Circuit;
use crate::laws::OPEN;
use crate::{Cache, magnet, shock};

/// Rayon (m) d'une borne d'appareil plongée dans l'eau.
const TERMINAL: f64 = 0.02;
/// Demi-largeur (m) d'une personne, bras compris.
const PERSON: f32 = 0.4;
/// Taille (m) d'une personne.
const HEIGHT: f32 = 1.8;
/// Distance (m) sous laquelle deux objets se touchent.
const GAP: f32 = 0.01;
/// Pas (m) entre deux points d'un câble.
const STRIDE: f32 = 0.2;
/// Durée (s) pendant laquelle une gaine en feu allume ce qu'elle touche.
const SHEATH_FIRE: f32 = 60.0;
/// Temps (s) pour se remettre d'un choc.
const RECOVERY: f64 = 10.0;
/// Verrou posé sur quelqu'un qui ne peut plus lâcher prise.
const LOCK: &str = "électricité";

/// Conducteur sous tension accessible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Live {
    Unit(usize),
    Wire(usize),
}

/// Quelqu'un qui touche un conducteur, ou qui nage près d'une source.
#[derive(Debug, Clone, Copy)]
enum Path {
    /// Le courant va du conducteur au sol à travers lui.
    Touch { live: Live, wet: bool },
    /// Courant de l'eau : résistivité (Ω·m) et distance (m).
    Swim {
        live: Live,
        resistivity: f64,
        distance: f64,
    },
}

/// Dernière lecture des alentours.
#[derive(Default)]
pub(crate) struct Surround {
    paths: Vec<(Entity, Path)>,
    /// Points de vie retirés, pas encore annoncés aux scripts.
    owed: BTreeMap<Entity, f32>,
}

/// Points d'un câble, tous les [`STRIDE`] mètres.
fn along(circuit: &Circuit, wire: usize) -> Vec<Vec3> {
    let w = &circuit.wires[wire];
    let ends = w.units.map(|u| circuit.units[u].position);
    let mut at = ends[0];
    let mut points = vec![at];
    let path = w.cable.path.iter().map(|p| Vec3::from_array(*p));
    for next in path.chain([ends[1]]) {
        // Un très long câble garde un nombre raisonnable de points.
        let count = (at.distance(next) / STRIDE).ceil().clamp(1.0, 500.0);
        for i in 1..=count as usize {
            points.push(at.lerp(next, i as f32 / count));
        }
        at = next;
    }
    points
}

/// Point de la boîte le plus proche de `p`.
fn nearest(block: &Block, p: Vec3) -> Vec3 {
    block.world(block.local(p).clamp(-block.half, block.half))
}

/// Distance (m) entre deux boîtes.
fn apart(a: &Block, b: &Block) -> f32 {
    // Mesuré près d'eux : loin du centre du monde, un `f32` saute de 8 mm (phase 113).
    let (a, b) = (&a.seen_from(a.place), &b.seen_from(a.place));
    let mut p = nearest(a, b.center);
    let mut q = nearest(b, p);
    // Projections alternées : elles convergent vers les deux points les plus proches.
    for _ in 0..12 {
        p = nearest(a, q);
        q = nearest(b, p);
    }
    p.distance(q)
}

/// Relit l'eau, les gens et les objets autour des circuits.
pub(crate) fn look(world: &mut World, cache: &mut Cache) {
    cache.surround.paths.clear();
    let mut query = world.query::<(Entity, &Health, &Transform3d, Option<&WetFilm>)>();
    let mut people: Vec<(Entity, Vec3, bool)> = query
        .iter(world)
        .filter(|(_, h, ..)| h.alive())
        .map(|(e, _, t, film)| (e, t.translation, film.is_some()))
        .collect();
    people.sort_by_key(|p| p.0);
    let flooded = world
        .get_resource::<Basins>()
        .is_some_and(|b| !b.is_empty());
    let bare: Vec<usize> = (0..cache.circuit.wires.len())
        .filter(|w| {
            let wire = &cache.circuit.wires[*w];
            !wire.cable.insulated
        })
        .collect();
    let mut leaks: HashMap<Live, f64> = HashMap::new();
    let mut soaked: HashMap<usize, f64> = HashMap::new();
    // Où le courant entre dans l'eau : bassin, conducteur, point, résistivité.
    let mut wet: Vec<(usize, Live, Vec3, f64)> = Vec::new();

    if flooded || !people.is_empty() || !bare.is_empty() {
        refresh_places(world, &mut cache.circuit);
    }
    if flooded {
        for u in 0..cache.circuit.units.len() {
            let unit = &cache.circuit.units[u];
            if unit.electric.is_some_and(|e| e.sealed) {
                continue;
            }
            let at = unit.position;
            let Some((index, resistivity, earthed)) = pool(world, cache, at) else {
                continue;
            };
            let ohms = electrode(resistivity, TERMINAL);
            soaked.insert(u, 1.0 / (2.0 * ohms));
            if earthed {
                leaks.insert(Live::Unit(u), 1.0 / ohms);
            }
            wet.push((index, Live::Unit(u), at, resistivity));
        }
        for &w in &bare {
            let radius = (f64::from(cache.circuit.wires[w].cable.section) * 1e-6
                / std::f64::consts::PI)
                .sqrt();
            let mut inside = 0;
            for p in along(&cache.circuit, w) {
                let Some((index, resistivity, earthed)) = pool(world, cache, p) else {
                    continue;
                };
                inside += 1;
                if inside == 1 {
                    wet.push((index, Live::Wire(w), p, resistivity));
                }
                if earthed {
                    // Chaque bout de fil nu est une électrode de plus.
                    let ohms = electrode(resistivity, radius.max(f64::from(STRIDE) / 8.0));
                    *leaks.entry(Live::Wire(w)).or_default() += 1.0 / ohms;
                }
            }
        }
    }

    let blocks = energized(world, cache, &bare);
    for (person, feet, damp) in &people {
        let body: Vec<Vec3> = (0..=4)
            .map(|i| *feet + Vec3::Y * (HEIGHT * i as f32 / 4.0))
            .collect();
        let swims = flooded
            .then(|| pool(world, cache, *feet + Vec3::Y * 0.3))
            .flatten();
        if let Some((index, ..)) = swims {
            let basins = world.get_resource::<Basins>();
            let sources = wet.iter().filter(|(i, _, at, _)| {
                *i == index && basins.is_some_and(|b| b.joined(index, *feet, *at))
            });
            for (_, live, at, resistivity) in sources {
                let distance = body
                    .iter()
                    .map(|p| p.distance(*at))
                    .fold(f32::MAX, f32::min);
                cache.surround.paths.push((
                    *person,
                    Path::Swim {
                        live: *live,
                        resistivity: *resistivity,
                        distance: f64::from(distance),
                    },
                ));
            }
        }
        let is_wet = *damp || swims.is_some();
        let by_wire = bare.iter().copied().find(|w| {
            along(&cache.circuit, *w).iter().any(|p| {
                let y = p.y.clamp(feet.y, feet.y + HEIGHT);
                p.distance(Vec3::new(feet.x, y, feet.z)) < PERSON
            })
        });
        let by_block = blocks.iter().find(|(_, block)| {
            body.iter()
                .any(|p| nearest(block, *p).distance(*p) < PERSON)
        });
        let live = by_wire
            .map(Live::Wire)
            .or_else(|| by_block.map(|(live, _)| *live));
        if let Some(live) = live {
            let volts = to_earth(&cache.circuit, live);
            *leaks.entry(live).or_default() += 1.0 / shock::body_ohms(volts, is_wet);
            cache
                .surround
                .paths
                .push((*person, Path::Touch { live, wet: is_wet }));
        }
    }
    apply(&mut cache.circuit, &leaks, &soaked);
}

fn to_earth(circuit: &Circuit, live: Live) -> f64 {
    match live {
        Live::Unit(u) => circuit.to_earth(u),
        Live::Wire(w) => circuit.wire_to_earth(w),
    }
}

/// Suit les appareils déplacés.
fn refresh_places(world: &World, circuit: &mut Circuit) {
    for unit in &mut circuit.units {
        if let Some(t) = world.get::<Transform3d>(unit.entity) {
            unit.position = t.translation;
        }
    }
}

/// Bassin, résistivité et liaison à la terre du liquide au point `p`, s'il conduit.
fn pool(world: &World, cache: &mut Cache, p: Vec3) -> Option<(usize, f64, bool)> {
    let (index, liquid, earthed) = {
        let pool = world.get_resource::<Basins>()?.pool(p)?;
        (pool.index, pool.liquid.to_owned(), pool.earthed)
    };
    // Une huile ou un liquide sans résistivité connue ne conduit pas.
    let metal = cache.metal(&liquid).ok()?;
    (metal.resistivity < 1e6).then_some((index, metal.resistivity, earthed))
}

/// Écrit fuites et eau dans les circuits et réveille ceux qui changent.
fn apply(circuit: &mut Circuit, leaks: &HashMap<Live, f64>, soaked: &HashMap<usize, f64>) {
    let leaking = !leaks.is_empty() || !soaked.is_empty();
    if !std::mem::replace(&mut circuit.leaking, leaking) && !leaking {
        return;
    }
    let differs = |a: f64, b: f64| (a - b).abs() > 0.01 * a.max(b);
    for u in 0..circuit.units.len() {
        let leak = OPEN + leaks.get(&Live::Unit(u)).copied().unwrap_or(0.0);
        let water = soaked.get(&u).copied().unwrap_or(0.0);
        let unit = &mut circuit.units[u];
        if differs(unit.leak, leak) || differs(unit.soaked, water) {
            unit.leak = leak;
            unit.soaked = water;
            circuit.wake_unit(u);
        }
    }
    for w in 0..circuit.wires.len() {
        let leak = OPEN + leaks.get(&Live::Wire(w)).copied().unwrap_or(0.0);
        if differs(circuit.wires[w].leak, leak) {
            circuit.wires[w].leak = leak;
            circuit.wake_wire(w);
        }
    }
}

/// Objets en métal sous tension : reliés à un câble, touchés par un fil nu, ou qui touchent un
/// autre objet sous tension.
fn energized(world: &mut World, cache: &mut Cache, bare: &[usize]) -> Vec<(Live, Block)> {
    let plugged: Vec<(Entity, usize)> = (cache.circuit.units.iter().enumerate())
        .filter(|(_, u)| u.electric.is_none())
        .map(|(i, u)| (u.entity, i))
        .collect();
    if plugged.is_empty() && bare.is_empty() {
        return Vec::new();
    }
    let mut query = world.query::<(Entity, &RealMaterial, &Transform3d, Option<&Collider3d>)>();
    let mut metal: Vec<Block> = query
        .iter(world)
        .filter(|(_, m, t, _)| {
            t.translation.is_finite() && cache.metal(&m.material).is_ok_and(|c| c.conducts())
        })
        .map(|(e, _, t, c)| Block::new(e, t, c))
        .collect();
    metal.sort_by_key(|b| b.entity);
    let mut found: Vec<(Live, Block)> = Vec::new();
    let mut seen: HashSet<Entity> = HashSet::new();
    for block in &metal {
        let live = plugged
            .iter()
            .find(|(e, _)| *e == block.entity)
            .map(|(_, u)| Live::Unit(*u))
            .or_else(|| {
                bare.iter()
                    .copied()
                    .find(|w| {
                        along(&cache.circuit, *w)
                            .iter()
                            .any(|p| nearest(block, *p).distance(*p) < GAP)
                    })
                    .map(Live::Wire)
            });
        if let Some(live) = live {
            seen.insert(block.entity);
            found.push((live, *block));
        }
    }
    let mut next = 0;
    while next < found.len() {
        let (live, from) = found[next];
        next += 1;
        for block in &metal {
            let reach = from.radius() + block.radius() + GAP;
            if !seen.contains(&block.entity)
                && from.center.distance(block.center) <= reach
                && apart(&from, block) < GAP
            {
                seen.insert(block.entity);
                found.push((live, *block));
            }
        }
    }
    found
}

/// Courant dans chaque personne, blessures et muscles bloqués.
pub(crate) fn shock(world: &mut World, cache: &mut Cache, dt: f64) {
    let mut amps: BTreeMap<Entity, f64> = BTreeMap::new();
    for (person, path) in &cache.surround.paths {
        let through = match *path {
            Path::Touch { live, wet } => {
                let volts = to_earth(&cache.circuit, live).abs();
                volts / shock::body_ohms(volts, wet)
            }
            Path::Swim {
                live,
                resistivity,
                distance,
            } => {
                let volts = to_earth(&cache.circuit, live).abs();
                shock::swimmer_amps(
                    resistivity,
                    volts / electrode(resistivity, TERMINAL),
                    distance,
                )
            }
        };
        // Sous 0,1 mA, personne ne sent rien.
        if through > 1e-4 {
            let most = amps.entry(*person).or_default();
            *most = most.max(through);
        }
    }
    let mut shocked = world.query::<(Entity, &Shock)>();
    let known: Vec<(Entity, Shock)> = shocked.iter(world).map(|(e, s)| (e, *s)).collect();
    for (entity, _) in &known {
        amps.entry(*entity).or_insert(0.0);
    }
    for (entity, through) in amps {
        let before = known.iter().find(|(e, _)| *e == entity).map(|(_, s)| *s);
        hit(world, cache, entity, through, before, dt);
    }
    if cache.tick.is_multiple_of(SAY) && !cache.surround.owed.is_empty() {
        let owed = std::mem::take(&mut cache.surround.owed);
        for (entity, damage) in owed {
            hurt(world, entity, damage);
        }
    }
}

/// Les blessures sont annoncées aux scripts tous les ce nombre de pas.
const SAY: u64 = 10;

fn hurt(world: &mut World, entity: Entity, damage: f32) {
    if let Some(id) = world.get::<EntityId>(entity).copied() {
        world
            .get_resource_or_insert_with(Signals::default)
            .push(Signal::Hurt {
                target: id,
                damage,
                by: None,
            });
    }
}

/// Fait passer `amps` pendant `dt` secondes dans quelqu'un.
fn hit(
    world: &mut World,
    cache: &mut Cache,
    entity: Entity,
    amps: f64,
    before: Option<Shock>,
    dt: f64,
) {
    let old = before.map_or(0.0, |s| f64::from(s.dose));
    let gained = amps * amps * dt / shock::FATAL;
    let dose = old * (-dt / RECOVERY).exp() + gained;
    let now = Shock {
        milliamps: ((amps * 10_000.0).round() / 10.0) as f32,
        locked: amps > shock::LET_GO,
        dose: ((dose * 1e4).round() / 1e4) as f32,
    };
    // En dessous du seuil de contraction, le courant pique mais ne blesse pas.
    if now.locked {
        let damage = wound(world, entity, gained);
        if damage > 0.0 {
            *cache.surround.owed.entry(entity).or_default() += damage;
        }
    }
    let was_locked = before.is_some_and(|s| s.locked);
    if now.locked && !was_locked && world.get::<MoveLock>(entity).is_none() {
        if let Ok(mut person) = world.get_entity_mut(entity) {
            person.insert(MoveLock {
                by: LOCK.to_owned(),
            });
        }
    } else if !now.locked
        && was_locked
        && world.get::<MoveLock>(entity).is_some_and(|l| l.by == LOCK)
    {
        world.entity_mut(entity).remove::<MoveLock>();
    }
    if amps <= 0.0 && now.dose < 1e-3 {
        if before.is_some() {
            world.entity_mut(entity).remove::<Shock>();
        }
    } else if before != Some(now)
        && let Ok(mut person) = world.get_entity_mut(entity)
    {
        person.insert(now);
    }
}

/// Retire de la santé en proportion de la part de dose mortelle reçue. Rend les points retirés.
pub(crate) fn wound(world: &mut World, entity: Entity, part: f64) -> f32 {
    let Some(mut health) = world.get_mut::<Health>(entity) else {
        return 0.0;
    };
    if !health.alive() {
        return 0.0;
    }
    let damage = (part as f32 * health.max).min(health.current);
    health.current -= damage;
    // Les arrondis ne laissent pas quelqu'un vivant à un cheveu de zéro.
    if health.current < 1e-3 {
        health.current = 0.0;
    }
    damage
}

/// Blesse et prévient les scripts tout de suite.
pub(crate) fn strike(world: &mut World, entity: Entity, part: f64) -> f32 {
    let damage = wound(world, entity, part);
    if damage > 0.0 {
        hurt(world, entity, damage);
    }
    damage
}

/// La gaine d'un câble brûle : elle allume ce qui peut brûler sur son chemin.
pub(crate) fn ignite(world: &mut World, cache: &Cache, wire: usize) {
    /// Longueur des flammes d'une gaine (m).
    const FLAME: f32 = 0.05;
    let mut points = along(&cache.circuit, wire);
    if cache.circuit.wires[wire].cable.broken > 0 {
        // Seul l'endroit où des brins ont cassé est assez chaud.
        let from = points[0];
        points.retain(|p| p.distance(from) <= Cable::WORN);
    }
    let mut query = world.query::<(Entity, &RealMaterial, &Transform3d, Option<&Collider3d>)>();
    let mut near: Vec<(Entity, String)> = query
        .iter(world)
        .filter(|(e, _, t, c)| {
            let block = Block::new(*e, t, *c);
            points
                .iter()
                .any(|p| nearest(&block, *p).distance(*p) < FLAME)
        })
        .map(|(e, m, ..)| (e, m.material.clone()))
        .collect();
    near.sort();
    for (entity, material) in near {
        flame(
            world,
            cache.library.as_ref(),
            entity,
            &material,
            SHEATH_FIRE,
        );
    }
}

/// Tient une petite flamme contre un objet qui peut brûler. `true` s'il en est ainsi.
pub(crate) fn flame(
    world: &mut World,
    library: Option<&Library>,
    entity: Entity,
    material: &str,
    seconds: f32,
) -> bool {
    let burns = library
        .and_then(|l| l.thermal(material).ok())
        .is_some_and(|t| t.fuel.is_some());
    if !burns
        || world.get::<HeatSource>(entity).is_some()
        || world.get::<Heat>(entity).is_some_and(Heat::burning)
    {
        return burns;
    }
    if let Ok(mut entity) = world.get_entity_mut(entity) {
        entity.insert(HeatSource {
            flame: true,
            seconds: Some(seconds),
            ..HeatSource::default()
        });
    }
    true
}

/// Accélération (m/s²) qu'un aimant donne au plus à un corps mobile. Un gros aimant tire un clou à
/// plus de 100 g : plaqué plus fort que ce qu'un contact retient, il traversait l'aimant et partait
/// de l'autre côté. À 7 g, il s'enfonce de moins de 2 mm et porte encore six fois son poids.
const MOST_PULL: f32 = 70.0;

/// Aimant prêt à tirer.
struct Pull {
    entity: Entity,
    /// Position exacte : la force dépend de l'écart au millimètre.
    at: DVec3,
    /// Au-delà (m), sa force ne compte plus.
    reach: f32,
    kind: PullKind,
}

enum PullKind {
    Permanent { magnet: Magnet, up: Vec3 },
    Coil { turns: f64, amps: f64, pole: f64 },
}

/// Forces des aimants sur les corps mobiles.
pub(crate) fn magnetism(
    world: &mut World,
    circuit: &Circuit,
    library: &Library,
) -> Vec<(Entity, Vec3)> {
    let mut query = world.query::<(Entity, &Magnet, &Transform3d)>();
    let mut pulls: Vec<Pull> = query
        .iter(world)
        .filter(|(_, m, t)| m.size.iter().all(|s| *s > 0.0) && t.translation.is_finite())
        .map(|(entity, m, t)| Pull {
            entity,
            at: t.position(),
            reach: 8.0 * m.size[0].max(m.size[1]) + 0.1,
            kind: PullKind::Permanent {
                magnet: *m,
                up: t.quat() * Vec3::Y,
            },
        })
        .collect();
    for unit in circuit.coils.iter().map(|u| &circuit.units[*u]) {
        if let Some(Device::Electromagnet { turns, pole, .. }) = unit.electric.map(|e| e.device)
            && unit.power.amps.abs() > 1e-6
            && let Some(t) = world.get::<Transform3d>(unit.entity)
        {
            let pole = f64::from(pole.max(0.01)) * 1e-4;
            pulls.push(Pull {
                entity: unit.entity,
                at: t.position(),
                reach: 20.0 * pole.sqrt() as f32 + 0.1,
                kind: PullKind::Coil {
                    turns: f64::from(turns),
                    amps: f64::from(unit.power.amps),
                    pole,
                },
            });
        }
    }
    if pulls.is_empty() {
        return Vec::new();
    }
    pulls.sort_by_key(|p| p.entity);
    let mut query = world.query::<(
        Entity,
        &RealMaterial,
        &Transform3d,
        Option<&Collider3d>,
        Option<&RigidBody3d>,
    )>();
    let mut magnetic: HashMap<&str, bool> = HashMap::new();
    let mut iron: Vec<(Block, bool)> = query
        .iter(world)
        .filter(|(_, m, t, ..)| {
            t.translation.is_finite()
                && *magnetic
                    .entry(m.material.as_str())
                    .or_insert_with(|| library.is_magnetic(&m.material))
        })
        .map(|(e, _, t, c, body)| {
            let moves = body.is_some_and(|b| b.kind == BodyKind::Dynamic);
            (Block::new(e, t, c), moves)
        })
        .collect();
    iron.sort_by_key(|(b, _)| b.entity);
    let mut forces: BTreeMap<Entity, Vec3> = BTreeMap::new();
    let physics = world.get_resource::<Physics3d>();
    // Force que supporte le plus léger des deux ; un objet immobile n'a pas de limite.
    let bearable = |a: Entity, b: Entity| {
        let mass = |e: Entity| {
            let body = world.get::<RigidBody3d>(e);
            if body.is_none_or(|b| b.kind != BodyKind::Dynamic) {
                return f32::MAX;
            }
            // Au premier pas, il n'est pas encore dans la physique : masse tirée de sa boîte.
            physics.and_then(|p| p.mass_of(e)).unwrap_or_else(|| {
                let (t, c) = (world.get::<Transform3d>(e), world.get::<Collider3d>(e));
                t.zip(c).map_or(0.0, |(t, c)| {
                    8.0 * Block::new(e, t, Some(c)).half.element_product() * c.density
                })
            })
        };
        mass(a).min(mass(b)) * MOST_PULL
    };
    for pull in &pulls {
        // Le pôle est à la surface de l'objet qui porte l'aimant.
        let own = world.get::<Transform3d>(pull.entity).map(|t| {
            Block::new(pull.entity, t, world.get::<Collider3d>(pull.entity)).seen_from(pull.at)
        });
        for (block, moves) in iron.iter().filter(|(b, _)| b.entity != pull.entity) {
            // Tout est mesuré depuis l'aimant.
            let block = block.seen_from(pull.at);
            let face = nearest(&block, Vec3::ZERO);
            let from = own.as_ref().map_or(Vec3::ZERO, |b| nearest(b, face));
            let gap = from.distance(face);
            if gap > pull.reach {
                continue;
            }
            let area = 4.0 * f64::from(largest_face(block.half));
            let force = match &pull.kind {
                PullKind::Permanent { magnet, .. } => {
                    magnet::magnet_pull(magnet, f64::from(gap), area)
                }
                PullKind::Coil { turns, amps, pole } => {
                    magnet::coil_pull(*turns, *amps, *pole, f64::from(gap), area)
                }
            };
            let toward = (-face).normalize_or((-block.center).normalize_or_zero());
            let force = toward * (force as f32).min(bearable(block.entity, pull.entity));
            if *moves {
                *forces.entry(block.entity).or_default() += force;
            }
            *forces.entry(pull.entity).or_default() -= force;
        }
    }
    for (i, a) in pulls.iter().enumerate() {
        for b in &pulls[i + 1..] {
            let (
                PullKind::Permanent { magnet: ma, up: ua },
                PullKind::Permanent { magnet: mb, up: ub },
            ) = (&a.kind, &b.kind)
            else {
                continue;
            };
            let between = (b.at - a.at).as_vec3();
            if between.length() > a.reach + b.reach {
                continue;
            }
            let push = magnet::magnets_push(ma, *ua, mb, *ub, between)
                .clamp_length_max(bearable(a.entity, b.entity));
            *forces.entry(b.entity).or_default() += push;
            *forces.entry(a.entity).or_default() -= push;
        }
    }
    forces
        .into_iter()
        .filter(|(e, _)| {
            world
                .get::<RigidBody3d>(*e)
                .is_some_and(|b| b.kind == BodyKind::Dynamic)
        })
        .collect()
}

/// Quart de la plus grande face (m²).
fn largest_face(half: Vec3) -> f32 {
    (half.x * half.y).max(half.y * half.z).max(half.x * half.z)
}
