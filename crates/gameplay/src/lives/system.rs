//! Système à pas fixe des vies : besoins, décisions, rencontres, rumeurs, alertes, deuils.
//!
//! Chaque habitant est mis à jour une fois par seconde près des joueurs, toutes les cinq
//! secondes au loin, jamais tous au même tick ; le temps écoulé est rattrapé d'un coup.

use std::collections::{BTreeMap, HashMap};

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::Vec3;
use se_brain::talk::recall::EventKind;
use se_brain::{Brain, BrainVars};
use se_command::{EntityId, SenseEvent, Signal, Signals};
use se_core::{KnownComponents, SimLod, Tick};
use se_ecs::{Environment, LivingSky, Transform, Transform3d};
use se_nav::{NavAgent, NavWorld};
use se_script::Player;
use se_senses::Landmarks;
use se_sky::SkyNow;
use serde::Serialize;
use serde_json::json;

use super::memory::{
    Fact, Happening, Known, LEAST_CERTAINTY, LifeMemory, Sighting, TOLD_CERTAINTY, Via, absorb,
    clock, game_hours, name_of, place_near, position_of, regard, report,
};
use super::{
    Alert, AlertKind, Doing, LifePlace, PLACE_RADIUS, PlaceKind, PlaceState, Resident, Town,
    at_place,
};
use crate::life::{DEFAULT_DECAY, Relationships};
use crate::npc::Npc;
use crate::tx::Tx;
use crate::{GameEvent, GameResult, GameplayRegistry, Rng};

/// Ticks entre deux mises à jour, près d'un joueur puis au loin.
const PERIOD: [u64; 2] = [20, 100];
/// Distance (m) à laquelle on se parle.
const TALK_RANGE: f32 = 4.0;
/// Marge (m) autour d'un incendie où l'on fuit.
const FIRE_MARGIN: f32 = 18.0;
/// Rayon (m) de l'alerte donnée par un objet en feu ; un feu voisin rejoint la même alerte.
const FIRE_REACH: f32 = 8.0;
/// Objets brûlés dans un même incendie à partir desquels les lieux touchés sont détruits.
const RUIN: u32 = 3;
/// Nuit : on dort.
const NIGHT: [f32; 2] = [22.0, 6.0];
/// Soirée : on rentre une fois qu'on s'est changé les idées.
const EVENING: [f32; 2] = [19.0, 22.0];

/// Lecture des signaux déjà faite.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub(crate) struct LivesCursor(pub u64);

/// Activité des vies (non sauvegardée).
#[derive(Resource, Debug, Clone, Default, Serialize)]
pub struct LivesStats {
    /// Habitants vivants vus au dernier passage.
    pub residents: usize,
    /// Mises à jour au dernier tick.
    pub updated: usize,
    /// Faits racontés d'un habitant à un autre, en tout.
    pub told: u64,
    /// Familles relogées, en tout.
    pub rehoused: u64,
}

/// Alerte à déclencher.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertDef {
    /// Genre.
    pub kind: AlertKind,
    /// Centre.
    pub position: Vec3,
    /// Rayon (m) : les lieux dedans sont touchés.
    pub radius: f32,
    /// Durée en heures de jeu ; `None` : jusqu'à [`clear_alert`].
    pub hours: Option<f64>,
}

/// Déclenche un incendie ou une panne ; le feu simulé (phase 154) passe aussi par ici. Rend le
/// numéro de l'alerte.
///
/// # Errors
/// Monde illisible.
pub fn raise_alert(tx: &mut Tx<'_>, def: &AlertDef) -> GameResult<u64> {
    let kind = match def.kind {
        AlertKind::Fire => EventKind::Fire,
        AlertKind::Outage => EventKind::Outage,
    };
    let fact = report(
        tx,
        &Happening {
            position: Some(def.position),
            ..Happening::new(kind)
        },
    )?
    .fact;
    for (id, mut place) in touched(tx, def.position, def.radius)? {
        match def.kind {
            AlertKind::Fire => place.state = PlaceState::Burning,
            AlertKind::Outage => place.dark = true,
        }
        tx.set(id, place)?;
    }
    let town_id = tx.singleton::<Town>();
    let mut town = tx.get::<Town>(town_id)?.unwrap_or_default();
    let now = game_hours(&clock(tx.world_mut()));
    town.last_id += 1;
    let id = town.last_id;
    town.alerts.push(Alert {
        id,
        kind: def.kind,
        position: def.position,
        radius: def.radius,
        until: def.hours.map(|h| now + h),
        fact,
        burning: Vec::new(),
        caught: 0,
    });
    tx.set(town_id, town)?;
    tx.emit(
        "lives_alert",
        json!({ "alert": id, "kind": def.kind, "position": def.position, "radius": def.radius }),
    );
    Ok(id)
}

/// Termine une alerte : le courant revient, ou le feu s'éteint en laissant les lieux touchés
/// détruits ; leurs habitants cherchent alors un nouveau toit.
///
/// # Errors
/// Alerte inconnue.
pub fn clear_alert(tx: &mut Tx<'_>, id: u64) -> GameResult<()> {
    let town_id = tx.singleton::<Town>();
    let mut town = tx.get::<Town>(town_id)?.unwrap_or_default();
    let Some(i) = town.alerts.iter().position(|a| a.id == id) else {
        let known: Vec<String> = town.alerts.iter().map(|a| a.id.to_string()).collect();
        return Err(crate::GameplayError::unknown(
            "alerte",
            &id.to_string(),
            known.iter(),
        ));
    };
    let alert = town.alerts.remove(i);
    for (id, mut place) in touched(tx, alert.position, alert.radius)? {
        // Une autre alerte peut toucher le même lieu.
        let position = crate::find_entity(tx.world_mut(), id)
            .and_then(|e| position_of(tx.world(), e))
            .unwrap_or(alert.position);
        let still = town
            .alerts
            .iter()
            .any(|a| a.kind == alert.kind && a.position.distance(position) <= a.radius);
        if still {
            continue;
        }
        match alert.kind {
            AlertKind::Fire if place.state == PlaceState::Burning => {
                // Une chaise brûlée ne détruit pas une maison.
                place.state = if (1..RUIN).contains(&alert.caught) {
                    PlaceState::Open
                } else {
                    PlaceState::Burnt
                };
            }
            AlertKind::Fire => continue,
            AlertKind::Outage => place.dark = false,
        }
        tx.set(id, place)?;
    }
    tx.set(town_id, town)?;
    tx.emit(
        "lives_alert_over",
        json!({ "alert": id, "kind": alert.kind }),
    );
    Ok(())
}

/// Lieux de vie dans un rayon.
fn touched(tx: &mut Tx<'_>, center: Vec3, radius: f32) -> GameResult<Vec<(EntityId, LifePlace)>> {
    let mut out = Vec::new();
    for id in tx.ids_with::<LifePlace>() {
        let near = crate::find_entity(tx.world_mut(), id)
            .and_then(|e| position_of(tx.world(), e))
            .is_some_and(|p| p.distance(center) <= radius);
        if near && let Some(p) = tx.get::<LifePlace>(id)? {
            out.push((id, p));
        }
    }
    Ok(out)
}

/// Ce que l'on retient d'un lieu pour décider, sans recopier ses textes.
#[derive(Clone, Copy)]
struct Spot {
    id: EntityId,
    kind: PlaceKind,
    at: Vec3,
    open: [f32; 2],
    covered: bool,
    usable: bool,
    lit: bool,
    beds: u32,
    burning: bool,
}

/// Entre voisins, on parle plus volontiers qu'entre inconnus (un ami vaut 1).
const NEIGHBOUR_BOND: f64 = 0.8;
/// Intérêt d'une nouvelle pour celui près de chez qui elle s'est passée.
const LOCAL_NEWS: f32 = 6.0;
/// « Près de chez soi » (m).
const AREA: f32 = 40.0;
/// Deux maisons sont voisines jusqu'à cette distance (m).
const NEXT_DOOR: f32 = 30.0;

/// Rayon utile d'une pièce (m).
const ROOM: f32 = 3.0;

struct Person {
    id: EntityId,
    entity: Entity,
    at: Vec3,
    awake: bool,
    near: bool,
    /// Lieu de travail et logement.
    work: Option<EntityId>,
    home: Option<EntityId>,
}

fn within(hours: [f32; 2], h: f32) -> bool {
    if hours[0] <= hours[1] {
        (hours[0]..hours[1]).contains(&h)
    } else {
        h >= hours[0] || h < hours[1]
    }
}

fn cell(p: Vec3) -> (i32, i32) {
    // En 2D la profondeur est nulle : y sépare alors les gens.
    let v = if p.z == 0.0 { p.y } else { p.z };
    (
        (p.x / TALK_RANGE).floor() as i32,
        (v / TALK_RANGE).floor() as i32,
    )
}

/// Tirage stable : même personne, même créneau, même choix.
fn pick(id: EntityId, slot: u64, len: usize) -> usize {
    let mut r = Rng::new(id.0.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ slot.wrapping_mul(0xA24B_AED5));
    (r.unit() * len as f64) as usize % len.max(1)
}

/// Système à pas fixe : la vie des habitants.
pub fn lives_system(world: &mut World) {
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let mut q = world.query::<(
        &EntityId,
        Entity,
        &Resident,
        Option<&Npc>,
        Option<&Transform3d>,
        Option<&Transform>,
    )>();
    let mut people: Vec<Person> = Vec::new();
    for (id, entity, r, npc, d, f) in q.iter(world) {
        let at = d
            .map(|t| t.translation)
            .or_else(|| f.map(|t| t.translation.extend(0.0)));
        if let Some(at) = at.filter(|_| !r.dead) {
            people.push(Person {
                id: *id,
                entity,
                at,
                awake: r.doing != Doing::Sleep,
                near: npc.is_none_or(|n| n.lod < 2),
                work: r.work,
                home: r.home,
            });
        }
    }
    let mut stats = world.remove_resource::<LivesStats>().unwrap_or_default();
    stats.residents = people.len();
    stats.updated = 0;
    if people.is_empty() {
        world.insert_resource(stats);
        return;
    }
    people.sort_unstable_by_key(|p| p.id);
    crimes_and_sightings(world);
    deaths_without_culprit(world, tick);
    let clock = clock(world);
    let (now, hour) = (game_hours(&clock), clock.hour());
    end_alerts(world, tick, now);

    let mut q = world.query::<(Entity, &mut Town)>();
    let Some((town_entity, town)) = q
        .iter_mut(world)
        .next()
        .map(|(e, mut t)| (e, std::mem::take(&mut *t)))
    else {
        // Première seconde d'une scène faite à la main : la chronique se crée toute seule.
        apply(world, |tx| {
            tx.singleton::<Town>();
            Ok(())
        });
        world.insert_resource(stats);
        return;
    };
    let mut q = world.query::<(
        &EntityId,
        &LifePlace,
        Option<&Transform3d>,
        Option<&Transform>,
    )>();
    let mut spots: Vec<Spot> = q
        .iter(world)
        .filter_map(|(id, l, d, f)| {
            Some(Spot {
                id: *id,
                kind: l.kind,
                at: d
                    .map(|t| t.translation)
                    .or_else(|| f.map(|t| t.translation.extend(0.0)))?,
                open: l.open,
                covered: l.covered,
                usable: l.state == PlaceState::Open,
                lit: !l.dark,
                beds: l.capacity,
                burning: l.state == PlaceState::Burning,
            })
        })
        .collect();
    spots.sort_unstable_by_key(|s| s.id);
    rehouse(world, &town, &people, &spots, (tick, now), &mut stats);

    let rain = rain_on(world, &people);
    let mut grid: Vec<((i32, i32), usize)> = people
        .iter()
        .enumerate()
        .map(|(i, p)| (cell(p.at), i))
        .collect();
    grid.sort_unstable();
    let night = within(NIGHT, hour);
    let slot = (now / 3.0) as u64;
    let around = Around {
        town: &town,
        spots: &spots,
        people: &people,
        grid: &grid,
        now,
        hour,
        slot,
        tick,
        rain: &rain,
        night,
        stride: 24.0 / clock.day_length.max(1.0) / 1.4,
    };
    let alarmed = around.town.alerts.iter().any(|a| a.kind == AlertKind::Fire);
    for (i, p) in people.iter().enumerate() {
        let period = PERIOD[usize::from(!p.near && !alarmed)];
        if !(p.id.0 + tick).is_multiple_of(period) {
            continue;
        }
        stats.updated += 1;
        live(world, &around, i, &mut stats);
    }
    if let Some(mut t) = world.get_mut::<Town>(town_entity) {
        *t = town;
    }
    world.insert_resource(stats);
}

/// Pluie sur chaque habitant : celle du ciel vivant là où il est (phase 159), ou celle de la
/// météo générale.
fn rain_on(world: &mut World, people: &[Person]) -> Vec<bool> {
    let mut q = world.query::<(&Environment, Option<&LivingSky>)>();
    let Some((env, sky)) = q.iter(world).next() else {
        return vec![false; people.len()];
    };
    let Some(sky) = sky else {
        return vec![env.weather.precipitation() > 0.0; people.len()];
    };
    let now = SkyNow::new(sky, env);
    if now.layer_rain() > 0.1 || sky.systems.is_empty() {
        return vec![now.layer_rain() > 0.1; people.len()];
    }
    // Un seul calcul par carré de 32 m : une foule tient dans quelques-uns.
    let mut known: HashMap<(i32, i32), bool> = HashMap::new();
    people
        .iter()
        .map(|p| {
            *known
                .entry((p.at.x as i32 >> 5, p.at.z as i32 >> 5))
                .or_insert_with(|| now.sample(p.at.x.into(), p.at.z.into()).rain > 0.1)
        })
        .collect()
}

/// Tout ce qu'un habitant peut consulter à ce tick.
struct Around<'a> {
    town: &'a Town,
    spots: &'a [Spot],
    people: &'a [Person],
    /// Case et rang dans `people`, triés.
    grid: &'a [((i32, i32), usize)],
    now: f64,
    hour: f32,
    slot: u64,
    tick: u64,
    /// Pluie sur chaque habitant, dans l'ordre de `people`.
    rain: &'a [bool],
    night: bool,
    /// Heures de jeu par mètre parcouru au pas.
    stride: f32,
}

impl Around<'_> {
    fn spot(&self, id: Option<EntityId>) -> Option<&Spot> {
        let id = id?;
        self.spots
            .binary_search_by_key(&id, |s| s.id)
            .ok()
            .map(|i| &self.spots[i])
    }

    fn person(&self, id: EntityId) -> Option<&Person> {
        self.people
            .binary_search_by_key(&id, |p| p.id)
            .ok()
            .map(|i| &self.people[i])
    }

    /// Rang de `me` parmi ceux qui travaillent au même endroit, et leur nombre.
    fn rank_at_work(&self, me: &Person) -> (u32, u32) {
        let mates = self.people.iter().filter(|p| p.work == me.work);
        mates.fold((0, 0), |(rank, count), p| {
            (rank + u32::from(p.id < me.id), count + 1)
        })
    }

    /// Habitants éveillés à portée de voix, le plus proche d'abord.
    fn listeners(&self, me: usize) -> Vec<usize> {
        let at = self.people[me].at;
        let c = cell(at);
        let mut out: Vec<(f32, usize)> = Vec::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                let key = (c.0 + dx, c.1 + dz);
                let start = self.grid.partition_point(|g| g.0 < key);
                for &(_, i) in self.grid[start..].iter().take_while(|g| g.0 == key) {
                    let d = self.people[i].at.distance(at);
                    if i != me && self.people[i].awake && d <= TALK_RANGE {
                        out.push((d, i));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        out.truncate(3);
        out.into_iter().map(|o| o.1).collect()
    }

    /// Lieu sûr le plus proche : ouvert, hors de portée du feu.
    fn safe(&self, at: Vec3) -> Vec3 {
        let clear = |p: Vec3| {
            self.town.alerts.iter().all(|a| {
                a.kind != AlertKind::Fire || a.position.distance(p) > a.radius + FIRE_MARGIN + 6.0
            })
        };
        self.spots
            .iter()
            .filter(|s| s.usable && s.kind != PlaceKind::Home && clear(s.at))
            .min_by(|a, b| a.at.distance(at).total_cmp(&b.at.distance(at)))
            .map_or_else(
                || {
                    // Aucun lieu : tout droit, à l'opposé du feu.
                    let fire = self
                        .town
                        .alerts
                        .iter()
                        .filter(|a| a.kind == AlertKind::Fire)
                        .min_by(|a, b| a.position.distance(at).total_cmp(&b.position.distance(at)));
                    fire.map_or(at, |f| {
                        let away = (at - f.position).normalize_or(Vec3::X);
                        f.position + away * (f.radius + FIRE_MARGIN + 12.0)
                    })
                },
                |s| s.at,
            )
    }
}

fn live(world: &mut World, around: &Around<'_>, index: usize, stats: &mut LivesStats) {
    let me = &around.people[index];
    let Some(mut life) = world.get::<Resident>(me.entity).cloned() else {
        return;
    };
    let mut memory = world
        .get_mut::<LifeMemory>(me.entity)
        .map(|mut m| std::mem::take(&mut *m))
        .unwrap_or_default();
    let mut relations = world
        .get_mut::<Relationships>(me.entity)
        .map(|mut r| std::mem::take(&mut *r))
        .unwrap_or_default();
    let hours = if life.updated > 0.0 {
        (around.now - life.updated).clamp(0.0, 24.0)
    } else {
        0.0
    };
    life.updated = around.now;
    walk_unseen(world, me, hours as f32 / around.stride.max(1e-6));
    let listeners = around.listeners(index);
    let home = around.spot(life.home).filter(|s| s.usable);
    let work = around.spot(life.work).filter(|s| s.usable && s.lit);
    needs(&mut life, around, me, home, &listeners, hours as f32);
    forget(&mut memory, around);
    mourn(me.id, &mut life, &mut memory, &mut relations, around);

    // Alertes : on apprend ce qu'on a sous les yeux, on fuit le feu.
    let mut danger = false;
    for a in &around.town.alerts {
        let d = a.position.distance(me.at);
        let reach = match a.kind {
            AlertKind::Fire => a.radius + FIRE_MARGIN,
            AlertKind::Outage => a.radius,
        };
        if d > reach {
            continue;
        }
        danger |= a.kind == AlertKind::Fire;
        if memory.about(a.fact).is_none()
            && let Some(f) = around.town.fact(a.fact)
        {
            let mine = around
                .spot(life.home)
                .is_some_and(|h| h.at.distance(a.position) <= a.radius);
            let news = Known {
                fact: a.fact,
                via: if mine { Via::Lived } else { Via::Seen },
                knows_who: false,
                certainty: 1.0,
                at: around.now,
            };
            absorb(me.id, &mut life, &mut memory, &mut relations, f, news);
        }
    }

    // Où aller.
    let mut places: BTreeMap<&str, Vec3> = BTreeMap::new();
    if let Some(h) = home {
        places.insert("@house", h.at);
    }
    if let Some(w) = work {
        // Chacun son poste : pas tous au même point.
        places.insert("@work", w.at + seat(around.rank_at_work(me)));
    }
    let shelter = around
        .spots
        .iter()
        .filter(|s| s.usable && s.covered && s.kind == PlaceKind::Shelter)
        .chain(
            around
                .spots
                .iter()
                .filter(|s| s.usable && s.covered && s.kind == PlaceKind::Leisure),
        )
        .next();
    if let Some(s) = shelter {
        places.insert("@shelter", s.at + scatter(me.id, 2.5));
    }
    let leisure: Vec<&Spot> = around
        .spots
        .iter()
        .filter(|s| {
            s.usable
                && s.kind == PlaceKind::Leisure
                && (s.lit || !s.covered)
                && (s.covered || !around.rain[index])
        })
        .collect();
    // Un des trois lieux les plus proches de chez lui, qui change toutes les trois heures.
    let base = home.map_or(me.at, |h| h.at);
    let mut by_distance = leisure;
    by_distance.sort_by(|a, b| a.at.distance(base).total_cmp(&b.at.distance(base)));
    by_distance.truncate(3);
    if !by_distance.is_empty() {
        let s = by_distance[pick(me.id, around.slot, by_distance.len())];
        places.insert("@leisure", s.at + scatter(me.id, 3.0));
    }
    // Quelqu'un à prévenir : tant qu'il est là et qu'il y a quelque chose à lui dire.
    if let Some(e) = life.errand
        && (around.person(e).is_none() || !has_news_for(around, &memory, e))
    {
        life.errand = None;
    }
    let friend = life.errand.and_then(|e| around.person(e)).or_else(|| {
        let friends: Vec<&Person> = life
            .friends
            .iter()
            .chain(life.family.iter().map(|k| &k.who))
            .filter_map(|f| around.person(*f))
            .filter(|p| p.awake)
            .collect();
        (!friends.is_empty()).then(|| friends[pick(me.id, around.slot, friends.len())])
    });
    if let Some(f) = friend {
        places.insert("@friend", f.at + scatter(me.id, 1.2));
    }
    if danger {
        places.insert("@safe", around.safe(me.at) + scatter(me.id, 3.0));
    }

    // Rencontres.
    if !danger && me.awake {
        for i in &listeners {
            chat(
                world,
                around,
                me,
                &around.people[*i],
                &mut life,
                &memory,
                hours,
                stats,
            );
        }
    }

    // On part à temps pour l'ouverture, au plus deux heures avant.
    let at_work = work.is_some_and(|w| {
        let trip = (w.at.distance(me.at) * around.stride).min(2.0);
        within(w.open, around.hour) || within(w.open, (around.hour + trip) % 24.0)
    });
    let on = |b: bool| if b { 100.0 } else { 0.0 };
    let vars = [
        ("danger", on(danger)),
        ("night", on(around.night)),
        ("evening", on(within(EVENING, around.hour))),
        ("rain", on(around.rain[index])),
        ("outage", on(around.spot(life.home).is_some_and(|h| !h.lit))),
        ("homeless", on(home.is_none())),
        ("grief", on(life.grief_until > around.now)),
        ("work_time", on(at_work)),
        ("errand", on(life.errand.is_some())),
        ("hunger", life.needs.hunger),
        ("energy", life.needs.energy),
        ("social", life.needs.social),
        ("fun", life.needs.fun),
    ];
    decide(world, me, &mut life, &vars, places, home, danger);
    let mut e = world.entity_mut(me.entity);
    e.insert((life, memory, relations));
}

/// Trop loin des joueurs, la navigation est gelée : l'habitant avance tout droit de `metres`
/// vers sa destination, sans chemin ni collision que personne ne pourrait voir.
fn walk_unseen(world: &mut World, me: &Person, metres: f32) {
    if world
        .get::<SimLod>(me.entity)
        .is_none_or(|l| l.period() != 0)
    {
        return;
    }
    let Some(goal) = world.get::<NavAgent>(me.entity).and_then(|a| a.destination) else {
        return;
    };
    let Some(mut t) = world.get_mut::<Transform3d>(me.entity) else {
        return;
    };
    let step = (goal.as_dvec3() - t.position()).as_vec3();
    t.translate(step.clamp_length_max(metres.max(0.0)));
    if t.translation.distance(goal) < 0.6
        && let Some(mut agent) = world.get_mut::<NavAgent>(me.entity)
    {
        agent.destination = None;
    }
}

/// Habitent-ils l'un près de l'autre ?
fn near_homes(around: &Around<'_>, a: &Person, b: &Person) -> bool {
    match (around.spot(a.home), around.spot(b.home)) {
        (Some(x), Some(y)) => x.at.distance(y.at) <= NEXT_DOOR,
        _ => false,
    }
}

/// Poste de travail : une spirale régulière, où chacun a la place de son corps. Une équipe
/// nombreuse se serre pour tenir dans la pièce.
fn seat((rank, count): (u32, u32)) -> Vec3 {
    let gap = (ROOM / (count.max(1) as f32).sqrt()).clamp(0.36, 0.7);
    let r = gap * (rank as f32 + 0.5).sqrt();
    let angle = rank as f32 * 2.399_963;
    Vec3::new(angle.cos() * r, 0.0, angle.sin() * r)
}

/// Décalage stable autour d'un point : on ne se superpose pas.
fn scatter(id: EntityId, radius: f32) -> Vec3 {
    let angle = (id.0 % 16) as f32 / 16.0 * std::f32::consts::TAU;
    let r = radius * (0.35 + 0.65 * ((id.0 / 16) % 4) as f32 / 3.0);
    Vec3::new(angle.cos() * r, 0.0, angle.sin() * r)
}

fn needs(
    life: &mut Resident,
    around: &Around<'_>,
    me: &Person,
    home: Option<&Spot>,
    listeners: &[usize],
    hours: f32,
) {
    let near = |kind: PlaceKind| {
        around
            .spots
            .iter()
            .any(|s| s.kind == kind && s.usable && s.at.distance(me.at) <= PLACE_RADIUS + 1.0)
    };
    let at_home = home.is_some_and(|h| h.at.distance(me.at) <= PLACE_RADIUS);
    let leisure = near(PlaceKind::Leisure);
    let asleep = life.doing == Doing::Sleep;
    let [hunger, energy, _, fun, social] = DEFAULT_DECAY.map(|d| d / 24.0);
    let add = |v: &mut f32, rate: f32| *v = (*v + rate * hours).clamp(0.0, 100.0);
    let n = &mut life.needs;
    add(
        &mut n.hunger,
        if asleep {
            -hunger * 0.3
        } else if at_home || leisure || near(PlaceKind::Shelter) {
            60.0
        } else {
            -hunger
        },
    );
    add(&mut n.energy, if asleep { 13.0 } else { -energy });
    add(
        &mut n.social,
        if asleep {
            0.0
        } else if listeners.is_empty() {
            -social
        } else {
            25.0
        },
    );
    add(&mut n.fun, if leisure { 40.0 } else { -fun * 0.5 });
}

/// Un souvenir s'efface d'autant plus vite qu'il est léger ; un fait sorti de la chronique
/// aussi. Le vécu grave reste.
fn forget(memory: &mut LifeMemory, around: &Around<'_>) {
    memory.known.retain(|k| {
        around.town.fact(k.fact).is_some_and(|f| {
            let days = (around.now - f.at) / 24.0;
            let lived = if k.via == Via::Lived { 4.0 } else { 1.0 };
            days <= f64::from(f.gravity * k.certainty) * 3.0 * lived
        })
    });
    memory.sightings.retain(|s| around.now - s.at <= 72.0);
}

/// Un proche apprend toujours la mort des siens, au plus tard quelques heures après.
fn mourn(
    me: EntityId,
    life: &mut Resident,
    memory: &mut LifeMemory,
    relations: &mut Relationships,
    around: &Around<'_>,
) {
    for f in around.town.facts.iter().rev() {
        let age = around.now - f.at;
        if age > 72.0 {
            break;
        }
        if age >= 6.0
            && matches!(f.kind, EventKind::Death | EventKind::Murder)
            && f.victim.is_some_and(|v| life.is_kin(v))
            && memory.about(f.id).is_none()
        {
            let news = Known {
                fact: f.id,
                via: Via::Told(String::new()),
                knows_who: false,
                certainty: 1.0,
                at: around.now,
            };
            absorb(me, life, memory, relations, f, news);
        }
    }
}

/// `memory` contient-elle quelque chose que `who` devrait savoir ?
fn has_news_for(around: &Around<'_>, memory: &LifeMemory, who: EntityId) -> bool {
    memory.known.iter().any(|k| {
        k.knows_who
            && around
                .town
                .fact(k.fact)
                .is_some_and(|f| f.victim == Some(who))
    })
}

/// Raconte au plus un fait à `other`.
#[allow(clippy::too_many_arguments)]
fn chat(
    world: &mut World,
    around: &Around<'_>,
    me: &Person,
    other: &Person,
    life: &mut Resident,
    memory: &LifeMemory,
    hours: f64,
    stats: &mut LivesStats,
) {
    let Some(theirs) = world.get::<LifeMemory>(other.entity) else {
        return;
    };
    let mut best: Option<(f32, &Fact, &Known)> = None;
    for k in &memory.known {
        let Some(f) = around.town.fact(k.fact) else {
            continue;
        };
        let certainty = k.certainty * TOLD_CERTAINTY;
        let old = theirs.about(k.fact);
        let new = old.is_none_or(|o| k.knows_who && !o.knows_who);
        let guilty = f.who == Some(me.id) && regard(f.kind) < 0.0;
        // Pas devant l'intéressé, pas deux fois, pas une vieille histoire.
        if !new
            || guilty
            || certainty < LEAST_CERTAINTY
            || (f.who == Some(other.id) && regard(f.kind) < 0.0)
            || (around.now - f.at) / 24.0 > f64::from(f.gravity * 0.5 + 1.0)
        {
            continue;
        }
        let concerned = f.victim == Some(other.id);
        // Ce qui s'est passé près de chez quelqu'un l'intéresse davantage.
        let local = around
            .spot(other.home)
            .is_some_and(|h| h.at.distance(f.position) <= AREA);
        let juice = f.gravity * certainty * if local { LOCAL_NEWS } else { 1.0 }
            + if concerned { 100.0 } else { 0.0 };
        if best.is_none_or(|b| juice > b.0) {
            best = Some((juice, f, k));
        }
    }
    let Some((juice, fact, known)) = best else {
        if life.errand == Some(other.id) {
            life.errand = None;
        }
        return;
    };
    // Chances par heure passée ensemble : on se confie plus à ses proches.
    let bond = if life.is_kin(other.id) {
        1.5
    } else if life.friends.contains(&other.id) {
        1.0
    } else if near_homes(around, me, other) {
        NEIGHBOUR_BOND
    } else {
        0.35
    };
    let rate = bond * f64::from((juice / 5.0).clamp(0.2, 20.0));
    let mut rng = Rng::new(around.tick ^ me.id.0.rotate_left(32) ^ other.id.0.rotate_left(17));
    if rng.unit() >= 1.0 - (-rate * hours).exp() {
        return;
    }
    let news = Known {
        fact: fact.id,
        via: Via::Told(name_of(world, me.id)),
        knows_who: known.knows_who,
        certainty: known.certainty * TOLD_CERTAINTY,
        at: around.now,
    };
    let Some(mut their_life) = world.get::<Resident>(other.entity).cloned() else {
        return;
    };
    let mut their_memory = world
        .get::<LifeMemory>(other.entity)
        .cloned()
        .unwrap_or_default();
    let mut their_relations = world
        .get::<Relationships>(other.entity)
        .cloned()
        .unwrap_or_default();
    if absorb(
        other.id,
        &mut their_life,
        &mut their_memory,
        &mut their_relations,
        fact,
        news,
    ) {
        stats.told += 1;
        world
            .entity_mut(other.entity)
            .insert((their_life, their_memory, their_relations));
    }
    if life.errand == Some(other.id) {
        life.errand = None;
    }
}

/// Donne variables et lieux au cerveau (arbre, utilité, GOAP ou Instinct), et lit ce qu'il a
/// choisi de faire.
fn decide(
    world: &mut World,
    me: &Person,
    life: &mut Resident,
    vars: &[(&str, f32)],
    places: BTreeMap<&str, Vec3>,
    home: Option<&Spot>,
    danger: bool,
) {
    let snap = |p: Vec3| {
        let nav = world.get_resource::<NavWorld>()?;
        nav.mesh
            .nearest_walkable(glam::Vec2::new(p.x, p.z), 4.0)
            .map(|w| Vec3::new(w.x, p.y, w.y))
    };
    let places: BTreeMap<String, Vec3> = places
        .into_iter()
        .map(|(k, p)| (k.to_owned(), snap(p).unwrap_or(p)))
        .collect();
    let at_home = home.is_some_and(|h| h.at.distance(me.at) <= PLACE_RADIUS);
    if world.get::<Brain>(me.entity).is_some() {
        let mut v = world
            .get::<BrainVars>(me.entity)
            .cloned()
            .unwrap_or_default();
        for (k, x) in vars {
            v.values.insert((*k).to_owned(), *x);
        }
        world.entity_mut(me.entity).insert(v);
    }
    let mut doing = life.doing;
    if let Some(mut npc) = world.get_mut::<Npc>(me.entity) {
        // Ce qui ne peut pas attendre : danger, tombée de la nuit, pluie, mauvaise nouvelle.
        let mut urgent = false;
        for (k, x) in vars {
            let before = crate::npc::set_var(&mut npc, k, *x).unwrap_or(0.0);
            urgent |= matches!(
                *k,
                "danger" | "night" | "rain" | "grief" | "work_time" | "errand"
            ) && (before - x).abs() > 50.0;
        }
        if urgent {
            npc.action = None;
            npc.target = None;
            npc.plan.clear();
            npc.next_think = 0.0;
        }
        doing = match npc.action.as_deref().unwrap_or_default() {
            "habitant_fuir" => Doing::Flee,
            "habitant_dormir" if at_home => Doing::Sleep,
            "habitant_dormir" | "habitant_rentrer" => Doing::Home,
            "habitant_abriter" => Doing::Shelter,
            "habitant_travailler" => Doing::Work,
            "habitant_visiter" | "habitant_prevenir" => Doing::Visit,
            "habitant_sortir" => Doing::Leisure,
            _ if danger => Doing::Flee,
            _ => Doing::Idle,
        };
    }
    life.doing = doing;
    world.entity_mut(me.entity).insert(Landmarks(places));
}

/// Reloge ceux dont la maison a brûlé : près des leurs s'il reste un lit, sinon au plus près.
fn rehouse(
    world: &mut World,
    town: &Town,
    people: &[Person],
    spots: &[Spot],
    (tick, now): (u64, f64),
    stats: &mut LivesStats,
) {
    if !tick.is_multiple_of(20) {
        return;
    }
    let find = |id: EntityId| {
        spots
            .binary_search_by_key(&id, |s| s.id)
            .ok()
            .map(|i| &spots[i])
    };
    let mut used: HashMap<EntityId, u32> = HashMap::new();
    let mut seekers: Vec<(usize, Option<EntityId>)> = Vec::new();
    for (i, p) in people.iter().enumerate() {
        let home = world.get::<Resident>(p.entity).and_then(|r| r.home);
        match home {
            Some(h) => match find(h) {
                Some(s) if s.usable => *used.entry(h).or_default() += 1,
                // En feu : trop tôt pour chercher ailleurs.
                Some(s) if s.burning => {}
                _ => seekers.push((i, Some(h))),
            },
            None => seekers.push((i, None)),
        }
    }
    if seekers.is_empty() {
        return;
    }
    let mut homes: HashMap<EntityId, EntityId> = HashMap::new();
    let mut events = Vec::new();
    for (i, old) in &seekers {
        let p = &people[*i];
        let Some(life) = world.get::<Resident>(p.entity).cloned() else {
            continue;
        };
        let size = 1 + seekers
            .iter()
            .filter(|s| life.is_kin(people[s.0].id) && !homes.contains_key(&people[s.0].id))
            .count() as u32;
        let free = |s: &Spot| s.beds.saturating_sub(used.get(&s.id).copied().unwrap_or(0));
        let kin_homes: Vec<EntityId> = life
            .family
            .iter()
            .filter_map(|k| {
                homes.get(&k.who).copied().or_else(|| {
                    let i = people.binary_search_by_key(&k.who, |p| p.id).ok()?;
                    world.get::<Resident>(people[i].entity)?.home
                })
            })
            .collect();
        let nearest = |room: u32| {
            spots
                .iter()
                .filter(|s| s.kind == PlaceKind::Home && s.usable && free(s) >= room)
                .min_by(|a, b| a.at.distance(p.at).total_cmp(&b.at.distance(p.at)))
                .map(|s| s.id)
        };
        let new = kin_homes
            .into_iter()
            .find(|h| find(*h).is_some_and(|s| s.usable && free(s) > 0))
            .or_else(|| nearest(size))
            .or_else(|| nearest(1));
        if let Some(h) = new {
            *used.entry(h).or_default() += 1;
            homes.insert(p.id, h);
            if old.is_some() {
                stats.rehoused += 1;
                events.push(GameEvent {
                    seq: 0,
                    tick,
                    kind: "lives_rehoused".into(),
                    data: json!({ "resident": p.id, "from": old, "to": h }),
                });
            }
        }
        if (new.is_some() || old.is_some())
            && let Some(mut r) = world.get_mut::<Resident>(p.entity)
        {
            r.home = new;
            r.lost_home = old.or(r.lost_home);
        }
        // Absent pendant l'incendie, il l'apprend en trouvant sa maison en cendres.
        let fire = old.and_then(&find).and_then(|h| {
            town.facts
                .iter()
                .rev()
                .take_while(|f| now - f.at <= 48.0)
                .find(|f| f.kind == EventKind::Fire && f.position.distance(h.at) <= 200.0)
        });
        if let Some(f) = fire
            && let Some(mut m) = world.get_mut::<LifeMemory>(p.entity)
        {
            m.known.retain(|k| k.fact != f.id);
            m.known.push(Known {
                fact: f.id,
                via: Via::Lived,
                knows_who: false,
                certainty: 1.0,
                at: now,
            });
        }
    }
    crate::publish(world, events);
}

/// Applique une petite transaction du système (jamais dans l'historique d'annulation).
fn apply(world: &mut World, f: impl FnOnce(&mut Tx<'_>) -> GameResult<()>) {
    let registry = world
        .get_resource::<GameplayRegistry>()
        .cloned()
        .unwrap_or_default();
    let mut tx = Tx::new(world, "vie de la ville");
    // Une erreur ici veut dire qu'une personne vient de disparaître : rien à écrire.
    if f(&mut tx).is_ok() {
        let _ = tx.finish().apply(world, &registry.0);
    }
}

fn end_alerts(world: &mut World, tick: u64, now: f64) {
    if tick.is_multiple_of(20) {
        burnt_away(world);
    }
    let mut q = world.query::<&Town>();
    let over: Vec<u64> = q
        .iter(world)
        .flat_map(|t| &t.alerts)
        .filter(|a| a.until.is_some_and(|u| now >= u))
        .map(|a| a.id)
        .collect();
    for id in over {
        apply(world, |tx| clear_alert(tx, id));
    }
}

/// Un objet en feu qui n'existe plus (consumé, cassé, retiré par le jeu) ne dira jamais qu'il
/// s'est éteint : il sort de l'alerte, qui finit avec le dernier.
fn burnt_away(world: &mut World) {
    let mut q = world.query::<&Town>();
    let fires: Vec<(u64, Vec<EntityId>)> = q
        .iter(world)
        .flat_map(|t| &t.alerts)
        .filter(|a| a.caught > 0)
        .map(|a| (a.id, a.burning.clone()))
        .collect();
    for (id, burning) in fires {
        let left: Vec<EntityId> = burning
            .iter()
            .copied()
            .filter(|b| crate::find_entity(world, *b).is_some())
            .collect();
        if left.len() == burning.len() && !left.is_empty() {
            continue;
        }
        apply(world, |tx| {
            if left.is_empty() {
                return clear_alert(tx, id);
            }
            let town_id = tx.singleton::<Town>();
            let mut town = tx.get::<Town>(town_id)?.unwrap_or_default();
            if let Some(alert) = town.alerts.iter_mut().find(|a| a.id == id) {
                alert.burning = left;
            }
            tx.set(town_id, town)
        });
    }
}

/// Signaux du tick : un coup reçu devient une agression (ou un meurtre), ce que les sens
/// remarquent devient un souvenir.
fn crimes_and_sightings(world: &mut World) {
    let cursor = world
        .get_resource::<LivesCursor>()
        .copied()
        .unwrap_or_default();
    let Some(signals) = world.get_resource::<Signals>() else {
        return;
    };
    let (new, last) = signals.since(cursor.0);
    let new: Vec<Signal> = new
        .filter(|s| {
            matches!(
                s,
                Signal::Hurt { .. } | Signal::Sense { .. } | Signal::Fire { .. }
            )
        })
        .cloned()
        .collect();
    world.insert_resource(LivesCursor(last));
    for s in new {
        match s {
            Signal::Hurt {
                target,
                by: Some(by),
                ..
            } => hurt(world, target, by),
            Signal::Sense {
                entity,
                event: event @ (SenseEvent::See | SenseEvent::Hear),
                other,
                kind,
                position,
            } => notice(
                world,
                entity,
                event,
                other,
                &kind,
                Vec3::from_array(position),
            ),
            Signal::Fire {
                entity,
                burning,
                position,
                ..
            } => apply(world, |tx| {
                real_fire(tx, entity, burning, Vec3::from_array(position))
            }),
            _ => {}
        }
    }
}

/// Un objet prend feu ou s'éteint (phase 154) : l'alerte commence au premier, s'étend avec
/// les suivants et finit quand plus rien ne brûle.
fn real_fire(tx: &mut Tx<'_>, object: EntityId, burning: bool, position: Vec3) -> GameResult<()> {
    let town_id = tx.singleton::<Town>();
    let mut town = tx.get::<Town>(town_id)?.unwrap_or_default();
    let holds = |a: &Alert| a.burning.contains(&object);
    if !burning {
        let Some(alert) = town.alerts.iter_mut().find(|a| holds(a)) else {
            return Ok(());
        };
        alert.burning.retain(|b| *b != object);
        let over = alert.burning.is_empty().then_some(alert.id);
        tx.set(town_id, town)?;
        return over.map_or(Ok(()), |id| clear_alert(tx, id));
    }
    if town.alerts.iter().any(holds) {
        return Ok(());
    }
    let near =
        |a: &Alert| a.caught > 0 && a.position.distance(position) <= a.radius + FIRE_REACH / 2.0;
    let id = match town.alerts.iter().find(|a| near(a)) {
        Some(alert) => alert.id,
        None => {
            let id = raise_alert(
                tx,
                &AlertDef {
                    kind: AlertKind::Fire,
                    position,
                    radius: FIRE_REACH,
                    hours: None,
                },
            )?;
            town = tx.get::<Town>(town_id)?.unwrap_or_default();
            id
        }
    };
    if let Some(alert) = town.alerts.iter_mut().find(|a| a.id == id) {
        alert.burning.push(object);
        alert.caught += 1;
    }
    tx.set(town_id, town)
}

/// Ticks entre deux contrôles de la santé d'un même habitant.
const HEALTH_CHECK: u64 = 40;

/// Santé tombée à zéro (composant `Health`, s'il en porte un).
fn is_out_of_health(world: &World, entity: Entity) -> bool {
    world.get_resource::<KnownComponents>().is_some_and(|k| {
        k.0.get(world, entity, "Health")
            .ok()
            .flatten()
            .and_then(|h| h["current"].as_f64())
            .is_some_and(|h| h <= 0.0)
    })
}

/// Un habitant mort sans que personne ne l'ait tué : animal, chute, brûlure, choc électrique,
/// santé mise à zéro par un script. Il meurt aussi pour la ville, et sa famille le pleure. Les
/// meurtres du tick sont déjà notés ; chaque tick contrôle une part des habitants.
fn deaths_without_culprit(world: &mut World, tick: u64) {
    let mut query = world.query::<(Entity, &EntityId, &Resident)>();
    let due: Vec<(Entity, EntityId)> = query
        .iter(world)
        .filter(|(_, id, r)| !r.dead && (id.0.wrapping_add(tick)).is_multiple_of(HEALTH_CHECK))
        .map(|(e, id, _)| (e, *id))
        .collect();
    for (entity, id) in due {
        if is_out_of_health(world, entity) {
            apply(world, |tx| {
                let death = Happening {
                    victim: Some(id),
                    ..Happening::new(EventKind::Death)
                };
                report(tx, &death).map(|_| ())
            });
        }
    }
}

fn hurt(world: &mut World, target: EntityId, by: EntityId) {
    let (Some(t), Some(b)) = (
        crate::find_entity(world, target),
        crate::find_entity(world, by),
    ) else {
        return;
    };
    let citizen =
        |e: Entity| world.get::<Resident>(e).is_some() || world.get::<Player>(e).is_some();
    let dead = world.get::<Resident>(t).is_some_and(|r| r.dead);
    if dead || !citizen(t) || !citizen(b) || target == by {
        return;
    }
    let kind = if is_out_of_health(world, t) {
        EventKind::Murder
    } else {
        EventKind::Assault
    };
    let now = game_hours(&clock(world));
    // Une bagarre est un seul fait, pas un par coup.
    let mut q = world.query::<&Town>();
    let known = q.iter(world).flat_map(|t| t.facts.iter().rev()).any(|f| {
        f.kind == kind && f.who == Some(by) && f.victim == Some(target) && now - f.at < 1.0
    });
    if !known {
        apply(world, |tx| {
            report(
                tx,
                &Happening {
                    who: Some(by),
                    victim: Some(target),
                    ..Happening::new(kind)
                },
            )
            .map(|_| ())
        });
    }
}

fn notice(
    world: &mut World,
    who: EntityId,
    event: SenseEvent,
    other: Option<EntityId>,
    kind: &str,
    position: Vec3,
) {
    let Some(e) = crate::find_entity(world, who) else {
        return;
    };
    let Some(asleep) = world.get::<Resident>(e).map(|r| r.doing == Doing::Sleep) else {
        return;
    };
    let at = game_hours(&clock(world));
    let heard = event == SenseEvent::Hear;
    // Un pas ou une porte ne laissent pas de souvenir.
    if (asleep && !heard) || (heard && !matches!(kind, "shot" | "cry")) {
        return;
    }
    let name = if heard {
        kind.to_owned()
    } else {
        other.map(|o| name_of(world, o)).unwrap_or_default()
    };
    if name.is_empty() {
        return;
    }
    // Un cri ou un tir : le fait qui vient de se produire là, sans savoir qui.
    if heard {
        let mut q = world.query::<&Town>();
        let fact = q.iter(world).flat_map(|t| t.facts.iter().rev()).find(|f| {
            at - f.at < 0.2
                && f.position.distance(position) < 10.0
                && matches!(f.kind, EventKind::Assault | EventKind::Murder)
        });
        if let Some(fact) = fact.cloned() {
            apply(world, |tx| {
                super::memory::teach(tx, who, &fact, Via::Heard, false).map(|_| ())
            });
            return;
        }
    }
    let place = place_near(world, position, 12.0)
        .map(|p| at_place(&p.1))
        .unwrap_or_default();
    if let Some(mut m) = world.get_mut::<LifeMemory>(e) {
        m.notice(Sighting {
            who: if heard { None } else { other },
            name,
            heard,
            place,
            at,
        });
    }
}
