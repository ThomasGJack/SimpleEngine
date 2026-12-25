//! Sons du monde en ligne : le serveur calcule les contacts, chaque joueur reçoit ceux qu'il
//! peut entendre et refait le son chez lui. Le son lui-même ne voyage jamais.

use std::collections::{BTreeMap, VecDeque};

use glam::Vec3;
use se_ecs::world::World;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(test)]
use super::Support;
use super::play::{reach, reach_of};
use super::{BodySpec, Burst, Explosion, WorldRub, WorldSound, WorldSoundKind, WorldSounds};

/// Sorte des messages « sons du monde ».
pub const WORLD_SOUND_KIND: &str = "world_sound";
/// Débit laissé à ces messages, par joueur (octets par seconde), et avance permise d'un coup.
const BYTES_PER_SEC: f32 = 2048.0;
const BURST: f32 = 2048.0;
/// Écart entre deux nouvelles d'un frottement (s).
const RUB_EVERY: f32 = 0.2;
/// Taille des frottements d'un message et débit qu'ils peuvent prendre : le reste est aux chocs.
/// Les plus forts passent d'abord. Une liste pleine revient toutes les 0,5 s, avant l'oubli.
const RUB_BYTES: f32 = 512.0;
const RUB_BYTES_PER_SEC: f32 = 1024.0;
/// Sans nouvelles, le joueur oublie les frottements après ce délai (s).
const RUB_FORGET: f32 = 0.6;
/// Sons en attente chez le joueur.
const MAX_WAITING: usize = 128;
/// Avance au-delà de laquelle un son n'attend plus son tour (ticks) : horloge recalée.
const FAR_AHEAD: f64 = 40.0;

/// Message d'un tick. Les objets sont rangés à part : une caisse qui rebondit sur le même sol
/// ne s'écrit qu'une fois.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Packet {
    /// Tick du serveur : le joueur voit le monde avec un léger retard, le son l'attend.
    t: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    b: Vec<BodySpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    s: Vec<SmallSound>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    k: Vec<SmallBreak>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    e: Vec<SmallBlast>,
    /// Frottements en cours ; absent si rien n'a changé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    r: Option<Vec<SmallRub>>,
    /// Souffles en cours, lus avec `r`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    j: Vec<SmallJet>,
}

/// Son : pas ou choc, position (cm), objets, vitesse (cm/s), volume (%), niveau (dB), tirage.
#[derive(Debug, Serialize, Deserialize)]
struct SmallSound(bool, [i32; 3], [u8; 2], u32, u16, u8, u8);

/// Casse : position (cm), éclat et objet entier, nombre d'éclats, énergie (mJ), volume (%),
/// niveau (dB), tirage.
#[derive(Debug, Serialize, Deserialize)]
struct SmallBreak([i32; 3], [u8; 2], u16, u32, u16, u8, u8);

/// Explosion : position (cm), énergie (J), volume (%), tirage.
#[derive(Debug, Serialize, Deserialize)]
struct SmallBlast([i32; 3], f32, u16, u8);

/// Frottement : numéro, position (cm), objets, roulement, vitesse (cm/s), appui (N),
/// volume (%), niveau (dB).
#[derive(Debug, Serialize, Deserialize)]
struct SmallRub(u64, [i32; 3], [u8; 2], bool, u32, u32, u16, u8);

/// Souffle : numéro, position (cm), hauteur (Hz), volume (%), niveau (dB).
#[derive(Debug, Serialize, Deserialize)]
struct SmallJet(u64, [i32; 3], u16, u16, u8);

#[allow(clippy::cast_possible_truncation)]
fn cm(position: Vec3) -> [i32; 3] {
    (position * 100.0).round().to_array().map(|v| v as i32)
}

#[allow(clippy::cast_precision_loss)]
fn meters(position: [i32; 3]) -> Vec3 {
    Vec3::from(position.map(|v| v as f32)) / 100.0
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn hundredths(value: f32) -> u32 {
    (value * 100.0).round() as u32
}

impl Packet {
    fn index(&mut self, body: &BodySpec) -> Option<u8> {
        let place = self.b.iter().position(|b| b == body).unwrap_or_else(|| {
            self.b.push(body.clone());
            self.b.len() - 1
        });
        u8::try_from(place).ok()
    }

    fn pair(&mut self, bodies: &[BodySpec; 2]) -> Option<[u8; 2]> {
        Some([self.index(&bodies[0])?, self.index(&bodies[1])?])
    }

    fn bodies(&self, [a, b]: [u8; 2]) -> Option<[BodySpec; 2]> {
        let get = |i: u8| self.b.get(usize::from(i)).cloned();
        Some([get(a)?, get(b)?])
    }

    /// Taille du message (octets JSON).
    fn size(&self) -> f32 {
        size_of_json(self)
    }
}

/// Taille en octets JSON.
#[allow(clippy::cast_precision_loss)]
fn size_of_json<T: Serialize>(value: &T) -> f32 {
    serde_json::to_vec(value).map_or(f32::MAX, |v| v.len() as f32)
}

/// Niveau à l'oreille (dB), ou `None` au-delà de `reach` m.
fn heard(ear: Vec3, position: Vec3, level: f32, reach: f32) -> Option<f32> {
    let away = ear.distance(position);
    (away < reach).then(|| level - 20.0 * away.max(1.0).log10())
}

/// Côté serveur : ce que chaque joueur a déjà reçu.
#[derive(Debug, Default)]
pub struct WorldSoundSender {
    players: BTreeMap<u64, Allowance>,
}

#[derive(Debug)]
struct Allowance {
    bytes: f32,
    rubs_in: f32,
    rubbing: bool,
}

impl WorldSoundSender {
    /// Oublie les joueurs partis.
    pub fn keep_only(&mut self, connected: impl Fn(u64) -> bool) {
        self.players.retain(|id, _| connected(*id));
    }

    /// Message à envoyer au joueur `client` dont l'oreille est en `ear`, une fois par tick.
    /// Les sons les plus forts à son oreille passent d'abord ; le reste est abandonné quand le
    /// débit est épuisé. Une explosion, rare et brève à dire, passe toujours. `None` : rien à
    /// dire.
    pub fn pack(
        &mut self,
        client: u64,
        ear: Vec3,
        tick: u32,
        sounds: &WorldSounds,
        dt: f32,
    ) -> Option<Value> {
        let state = self.players.entry(client).or_insert(Allowance {
            bytes: BURST,
            rubs_in: 0.0,
            rubbing: false,
        });
        state.bytes = (state.bytes + BYTES_PER_SEC * dt).min(BURST);
        state.rubs_in -= dt;
        let mut near: Vec<(f32, &WorldSound)> = sounds
            .this_tick()
            .iter()
            .filter_map(|s| Some((heard(ear, s.position, s.level, reach_of(s))?, s)))
            .collect();
        let blast = |s: &WorldSound| s.kind == WorldSoundKind::Blast;
        near.sort_by(|a, b| blast(b.1).cmp(&blast(a.1)).then(b.0.total_cmp(&a.0)));
        let mut packet = Packet {
            t: tick,
            ..Packet::default()
        };
        for (_, s) in near {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            if blast(s) {
                packet.e.push(SmallBlast(
                    cm(s.position),
                    s.burst.map_or(0.0, |b| b.energy).round(),
                    hundredths(s.volume) as u16,
                    (s.seed % 251) as u8,
                ));
                continue;
            }
            let known = packet.b.len();
            let Some(bodies) = packet.pair(&s.bodies) else {
                break;
            };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            if let Some(burst) = s.burst {
                packet.k.push(SmallBreak(
                    cm(s.position),
                    bodies,
                    burst.pieces.min(u32::from(u16::MAX)) as u16,
                    (burst.energy * 1000.0).round() as u32,
                    hundredths(s.volume) as u16,
                    s.level.round() as u8,
                    (s.seed % 251) as u8,
                ));
                if packet.size() > state.bytes {
                    packet.k.pop();
                    packet.b.truncate(known);
                    break;
                }
                continue;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            packet.s.push(SmallSound(
                s.kind == WorldSoundKind::Step,
                cm(s.position),
                bodies,
                hundredths(s.speed),
                hundredths(s.volume) as u16,
                s.level.round() as u8,
                (s.seed % 251) as u8,
            ));
            if packet.size() > state.bytes {
                packet.s.pop();
                packet.b.truncate(known);
                break;
            }
        }
        if state.rubs_in <= 0.0 {
            let mut near: Vec<(f32, &WorldRub)> = sounds
                .rubs()
                .iter()
                .filter_map(|r| Some((heard(ear, r.position, r.level, reach(r.level))?, r)))
                .collect();
            near.sort_by(|a, b| b.0.total_cmp(&a.0));
            let before = packet.size();
            let mut rubs = Vec::new();
            for (_, r) in near {
                let known = packet.b.len();
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                if r.jet {
                    packet.j.push(SmallJet(
                        r.key,
                        cm(r.position),
                        r.speed.round() as u16,
                        hundredths(r.volume) as u16,
                        r.level.round() as u8,
                    ));
                } else {
                    let Some(bodies) = packet.pair(&r.bodies) else {
                        break;
                    };
                    rubs.push(SmallRub(
                        r.key,
                        cm(r.position),
                        bodies,
                        r.rolling,
                        hundredths(r.speed),
                        r.force.round() as u32,
                        hundredths(r.volume) as u16,
                        r.level.round() as u8,
                    ));
                }
                if packet.size() + size_of_json(&rubs) - before > RUB_BYTES {
                    if r.jet {
                        packet.j.pop();
                    } else {
                        rubs.pop();
                        packet.b.truncate(known);
                    }
                    break;
                }
            }
            let taken = packet.size() + size_of_json(&rubs) - before;
            state.rubs_in = RUB_EVERY.max(taken / RUB_BYTES_PER_SEC);
            // La liste vide n'est envoyée qu'une fois, pour arrêter les boucles.
            let heard = !rubs.is_empty() || !packet.j.is_empty();
            if heard || state.rubbing {
                state.rubbing = heard;
                packet.r = Some(rubs);
            }
        }
        if packet.s.is_empty() && packet.k.is_empty() && packet.e.is_empty() && packet.r.is_none() {
            return None;
        }
        // Au pire une seconde de silence des chocs, après une rafale d'explosions.
        state.bytes = (state.bytes - packet.size()).max(-BURST);
        serde_json::to_value(packet).ok()
    }
}

/// Côté joueur : sons reçus, joués quand l'image montre le même instant.
#[derive(Debug, Default)]
pub struct WorldSoundFeed {
    waiting: VecDeque<(u32, WorldSound)>,
    rubs: Option<(u32, Vec<WorldRub>)>,
    silent: f32,
}

impl WorldSoundFeed {
    /// Range un message du serveur.
    ///
    /// # Errors
    /// Message illisible, valeur impossible ou objet absent de sa liste.
    pub fn receive(&mut self, payload: Value) -> Result<(), String> {
        let packet: Packet = serde_json::from_value(payload)
            .map_err(|e| format!("sons du monde illisibles : {e}"))?;
        let sane = |b: &BodySpec| {
            let size = b.outline.volume();
            size.is_finite() && size > 0.0 && b.mass.is_none_or(|m| m.is_finite() && m > 0.0)
        };
        if let Some(bad) = packet.b.iter().find(|b| !sane(b)) {
            return Err(format!("sons du monde : objet impossible ({bad:?})"));
        }
        let missing = |bodies: [u8; 2]| {
            format!(
                "sons du monde : objets {bodies:?} absents, {} reçus",
                packet.b.len()
            )
        };
        #[allow(clippy::cast_precision_loss)]
        let part = |v: u32| v as f32 / 100.0;
        for SmallSound(step, position, bodies, speed, volume, level, seed) in &packet.s {
            self.waiting.push_back((
                packet.t,
                WorldSound {
                    kind: if *step {
                        WorldSoundKind::Step
                    } else {
                        WorldSoundKind::Impact
                    },
                    position: meters(*position),
                    bodies: packet.bodies(*bodies).ok_or_else(|| missing(*bodies))?,
                    speed: part(*speed),
                    volume: part(u32::from(*volume)),
                    level: f32::from(*level),
                    seed: u32::from(*seed),
                    source: None,
                    burst: None,
                    facing: None,
                },
            ));
        }
        for SmallBreak(position, bodies, pieces, energy, volume, level, seed) in &packet.k {
            #[allow(clippy::cast_precision_loss)]
            let energy = *energy as f32 / 1000.0;
            self.waiting.push_back((
                packet.t,
                WorldSound {
                    kind: WorldSoundKind::Break,
                    position: meters(*position),
                    bodies: packet.bodies(*bodies).ok_or_else(|| missing(*bodies))?,
                    speed: 0.0,
                    volume: part(u32::from(*volume)),
                    level: f32::from(*level),
                    seed: u32::from(*seed),
                    source: None,
                    burst: Some(Burst {
                        pieces: u32::from(*pieces),
                        energy,
                    }),
                    facing: None,
                },
            ));
        }
        for SmallBlast(position, energy, volume, seed) in &packet.e {
            if !energy.is_finite() || *energy < 0.0 {
                return Err(format!("sons du monde : énergie impossible ({energy} J)"));
            }
            let explosion = Explosion {
                position: meters(*position),
                energy: *energy,
                source: None,
            };
            let sound = WorldSound {
                volume: part(u32::from(*volume)),
                ..explosion.sound(u32::from(*seed))
            };
            self.waiting.push_back((packet.t, sound));
        }
        let extra = self.waiting.len().saturating_sub(MAX_WAITING);
        self.waiting.drain(..extra);
        if let Some(rubs) = &packet.r {
            let mut rubs = rubs
                .iter()
                .map(|r| {
                    let SmallRub(key, position, bodies, rolling, speed, force, volume, level) = r;
                    #[allow(clippy::cast_precision_loss)]
                    Ok(WorldRub {
                        key: *key,
                        position: meters(*position),
                        bodies: packet.bodies(*bodies).ok_or_else(|| missing(*bodies))?,
                        rolling: *rolling,
                        jet: false,
                        speed: part(*speed),
                        force: *force as f32,
                        volume: part(u32::from(*volume)),
                        level: f32::from(*level),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            for SmallJet(key, position, hz, volume, level) in &packet.j {
                rubs.push(WorldRub {
                    volume: part(u32::from(*volume)),
                    ..WorldRub::jet(*key, meters(*position), f32::from(*hz), f32::from(*level))
                });
            }
            self.rubs = Some((packet.t, rubs));
        }
        Ok(())
    }

    /// Remet au monde affiché les sons dont le tick est arrivé à l'écran (`shown`).
    pub fn release(&mut self, world: &mut World, shown: Option<f64>, dt: f32) {
        let due = |tick: u32| {
            shown.is_none_or(|now| {
                let ahead = f64::from(tick) - now;
                ahead <= 0.0 || ahead > FAR_AHEAD
            })
        };
        self.silent += dt;
        let mut sounds = world.get_resource_or_insert_with(WorldSounds::default);
        while self.waiting.front().is_some_and(|(tick, _)| due(*tick)) {
            if let Some((_, sound)) = self.waiting.pop_front() {
                sounds.push(sound);
            }
        }
        if self.rubs.as_ref().is_some_and(|(tick, _)| due(*tick)) {
            if let Some((_, rubs)) = self.rubs.take() {
                sounds.set_rubs(rubs);
                self.silent = 0.0;
            }
        } else if self.silent > RUB_FORGET && !sounds.rubs().is_empty() {
            sounds.set_rubs(Vec::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contact::Outline;

    fn body(material: &str, mass: Option<f32>) -> BodySpec {
        BodySpec {
            material: material.to_owned(),
            outline: Outline::Box(Vec3::splat(0.5)),
            mass,
            wall: None,
            support: Support::Free,
            fill: 0.0,
        }
    }

    fn crash(position: Vec3, level: f32) -> WorldSound {
        WorldSound {
            kind: WorldSoundKind::Impact,
            position,
            bodies: [body("oak", Some(12.0)), body("steel", None)],
            speed: 4.43,
            volume: 1.0,
            level,
            seed: 7,
            source: None,
            burst: None,
            facing: None,
        }
    }

    fn rub() -> WorldRub {
        WorldRub {
            key: u64::MAX - 5,
            position: Vec3::X,
            bodies: [body("oak", Some(12.0)), body("steel", None)],
            rolling: false,
            jet: false,
            speed: 1.5,
            force: 118.0,
            volume: 1.0,
            level: 70.0,
        }
    }

    #[test]
    fn player_hears_the_same_sound_when_the_picture_reaches_it() {
        let mut server = WorldSounds::default();
        server.push(crash(Vec3::new(1.234, 0.0, -3.0), 95.0));
        let hiss = WorldRub::jet(9, Vec3::Y, 4000.0, 95.0);
        server.set_rubs(vec![rub(), hiss]);
        let mut sender = WorldSoundSender::default();
        let message = sender.pack(1, Vec3::ZERO, 100, &server, 0.05).unwrap();
        assert!(message.to_string().len() < 400, "{message}");

        let mut world = World::new();
        let mut feed = WorldSoundFeed::default();
        feed.receive(message).unwrap();
        feed.release(&mut world, Some(98.0), 0.016);
        assert!(!world.resource::<WorldSounds>().is_audible());
        feed.release(&mut world, Some(100.1), 0.016);
        let mut heard = world.resource_mut::<WorldSounds>();
        let sound = heard.take().remove(0);
        assert_eq!(sound.bodies, server.this_tick()[0].bodies);
        assert!((sound.speed - 4.43).abs() < 0.01);
        assert!(sound.position.distance(Vec3::new(1.234, 0.0, -3.0)) < 0.01);
        assert_eq!(heard.rubs(), server.rubs());
        // Serveur muet : le frottement s'arrête de lui-même.
        feed.release(&mut world, Some(120.0), 1.0);
        assert!(world.resource::<WorldSounds>().rubs().is_empty());
    }

    #[test]
    fn a_breaking_window_travels_too() {
        let mut server = WorldSounds::default();
        let pane = WorldSound {
            kind: WorldSoundKind::Break,
            speed: 0.0,
            burst: Some(Burst {
                pieces: 40,
                energy: 6.5,
            }),
            ..crash(Vec3::X, 101.0)
        };
        server.push(pane.clone());
        let message = WorldSoundSender::default()
            .pack(1, Vec3::ZERO, 3, &server, 0.05)
            .unwrap();
        let mut feed = WorldSoundFeed::default();
        feed.receive(message).unwrap();
        let mut world = World::new();
        feed.release(&mut world, None, 0.016);
        assert_eq!(world.resource_mut::<WorldSounds>().take(), [pane]);
    }

    #[test]
    fn far_sounds_are_not_sent_and_a_stopped_rub_is_told_once() {
        let mut server = WorldSounds::default();
        server.push(crash(Vec3::X * 60.0, 45.0));
        let mut sender = WorldSoundSender::default();
        assert!(sender.pack(1, Vec3::ZERO, 1, &server, 0.05).is_none());
        server.set_rubs(vec![rub()]);
        assert!(sender.pack(1, Vec3::ZERO, 5, &server, 0.25).is_some());
        server.set_rubs(Vec::new());
        assert!(sender.pack(1, Vec3::ZERO, 10, &server, 0.25).is_some());
        assert!(sender.pack(1, Vec3::ZERO, 15, &server, 0.25).is_none());
    }

    #[test]
    fn a_landslide_stays_within_its_bandwidth_and_keeps_the_loudest() {
        let mut sender = WorldSoundSender::default();
        let mut bytes = 0;
        for tick in 0..200 {
            let mut server = WorldSounds::default();
            for i in 0..16_u8 {
                let mut sound = crash(Vec3::X * f32::from(i), 80.0);
                sound.bodies[0].mass = Some(1.0 + f32::from(i));
                server.push(sound);
            }
            if let Some(message) = sender.pack(1, Vec3::ZERO, tick, &server, 0.05) {
                bytes += message.to_string().len();
                assert_eq!(message["s"][0][1][0], 0, "le plus proche d'abord");
            }
        }
        // 10 s de jeu, plus l'avance permise au départ.
        assert!(bytes <= 11 * 2048, "{bytes} octets");
    }

    #[test]
    fn an_explosion_is_heard_in_the_middle_of_a_landslide() {
        let mut sender = WorldSoundSender::default();
        for tick in 0..100 {
            let mut server = WorldSounds::default();
            for i in 0..16_u8 {
                let mut sound = crash(Vec3::X * f32::from(i), 100.0);
                sound.bodies[0].mass = Some(1.0 + f32::from(i));
                server.push(sound);
            }
            let explodes = tick % 10 == 9;
            if explodes {
                let far = Explosion {
                    position: Vec3::X * 400.0,
                    energy: 4.2e6,
                    source: None,
                };
                server.push(far.sound(3));
            }
            let message = sender.pack(1, Vec3::ZERO, tick, &server, 0.05);
            let told = message.is_some_and(|m| m.get("e").is_some());
            assert_eq!(told, explodes, "tick {tick}");
        }
    }

    #[test]
    fn sliding_crates_do_not_silence_the_knocks() {
        let mut sender = WorldSoundSender::default();
        let (mut bytes, mut told, mut last_rub) = (0, 0, 0);
        for tick in 0..400 {
            let mut server = WorldSounds::default();
            let rubs = (0..8_u8).map(|i| {
                let mut r = rub();
                r.key = u64::MAX - u64::from(i);
                r.position = Vec3::X * f32::from(i);
                r.bodies[0].mass = Some(12.5 + f32::from(i));
                r
            });
            server.set_rubs(rubs.collect());
            if tick % 20 == 19 {
                server.push(crash(Vec3::X, 80.0));
            }
            if let Some(message) = sender.pack(1, Vec3::ZERO, tick, &server, 0.05) {
                bytes += message.to_string().len();
                told += usize::from(message.get("s").is_some());
                if message.get("r").is_some() {
                    // Le joueur n'oublie jamais un frottement qui dure.
                    assert!(tick - last_rub <= 11, "{} ticks", tick - last_rub);
                    last_rub = tick;
                }
            }
        }
        assert_eq!(told, 20, "chocs entendus");
        assert!(bytes <= 21 * 2048, "{bytes} octets");
    }

    #[test]
    fn hostile_messages_are_refused() {
        let mut feed = WorldSoundFeed::default();
        for bad in [
            serde_json::json!([]),
            serde_json::json!({"t": 1, "s": [[false, [0, 0, 0], [0, 9], 1, 1, 1, 1]]}),
            serde_json::json!({"t": 1, "b": [{"material": "oak", "outline": {"ball": -1.0}}]}),
        ] {
            assert!(feed.receive(bad).is_err());
        }
    }
}
