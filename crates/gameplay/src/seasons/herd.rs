//! Les animaux visibles : ils broutent, écoutent, s'enfuient du même côté, chassent. Tout est
//! décidé par le serveur ; les écrans ne calculent que leurs pas.

use std::collections::{BTreeMap, BTreeSet};

use glam::{Vec2, Vec3};
use se_anim::beast::{BeastGait, Doing};
use se_command::{EntityId, Noises};
use se_core::{FixedStep, Tick};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::world::World;
use se_ecs::{Heat, Herd, HerdMember, Model3d, Name, Transform3d, ensure_id};
use se_physics::{Physics3d, QueryFilter3d};
use se_script::Player;
use se_seasons::animals::take;
use se_seasons::{Animal, SeasonViewers, animal, roll};
use se_senses::level_at;
use se_wind::WindField;

use super::ground;

/// Animaux visibles au plus par groupe, et en tout.
const SHOWN: u32 = 60;
const SHOWN_ALL: usize = 1200;
/// Distance (m) aux joueurs où les animaux d'un groupe apparaissent.
const APPEAR: f32 = 220.0;
/// Taille d'un petit.
const YOUNG: f32 = 0.55;
/// Bruit (dB reçus) qui fait lever la tête, et qui fait partir.
const HEARD: f32 = 46.0;
const STARTLED: f32 = 66.0;
/// Distance (m) à laquelle un feu fait partir n'importe quel animal.
const FIRE: f32 = 32.0;
/// L'alerte passe d'un animal à l'autre à cette vitesse (m/s).
const CONTAGION: f32 = 20.0;
/// Durée d'une alerte et d'une fuite après la dernière peur (ticks).
const LISTEN: u64 = 90;
const FLEE: u64 = 110;
/// Pesanteur (m/s²).
const G: f32 = 9.81;

/// Ce qu'un animal visible a en tête. Il se recrée au chargement : rien à sauvegarder.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct HerdMind {
    /// Vitesse au sol (m/s).
    pub velocity: Vec2,
    /// Vitesse verticale d'un saut (m/s).
    pub climb: f32,
    /// En l'air.
    pub leaping: bool,
    /// Ce qu'il fait.
    pub doing: Doing,
    /// Hauteur du sol relue au dernier passage, et sa pente le long du chemin.
    floor: f32,
    /// Écart demandé par un obstacle trop haut.
    dodge: Vec2,
}

/// Peur ou chasse d'un groupe entier.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct HerdAlarm {
    /// D'où vient la peur (X, Z).
    pub from: Vec2,
    /// Direction de fuite, la même pour tous.
    pub way: Vec2,
    /// Tick du début, et de la fin de l'écoute et de la fuite.
    pub since: u64,
    listen: u64,
    flee: u64,
    /// Proie d'une meute (son groupe), et tick de fin de chasse.
    prey: Option<Entity>,
    chase: u64,
    /// Bruits déjà entendus.
    heard: u64,
}

impl HerdAlarm {
    /// Le groupe s'enfuit au tick `tick`.
    #[must_use]
    pub fn flees(&self, tick: u64) -> bool {
        tick < self.flee
    }

    /// Le groupe écoute au tick `tick`.
    #[must_use]
    pub fn listens(&self, tick: u64) -> bool {
        tick < self.listen && !self.flees(tick)
    }

    /// Le groupe chasse au tick `tick`.
    #[must_use]
    pub fn hunts(&self, tick: u64) -> bool {
        self.prey.is_some() && tick < self.chase
    }
}

/// Allure d'un joueur, mesurée d'un tick à l'autre.
#[derive(Component, Debug, Clone, Copy)]
struct Seen {
    at: Vec3,
    speed: f32,
}

/// Un groupe pendant un tick.
struct Pack {
    entity: Entity,
    id: u64,
    kind: &'static Animal,
    label: String,
    model: String,
    /// Hauteur au garrot, et ce qu'elle change aux vitesses.
    shoulder: f32,
    quick: f32,
    shyness: f32,
    center: Vec3,
    seed: u64,
    adults: u32,
    shown: u32,
    alarm: HerdAlarm,
}

/// Une chose qui fait peur : place, portée, et si elle fait partir ou seulement écouter.
struct Threat {
    at: Vec2,
    listen: f32,
    flee: f32,
}

impl Pack {
    /// Rayon où les animaux se dispersent (m).
    fn spread(&self) -> f32 {
        (3.0 + 2.6 * (self.shown as f32).sqrt()) * (self.shoulder / 1.2).max(0.5)
    }

    /// Où l'animal `index` va brouter en ce moment.
    fn spot(&self, index: u32, tick: u64) -> Vec2 {
        let pause = 240 + (roll(self.seed, u64::from(index), 51) * 240.0) as u64;
        let turn = tick / pause;
        let dice = |channel| roll(self.seed ^ u64::from(index), turn, channel);
        Vec2::new(self.center.x, self.center.z)
            + Vec2::from_angle(dice(52) * std::f32::consts::TAU) * dice(53).sqrt() * self.spread()
    }

    /// Un animal sur six lève la tête à tour de rôle : plus le groupe est grand, moins chacun
    /// surveille.
    fn watches(&self, index: u32, tick: u64) -> bool {
        let turn = tick / 80 + u64::from(index) * 7;
        let share = 0.08 + 0.35 / (self.shown as f32).sqrt();
        roll(self.seed ^ u64::from(index), turn, 55) < share
    }
}

/// Un animal pendant un tick.
#[derive(Clone, Copy)]
struct Beast {
    entity: Entity,
    index: u32,
    young: bool,
    place: Transform3d,
    mind: HerdMind,
}

impl Beast {
    fn at(&self) -> Vec2 {
        Vec2::new(self.place.translation.x, self.place.translation.z)
    }
}

/// Système : fait apparaître les animaux des groupes proches d'un joueur (ou de tous, sans
/// joueur), les fait brouter, écouter, fuir et chasser, et les retire quand on s'éloigne.
pub fn herd_members_system(world: &mut World) {
    let mut herds = world.query::<(
        Entity,
        Option<&EntityId>,
        &Herd,
        &Transform3d,
        Option<&HerdAlarm>,
    )>();
    let mut members = world.query::<(Entity, &HerdMember, &Transform3d, Option<&HerdMind>)>();
    if herds.iter(world).next().is_none() && members.iter(world).next().is_none() {
        return;
    }
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let viewers: Vec<Vec3> = world
        .get_resource::<SeasonViewers>()
        .map(|v| v.0.clone())
        .unwrap_or_default();
    let nearest = |p: Vec3| {
        viewers
            .iter()
            .map(|v| Vec2::new(v.x - p.x, v.z - p.z).length())
            .min_by(f32::total_cmp)
    };

    let mut packs: BTreeMap<u64, Pack> = BTreeMap::new();
    for (entity, id, herd, t, alarm) in herds.iter(world) {
        let (Some(id), Ok(kind)) = (id, animal(&herd.species)) else {
            continue;
        };
        let close = nearest(t.translation).is_none_or(|d| d < APPEAR);
        let count = herd.count();
        let breed = herd.breed.as_ref();
        let shoulder = breed.map_or(kind.shoulder, |b| b.shoulder);
        packs.insert(
            id.0,
            Pack {
                entity,
                id: id.0,
                kind,
                label: breed.map_or(kind.label, |b| &b.label).to_owned(),
                model: breed.map_or(kind.model, |b| &b.model).to_owned(),
                shoulder,
                // À même allure, la vitesse suit la racine de la taille (nombre de Froude).
                quick: (shoulder / kind.shoulder).sqrt(),
                shyness: herd.shyness,
                center: t.translation,
                seed: herd.seed ^ (id.0 << 20),
                adults: count - herd.ages.first().copied().unwrap_or(0).min(count),
                shown: if close { count.min(SHOWN) } else { 0 },
                alarm: alarm.copied().unwrap_or_default(),
            },
        );
    }

    let mut there: BTreeMap<u64, BTreeSet<u32>> = BTreeMap::new();
    let mut bands: BTreeMap<u64, Vec<Beast>> = BTreeMap::new();
    let mut gone = Vec::new();
    for (entity, member, t, mind) in members.iter(world) {
        let at = t.translation;
        let Some(pack) = packs.get(&member.herd) else {
            gone.push(entity);
            continue;
        };
        let far = Vec2::new(at.x - pack.center.x, at.z - pack.center.z).length();
        let unseen = nearest(at).is_none_or(|d| d > 60.0);
        if member.index >= pack.shown && unseen
            || far > 260.0 && unseen
            || !there.entry(member.herd).or_default().insert(member.index)
        {
            gone.push(entity);
            continue;
        }
        bands.entry(member.herd).or_default().push(Beast {
            entity,
            index: member.index,
            young: member.young,
            place: *t,
            mind: mind.copied().unwrap_or(HerdMind {
                velocity: Vec2::ZERO,
                climb: 0.0,
                leaping: false,
                doing: Doing::Calm,
                floor: at.y,
                dodge: Vec2::ZERO,
            }),
        });
    }
    for entity in gone {
        world.despawn(entity);
    }
    for band in bands.values_mut() {
        band.sort_unstable_by_key(|b| b.index);
    }

    alarms(world, &mut packs, &bands, tick, dt);
    hunts(&mut packs, &bands, tick);
    let caught = walk(world, &packs, &mut bands, tick, dt);

    for (id, band) in bands {
        for beast in band {
            let Ok(mut it) = world.get_entity_mut(beast.entity) else {
                continue;
            };
            if it.get::<Transform3d>() != Some(&beast.place) {
                it.insert(beast.place);
            }
            if it.get::<HerdMind>() != Some(&beast.mind) {
                it.insert(beast.mind);
            }
            let gait = BeastGait {
                enabled: true,
                doing: beast.mind.doing,
            };
            if it.get::<BeastGait>() != Some(&gait) {
                it.insert(gait);
            }
        }
        if let Some(pack) = packs.get(&id)
            && world.get::<HerdAlarm>(pack.entity) != Some(&pack.alarm)
        {
            world.entity_mut(pack.entity).insert(pack.alarm);
        }
    }
    for [hunters, herd, victim] in caught {
        // Une prise suffit : la meute mange et se repose.
        if let Some(mut alarm) = world.get_mut::<HerdAlarm>(hunters) {
            alarm.chase = tick;
        }
        world.despawn(victim);
        if let Some(mut herd) = world.get_mut::<Herd>(herd) {
            take(&mut herd, 1);
        }
    }

    if !tick.is_multiple_of(10) && !there.is_empty() {
        return;
    }
    appear(world, &packs, &there, tick);
}

/// Écoute ce qui se passe autour de chaque groupe : joueurs, bruits, odeurs, feux, meutes.
fn alarms(
    world: &mut World,
    packs: &mut BTreeMap<u64, Pack>,
    bands: &BTreeMap<u64, Vec<Beast>>,
    tick: u64,
    dt: f32,
) {
    let mut players = world.query_filtered::<(Entity, &Transform3d, Option<&Seen>), With<Player>>();
    let seen: Vec<(Entity, Seen)> = players
        .iter(world)
        .map(|(e, t, seen)| {
            let speed = seen.map_or(0.0, |s| {
                let now = (t.translation - s.at).with_y(0.0).length() / dt;
                // Une téléportation n'est pas une course.
                if now > 90.0 {
                    s.speed
                } else {
                    s.speed + (now - s.speed) * 0.25
                }
            });
            (
                e,
                Seen {
                    at: t.translation,
                    speed,
                },
            )
        })
        .collect();
    for (entity, seen) in &seen {
        world.entity_mut(*entity).insert(*seen);
    }
    let mut fires = Vec::new();
    if tick.is_multiple_of(8) {
        let mut hot = world.query::<(&Heat, &Transform3d)>();
        fires.extend(
            (hot.iter(world))
                .filter(|(h, _)| h.power > 0.0)
                .map(|(_, t)| Vec2::new(t.translation.x, t.translation.z)),
        );
    }
    let wind = world.get_resource::<WindField>();
    let noises = world.get_resource::<Noises>();
    let wolves: Vec<(u64, Vec2, bool)> = (packs.values())
        .filter(|p| p.kind.hunts)
        .flat_map(|p| {
            let chases = p.alarm.hunts(tick);
            let band = bands.get(&p.id).into_iter().flatten();
            band.map(move |b| (p.id, b.at(), chases))
        })
        .collect();
    for pack in packs.values_mut() {
        let Some(band) = bands.get(&pack.id).filter(|b| !b.is_empty()) else {
            continue;
        };
        let middle = band.iter().map(Beast::at).sum::<Vec2>() / band.len() as f32;
        let closest = |p: Vec2| {
            (band.iter().map(|b| b.at().distance_squared(p)))
                .min_by(f32::total_cmp)
                .map_or(f32::MAX, f32::sqrt)
        };
        let shy = pack.kind.shy * pack.shyness;
        let mut threats: Vec<Threat> = Vec::new();
        for (_, s) in seen.iter().filter(|_| shy > 0.0) {
            let at = Vec2::new(s.at.x, s.at.z);
            // Lent, il passe ; en courant ou en voiture, il fait partir de bien plus loin.
            let pace = match s.speed {
                v if v < 0.4 => 0.6,
                v if v < 2.2 => 0.6 + 0.4 * (v - 0.4) / 1.2,
                v => (1.2 + 0.32 * (v - 2.2)).min(4.0),
            };
            // L'odeur voyage avec le vent.
            let to = (middle - at).normalize_or(Vec2::X);
            let scent = wind.map_or(1.0, |w| {
                let blow = w.reference();
                let carry = blow.dot(to) / blow.length().max(1.0);
                1.0 + if carry > 0.0 { 0.7 } else { 0.2 } * carry
            });
            let flee = shy * pace;
            threats.push(Threat {
                at,
                listen: (flee * 2.4 * scent).max(shy * 1.6 * scent),
                flee: flee * scent.min(1.3),
            });
        }
        for at in &fires {
            threats.push(Threat {
                at: *at,
                listen: FIRE * 2.0,
                flee: FIRE,
            });
        }
        if !pack.kind.hunts {
            for (_, at, chases) in &wolves {
                threats.push(Threat {
                    at: *at,
                    listen: 60.0,
                    flee: if *chases { 24.0 } else { 12.0 },
                });
            }
        }
        // Bruits nouveaux : leur niveau baisse de 6 dB quand la distance double.
        let mut fright: Option<(bool, Vec2)> = None;
        if let Some(noises) = noises {
            let (total, waiting) = noises.pending();
            let read = total - waiting.len() as u64;
            let fresh = read.saturating_sub(pack.alarm.heard) as usize;
            for noise in noises.recent().rev().take(fresh) {
                let at = Vec2::new(noise.position.x, noise.position.z);
                let level = level_at(noise.loudness, at.distance(middle));
                let (listen, flee) = if shy > 0.0 {
                    (HEARD, STARTLED)
                } else {
                    (HEARD + 12.0, STARTLED + 18.0)
                };
                let calm = noise.kind == "step";
                if level > flee && !calm {
                    fright = Some((true, at));
                } else if level > listen && !calm && fright.is_none() {
                    fright = Some((false, at));
                }
            }
            pack.alarm.heard = read;
        }
        for t in &threats {
            if middle.distance(t.at) > t.listen + pack.spread() * 2.0 {
                continue;
            }
            let far = closest(t.at);
            if far < t.flee {
                fright = Some((true, t.at));
                break;
            }
            if far < t.listen && fright.is_none() {
                fright = Some((false, t.at));
            }
        }
        let alarm = &mut pack.alarm;
        match fright {
            Some((true, from)) => {
                if !alarm.flees(tick) {
                    alarm.since = tick;
                    alarm.way = (middle - from).normalize_or(Vec2::Y);
                } else {
                    // Le groupe infléchit sa course, sans demi-tour brusque.
                    let away = (middle - from).normalize_or(alarm.way);
                    alarm.way = (alarm.way + away * 0.06).normalize_or(away);
                }
                alarm.from = from;
                alarm.flee = tick + FLEE;
                alarm.listen = alarm.flee + LISTEN;
            }
            Some((false, from)) if !alarm.flees(tick) => {
                if !alarm.listens(tick) {
                    alarm.since = tick;
                }
                alarm.from = from;
                alarm.listen = tick + LISTEN;
            }
            _ => {}
        }
    }
}

/// Une meute choisit une proie, court vingt-cinq secondes au plus, puis se repose.
fn hunts(packs: &mut BTreeMap<u64, Pack>, bands: &BTreeMap<u64, Vec<Beast>>, tick: u64) {
    let hunters: Vec<u64> = (packs.values())
        .filter(|p| p.kind.hunts && tick >= p.alarm.chase && !p.alarm.flees(tick))
        .map(|p| p.id)
        .collect();
    for id in hunters {
        let Some(pack) = packs.get(&id) else { continue };
        // Une minute de repos entre deux courses, et une chance de partir chaque seconde.
        let rested = tick >= pack.alarm.chase + 1200 || pack.alarm.chase == 0;
        if !rested || !tick.is_multiple_of(20) || roll(pack.seed, tick, 56) > 0.25 {
            continue;
        }
        let Some(first) = bands.get(&id).and_then(|b| b.first()).map(Beast::at) else {
            continue;
        };
        let prey = (packs.values())
            .filter(|p| !p.kind.hunts && bands.contains_key(&p.id))
            .map(|p| (Vec2::new(p.center.x, p.center.z).distance(first), p.entity))
            .filter(|p| p.0 < 140.0)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let (Some((_, prey)), Some(pack)) = (prey, packs.get_mut(&id)) {
            pack.alarm.prey = Some(prey);
            pack.alarm.chase = tick + 500;
            pack.alarm.since = tick;
        }
    }
}

/// Chaque animal choisit où aller et y va. Rend chaque prise : la meute, le
/// groupe de la proie et la proie.
fn walk(
    world: &World,
    packs: &BTreeMap<u64, Pack>,
    bands: &mut BTreeMap<u64, Vec<Beast>>,
    tick: u64,
    dt: f32,
) -> Vec<[Entity; 3]> {
    let mut caught = Vec::new();
    let mut quarry: BTreeMap<u64, (Vec2, Vec2)> = BTreeMap::new();
    for pack in packs.values().filter(|p| p.alarm.hunts(tick)) {
        let Some(prey) = packs.values().find(|p| Some(p.entity) == pack.alarm.prey) else {
            continue;
        };
        let (Some(wolves), Some(band)) = (bands.get(&pack.id), bands.get(&prey.id)) else {
            continue;
        };
        let middle = wolves.iter().map(Beast::at).sum::<Vec2>() / wolves.len().max(1) as f32;
        // La plus faible : un petit, ou celle qui traîne le plus près.
        let weak = band.iter().min_by(|a, b| {
            let cost = |b: &Beast| b.at().distance(middle) - if b.young { 12.0 } else { 0.0 };
            cost(a).total_cmp(&cost(b))
        });
        if let Some(weak) = weak {
            quarry.insert(pack.id, (weak.at(), weak.mind.velocity));
            let bite = 0.6 * (pack.shoulder + prey.shoulder);
            if (wolves.iter()).any(|w| w.at().distance(weak.at()) < bite) {
                caught.push([pack.entity, prey.entity, weak.entity]);
            }
        }
    }
    let physics = world.get_resource::<Physics3d>();
    let packs_of: Vec<(&u64, &mut Vec<Beast>)> = bands.iter_mut().collect();
    for (id, band) in packs_of {
        let Some(pack) = packs.get(id) else { continue };
        let others: Vec<(Vec2, Vec2)> = band.iter().map(|b| (b.at(), b.mind.velocity)).collect();
        let middle = others.iter().map(|o| o.0).sum::<Vec2>() / others.len().max(1) as f32;
        let chase = quarry.get(id).copied();
        for (k, beast) in band.iter_mut().enumerate() {
            step_one(
                (world, physics, pack),
                (k, beast),
                (&others, middle, chase),
                (tick, dt),
            );
        }
    }
    caught
}

/// Place et vitesse au sol d'un animal.
type Moving = (Vec2, Vec2);

fn step_one(
    (world, physics, pack): (&World, Option<&Physics3d>, &Pack),
    (k, beast): (usize, &mut Beast),
    (others, middle, chase): (&[Moving], Vec2, Option<Moving>),
    (tick, dt): (u64, f32),
) {
    let kind = pack.kind;
    let at = beast.at();
    let mind = &mut beast.mind;
    let index = beast.index;
    let alarm = &pack.alarm;
    let own = roll(pack.seed, u64::from(index), 57);
    let size = if beast.young { 0.8 } else { 1.0 };
    let (stroll, sprint) = (
        kind.speed * pack.quick * size,
        kind.sprint * pack.quick * size * (0.88 + 0.12 * own),
    );
    // La peur gagne de proche en proche.
    let delay = (at.distance(alarm.from) / CONTAGION / dt) as u64;
    let warned = tick >= alarm.since + delay.min(40);
    let mut look = None;
    let doing;
    let mut wish = Vec2::ZERO;
    if let Some((prey, runs)) = chase {
        // Chacun arrive par un côté : de près la meute se referme.
        let far = prey.distance(at);
        let round = Vec2::from_angle(index as f32 * 2.399) * (far * 0.35).min(9.0);
        let goal = prey + runs * (far / sprint.max(1.0)).min(1.2) + round;
        let speed = if far < 45.0 { sprint } else { stroll * 2.2 };
        wish = (goal - at).normalize_or(Vec2::ZERO) * speed;
        doing = Doing::Run;
    } else if alarm.flees(tick) && warned {
        let astray = middle - at;
        let gather = astray * (0.02 * (astray.length() / pack.spread()).min(2.0));
        wish = (alarm.way + gather).normalize_or(alarm.way) * sprint;
        doing = Doing::Run;
    } else if alarm.listens(tick) && warned {
        // Tête haute, tourné vers le bruit.
        look = Some(alarm.from - at);
        doing = Doing::Alert;
    } else {
        let spot = pack.spot(index, tick);
        let way = spot - at;
        let far = way.length();
        let near = 0.35 * pack.shoulder.max(0.5);
        if far > near {
            // Loin de son groupe il trotte, sinon il va d'une touffe à l'autre.
            let hurry = (far / (pack.spread() * 2.0)).clamp(0.55, 3.0);
            wish = way / far * (stroll * hurry).min(far * 0.8);
        }
        doing = if pack.watches(index, tick) {
            wish = Vec2::ZERO;
            Doing::Alert
        } else if kind.hunts || far > 4.0 * pack.shoulder {
            Doing::Calm
        } else {
            wish *= 0.35;
            Doing::Graze
        };
    }
    let fast = wish.length() > 1.5 * stroll;
    // Personne ne marche sur son voisin ; en courant, ils gardent aussi le même cap.
    if fast || (tick + k as u64).is_multiple_of(4) {
        let room = pack.shoulder * if fast { 1.9 } else { 1.4 };
        let (mut push, mut same, mut near) = (Vec2::ZERO, Vec2::ZERO, 0.0f32);
        for (j, (p, v)) in others.iter().enumerate() {
            let gap = at - *p;
            let far = gap.length_squared();
            if j == k || far > room * room * 4.0 {
                continue;
            }
            let far = far.sqrt().max(0.05);
            push += gap / far * (2.0 * room / far - 1.0).clamp(0.0, 4.0);
            same += *v - mind.velocity;
            near += 1.0;
        }
        if near > 0.0 {
            let strength = if fast { 0.22 * sprint } else { 0.35 * stroll };
            let push = push * strength;
            // À l'arrêt, un voisin un peu près ne le dérange pas.
            if fast || push.length() > 0.5 * stroll {
                wish += push.clamp_length_max(0.8 * wish.length().max(stroll));
            }
            if fast {
                wish += same * (0.25 / near);
            }
        }
    }
    wish += mind.dodge * wish.length();
    mind.dodge *= 0.9;

    // Accélérer prend une foulée ou deux ; tourner aussi.
    let most = if fast { 6.5 } else { 2.5 } * pack.quick.max(0.6) * dt;
    if !mind.leaping {
        mind.velocity += (wish - mind.velocity).clamp_length_max(most);
        if wish == Vec2::ZERO && mind.velocity.length() < 0.03 {
            mind.velocity = Vec2::ZERO;
        }
    }
    let speed = mind.velocity.length();
    let facing = if speed > 0.12 {
        Some(mind.velocity)
    } else {
        look
    };
    let mut place = beast.place;
    if let Some(way) = facing.filter(|w| w.length_squared() > 1e-6) {
        let wanted = (-way.x).atan2(-way.y).to_degrees();
        let turn = (wanted - place.rotation.y + 180.0).rem_euclid(360.0) - 180.0;
        let most = if speed > 0.12 { 300.0 } else { 90.0 } / pack.quick.max(0.7) * dt;
        // De la tête aux oreilles, il se tourne d'abord ; le corps suit s'il le faut.
        if look.is_none() || turn.abs() > 40.0 {
            place.rotation.y += turn.clamp(-most, most);
        }
    }
    mind.doing = doing;
    // Il avance devant lui : son corps ne glisse jamais de côté.
    let yaw = place.rotation.y.to_radians();
    let ahead = Vec2::new(-yaw.sin(), -yaw.cos());
    let onward = ahead * mind.velocity.dot(ahead).max(0.0);
    if speed > 0.0 {
        place.translate(Vec3::new(onward.x, 0.0, onward.y) * dt);
        obstacles(physics, pack, mind, (&place, ahead), tick + k as u64);
        // Un marcheur relit le sol une fois sur trois, un coureur à chaque pas.
        if fast || mind.leaping || (tick + k as u64).is_multiple_of(3) {
            let from = place.translation + Vec3::Y * 2.0_f32.max(pack.shoulder);
            if let Some(y) = se_physics::ground_height_3d(world, from) {
                mind.floor = y;
            }
        }
    }
    let y = place.translation.y;
    if mind.leaping {
        mind.climb -= G * dt;
        let next = y + mind.climb * dt;
        if next <= mind.floor && mind.climb < 0.0 {
            mind.leaping = false;
            mind.climb = 0.0;
            place.translation.y = mind.floor;
        } else {
            place.translation.y = next;
        }
    } else if speed > 0.0 {
        // Pas de marche d'escalier entre deux lectures du sol.
        let rate = if fast { 0.7 } else { 0.35 };
        place.translation.y = y + (mind.floor - y) * rate;
    }
    beast.place = place;
}

/// Un obstacle devant : il le saute s'il est assez bas, sinon il le contourne.
fn obstacles(
    physics: Option<&Physics3d>,
    pack: &Pack,
    mind: &mut HerdMind,
    (place, ahead): (&Transform3d, Vec2),
    turn: u64,
) {
    let speed = mind.velocity.length();
    if mind.leaping || speed < 0.8 || !turn.is_multiple_of(if speed > 3.0 { 2 } else { 6 }) {
        return;
    }
    let Some(physics) = physics else { return };
    let filter = QueryFilter3d::solid_ground();
    let way = Vec3::new(ahead.x, 0.0, ahead.y);
    let knee = place.translation + Vec3::Y * (0.35 * pack.shoulder);
    let reach = 0.5 * pack.shoulder + 0.45 * speed;
    let ray = se_physics::RayQuery3d {
        origin: knee,
        dir: way,
        max_distance: reach,
    };
    let Some(hit) = physics.cast_ray(&ray, &filter).filter(|h| h.normal.y < 0.5) else {
        return;
    };
    let above = hit.point + way * 0.15 + Vec3::Y * (1.6 * pack.shoulder);
    let top = physics
        .ground_below(above, 2.0 * pack.shoulder, &filter)
        .map_or(f32::MAX, |h| h.point.y - place.translation.y);
    let gap = (hit.point - knee).with_y(0.0).length();
    if speed > 2.0 && top < 0.95 * pack.shoulder {
        // Le sommet du saut est au-dessus de l'obstacle.
        let climb = (2.0 * G * (top + 0.22 * pack.shoulder)).sqrt();
        if gap < speed * climb / G * 1.1 {
            mind.climb = climb;
            mind.leaping = true;
        }
        return;
    }
    let wall = Vec2::new(hit.normal.x, hit.normal.z).normalize_or(-ahead);
    let along = Vec2::new(-wall.y, wall.x);
    let side = if along.dot(ahead) >= 0.0 {
        along
    } else {
        -along
    };
    mind.dodge = side * 1.2 + wall * 0.8;
}

/// Fait venir les animaux qui manquent autour de leur groupe.
fn appear(
    world: &mut World,
    packs: &BTreeMap<u64, Pack>,
    there: &BTreeMap<u64, BTreeSet<u32>>,
    tick: u64,
) {
    let mut room = SHOWN_ALL.saturating_sub(there.values().map(BTreeSet::len).sum());
    for pack in packs.values() {
        let known = there.get(&pack.id);
        for index in 0..pack.shown {
            if room == 0 {
                return;
            }
            if known.is_some_and(|k| k.contains(&index)) {
                continue;
            }
            room -= 1;
            let spot = pack.spot(index, tick);
            let y = ground(world, spot.x, spot.y).unwrap_or(pack.center.y);
            let young = index % pack_ratio(pack) == 1 && pack.adults > 0;
            let scale = if young { YOUNG } else { 1.0 };
            let entity = world
                .spawn((
                    Name(pack.label.clone()),
                    HerdMember {
                        herd: pack.id,
                        index,
                        young,
                    },
                    Transform3d {
                        translation: Vec3::new(spot.x, y, spot.y),
                        rotation: Vec3::new(
                            0.0,
                            roll(pack.seed, u64::from(index), 54) * 360.0,
                            0.0,
                        ),
                        scale: Vec3::splat(scale),
                        ..Transform3d::IDENTITY
                    },
                    Model3d::new(&pack.model),
                    BeastGait::default(),
                ))
                .id();
            ensure_id(world, entity);
        }
    }
}

/// Un visible sur combien est un petit, comme dans le groupe.
fn pack_ratio(pack: &Pack) -> u32 {
    let young = pack.shown.saturating_sub(pack.adults.min(pack.shown));
    if young == 0 {
        return u32::MAX;
    }
    (pack.shown / young).max(2)
}
