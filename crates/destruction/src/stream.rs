//! Morceaux et corps mous envoyés aux joueurs (phase 119).
//!
//! La découpe se refait chez chaque client à partir du composant `Rubble` : seules les poses
//! voyagent. Un morceau qui se détache ou se pose part sur le canal fiable ; en vol, il n'est
//! corrigé que lorsqu'il s'écarte de la trajectoire prévue, du plus visible au moins visible,
//! dans la limite du débit choisi.

use std::collections::{BTreeMap, HashMap, VecDeque};

use glam::{DVec3, Quat, Vec3};
use se_core::FixedStep;
use se_ecs::entity::Entity;
use se_ecs::query::{Or, With, Without};
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{LOCAL_STEP, Transform3d, local_origin};
use se_net::{NetClient, NetId, NetServer, Replicated};
use se_physics::{
    CollisionLayer, Physics3d, Physics3dConfig, QueryFilter3d, StaticCollider3d, StaticShape3d,
};

use crate::components::{
    Breakable, DestructionSettings, LooseShard, Rubble, RubbleShards, SmoothMotion, SoftBody,
    SoftShape,
};
use crate::pattern::Pattern;
use crate::soft_mesh::SoftMesh;
use crate::step::{Frame as ObjectFrame, Ruins};
use crate::wire::{
    FLYING, FRAME_KIND, Flight, Frame, HEAD, MARK, RESTING, ShardFrame, ShardNews, SoftFrame,
    rounded,
};

/// Écart toujours toléré (m), plus une part de la distance au joueur.
const TOLERANCE: (f32, f32) = (0.02, 0.004);
/// Réserve de débit (s) : de quoi annoncer d'un coup une cassure de 200 morceaux.
const RESERVE: f32 = 1.0;
/// Octets par seconde tolérés en plus des deux budgets : voix, sons, messages.
const BESIDES: f32 = 2048.0;
/// Hausse attendue du débit des entités pendant une cassure (mesurée : 6,5 puis 9,7 Ko/s).
const GROWTH: f32 = 0.5;
/// Part de la réserve que les corrections en vol laissent aux annonces d'une cassure.
const KEPT: f32 = 0.25;
/// Octets d'une trame, pour tenir dans un paquet.
const PACKET: usize = 1100;
/// Octets de paquet comptés avec chaque trame.
const OVERHEAD: usize = se_net::PACKET_OVERHEAD + 2;
/// Rapidité du rattrapage après une correction (1/s).
const SMOOTHING: f32 = 12.0;
/// Durée (s) et nombre de trames gardées pour un objet dont la cassure n'est pas encore connue.
const EARLY: (f32, usize) = (3.0, 512);
/// Au-delà de cet écart (m), un morceau saute à sa place.
const JUMP: f32 = 2.0;

/// Ce que le serveur sait du client pour un morceau.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sent {
    Held,
    Gone,
    Resting(Vec3, Quat),
    Flying(Flight, u32),
}

struct SentRubble {
    epoch: u16,
    shards: Vec<Sent>,
}

#[derive(Clone)]
struct SentSoft {
    tick: u32,
    gravity: f32,
    velocity: Vec3,
    points: Vec<Vec3>,
    resting: bool,
}

#[derive(Default)]
struct Viewer {
    /// Octets envoyés à chaque tick de la dernière seconde.
    recent: VecDeque<u32>,
    allowance: f32,
    rubbles: HashMap<Entity, SentRubble>,
    softs: HashMap<Entity, SentSoft>,
}

/// Envoi des morceaux et des corps mous (ressource du serveur).
#[derive(Resource, Default)]
pub struct DestructionStream {
    viewers: BTreeMap<u32, Viewer>,
    /// Vitesses au tick précédent : un morceau qui n'accélère pas ne tombe pas.
    last: HashMap<(Entity, u16), Vec3>,
    last_soft: HashMap<Entity, Vec3>,
    /// Octets envoyés au dernier tick, par joueur.
    bytes: BTreeMap<u32, u32>,
}

impl DestructionStream {
    /// Octets envoyés à chaque joueur au dernier tick.
    #[must_use]
    pub fn bytes(&self) -> &BTreeMap<u32, u32> {
        &self.bytes
    }
}

struct RubbleNow {
    entity: Entity,
    /// Point du monde d'où tout est mesuré ([`LooseShard::position`]).
    origin: DVec3,
    net_id: u32,
    epoch: u16,
    center: Vec3,
    /// Tous les morceaux : ce qu'il faut dire d'eux.
    shards: Vec<Now>,
    /// Place de chaque morceau dans l'objet entier, et rotation de l'objet.
    seats: Vec<Vec3>,
    turn: Quat,
    radius: Vec<f32>,
    /// Freinage de l'air de chaque morceau.
    drag: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Now {
    Held,
    Gone,
    Loose(LooseShard, bool),
}

struct SoftNow {
    entity: Entity,
    /// Point du monde d'où tout est mesuré ([`SoftShape::points`]).
    origin: DVec3,
    net_id: u32,
    points: Vec<Vec3>,
    center: Vec3,
    velocity: Vec3,
    gravity: f32,
    resting: bool,
}

/// Envoi à faire, du plus urgent au moins urgent.
struct Wish {
    priority: f32,
    cost: usize,
    reliable: bool,
    /// Objet brisé et morceau, ou corps mou.
    what: (usize, Option<u16>),
}

fn epoch_of(rubble: &Rubble) -> u16 {
    // Même objet, cassure différente : la graine et le tick changent le numéro.
    (rubble.broken_at as u16) ^ (rubble.seed as u16).rotate_left(5) ^ rubble.pieces
}

/// Donne aux objets cassables, brisés et mous une existence chez les joueurs.
pub fn mark_replicated(world: &mut World) {
    let mut query = world.query_filtered::<Entity, (
        Or<(With<Breakable>, With<Rubble>, With<SoftBody>)>,
        With<Transform3d>,
        Without<Replicated>,
    )>();
    let new: Vec<Entity> = query.iter(world).collect();
    for e in new {
        world.entity_mut(e).insert(Replicated);
    }
}

/// Serveur, juste après `NetServer::send` : envoie à chaque joueur ce qu'il voit de faux.
pub fn send(net: &mut NetServer, world: &mut World) {
    let mut any = world.query_filtered::<(), Or<(With<Rubble>, With<SoftBody>)>>();
    if any.iter(world).next().is_none() {
        if world.contains_resource::<DestructionStream>() {
            world.remove_resource::<DestructionStream>();
        }
        return;
    }
    let mut stream = world
        .remove_resource::<DestructionStream>()
        .unwrap_or_default();
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(9.81, |c| -c.gravity.y);
    let mut limits = world.query::<&DestructionSettings>();
    let rate = limits
        .iter(world)
        .next()
        .copied()
        .unwrap_or_default()
        .network_kb
        .max(0.5)
        * 1024.0;
    let rubbles = rubbles_now(world, &mut stream, dt, gravity);
    let softs = softs_now(world, &mut stream, dt, gravity);
    let tick = net.tick();
    let players: Vec<(u32, Entity)> = net
        .viewers_info()
        .into_iter()
        .map(|v| (v.net_id, v.entity))
        .collect();
    stream
        .viewers
        .retain(|id, _| players.iter().any(|(p, _)| p == id));
    stream.bytes.clear();
    let mut sent = false;
    for (id, entity) in players {
        let Some(eye) = world.get::<Transform3d>(entity).map(Transform3d::position) else {
            continue;
        };
        let viewer = stream.viewers.entry(id).or_insert_with(|| Viewer {
            allowance: rate * RESERVE,
            ..Viewer::default()
        });
        viewer.allowance = (viewer.allowance + rate * dt).min(rate * RESERVE);
        // Pendant un effondrement, les éléments entiers qui tombent prennent aussi leur part :
        // les morceaux attendent, pour que la somme tienne dans les deux budgets.
        let second = (1.0 / dt).round().max(1.0) as usize;
        while viewer.recent.len() >= second {
            viewer.recent.pop_front();
        }
        let own: u32 = viewer.recent.iter().sum();
        let room = net.load_of(id).map_or(f32::MAX, |(sent, budget)| {
            // Ce que les entités pourront encore prendre dans la même seconde : des objets qui
            // cassent en font envoyer davantage juste après la rafale des morceaux.
            let entities = sent.saturating_sub(own) as f32;
            let growth = (GROWTH * entities).min(budget as f32 + BESIDES - entities);
            budget as f32 + rate + BESIDES - sent as f32 - growth.max(0.0)
        });
        let saved = (viewer.allowance - room.max(0.0)).max(0.0);
        viewer.allowance -= saved;
        // Hors de vue, le client a tout oublié ; de nouveau visible, il faut tout redire.
        viewer.rubbles.retain(|e, _| {
            rubbles
                .iter()
                .any(|r| r.entity == *e && net.knows(id, r.net_id))
        });
        viewer.softs.retain(|e, _| {
            softs
                .iter()
                .any(|s| s.entity == *e && net.knows(id, s.net_id))
        });
        let mut wishes = Vec::new();
        for (i, r) in rubbles.iter().enumerate() {
            if net.knows(id, r.net_id) {
                let eye = (eye - r.origin).as_vec3();
                wish_shards(viewer, &mut wishes, (i, r), eye, (tick, dt, gravity));
            }
        }
        for (i, s) in softs.iter().enumerate() {
            if net.knows(id, s.net_id) {
                let eye = (eye - s.origin).as_vec3();
                wish_soft(viewer, &mut wishes, (i, s), eye, (tick, dt));
            }
        }
        let bytes = serve(
            net,
            world,
            viewer,
            id,
            wishes,
            (&rubbles, &softs),
            (tick, gravity, rate * RESERVE),
        );
        viewer.allowance += saved;
        viewer.recent.push_back(bytes);
        sent |= bytes > 0;
        stream.bytes.insert(id, bytes);
    }
    if sent {
        net.flush();
    }
    world.insert_resource(stream);
}

fn rubbles_now(
    world: &mut World,
    stream: &mut DestructionStream,
    dt: f32,
    gravity: f32,
) -> Vec<RubbleNow> {
    let mut query = world.query::<(Entity, &NetId, &Transform3d, &Rubble, &RubbleShards)>();
    let ruins = world.get_resource::<Ruins>();
    let mut speeds = HashMap::new();
    let mut out: Vec<RubbleNow> = query
        .iter(world)
        .filter_map(|(entity, id, place, rubble, shards)| {
            let pattern = ruins?.pattern(entity)?;
            let drag = drags(pattern, rubble, gravity);
            let mut now = vec![Now::Held; pattern.shards.len()];
            for s in &shards.loose {
                let key = (entity, s.shard);
                // Un morceau qui n'accélère pas comme en chute libre roule, glisse ou flotte.
                let coasting = !s.resting
                    && stream.last.get(&key).is_some_and(|old| {
                        let k = drag.get(usize::from(s.shard)).copied().unwrap_or(0.0);
                        let air = k * s.velocity.length() * s.velocity.y;
                        ((s.velocity.y - old.y) / dt + gravity + air).abs() > 0.5 * gravity
                    });
                if !s.resting {
                    speeds.insert(key, s.velocity);
                }
                if let Some(slot) = now.get_mut(usize::from(s.shard)) {
                    *slot = Now::Loose(*s, coasting);
                }
            }
            for i in &shards.gone {
                if let Some(slot) = now.get_mut(usize::from(*i)) {
                    *slot = Now::Gone;
                }
            }
            let origin = local_origin(place.position());
            let place = place.seen_from(origin);
            Some(RubbleNow {
                entity,
                origin,
                net_id: id.0,
                epoch: epoch_of(rubble),
                center: place.translation,
                shards: now,
                seats: pattern
                    .shards
                    .iter()
                    .map(|s| place.translation + place.quat() * (rubble.offset + s.center))
                    .collect(),
                turn: place.quat(),
                radius: pattern.shards.iter().map(|s| s.radius).collect(),
                drag,
            })
        })
        .collect();
    stream.last = speeds;
    out.sort_unstable_by_key(|r| r.net_id);
    out
}

/// Freinage de l'air de chaque morceau : le même calcul au serveur et chez les clients. Sans
/// pesanteur, dans l'espace, il n'y a pas d'air non plus.
fn drags(pattern: &Pattern, rubble: &Rubble, gravity: f32) -> Vec<f32> {
    let air = f32::from(u8::from(gravity > 0.0));
    let of = |s: &crate::pattern::Shard| air * s.drag(rubble.density);
    pattern.shards.iter().map(of).collect()
}

fn in_air(news: ShardNews, drag: f32) -> ShardNews {
    match news {
        ShardNews::Flying(f) => ShardNews::Flying(Flight { drag, ..f }),
        other => other,
    }
}

fn softs_now(
    world: &mut World,
    stream: &mut DestructionStream,
    dt: f32,
    gravity: f32,
) -> Vec<SoftNow> {
    let mut query = world.query::<(Entity, &NetId, &Transform3d, &SoftShape)>();
    let softs = world.get_resource::<crate::soft::Softs>();
    let mut speeds = HashMap::new();
    let mut out: Vec<SoftNow> = query
        .iter(world)
        .filter_map(|(entity, id, place, shape)| {
            let skin = softs?.mesh(entity)?.skin();
            let n = shape.points.len().max(1) as f32;
            let velocity = shape.velocities.iter().sum::<Vec3>() / n;
            speeds.insert(entity, velocity);
            let falls = stream
                .last_soft
                .get(&entity)
                .is_some_and(|old| ((velocity.y - old.y) / dt + gravity).abs() < 0.1 * gravity);
            Some(SoftNow {
                entity,
                origin: local_origin(place.position()),
                net_id: id.0,
                points: skin
                    .iter()
                    .filter_map(|i| shape.points.get(*i as usize).copied())
                    .collect(),
                center: shape.points.iter().sum::<Vec3>() / n,
                velocity: if shape.resting { Vec3::ZERO } else { velocity },
                gravity: if falls && !shape.resting {
                    gravity
                } else {
                    0.0
                },
                resting: shape.resting,
            })
        })
        .collect();
    stream.last_soft = speeds;
    out.sort_unstable_by_key(|s| s.net_id);
    out
}

/// Écart entre ce que le client affiche et la réalité, en mètres vus de près.
fn gap((p, q): (Vec3, Quat), (at, turn): (Vec3, Quat), radius: f32) -> f32 {
    let angle = 2.0 * q.dot(turn).abs().min(1.0).acos();
    p.distance(at) + 0.5 * angle * radius
}

fn wish_shards(
    viewer: &mut Viewer,
    wishes: &mut Vec<Wish>,
    (index, now): (usize, &RubbleNow),
    eye: Vec3,
    (tick, dt, gravity): (u32, f32, f32),
) {
    let fresh = SentRubble {
        epoch: now.epoch,
        shards: vec![Sent::Held; now.shards.len()],
    };
    let sent = viewer.rubbles.entry(now.entity).or_insert(fresh);
    if sent.epoch != now.epoch || sent.shards.len() != now.shards.len() {
        *sent = SentRubble {
            epoch: now.epoch,
            shards: vec![Sent::Held; now.shards.len()],
        };
    }
    for (i, (state, known)) in now.shards.iter().zip(&sent.shards).enumerate() {
        let what = (index, Some(i as u16));
        let far = |p: Vec3| p.distance(eye).max(1.0);
        let certain = |cost, distance: f32| Wish {
            // Avant toute correction en vol : c'est ce qui se voit le plus.
            priority: 100.0 / distance,
            cost,
            reliable: true,
            what,
        };
        let wish = match (state, known) {
            (Now::Held, Sent::Held) | (Now::Gone, Sent::Gone) => None,
            (Now::Held | Now::Gone, _) => Some(certain(MARK, far(now.center))),
            // Poussé puis reposé avant qu'on ait pu le dire : sa dernière place serait fausse.
            (Now::Loose(s, _), Sent::Resting(at, turn))
                if s.resting
                    && gap(
                        (*at, *turn),
                        (s.position, Quat::from_array(s.rotation)),
                        now.radius[i],
                    ) < TOLERANCE.0 =>
            {
                None
            }
            (Now::Loose(s, _), _) if s.resting => Some(certain(RESTING, far(s.position))),
            (Now::Loose(s, _), Sent::Flying(flight, at)) => {
                let age = tick.wrapping_sub(*at) as f32 * dt;
                let real = (s.position, Quat::from_array(s.rotation));
                let e = gap(flight.at(age, gravity), real, now.radius[i]);
                let distance = far(s.position);
                (e > TOLERANCE.0 + TOLERANCE.1 * distance).then_some(Wish {
                    priority: e.min(10.0) / distance,
                    cost: FLYING,
                    reliable: false,
                    what,
                })
            }
            // Détaché mais pas encore parti de sa place : rien ne se voit, et sa vitesse dans
            // les premiers instants du choc ne dit rien de la suite.
            (Now::Loose(s, _), Sent::Held)
                if gap(
                    (now.seats[i], now.turn),
                    (s.position, Quat::from_array(s.rotation)),
                    now.radius[i],
                ) < TOLERANCE.0 =>
            {
                None
            }
            (Now::Loose(s, _), _) => Some(certain(FLYING, far(s.position))),
        };
        wishes.extend(wish);
    }
}

fn wish_soft(
    viewer: &mut Viewer,
    wishes: &mut Vec<Wish>,
    (index, now): (usize, &SoftNow),
    eye: Vec3,
    (tick, dt): (u32, f32),
) {
    let distance = now.center.distance(eye).max(1.0);
    let wish = |priority, reliable| Wish {
        priority,
        cost: SoftFrame::size(now.points.len()) + OVERHEAD,
        reliable,
        what: (index, None),
    };
    let Some(known) = viewer
        .softs
        .get(&now.entity)
        .filter(|k| k.points.len() == now.points.len())
    else {
        wishes.push(wish(100.0 / distance, true));
        return;
    };
    if now.resting {
        if !known.resting {
            wishes.push(wish(100.0 / distance, true));
        }
        return;
    }
    let shift = soft_shift(
        known.velocity,
        known.gravity,
        tick.wrapping_sub(known.tick),
        dt,
    );
    let e = known
        .points
        .iter()
        .zip(&now.points)
        .map(|(a, b)| (*a + shift).distance_squared(*b))
        .fold(0.0, f32::max)
        .sqrt();
    if e > TOLERANCE.0 + TOLERANCE.1 * distance {
        wishes.push(wish(e.min(10.0) / distance, false));
    }
}

fn soft_shift(velocity: Vec3, gravity: f32, ticks: u32, dt: f32) -> Vec3 {
    let t = ticks as f32 * dt;
    velocity * t - Vec3::Y * 0.5 * gravity * t * t
}

/// Envoie les vœux les plus urgents qui tiennent dans le débit. Renvoie les octets envoyés.
fn serve(
    net: &mut NetServer,
    world: &World,
    viewer: &mut Viewer,
    id: u32,
    mut wishes: Vec<Wish>,
    (rubbles, softs): (&[RubbleNow], &[SoftNow]),
    (tick, gravity, reserve): (u32, f32, f32),
) -> u32 {
    wishes.sort_by(|a, b| b.priority.total_cmp(&a.priority).then(a.what.cmp(&b.what)));
    let mut total = 0_usize;
    let mut open: BTreeMap<(usize, bool), ShardFrame> = BTreeMap::new();
    let mut spend = |viewer: &mut Viewer, n: usize| {
        viewer.allowance -= n as f32;
        total += n;
    };
    for w in wishes {
        let (index, shard) = w.what;
        let key = (index, w.reliable);
        let cost = w.cost
            + if shard.is_some() && !open.contains_key(&key) {
                HEAD + OVERHEAD
            } else {
                0
            };
        // Un corps mou plus gros que la réserve passe quand elle est pleine.
        let kept = if w.reliable { 0.0 } else { reserve * KEPT };
        if (cost as f32).min(reserve - kept) > viewer.allowance - kept {
            // Rien de moins urgent ne lui passe devant : son tour viendra.
            break;
        }
        spend(viewer, cost);
        let Some(i) = shard else {
            let s = &softs[index];
            let frame = SoftFrame {
                net_id: s.net_id,
                tick,
                gravity: s.gravity,
                velocity: s.velocity,
                points: s.points.clone(),
            };
            net.send_frame(id, w.reliable, FRAME_KIND, &frame.encode());
            viewer.softs.insert(
                s.entity,
                SentSoft {
                    tick,
                    gravity: s.gravity,
                    velocity: s.velocity,
                    points: frame.points,
                    resting: s.resting,
                },
            );
            continue;
        };
        let r = &rubbles[index];
        let frame = open.entry(key).or_insert_with(|| ShardFrame {
            net_id: r.net_id,
            tick,
            epoch: r.epoch,
            gravity,
            center: r.center,
            news: Vec::new(),
        });
        let news = match r.shards[usize::from(i)] {
            Now::Held => ShardNews::Held,
            Now::Gone => ShardNews::Gone,
            Now::Loose(s, coasting) => {
                let turn = Quat::from_array(s.rotation);
                if s.resting {
                    ShardNews::Resting(s.position, turn)
                } else {
                    ShardNews::Flying(Flight {
                        place: s.position,
                        turn,
                        velocity: s.velocity,
                        spin: s.spin,
                        floor: floor_under(world, r, i, s.position),
                        coasting,
                        drag: 0.0,
                    })
                }
            }
        };
        let news = in_air(rounded(news, r.center), r.drag[usize::from(i)]);
        if let Some(slot) = viewer
            .rubbles
            .get_mut(&r.entity)
            .and_then(|s| s.shards.get_mut(usize::from(i)))
        {
            *slot = match news {
                ShardNews::Held => Sent::Held,
                ShardNews::Gone => Sent::Gone,
                ShardNews::Resting(p, q) => Sent::Resting(p, q),
                ShardNews::Flying(f) => Sent::Flying(f, tick),
            };
        }
        frame.news.push((i, news));
        if HEAD + frame.news.len() * FLYING + FLYING > PACKET
            && let Some(full) = open.remove(&key)
        {
            net.send_frame(id, key.1, FRAME_KIND, &full.encode());
        }
    }
    for ((_, reliable), frame) in open {
        net.send_frame(id, reliable, FRAME_KIND, &frame.encode());
    }
    total as u32
}

/// Hauteur du centre du morceau une fois posé sur le décor sous lui.
fn floor_under(world: &World, r: &RubbleNow, shard: u16, at: Vec3) -> f32 {
    let filter = QueryFilter3d::solid_ground();
    let layers = filter.layers.without(CollisionLayer::Debris);
    let thin = world
        .get_resource::<Ruins>()
        .and_then(|ruins| ruins.pattern(r.entity)?.shards.get(usize::from(shard)))
        .map_or(0.0, |s| {
            let (lo, hi) = s.shape.bounds();
            0.5 * (hi - lo).min_element()
        });
    world
        .get_resource::<Physics3d>()
        .and_then(|p| {
            p.ground_below(
                (r.origin + at.as_dvec3()).as_vec3(),
                120.0,
                &filter.layers(layers),
            )
        })
        .map_or(at.y - 120.0, |hit| (hit.point.y + thin).min(at.y))
}

/// Morceau affiché par un client.
#[derive(Clone, Copy)]
struct Shown {
    news: ShardNews,
    tick: u32,
    age: f32,
    /// Écart qui reste à rattraper après la dernière correction.
    lag: (Vec3, Quat),
}

impl Shown {
    fn goal(&self, gravity: f32) -> Option<(Vec3, Quat)> {
        match self.news {
            ShardNews::Resting(p, q) => Some((p, q)),
            ShardNews::Flying(f) => Some(f.at(self.age, gravity)),
            ShardNews::Held | ShardNews::Gone => None,
        }
    }

    fn pose(&self, gravity: f32) -> Option<(Vec3, Quat)> {
        let (p, q) = self.goal(gravity)?;
        Some((p + self.lag.0, (self.lag.1 * q).normalize()))
    }
}

struct RubbleView {
    epoch: u16,
    pattern: Pattern,
    /// Freinage de l'air de chaque morceau, là où il y a de l'air.
    drag: Vec<f32>,
    gravity: f32,
    shards: Vec<Shown>,
    solid: Vec<bool>,
    dirty: bool,
}

struct SoftView {
    mesh: SoftMesh,
    skin: Vec<u32>,
    body: SoftBody,
    frame: Option<SoftFrame>,
    age: f32,
}

/// Morceaux et corps mous reçus du serveur (à garder par le client).
#[derive(Default)]
pub struct DestructionReceiver {
    rubbles: BTreeMap<u32, RubbleView>,
    softs: BTreeMap<u32, SoftView>,
    /// Trames arrivées avant l'objet qu'elles décrivent, avec leur attente (s) : les
    /// composants voyagent par un autre chemin.
    early: Vec<(Frame, f32)>,
}

impl DestructionReceiver {
    /// Client, après `NetClient::sync_world` : lit les trames et met à jour `RubbleShards`,
    /// `SoftShape` et le décor solide du monde miroir. `dt` : temps depuis la dernière image.
    pub fn update(&mut self, net: &mut NetClient, world: &mut World, dt: f32) {
        let frames = net.drain_frames_of(FRAME_KIND);
        world.init_resource::<SmoothMotion>();
        let known: BTreeMap<u32, Entity> = net.mirror_entities().collect();
        self.follow(world, &known);
        // Ce qui est déjà là vieillit d'abord : l'âge d'une trame reçue compte déjà `dt`.
        for view in self.rubbles.values_mut() {
            for s in &mut view.shards {
                s.age += dt;
            }
        }
        for view in self.softs.values_mut() {
            view.age += dt;
        }
        for (frame, wait) in std::mem::take(&mut self.early) {
            self.read(frame, wait + dt);
        }
        for bytes in frames {
            match Frame::decode(&bytes) {
                Some(frame) => {
                    let (Frame::Shards(ShardFrame { tick, .. })
                    | Frame::Soft(SoftFrame { tick, .. })) = &frame;
                    let age = net.age_of(*tick) as f32;
                    self.read(frame, age.min(EARLY.0 * 0.5));
                }
                None => eprintln!("réseau : trame de morceaux illisible ignorée"),
            }
        }
        self.show(world, &known, dt);
    }

    /// Applique une trame partie il y a `wait` secondes, ou la garde pour plus tard.
    fn read(&mut self, frame: Frame, wait: f32) {
        let ready = match &frame {
            Frame::Shards(f) => self
                .rubbles
                .get(&f.net_id)
                .is_some_and(|v| v.epoch == f.epoch),
            Frame::Soft(f) => self
                .softs
                .get(&f.net_id)
                .is_some_and(|v| v.skin.len() == f.points.len()),
        };
        match frame {
            Frame::Shards(f) if ready => self.shards(f, wait),
            Frame::Soft(f) if ready => self.soft(f, wait),
            frame if wait < EARLY.0 && self.early.len() < EARLY.1 => {
                self.early.push((frame, wait));
            }
            _ => {}
        }
    }

    /// Aligne les vues sur les entités connues.
    fn follow(&mut self, world: &mut World, known: &BTreeMap<u32, Entity>) {
        self.rubbles.retain(|id, _| {
            let entity = known.get(id).copied();
            let broken = entity.is_some_and(|e| world.get::<Rubble>(e).is_some());
            // Réparé : ses morceaux ne sont plus ni solides ni visibles.
            if let Some(e) = entity.filter(|_| !broken) {
                if let Some(mut physics) = world.get_resource_mut::<Physics3d>() {
                    physics.remove_statics(e);
                }
                world.entity_mut(e).remove::<RubbleShards>();
            }
            broken
        });
        self.softs.retain(|id, view| {
            known
                .get(id)
                .is_some_and(|e| world.get::<SoftBody>(*e) == Some(&view.body))
        });
        for (id, entity) in known {
            if let Some(rubble) = world.get::<Rubble>(*entity) {
                let epoch = epoch_of(rubble);
                if self.rubbles.get(id).is_some_and(|v| v.epoch == epoch) {
                    continue;
                }
                let pattern = Pattern::new(rubble);
                let n = pattern.shards.len();
                let still = Shown {
                    news: ShardNews::Held,
                    tick: 0,
                    age: 0.0,
                    lag: (Vec3::ZERO, Quat::IDENTITY),
                };
                self.rubbles.insert(
                    *id,
                    RubbleView {
                        epoch,
                        drag: drags(&pattern, rubble, 9.81),
                        pattern,
                        gravity: 9.81,
                        shards: vec![still; n],
                        solid: vec![false; n],
                        dirty: true,
                    },
                );
                // Les morceaux d'une cassure précédente n'ont plus lieu d'être.
                if let Some(mut physics) = world.get_resource_mut::<Physics3d>() {
                    physics.remove_statics(*entity);
                }
            } else if let Some(body) = world.get::<SoftBody>(*entity)
                && !self.softs.contains_key(id)
            {
                let scale = world
                    .get::<Transform3d>(*entity)
                    .map_or(Vec3::ONE, |t| t.scale);
                let mesh = SoftMesh::new(body, scale);
                self.softs.insert(
                    *id,
                    SoftView {
                        skin: mesh.skin(),
                        mesh,
                        body: body.clone(),
                        frame: None,
                        age: 0.0,
                    },
                );
            }
        }
    }

    fn shards(&mut self, frame: ShardFrame, wait: f32) {
        let Some(view) = self.rubbles.get_mut(&frame.net_id) else {
            return;
        };
        view.gravity = frame.gravity;
        for (i, news) in frame.news {
            let i = usize::from(i);
            let Some(old) = view.shards.get(i).copied() else {
                continue;
            };
            // Le canal rapide peut doubler le canal fiable, ou l'inverse.
            if (frame.tick.wrapping_sub(old.tick) as i32) < 0 {
                continue;
            }
            let drag = if view.gravity > 0.0 {
                view.drag[i]
            } else {
                0.0
            };
            let mut new = Shown {
                news: in_air(news, drag),
                tick: frame.tick,
                age: wait,
                lag: (Vec3::ZERO, Quat::IDENTITY),
            };
            if let (Some((p, q)), Some((at, turn))) =
                (old.pose(view.gravity), new.goal(view.gravity))
                && p.distance(at) < JUMP
            {
                new.lag = (p - at, (q * turn.inverse()).normalize());
            }
            view.shards[i] = new;
            view.dirty = true;
        }
    }

    fn soft(&mut self, frame: SoftFrame, wait: f32) {
        if let Some(view) = self.softs.get_mut(&frame.net_id)
            && view
                .frame
                .as_ref()
                .is_none_or(|old| (frame.tick.wrapping_sub(old.tick) as i32) >= 0)
        {
            view.frame = Some(frame);
            view.age = wait;
        }
    }

    fn show(&mut self, world: &mut World, known: &BTreeMap<u32, Entity>, dt: f32) {
        let fade = (-SMOOTHING * dt).exp();
        for (id, view) in &mut self.rubbles {
            let Some(entity) = known.get(id).copied() else {
                continue;
            };
            let mut moving = false;
            for s in &mut view.shards {
                s.lag.0 *= fade;
                s.lag.1 = Quat::IDENTITY.slerp(s.lag.1, fade);
                moving |= matches!(s.news, ShardNews::Flying(_)) || s.lag.0.length() > 1e-4;
            }
            if !moving && !view.dirty {
                continue;
            }
            let mut shards = RubbleShards::default();
            for (i, s) in view.shards.iter().enumerate() {
                match s.pose(view.gravity) {
                    Some((position, turn)) => shards.loose.push(LooseShard {
                        shard: i as u16,
                        position,
                        rotation: turn.to_array(),
                        velocity: Vec3::ZERO,
                        spin: Vec3::ZERO,
                        resting: matches!(s.news, ShardNews::Resting(..)),
                    }),
                    None if s.news == ShardNews::Gone => shards.gone.push(i as u16),
                    None => {}
                }
            }
            world.entity_mut(entity).insert(shards);
            if view.dirty {
                view.dirty = false;
                solidify(world, entity, view);
            }
        }
        for (id, view) in &mut self.softs {
            let (Some(entity), Some(frame)) = (known.get(id).copied(), &view.frame) else {
                continue;
            };
            let shift = soft_shift(frame.velocity, frame.gravity, 1, view.age);
            let old = world.get::<SoftShape>(entity).map(|s| &s.points);
            let close = 1.0 - fade;
            let center = frame.points.iter().sum::<Vec3>() / frame.points.len().max(1) as f32;
            let shift = shift + rebase(world, entity, center);
            let mut points = vec![center + shift; view.mesh.points.len()];
            for (i, p) in view.skin.iter().zip(&frame.points) {
                let i = *i as usize;
                let goal = *p + shift;
                points[i] = match old.and_then(|o| o.get(i)) {
                    Some(o) if o.distance(goal) < JUMP => {
                        let o = *o + frame.velocity * dt;
                        o + (goal - o) * close
                    }
                    _ => goal,
                };
            }
            let shape = SoftShape {
                points,
                velocities: Vec::new(),
                resting: frame.velocity == Vec3::ZERO && frame.gravity == 0.0,
            };
            world.entity_mut(entity).insert(shape);
        }
    }
}

/// Les points d'un corps mou sont mesurés depuis un point du monde qui change en route
/// ([`SoftShape::points`]) : écart entre celui de la trame, centrée en `center`, et celui du
/// corps tel que ce client le voit.
fn rebase(world: &World, entity: Entity, center: Vec3) -> Vec3 {
    let Some(t) = world.get::<Transform3d>(entity) else {
        return Vec3::ZERO;
    };
    let here = t.seen_from(local_origin(t.position())).translation;
    let away = (here - center).with_y(0.0);
    (away / LOCAL_STEP as f32).round() * LOCAL_STEP as f32
}

/// Morceaux encore en place, solides pour la marche prédite du joueur.
fn solidify(world: &mut World, entity: Entity, view: &mut RubbleView) {
    let Some(frame) = ObjectFrame::of(world, entity) else {
        return;
    };
    let Some(mut physics) = world.get_resource_mut::<Physics3d>() else {
        return;
    };
    for (i, shard) in view.pattern.shards.iter().enumerate() {
        let held = view.shards[i].news == ShardNews::Held;
        if held == view.solid[i] {
            continue;
        }
        view.solid[i] = held;
        if held {
            let mut part = StaticCollider3d::new(
                StaticShape3d::Convex {
                    points: shard.shape.points(),
                },
                frame.place_of(shard.center),
                CollisionLayer::Object,
            );
            part.rotation = frame.rotation;
            let _ = physics.insert_static(entity, i as u64, &part);
        } else {
            physics.remove_static(entity, i as u64);
        }
    }
}
