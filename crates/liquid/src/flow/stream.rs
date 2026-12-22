//! Eau partagée avec les joueurs.
//!
//! Le serveur décide où est l'eau ; il envoie sa surface, fine près du joueur et grossière au
//! loin, seulement là où elle a changé et dans la limite du débit. Chaque carré n'est écrit
//! qu'une fois, quel que soit le nombre de joueurs qui le regardent. Le client glisse d'une
//! surface à la suivante et ajoute seul les détails (rides, écume, éclaboussures).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_core::FixedStep;
use se_ecs::{LiquidTank, Transform3d, Water};
use se_net::{NetClient, NetServer};
use serde::{Deserialize, Serialize};

use super::field::FlowView;
use super::sheet::{FlowSheet, PATCH_SIDE, Patch, PatchKey, read_patch, select};
use super::wire::{FRAME_KIND, News, Rounded, decode, encode, tolerance};
use crate::Basins;

/// Débit par défaut de l'eau, par joueur (octets/s).
pub const RATE: f32 = 8.0 * 1024.0;
/// Réserve de débit (s) : de quoi montrer un lac à qui arrive.
const RESERVE: f32 = 1.0;
/// Un joueur est servi un tick sur quatre : 5 fois par seconde.
const TURNS: u32 = 4;
/// Versions gardées d'un carré, pour n'envoyer qu'une différence à qui a du retard.
const KEPT: usize = 4;
/// Carré que plus personne ne regarde depuis ce temps : oublié (ticks).
const FORGET: u32 = 200;
/// Octets d'une trame, pour tenir dans un paquet.
const PACKET: usize = 1100;
/// Écart visible, par mètre de distance : moins d'un pixel. L'eau arrêtée est toujours exacte.
const SIGHT: f32 = 0.0007;
/// Distance au-delà de laquelle le contenu d'une cuve n'est plus tenu à jour (m).
const TANK_REACH: f32 = 120.0;

type Address = (u16, PatchKey);

/// Entité d'eau annoncée aux clients.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Water(Water),
    Tank(LiquidTank),
    Flow {
        size: [u32; 2],
        cell: f32,
        liquid: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Body {
    id: u16,
    at: Vec3,
    kind: Kind,
}

struct Announced {
    body: Body,
    json: Vec<u8>,
    version: u32,
    view: Option<FlowView>,
}

/// Dernier état publié d'un carré.
struct Published {
    version: u32,
    state: Arc<Rounded>,
    past: VecDeque<(u32, Arc<Rounded>)>,
    /// Somme des écarts d'une version à l'autre (m) : dit combien un joueur en retard se trompe.
    change: f32,
    checked: u32,
    asked: u32,
    /// L'eau ne bougeait plus à la dernière lecture.
    settled: bool,
}

#[derive(Default)]
struct Viewer {
    client: Option<u64>,
    allowance: f32,
    bodies: HashMap<u16, u32>,
    /// Version connue et somme des écarts à ce moment.
    patches: BTreeMap<Address, (u32, f32)>,
}

/// Envoi de l'eau (ressource du serveur).
#[derive(Resource)]
pub struct FlowStream {
    /// Débit permis par joueur (octets/s).
    pub rate: f32,
    numbers: HashMap<Entity, u16>,
    next: u16,
    bodies: BTreeMap<u16, Announced>,
    patches: BTreeMap<Address, Published>,
    viewers: BTreeMap<u32, Viewer>,
    bytes: BTreeMap<u32, u64>,
    versions: u32,
}

impl Default for FlowStream {
    fn default() -> Self {
        Self {
            rate: RATE,
            numbers: HashMap::new(),
            next: 1,
            bodies: BTreeMap::new(),
            patches: BTreeMap::new(),
            viewers: BTreeMap::new(),
            bytes: BTreeMap::new(),
            versions: 0,
        }
    }
}

struct Wish {
    priority: f32,
    news: Told,
}

#[derive(Clone, Copy)]
enum Told {
    Body(u16),
    Patch(Address),
}

impl FlowStream {
    /// Octets envoyés à chaque joueur depuis son arrivée.
    #[must_use]
    pub fn bytes(&self) -> &BTreeMap<u32, u64> {
        &self.bytes
    }

    /// Relève les étendues, lacs et cuves de la scène.
    fn survey(&mut self, world: &mut World) {
        let mut found: Vec<(Entity, Vec3, Kind, Option<FlowView>)> = Vec::new();
        let mut waters = world.query::<(Entity, &Water, &Transform3d)>();
        found.extend(
            waters
                .iter(world)
                .map(|(e, w, t)| (e, t.translation, Kind::Water(w.clone()), None)),
        );
        let mut tanks = world.query::<(Entity, &LiquidTank, &Transform3d)>();
        found.extend(
            tanks
                .iter(world)
                .map(|(e, tank, t)| (e, t.translation, Kind::Tank(tank.clone()), None)),
        );
        if let Some(basins) = world.get_resource::<Basins>() {
            found.extend(basins.views().map(|(entity, liquid, view)| {
                let kind = Kind::Flow {
                    size: view.grid().size(),
                    cell: view.grid().cell(),
                    liquid: liquid.to_owned(),
                };
                (entity, view.origin(), kind, Some(view.clone()))
            }));
        }
        found.sort_by_key(|(e, ..)| *e);
        let mut seen = Vec::with_capacity(found.len());
        for (entity, at, kind, view) in found {
            let id = *self.numbers.entry(entity).or_insert_with(|| {
                while self.bodies.contains_key(&self.next) {
                    self.next = self.next.wrapping_add(1);
                }
                let id = self.next;
                self.next = self.next.wrapping_add(1);
                id
            });
            seen.push(id);
            let body = Body { id, at, kind };
            match self.bodies.get_mut(&id) {
                Some(known) if known.body == body => known.view = view,
                _ => {
                    self.versions += 1;
                    self.patches.retain(|(b, _), _| *b != id);
                    let json = serde_json::to_vec(&body).unwrap_or_default();
                    let version = self.versions;
                    let new = Announced {
                        body,
                        json,
                        version,
                        view,
                    };
                    self.bodies.insert(id, new);
                }
            }
        }
        self.bodies.retain(|id, _| seen.contains(id));
        self.numbers.retain(|_, id| seen.contains(id));
        let bodies = &self.bodies;
        self.patches.retain(|(b, _), _| bodies.contains_key(b));
    }

    /// Relit les carrés demandés qui ont pu changer.
    fn refresh(&mut self, asked: Vec<Address>, tick: u32) {
        let bodies = &self.bodies;
        let due: Vec<Address> = asked
            .into_iter()
            .filter(|(body, key)| {
                let Some(view) = bodies.get(body).and_then(|b| b.view.as_ref()) else {
                    return false;
                };
                self.patches.get(&(*body, *key)).is_none_or(|p| {
                    let period = TURNS << key.level.min(3);
                    tick.wrapping_sub(p.checked) >= period && !(p.settled && !moving(view, *key))
                })
            })
            .collect();
        let read = se_core::par_map(&due, 2, |_, (body, key)| {
            let view = bodies.get(body)?.view.as_ref()?;
            let patch = read_patch(view.grid(), *key);
            let state = patch.map_or_else(Rounded::empty, |p| Rounded::of(&p));
            Some((state, !moving(view, *key)))
        });
        for (address, read) in due.into_iter().zip(read) {
            let Some((state, settled)) = read else {
                continue;
            };
            if let Some(old) = self.patches.get_mut(&address) {
                old.checked = tick;
                let gap = state.gap(&old.state, address.1.level);
                // L'eau qui s'arrête est dite exactement une fois.
                if gap < tolerance(address.1.level) && (gap == 0.0 || !settled) {
                    old.settled = settled;
                    continue;
                }
                old.settled = settled;
                self.versions += 1;
                old.past.push_back((old.version, Arc::clone(&old.state)));
                if old.past.len() > KEPT {
                    old.past.pop_front();
                }
                old.version = self.versions;
                old.change += gap;
                old.state = Arc::new(state);
            } else {
                self.versions += 1;
                let new = Published {
                    version: self.versions,
                    state: Arc::new(state),
                    past: VecDeque::new(),
                    change: 0.0,
                    checked: tick,
                    asked: tick,
                    settled,
                };
                self.patches.insert(address, new);
            }
        }
    }

    /// Ce que `viewer` voit de faux, du plus urgent au moins urgent.
    fn wishes(&self, viewer: &Viewer, eye: Vec3, shown: &[Address]) -> Vec<Wish> {
        let mut out = Vec::new();
        for (id, body) in &self.bodies {
            let known = viewer.bodies.get(id);
            let far =
                matches!(body.body.kind, Kind::Tank(_)) && body.body.at.distance(eye) > TANK_REACH;
            if known != Some(&body.version) && !(known.is_some() && far) {
                let news = Told::Body(*id);
                // Un carré n'a de sens qu'une fois son étendue connue.
                let priority = f32::MAX;
                out.push(Wish { priority, news });
            }
        }
        for address in shown {
            let (Some(patch), Some(body)) =
                (self.patches.get(address), self.bodies.get(&address.0))
            else {
                continue;
            };
            let known = viewer.patches.get(address);
            if known.is_some_and(|k| k.0 == patch.version)
                || (known.is_none() && !patch.state.is_wet())
            {
                continue;
            }
            let away = distance(body, address.1, eye).max(5.0);
            // Une eau jamais vue passe devant tout ce qui bouge déjà.
            let error = known.map_or(100.0, |k| patch.change - k.1);
            if error < away * SIGHT && !patch.settled {
                continue;
            }
            out.push(Wish {
                priority: error / away,
                news: Told::Patch(*address),
            });
        }
        out.sort_by(|a, b| b.priority.total_cmp(&a.priority));
        out
    }
}

fn moving(view: &FlowView, key: PatchKey) -> bool {
    let span = (PATCH_SIDE as u32) << key.level;
    let along = |rank: u16| u32::from(rank) * span..(u32::from(rank) + 1) * span;
    view.grid().is_moving(along(key.x), along(key.z))
}

fn distance(body: &Announced, key: PatchKey, eye: Vec3) -> f32 {
    let Kind::Flow { cell, .. } = &body.body.kind else {
        return 0.0;
    };
    let side = ((PATCH_SIDE as u32) << key.level) as f32 * cell;
    let low = Vec2::new(f32::from(key.x), f32::from(key.z)) * side;
    let eye = Vec2::new(eye.x - body.body.at.x, eye.z - body.body.at.z);
    eye.distance(eye.clamp(low, low + side))
}

/// Serveur, juste après `NetServer::send` : envoie à chaque joueur l'eau qui a changé.
pub fn send(net: &mut NetServer, world: &mut World) {
    let wet = crate::has_liquid(world);
    if !wet && !world.contains_resource::<FlowStream>() {
        return;
    }
    let mut stream = world.remove_resource::<FlowStream>().unwrap_or_default();
    stream.survey(world);
    let tick = net.tick();
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let players = net.viewers_info();
    stream
        .viewers
        .retain(|id, _| players.iter().any(|p| p.net_id == *id));
    stream
        .bytes
        .retain(|id, _| players.iter().any(|p| p.net_id == *id));
    let reserve = stream.rate * RESERVE;
    // Joueurs servis à ce tick, et ce qu'ils doivent voir.
    let mut turn: Vec<(u32, Vec3, Vec<Address>)> = Vec::new();
    for player in &players {
        let viewer = stream.viewers.entry(player.net_id).or_default();
        if viewer.client != player.client_id || viewer.allowance == 0.0 {
            // Nouvelle connexion : ce client ne sait rien.
            *viewer = Viewer {
                client: player.client_id,
                allowance: reserve,
                ..Viewer::default()
            };
        }
        viewer.allowance = (viewer.allowance + stream.rate * dt).min(reserve);
        if !(player.net_id.wrapping_add(tick)).is_multiple_of(TURNS) {
            continue;
        }
        let Some(eye) = world
            .get::<Transform3d>(player.entity)
            .map(|t| t.translation)
        else {
            continue;
        };
        let mut shown = Vec::new();
        for (id, body) in &stream.bodies {
            if let Kind::Flow { size, cell, .. } = &body.body.kind {
                let corner = Vec2::new(eye.x - body.body.at.x, eye.z - body.body.at.z);
                shown.extend(select(*size, *cell, corner).into_iter().map(|k| (*id, k)));
            }
        }
        turn.push((player.net_id, eye, shown));
    }
    let mut asked: Vec<Address> = turn.iter().flat_map(|(.., s)| s.iter().copied()).collect();
    asked.sort_unstable();
    asked.dedup();
    for address in &asked {
        if let Some(patch) = stream.patches.get_mut(address) {
            patch.asked = tick;
        }
    }
    stream.refresh(asked, tick);
    stream
        .patches
        .retain(|_, p| tick.wrapping_sub(p.asked) < FORGET);
    let wishes = se_core::par_map(&turn, 16, |_, (id, eye, shown)| {
        stream
            .viewers
            .get(id)
            .map(|v| stream.wishes(v, *eye, shown))
            .unwrap_or_default()
    });
    let mut written: HashMap<(Address, Option<u32>), Arc<News>> = HashMap::new();
    let mut sent = false;
    for ((id, _, shown), wishes) in turn.into_iter().zip(wishes) {
        let Some(mut viewer) = stream.viewers.remove(&id) else {
            continue;
        };
        let bytes = stream.serve(net, &mut viewer, id, &shown, wishes, &mut written);
        sent |= bytes > 0;
        *stream.bytes.entry(id).or_default() += bytes as u64;
        // Zéro veut dire « jamais servi ».
        viewer.allowance -= bytes as f32;
        if viewer.allowance == 0.0 {
            viewer.allowance = 1.0;
        }
        stream.viewers.insert(id, viewer);
    }
    if sent {
        net.flush();
    }
    if wet || !stream.viewers.values().all(|v| v.bodies.is_empty()) {
        world.insert_resource(stream);
    }
}

/// Trames d'un joueur en cours d'écriture.
struct Outbox<'a> {
    net: &'a mut NetServer,
    id: u32,
    frame: Vec<u8>,
    total: usize,
}

impl Outbox<'_> {
    fn add(&mut self, news: &News) {
        let mut bytes = Vec::new();
        news.write(&mut bytes);
        if !self.frame.is_empty() && self.frame.len() + bytes.len() > PACKET {
            self.close();
        }
        self.frame.extend(bytes);
    }

    fn close(&mut self) {
        if !self.frame.is_empty() {
            self.net.send_frame(self.id, true, FRAME_KIND, &self.frame);
            self.total += self.frame.len() + 2 + se_net::PACKET_OVERHEAD;
            self.frame.clear();
        }
    }
}

impl FlowStream {
    fn serve(
        &self,
        net: &mut NetServer,
        viewer: &mut Viewer,
        id: u32,
        shown: &[Address],
        wishes: Vec<Wish>,
        written: &mut HashMap<(Address, Option<u32>), Arc<News>>,
    ) -> usize {
        let mut out = Outbox {
            net,
            id,
            frame: Vec::new(),
            total: 0,
        };
        let gone: Vec<u16> = viewer
            .bodies
            .keys()
            .filter(|b| !self.bodies.contains_key(b))
            .copied()
            .collect();
        for body in gone {
            viewer.bodies.remove(&body);
            viewer.patches.retain(|(b, _), _| *b != body);
            out.add(&News::Gone(body));
        }
        for wish in wishes {
            if (out.total + out.frame.len()) as f32 >= viewer.allowance {
                // Rien de moins urgent ne passe devant : la suite viendra.
                break;
            }
            match wish.news {
                Told::Body(body) => {
                    if let Some(b) = self.bodies.get(&body) {
                        viewer.bodies.insert(body, b.version);
                        viewer.patches.retain(|(b, _), _| *b != body);
                        out.add(&News::Body(b.json.clone()));
                    }
                }
                Told::Patch(address) => {
                    let Some(patch) = self.patches.get(&address) else {
                        continue;
                    };
                    let (body, key) = address;
                    let base = viewer.patches.get(&address).and_then(|v| {
                        let past = patch.past.iter().find(|(old, _)| *old == v.0)?;
                        Some((past.0, &past.1))
                    });
                    let news = written
                        .entry((address, base.map(|b| b.0)))
                        .or_insert_with(|| {
                            let data = match base {
                                Some((_, from)) => encode(from, &patch.state, false),
                                None => encode(&Rounded::empty(), &patch.state, true),
                            };
                            Arc::new(News::Patch {
                                body,
                                key,
                                fresh: base.is_none(),
                                data,
                            })
                        });
                    viewer
                        .patches
                        .insert(address, (patch.version, patch.change));
                    out.add(news);
                }
            }
        }
        // Un carré remplacé par de plus fins (ou un plus grossier) ne s'efface qu'une fois les
        // remplaçants partis.
        let stale: Vec<Address> = viewer
            .patches
            .keys()
            .filter(|a| !shown.contains(a))
            .filter(|(body, key)| {
                shown
                    .iter()
                    .filter(|(b, k)| b == body && (k.covers(*key) || key.covers(*k)))
                    .all(|a| {
                        viewer.patches.contains_key(a)
                            || self.patches.get(a).is_some_and(|p| !p.state.is_wet())
                    })
            })
            .copied()
            .collect();
        for address in stale {
            viewer.patches.remove(&address);
            let (body, key) = address;
            out.add(&News::Hide { body, key });
        }
        out.close();
        out.total
    }
}

/// Carré reçu : d'où il part, où il va.
struct Moving {
    state: Rounded,
    shown: Arc<Patch>,
    goal: Arc<Patch>,
    /// Temps qui reste pour rejoindre le but (s).
    left: f32,
    /// Temps depuis la dernière nouvelle (s).
    age: f32,
}

struct Received {
    entity: Option<Entity>,
    body: Body,
    patches: BTreeMap<PatchKey, Moving>,
    dirty: bool,
}

/// Eau reçue du serveur (à garder par le client).
#[derive(Default)]
pub struct FlowReceiver {
    bodies: BTreeMap<u16, Received>,
}

impl FlowReceiver {
    /// Client, après `NetClient::sync_world` : lit les trames, tient à jour les étendues, lacs
    /// et cuves du monde miroir, et l'eau où marche le joueur. `dt` : temps depuis la dernière
    /// image.
    pub fn update(&mut self, net: &mut NetClient, world: &mut World, dt: f32) {
        let frames = net.drain_frames_of(FRAME_KIND);
        self.receive(&frames, world, dt);
    }

    /// Comme [`Self::update`], avec des trames déjà lues.
    pub fn receive(&mut self, frames: &[Vec<u8>], world: &mut World, dt: f32) {
        if frames.is_empty() && self.bodies.is_empty() {
            return;
        }
        for frame in frames {
            match News::read_all(frame) {
                Some(news) => news.into_iter().for_each(|n| self.read(n, world)),
                None => eprintln!("réseau : trame d'eau illisible ignorée"),
            }
        }
        for received in self.bodies.values_mut() {
            received.advance(dt);
            received.show(world);
        }
        crate::share_received(world);
    }

    fn read(&mut self, news: News, world: &mut World) {
        match news {
            News::Body(json) => match serde_json::from_slice::<Body>(&json) {
                Ok(body) => {
                    let id = body.id;
                    let old = self.bodies.remove(&id).and_then(|r| r.entity);
                    let entity = place(world, old, &body);
                    let patches = BTreeMap::new();
                    self.bodies.insert(
                        id,
                        Received {
                            entity,
                            body,
                            patches,
                            dirty: true,
                        },
                    );
                }
                Err(e) => eprintln!("réseau : étendue d'eau illisible : {e}"),
            },
            News::Gone(body) => {
                if let Some(entity) = self.bodies.remove(&body).and_then(|r| r.entity) {
                    world.despawn(entity);
                }
            }
            News::Hide { body, key } => {
                if let Some(received) = self.bodies.get_mut(&body) {
                    received.patches.remove(&key);
                    received.dirty = true;
                }
            }
            News::Patch {
                body,
                key,
                fresh,
                data,
            } => {
                if let Some(received) = self.bodies.get_mut(&body) {
                    received.patch(key, fresh, &data);
                }
            }
        }
    }
}

/// Entité du monde miroir pour cette eau. `None` si la scène locale a déjà la même.
fn place(world: &mut World, old: Option<Entity>, body: &Body) -> Option<Entity> {
    let at = Transform3d {
        translation: body.at,
        ..Transform3d::default()
    };
    if let Kind::Water(water) = &body.kind {
        let mut query = world.query::<(Entity, &Water, &Transform3d)>();
        let twin = query.iter(world).any(|(e, w, t)| {
            Some(e) != old && w.size == water.size && t.translation.distance(body.at) < 0.1
        });
        if twin {
            return old.and_then(|e| {
                world.despawn(e);
                None
            });
        }
    }
    let entity = old.unwrap_or_else(|| world.spawn_empty().id());
    let Ok(mut e) = world.get_entity_mut(entity) else {
        return place(world, None, body);
    };
    e.insert(at);
    match &body.kind {
        Kind::Water(water) => e.insert(water.clone()),
        Kind::Tank(tank) => e.insert(tank.clone()),
        Kind::Flow { .. } => e.insert(FlowSheet::default()),
    };
    Some(entity)
}

impl Received {
    fn patch(&mut self, key: PatchKey, fresh: bool, data: &[u8]) {
        let known = self.patches.remove(&key);
        let base = match &known {
            Some(k) if !fresh => k.state.clone(),
            None if !fresh => return,
            _ => Rounded::empty(),
        };
        let Some(state) = decode(&base, data) else {
            eprintln!("réseau : carré d'eau illisible ignoré");
            return;
        };
        self.dirty = true;
        if !state.is_wet() {
            return;
        }
        let goal = Arc::new(state.patch(key));
        let new = match known {
            // Glisser jusqu'à la nouvelle surface, le temps que la suivante arrive.
            Some(k) => Moving {
                // Pas plus que la cadence de ce niveau : glisser plus longtemps, c'est montrer
                // le passé.
                left: k.age.clamp(0.05, 0.2 * f32::from(1_u8 << key.level.min(2))),
                shown: k.shown,
                state,
                goal,
                age: 0.0,
            },
            None => Moving {
                left: 0.0,
                shown: Arc::clone(&goal),
                state,
                goal,
                age: 0.0,
            },
        };
        self.patches.insert(key, new);
    }

    fn advance(&mut self, dt: f32) {
        for patch in self.patches.values_mut() {
            patch.age += dt;
            if Arc::ptr_eq(&patch.shown, &patch.goal) {
                continue;
            }
            self.dirty = true;
            if patch.left <= dt {
                patch.shown = Arc::clone(&patch.goal);
                continue;
            }
            let t = dt / patch.left;
            patch.left -= dt;
            let (goal, shown) = (&patch.goal, Arc::make_mut(&mut patch.shown));
            for i in 0..goal.height.len() {
                // Une case qui se mouille ou s'assèche change tout de suite.
                let same = shown.wet[i] == goal.wet[i];
                let blend = |a: f32, b: f32| if same { a + (b - a) * t } else { b };
                shown.height[i] = blend(shown.height[i], goal.height[i]);
                shown.flow[i] = [0, 1].map(|k| blend(shown.flow[i][k], goal.flow[i][k]));
            }
            shown.wet.copy_from_slice(&goal.wet);
            shown.bed.copy_from_slice(&goal.bed);
        }
    }

    fn show(&mut self, world: &mut World) {
        let (Some(entity), Kind::Flow { size, cell, liquid }) = (self.entity, &self.body.kind)
        else {
            return;
        };
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        // Pendant un changement de finesse, le plus grossier reste seul visible.
        let patches = self
            .patches
            .iter()
            .filter(|(key, _)| {
                !self
                    .patches
                    .keys()
                    .any(|other| other != *key && other.covers(**key))
            })
            .map(|(key, p)| (*key, Arc::clone(&p.shown)))
            .collect();
        let sheet = FlowSheet {
            origin: self.body.at,
            cell: *cell,
            size: *size,
            liquid: liquid.clone(),
            patches,
        };
        if let Ok(mut e) = world.get_entity_mut(entity) {
            e.insert(sheet);
        }
    }
}
