//! Sols meubles partagés avec les joueurs.
//!
//! Le serveur seul creuse, tasse et fait glisser. Chaque joueur refait le sol de départ à partir de
//! [`LooseGround`], puis reçoit les carreaux qui ont changé, les plus proches d'abord, dans la
//! limite du débit. Un carreau n'est arrondi qu'une fois : tous les joueurs voient le même.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::{DVec3, IVec2, Vec2};
use se_core::FixedStep;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{LooseGround, Transform3d};
use se_net::{NetClient, NetId, NetServer};

use crate::bed::{Bed, Stack, TILE};
use crate::field::{GroundBed, columns, keep_beds};

/// Sorte de trame réseau.
const FRAME_KIND: u8 = 176;
/// Débit par défaut, par joueur (octets/s).
pub const RATE: f32 = 6.0 * 1024.0;
/// Réserve de débit (s).
const RESERVE: f32 = 2.0;
/// Un joueur est servi un tick sur quatre.
const TURNS: u32 = 4;
/// Octets d'une trame, pour tenir dans un paquet.
const PACKET: usize = 1100;
/// Un carreau plus loin que cela attend que le joueur approche (m).
const REACH: f32 = 250.0;
const SIDE: usize = (TILE * TILE) as usize;
/// Arrondis : épaisseur (m), tassement (‰) et enfoncement (dixièmes de mm).
const DEEP: f32 = 1e-3;
const TIGHT: i32 = 16;
const SUNK: i32 = 40;

/// Carreau arrondi : ce que voient tous les joueurs.
#[derive(Debug, Clone, PartialEq)]
struct Rounded([[i32; 3]; SIDE]);

impl Rounded {
    const EMPTY: Self = Self([[0; 3]; SIDE]);

    fn of(bed: &Bed, tile: IVec2) -> Self {
        let mut out = Self::EMPTY;
        for (value, c) in out.0.iter_mut().zip(columns(IVec2::splat(TILE))) {
            if let Some(s) = bed.stack(tile * TILE + c) {
                *value = round(s);
            }
        }
        out
    }

    fn apply(&self, bed: &mut Bed, tile: IVec2) {
        for (value, c) in self.0.iter().zip(columns(IVec2::splat(TILE))) {
            let c = tile * TILE + c;
            // Une colonne déjà juste garde sa valeur exacte.
            if bed.stack(c).is_some_and(|s| round(s) != *value) {
                bed.set(c, exact(*value));
            }
        }
    }

    /// Différence avec `from`, ou avec la colonne d'avant quand on ne sait rien.
    fn write(&self, from: Option<&Self>, out: &mut Vec<u8>) {
        let mut quiet = 0;
        for channel in 0..3 {
            let mut before = 0;
            for i in 0..SIDE {
                let now = self.0[i][channel];
                let guess = from.map_or(before, |f| f.0[i][channel]);
                before = now;
                if now == guess {
                    quiet += 1;
                    continue;
                }
                put(out, quiet);
                put(out, now - guess);
                quiet = 0;
            }
        }
        put(out, quiet);
    }

    fn read(from: Option<&Self>, bytes: &mut &[u8]) -> Option<Self> {
        let mut out = Self::EMPTY;
        let mut quiet = take(bytes)?;
        for channel in 0..3 {
            let mut before = 0;
            for i in 0..SIDE {
                let guess = from.map_or(before, |f| f.0[i][channel]);
                let now = if quiet > 0 {
                    quiet -= 1;
                    guess
                } else {
                    let now = guess.checked_add(take(bytes)?)?;
                    quiet = take(bytes)?;
                    now
                };
                out.0[i][channel] = now;
                before = now;
            }
        }
        (quiet == 0).then_some(out)
    }
}

fn round(s: Stack) -> [i32; 3] {
    [
        (s.deep() / DEEP).round() as i32,
        (i32::from(s.tight) - 1000) / TIGHT,
        i32::from(s.sunk) / SUNK,
    ]
}

fn exact([deep, tight, sunk]: [i32; 3]) -> Stack {
    let small = |v: i32| v.clamp(0, i32::from(u16::MAX)) as u16;
    let tight = small(1000 + tight * TIGHT).max(1000);
    Stack::packed(deep.max(0) as f32 * DEEP, tight, small(sunk * SUNK))
}

fn put(out: &mut Vec<u8>, value: i32) {
    let mut v = ((value << 1) ^ (value >> 31)) as u32;
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn take(bytes: &mut &[u8]) -> Option<i32> {
    let mut v = 0_u32;
    for shift in (0..35).step_by(7) {
        let (first, rest) = bytes.split_first()?;
        *bytes = rest;
        v |= u32::from(first & 0x7f).checked_shl(shift)?;
        if first & 0x80 == 0 {
            return Some((v >> 1) as i32 ^ -((v & 1) as i32));
        }
    }
    None
}

/// Une nouvelle : oublie un sol, ou un carreau.
const RESET: u8 = 0;
const FRESH: u8 = 1;
const CHANGE: u8 = 2;

/// Carreau publié.
#[derive(Clone)]
struct Tile {
    revision: u64,
    /// `None` : comme au départ, le joueur le connaît déjà.
    state: Option<Arc<Rounded>>,
}

struct Published {
    entity: Entity,
    made_of: LooseGround,
    corner: DVec3,
    side: f32,
    count: IVec2,
    revision: u64,
    tiles: Vec<Tile>,
    /// Carreaux différents du départ.
    changed: Vec<u32>,
    /// Change quand le sol est refait.
    version: u32,
}

#[derive(Default)]
struct Viewer {
    client: Option<u64>,
    allowance: f32,
    grounds: HashMap<u32, Known>,
}

struct Known {
    version: u32,
    tiles: HashMap<u32, (Arc<Rounded>, u32)>,
}

/// Envoi des sols meubles (ressource du serveur).
#[derive(Resource)]
pub struct GroundStream {
    /// Débit permis par joueur (octets/s).
    pub rate: f32,
    grounds: BTreeMap<u32, Published>,
    viewers: BTreeMap<u32, Viewer>,
    bytes: BTreeMap<u32, u64>,
    versions: u32,
}

impl Default for GroundStream {
    fn default() -> Self {
        Self {
            rate: RATE,
            grounds: BTreeMap::new(),
            viewers: BTreeMap::new(),
            bytes: BTreeMap::new(),
            versions: 0,
        }
    }
}

impl GroundStream {
    /// Octets envoyés à chaque joueur depuis son arrivée.
    #[must_use]
    pub fn bytes(&self) -> &BTreeMap<u32, u64> {
        &self.bytes
    }

    fn survey(&mut self, world: &mut World) {
        let mut found = world.query::<(Entity, &NetId, &GroundBed)>();
        let mut seen = Vec::new();
        for (entity, id, bed) in found.iter(world) {
            seen.push(id.0);
            let same = self.grounds.get(&id.0).is_some_and(|p| {
                p.entity == entity && p.corner == bed.corner && p.made_of == *bed.made_of()
            });
            if !same {
                self.versions += 1;
                let count = bed.bed.tiles();
                let unread = Tile {
                    revision: u64::MAX,
                    state: None,
                };
                self.grounds.insert(
                    id.0,
                    Published {
                        entity,
                        made_of: bed.made_of().clone(),
                        corner: bed.corner,
                        side: bed.bed.cell() * TILE as f32,
                        count,
                        revision: u64::MAX,
                        tiles: vec![unread; (count.x * count.y) as usize],
                        changed: Vec::new(),
                        version: self.versions,
                    },
                );
            }
            if let Some(published) = self.grounds.get_mut(&id.0) {
                published.refresh(bed);
            }
        }
        self.grounds.retain(|id, _| seen.contains(id));
    }
}

impl Published {
    /// Relit les carreaux qui ont bougé.
    fn refresh(&mut self, ground: &GroundBed) {
        let bed = &ground.bed;
        if self.revision == bed.revision() {
            return;
        }
        self.revision = bed.revision();
        let due: Vec<(usize, IVec2)> = columns(self.count)
            .enumerate()
            .filter(|(i, t)| self.tiles[*i].revision != bed.tile_revision(*t))
            .collect();
        let read = se_core::par_map(&due, 16, |_, (_, t)| {
            let now = Rounded::of(bed, *t);
            (now != ground.first_tile(*t, round)).then(|| Arc::new(now))
        });
        for ((i, t), state) in due.into_iter().zip(read) {
            let tile = &mut self.tiles[i];
            tile.revision = bed.tile_revision(t);
            // Un carreau revenu à son départ après avoir été montré doit encore se dire.
            let state = state.or_else(|| {
                tile.state
                    .is_some()
                    .then(|| Arc::new(ground.first_tile(t, round)))
            });
            match (&tile.state, state) {
                (Some(old), Some(new)) if **old == *new => {}
                (old, new) => {
                    if old.is_none() && new.is_some() {
                        self.changed.push(i as u32);
                    }
                    tile.state = new;
                }
            }
        }
    }

    fn distance(&self, tile: u32, eye: DVec3) -> f32 {
        let d = eye - self.corner;
        let at = Vec2::new(d.x as f32, d.z as f32);
        let t = IVec2::new(tile as i32 % self.count.x, tile as i32 / self.count.x);
        let low = t.as_vec2() * self.side;
        at.distance(at.clamp(low, low + self.side))
    }
}

impl GroundBed {
    /// Carreau `tile` tel qu'il était au départ.
    fn first_tile(&self, tile: IVec2, round: fn(Stack) -> [i32; 3]) -> Rounded {
        let size = self.bed.size();
        let mut out = Rounded::EMPTY;
        for (value, c) in out.0.iter_mut().zip(columns(IVec2::splat(TILE))) {
            let c = tile * TILE + c;
            if c.cmplt(size).all() {
                *value = round(Stack::fresh(self.first(c)));
            }
        }
        out
    }
}

/// Serveur, juste après `NetServer::send` : envoie à chaque joueur le sol qui a changé.
pub fn send(net: &mut NetServer, world: &mut World) {
    let mut beds = world.query_filtered::<(), With<GroundBed>>();
    let none = beds.iter(world).next().is_none();
    if none && !world.contains_resource::<GroundStream>() {
        return;
    }
    let mut stream = world.remove_resource::<GroundStream>().unwrap_or_default();
    stream.survey(world);
    let tick = net.tick();
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let players = net.viewers_info();
    let GroundStream {
        rate,
        grounds,
        viewers,
        bytes,
        ..
    } = &mut stream;
    viewers.retain(|id, _| players.iter().any(|p| p.net_id == *id));
    bytes.retain(|id, _| players.iter().any(|p| p.net_id == *id));
    let mut sent = false;
    for player in &players {
        let viewer = viewers.entry(player.net_id).or_default();
        if viewer.client != player.client_id {
            *viewer = Viewer {
                client: player.client_id,
                allowance: *rate * RESERVE,
                ..Viewer::default()
            };
        }
        viewer.allowance = (viewer.allowance + *rate * dt).min(*rate * RESERVE);
        if !player.net_id.wrapping_add(tick).is_multiple_of(TURNS) {
            continue;
        }
        let Some(eye) = world
            .get::<Transform3d>(player.entity)
            .map(Transform3d::position)
        else {
            continue;
        };
        let news = viewer.news(grounds, eye, tick);
        let mut frame: Vec<u8> = Vec::new();
        let mut total = 0;
        let mut close = |frame: &mut Vec<u8>| {
            if !frame.is_empty() {
                net.send_frame(player.net_id, true, FRAME_KIND, frame);
                total += frame.len() + 2 + se_net::PACKET_OVERHEAD;
                frame.clear();
            }
        };
        for one in news {
            if !frame.is_empty() && frame.len() + one.len() > PACKET {
                close(&mut frame);
            }
            frame.extend(one);
        }
        close(&mut frame);
        viewer.allowance -= total as f32;
        *bytes.entry(player.net_id).or_default() += total as u64;
        sent |= total > 0;
    }
    if sent {
        net.flush();
    }
    if !none || viewers.values().any(|v| !v.grounds.is_empty()) {
        world.insert_resource(stream);
    }
}

fn head(kind: u8, id: u32) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend(id.to_le_bytes());
    out
}

impl Viewer {
    /// Nouvelles à lui envoyer ce tick, déjà écrites, dans la limite de son débit.
    fn news(&mut self, grounds: &BTreeMap<u32, Published>, eye: DVec3, tick: u32) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        self.grounds.retain(|id, _| grounds.contains_key(id));
        let mut wishes: Vec<(f32, u32, u32)> = Vec::new();
        for (id, ground) in grounds {
            let known = self.grounds.entry(*id).or_insert_with(|| Known {
                version: ground.version,
                tiles: HashMap::new(),
            });
            if known.version != ground.version {
                known.version = ground.version;
                known.tiles.clear();
                out.push(head(RESET, *id));
            }
            for tile in &ground.changed {
                let Some(state) = &ground.tiles[*tile as usize].state else {
                    continue;
                };
                let seen = known.tiles.get(tile);
                if seen.is_some_and(|(s, _)| Arc::ptr_eq(s, state)) {
                    continue;
                }
                let away = ground.distance(*tile, eye);
                let waited = seen.map_or(100, |(_, t)| tick.wrapping_sub(*t));
                if away > REACH || waited < away as u32 / 8 {
                    continue;
                }
                wishes.push((waited as f32 / (away + 3.0), *id, *tile));
            }
        }
        wishes.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut left = self.allowance;
        for (_, id, tile) in wishes {
            if left <= 0.0 {
                break;
            }
            let (Some(ground), Some(known)) = (grounds.get(&id), self.grounds.get_mut(&id)) else {
                continue;
            };
            let Some(state) = &ground.tiles[tile as usize].state else {
                continue;
            };
            let from = known.tiles.get(&tile).map(|(s, _)| s);
            let mut one = head(if from.is_some() { CHANGE } else { FRESH }, id);
            one.extend((tile as i32 % ground.count.x).to_le_bytes());
            one.extend((tile as i32 / ground.count.x).to_le_bytes());
            state.write(from.map(|s| &**s), &mut one);
            known.tiles.insert(tile, (Arc::clone(state), tick));
            left -= one.len() as f32;
            out.push(one);
        }
        out
    }
}

/// Sols reçus du serveur (à garder par le client).
#[derive(Default)]
pub struct GroundReceiver {
    grounds: BTreeMap<u32, Received>,
}

#[derive(Default)]
struct Received {
    tiles: BTreeMap<(i32, i32), Rounded>,
    /// Carreaux pas encore posés.
    fresh: Vec<(i32, i32)>,
    /// Sol sur lequel ils sont posés.
    on: Option<(LooseGround, DVec3)>,
}

/// Sol meuble `id` du monde miroir.
fn mirrored(world: &mut World, id: u32) -> Option<Entity> {
    let mut found = world.query_filtered::<(Entity, &NetId), With<LooseGround>>();
    (found.iter(world).find(|(_, n)| n.0 == id)).map(|(e, _)| e)
}

impl GroundReceiver {
    /// Client, après `NetClient::sync_world` : refait les sols du monde miroir, puis y pose ce qui
    /// a changé.
    pub fn update(&mut self, net: &mut NetClient, world: &mut World) {
        let frames = net.drain_frames_of(FRAME_KIND);
        self.receive(&frames, world);
    }

    /// Comme [`Self::update`], avec des trames déjà lues.
    pub fn receive(&mut self, frames: &[Vec<u8>], world: &mut World) {
        for frame in frames {
            if self.read(frame, world).is_none() {
                eprintln!("réseau : trame de sol meuble illisible ignorée");
            }
        }
        keep_beds(world, None);
        self.lay(world);
    }

    fn read(&mut self, mut bytes: &[u8], world: &mut World) -> Option<()> {
        while let Some((kind, rest)) = bytes.split_first() {
            let (id, rest) = rest.split_first_chunk::<4>()?;
            let id = u32::from_le_bytes(*id);
            bytes = rest;
            if *kind == RESET {
                self.grounds.remove(&id);
                if let Some(entity) = mirrored(world, id) {
                    world.entity_mut(entity).remove::<GroundBed>();
                }
                continue;
            }
            let (x, rest) = bytes.split_first_chunk::<4>()?;
            let (z, rest) = rest.split_first_chunk::<4>()?;
            bytes = rest;
            let key = (i32::from_le_bytes(*x), i32::from_le_bytes(*z));
            let ground = self.grounds.entry(id).or_default();
            let from = match *kind {
                FRESH => None,
                CHANGE => Some(ground.tiles.get(&key)?),
                _ => return None,
            };
            let state = Rounded::read(from, &mut bytes)?;
            ground.tiles.insert(key, state);
            ground.fresh.push(key);
        }
        Some(())
    }

    /// Pose les carreaux reçus ; tous, si le sol vient d'être refait.
    fn lay(&mut self, world: &mut World) {
        self.grounds.retain(|id, ground| {
            let Some(entity) = mirrored(world, *id) else {
                // Le sol n'est pas encore arrivé, ou plus là.
                ground.on = None;
                return true;
            };
            let Some(mut bed) = world.get_mut::<GroundBed>(entity) else {
                ground.on = None;
                return true;
            };
            let on = (bed.made_of().clone(), bed.corner);
            if ground.on.as_ref() != Some(&on) {
                ground.on = Some(on);
                ground.fresh = ground.tiles.keys().copied().collect();
            }
            for key in ground.fresh.drain(..) {
                if let Some(state) = ground.tiles.get(&key) {
                    state.apply(&mut bed.bed, key.into());
                }
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::SoilKind;

    #[test]
    fn a_tile_is_written_and_read_back() {
        let mut bed = GroundBed::new(&LooseGround::new(SoilKind::Snow, [4.0, 4.0]), DVec3::ZERO);
        let tile = IVec2::new(1, 1);
        let first = Rounded::of(&bed.bed, tile);
        assert_eq!(first, bed.first_tile(tile, round));
        bed.bed
            .press(Vec2::splat(1.7), Vec2::splat(2.6), |_| Some(0.15));
        let now = Rounded::of(&bed.bed, tile);
        assert_ne!(first, now);
        for from in [None, Some(&first)] {
            let mut bytes = Vec::new();
            now.write(from, &mut bytes);
            // Au plus trois octets par colonne.
            assert!(bytes.len() < 3 * 256, "{} octets", bytes.len());
            let mut left = bytes.as_slice();
            assert_eq!(Rounded::read(from, &mut left), Some(now.clone()));
            assert!(left.is_empty());
        }
        let mut other = GroundBed::new(bed.made_of(), DVec3::ZERO);
        now.apply(&mut other.bed, tile);
        assert_eq!(Rounded::of(&other.bed, tile), now);
        // Une trame coupée ou folle ne fait rien tomber.
        assert_eq!(Rounded::read(None, &mut [1u8, 2].as_slice()), None);
        assert_eq!(Rounded::read(None, &mut [0xffu8; 9].as_slice()), None);
    }
}
