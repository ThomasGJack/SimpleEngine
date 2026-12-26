//! Liaison chiffrée de moteur à moteur, et choix du chemin : direct dès que possible, relais
//! sinon. Le jeu ne voit pas le changement.
//!
//! La partie s'ouvre toujours par le relais, tout de suite. Pendant ce temps, les deux moteurs
//! s'envoient des essais directs : dès que l'un répond, la partie passe en direct. Si le direct
//! se tait, les paquets partent des deux côtés à la fois, puis par le relais seul. Un paquet
//! arrivé deux fois est jeté par la fenêtre anti-rejeu du chiffrement.

use std::net::SocketAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::LinkSecret;
use crate::arq::Reliable;
use crate::bulk;
use crate::crypto::Channel;
use crate::wire::{DIRECT, Ticket, json};

/// Premier octet d'un paquet entre joueurs.
pub(crate) const ASK: u8 = 1;
pub(crate) const ANSWER: u8 = 2;
pub(crate) const SEALED: u8 = 3;

const DATA: u8 = 0;
const CONTROL: u8 = 1;
const PING: u8 = 2;
const PONG: u8 = 3;
const BULK: u8 = 4;
const BULK_ACK: u8 = 5;

/// Entre deux essais directs.
const PROBE_EVERY: Duration = Duration::from_millis(200);
/// Durée d'une série d'essais.
const PROBE_FOR: Duration = Duration::from_secs(6);
/// Nouvelle série quand la partie reste sur le relais.
const PROBE_AGAIN: Duration = Duration::from_secs(30);
/// Signe de vie en direct (garde aussi la porte ouverte dans les box).
const DIRECT_ALIVE: Duration = Duration::from_millis(250);
/// Signe de vie par le relais.
const RELAY_ALIVE: Duration = Duration::from_secs(1);
/// Direct muet : le relais double chaque paquet.
const DIRECT_DOUBT: Duration = Duration::from_millis(700);
/// Direct abandonné.
const DIRECT_LOST: Duration = Duration::from_secs(5);
/// Débit des gros envois, en octets par seconde.
const DIRECT_RATE: f64 = 2_000_000.0;
const RELAY_RATE: f64 = 100_000.0;
/// Adresses essayées, au plus.
const PLACES: usize = 8;

/// Messages de service entre l'hôte et un invité.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum Between {
    /// Première parole d'un invité : prouve qu'il a la bonne clé.
    Here,
    /// L'hôte doit accepter la demande.
    Waiting,
    /// Invité accepté : de quoi revenir après une coupure.
    Seated {
        pass: Ticket,
        secret: LinkSecret,
        host: String,
    },
    /// Le lien a changé.
    Secret { secret: LinkSecret },
    /// Demande refusée.
    Refused,
    /// Adresses où essayer le direct.
    Places { places: Vec<SocketAddr> },
    /// Rang de cet invité pour reprendre la partie, 0 le premier.
    Heir { rank: u8 },
    /// L'hôte s'en va, un successeur va reprendre.
    Leaving,
    /// La partie s'arrête, ou l'invité s'en va.
    Bye,
}

/// Par où passe un paquet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Road {
    Relay,
    Direct(SocketAddr),
}

/// Contenu lu.
#[derive(Debug, PartialEq)]
pub(crate) enum Read {
    Data(u16, Vec<u8>),
    Messages(Vec<Between>),
    Bulk(Vec<u8>),
}

#[derive(Debug, Clone, Copy)]
struct Direct {
    to: SocketAddr,
    heard: Duration,
}

#[derive(Debug)]
pub(crate) struct Tunnel {
    channel: Channel,
    reliable: Reliable,
    pub(crate) heard: Duration,
    direct: Option<Direct>,
    places: Vec<SocketAddr>,
    probe_from: Duration,
    probed: Option<Duration>,
    pinged: Option<Duration>,
    pub(crate) ping: Option<Duration>,
    giving: Option<bulk::Sender>,
    taking: bulk::Receiver,
    given: u32,
    /// Relais seulement : le joueur ne veut pas que ses amis puissent voir son adresse.
    relay_only: bool,
}

pub(crate) type Wires = Vec<(Road, Vec<u8>)>;

impl Tunnel {
    pub(crate) fn new(channel: Channel, relay_only: bool, now: Duration) -> Self {
        Self {
            channel,
            reliable: Reliable::default(),
            heard: now,
            direct: None,
            places: Vec::new(),
            probe_from: now,
            probed: None,
            pinged: None,
            ping: None,
            giving: None,
            taking: bulk::Receiver::default(),
            given: 0,
            relay_only,
        }
    }

    pub(crate) fn id(&self) -> u32 {
        self.channel.id()
    }

    pub(crate) fn is_direct(&self) -> bool {
        self.direct.is_some()
    }

    fn seal(&mut self, plain: &[u8]) -> Vec<u8> {
        let mut packet = Vec::with_capacity(plain.len() + 30);
        packet.push(SEALED);
        packet.extend_from_slice(&self.id().to_le_bytes());
        let header = [packet[0], packet[1], packet[2], packet[3], packet[4]];
        self.channel.seal(&header, plain, &mut packet);
        packet
    }

    fn to_direct(to: SocketAddr, packet: &[u8], out: &mut Wires) {
        let mut wrapped = Vec::with_capacity(packet.len() + 1);
        wrapped.push(DIRECT);
        wrapped.extend_from_slice(packet);
        out.push((Road::Direct(to), wrapped));
    }

    fn post(&mut self, plain: &[u8], now: Duration, out: &mut Wires) {
        let packet = self.seal(plain);
        if let Some(direct) = self.direct {
            Self::to_direct(direct.to, &packet, out);
            if now.saturating_sub(direct.heard) < DIRECT_DOUBT {
                return;
            }
        }
        out.push((Road::Relay, packet));
    }

    /// Envoie un paquet du jeu.
    pub(crate) fn data(&mut self, port: u16, payload: &[u8], now: Duration, out: &mut Wires) {
        let mut plain = Vec::with_capacity(payload.len() + 3);
        plain.push(DATA);
        plain.extend_from_slice(&port.to_le_bytes());
        plain.extend_from_slice(payload);
        self.post(&plain, now, out);
    }

    pub(crate) fn say(&mut self, message: &Between) {
        self.reliable.send(json(message));
    }

    /// Commence un gros envoi. Refusé tant que le précédent n'est pas arrivé.
    pub(crate) fn give(&mut self, bytes: Vec<u8>) -> bool {
        let free = self.giving.is_none();
        if free {
            let rate = if self.is_direct() {
                DIRECT_RATE
            } else {
                RELAY_RATE
            };
            self.given = self.given.wrapping_add(1);
            self.giving = Some(bulk::Sender::new(self.given, bytes, rate));
        }
        free
    }

    /// Un gros envoi est en route.
    pub(crate) fn is_giving(&self) -> bool {
        self.giving.is_some()
    }

    fn post_kind(&mut self, kind: u8, body: &[u8], now: Duration, out: &mut Wires) {
        let mut plain = Vec::with_capacity(body.len() + 1);
        plain.push(kind);
        plain.extend_from_slice(body);
        self.post(&plain, now, out);
    }

    fn bulk(&mut self, now: Duration, out: &mut Wires) {
        let ping = self.ping.unwrap_or(Duration::from_millis(100));
        let pieces = match &mut self.giving {
            Some(sender) if sender.is_done() => {
                self.giving = None;
                Vec::new()
            }
            Some(sender) => sender.poll(ping, now),
            None => Vec::new(),
        };
        for piece in pieces {
            self.post_kind(BULK, &piece, now, out);
        }
        if let Some(ack) = self.taking.ack(now) {
            self.post_kind(BULK_ACK, &ack, now, out);
        }
    }

    fn time(kind: u8, now: Duration) -> [u8; 5] {
        let t = (now.as_millis() as u32).to_le_bytes();
        [kind, t[0], t[1], t[2], t[3]]
    }

    fn control(&mut self, now: Duration, out: &mut Wires) {
        if let Some(frame) = self.reliable.poll(now) {
            let mut plain = vec![CONTROL];
            plain.extend_from_slice(&frame);
            self.post(&plain, now, out);
        }
    }

    /// Adresses données par l'autre moteur, ou découvertes : on les essaie.
    pub(crate) fn try_places(&mut self, places: &[SocketAddr], now: Duration) {
        if self.relay_only {
            return;
        }
        for place in places.iter().filter(|p| is_reachable(p)) {
            if self.places.len() < PLACES && !self.places.contains(place) {
                self.places.push(*place);
                self.probe_from = now;
            }
        }
    }

    pub(crate) fn tick(&mut self, now: Duration, out: &mut Wires) {
        self.control(now, out);
        self.bulk(now, out);
        if let Some(direct) = self.direct
            && now.saturating_sub(direct.heard) >= DIRECT_LOST
        {
            self.direct = None;
            self.probe_from = now;
        }
        let alive = if self.direct.is_some() {
            DIRECT_ALIVE
        } else {
            RELAY_ALIVE
        };
        if self.pinged.is_none_or(|at| now.saturating_sub(at) >= alive) {
            self.pinged = Some(now);
            self.post(&Self::time(PING, now), now, out);
        }
        if self.direct.is_some() || self.places.is_empty() {
            return;
        }
        let since = now.saturating_sub(self.probe_from);
        if since >= PROBE_AGAIN {
            self.probe_from = now;
        } else if since >= PROBE_FOR {
            return;
        }
        if self
            .probed
            .is_none_or(|at| now.saturating_sub(at) >= PROBE_EVERY)
        {
            self.probed = Some(now);
            let ping = Self::time(PING, now);
            for place in self.places.clone() {
                let packet = self.seal(&ping);
                Self::to_direct(place, &packet, out);
            }
        }
    }

    /// Lit un paquet arrivé par `road`. `None` : faux, déjà lu, ou rien pour l'appelant.
    pub(crate) fn open(
        &mut self,
        road: Road,
        packet: &[u8],
        now: Duration,
        out: &mut Wires,
    ) -> Option<Read> {
        if packet.len() < 5 || packet[1..5] != self.id().to_le_bytes() {
            return None;
        }
        let plain = self.channel.open(&packet[..5], &packet[5..])?;
        self.heard = now;
        if let Road::Direct(from) = road {
            if self.relay_only {
                return None;
            }
            match &mut self.direct {
                Some(direct) if direct.to == from => direct.heard = now,
                _ => self.try_places(&[from], now),
            }
        }
        let (kind, body) = plain.split_first()?;
        match *kind {
            DATA => {
                let (port, payload) = body.split_first_chunk::<2>()?;
                Some(Read::Data(u16::from_le_bytes(*port), payload.to_vec()))
            }
            CONTROL => {
                let messages = self
                    .reliable
                    .receive(body)
                    .iter()
                    .filter_map(|m| serde_json::from_slice(m).ok())
                    .collect();
                self.control(now, out);
                Some(Read::Messages(messages))
            }
            BULK => {
                let whole = self.taking.take(body, now);
                if let Some(ack) = self.taking.ack(now) {
                    self.post_kind(BULK_ACK, &ack, now, out);
                }
                whole.map(Read::Bulk)
            }
            BULK_ACK => {
                if let Some(sender) = &mut self.giving {
                    sender.acked(body);
                }
                None
            }
            PING => {
                let mut pong = plain;
                pong[0] = PONG;
                match road {
                    // La réponse repart par le même chemin : elle prouve qu'il marche dans les
                    // deux sens.
                    Road::Direct(from) => {
                        let packet = self.seal(&pong);
                        Self::to_direct(from, &packet, out);
                    }
                    Road::Relay => {
                        let packet = self.seal(&pong);
                        out.push((Road::Relay, packet));
                    }
                }
                None
            }
            PONG => {
                let sent = u32::from_le_bytes(*body.first_chunk::<4>()?);
                let took = (now.as_millis() as u32).wrapping_sub(sent);
                self.ping = Some(Duration::from_millis(u64::from(took.min(60_000))));
                if let Road::Direct(from) = road
                    && self.direct.is_none()
                {
                    self.direct = Some(Direct {
                        to: from,
                        heard: now,
                    });
                }
                None
            }
            _ => None,
        }
    }
}

/// Une adresse où un autre joueur peut se trouver : jamais ce programme, ni tout un réseau.
pub(crate) fn is_reachable(place: &SocketAddr) -> bool {
    let ip = place.ip().to_canonical();
    let broadcast = matches!(ip, std::net::IpAddr::V4(v4) if v4.is_broadcast());
    place.port() != 0
        && !ip.is_loopback()
        && !ip.is_multicast()
        && !ip.is_unspecified()
        && !broadcast
}
