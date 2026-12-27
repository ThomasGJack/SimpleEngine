//! Internet en miniature : des box, des pertes, des délais et un relais, en temps simulé.
#![allow(dead_code, clippy::unwrap_used, clippy::large_enum_variant)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use se_invite::crypto::KeyPair;
use se_invite::peer::{Guest, GuestState, Handover, Hop, Host, HostEvent, Posts, Table};
use se_invite::relay::{Place, Relay, RelaySettings};
use se_invite::{Invitation, RoomKind};

pub const STEP: Duration = Duration::from_millis(5);

pub fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Hasard rejouable.
pub struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn chance(&mut self, percent: f64) -> bool {
        (self.next() % 100_000) as f64 / 1_000.0 < percent
    }

    pub fn between(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low + 1)
    }
}

/// Comportement d'une box (RFC 4787).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Laisse entrer tout le monde sur un port ouvert.
    Anyone,
    /// Seulement les adresses déjà contactées.
    KnownAddress,
    /// Seulement les adresses et ports déjà contactés.
    KnownPort,
    /// Un port différent par destinataire (4G, grandes entreprises).
    PerDestination,
}

struct Nat {
    public: Ipv4Addr,
    filter: Filter,
    ports: HashMap<(SocketAddr, Option<SocketAddr>), u16>,
    back: HashMap<u16, SocketAddr>,
    contacted: HashSet<(u16, SocketAddr)>,
    next: u16,
}

impl Nat {
    fn out(&mut self, from: SocketAddr, to: SocketAddr) -> SocketAddr {
        let key = (from, (self.filter == Filter::PerDestination).then_some(to));
        let port = *self.ports.entry(key).or_insert_with(|| {
            self.next = self.next.wrapping_add(7_919).max(1_024);
            self.next
        });
        self.back.insert(port, from);
        self.contacted.insert((port, to));
        SocketAddr::from((self.public, port))
    }

    fn enter(&self, from: SocketAddr, port: u16) -> Option<SocketAddr> {
        let inner = *self.back.get(&port)?;
        let open = match self.filter {
            Filter::Anyone => true,
            Filter::KnownAddress => self
                .contacted
                .iter()
                .any(|(p, to)| *p == port && to.ip() == from.ip()),
            Filter::KnownPort | Filter::PerDestination => self.contacted.contains(&(port, from)),
        };
        open.then_some(inner)
    }
}

/// Les huit réseaux des essais.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    /// Adresse publique, sans box.
    Open,
    /// Box très ouverte.
    FullCone,
    /// Box qui ne laisse entrer que les adresses connues.
    Restricted,
    /// Box courante en France.
    PortRestricted,
    /// Box derrière la box de l'opérateur.
    DoubleNat,
    /// Même maison que l'hôte.
    SameHouse,
    /// 4G ou entreprise : un port par destinataire. Pas de direct possible avec une box courante.
    PerDestination,
    /// Hôtel, école : seul le web passe. Pas de direct possible.
    WebOnly,
}

pub const NETWORKS: [Network; 8] = [
    Network::Open,
    Network::FullCone,
    Network::Restricted,
    Network::PortRestricted,
    Network::DoubleNat,
    Network::SameHouse,
    Network::PerDestination,
    Network::WebOnly,
];

pub enum Player {
    Host(Host),
    Guest(Guest),
}

pub struct Machine {
    pub player: Option<Player>,
    addr: SocketAddr,
    lan: usize,
    nats: Vec<usize>,
    web: bool,
    /// Moitié de l'aller-retour jusqu'au cœur du réseau.
    pub half: u64,
    pub loss: f64,
    pub cut: bool,
    born: Duration,
    /// Octets envoyés et reçus, en-têtes IP et UDP compris.
    pub bytes: u64,
}

enum To {
    Machine(usize, Hop),
    Relay(Place),
}

pub struct World {
    pub now: Duration,
    pub relay: Relay,
    relay_keys: KeyPair,
    relay_from: Duration,
    pub relay_on: bool,
    relay_addr: SocketAddr,
    pub machines: Vec<Machine>,
    nats: Vec<Nat>,
    flying: BTreeMap<(Duration, u64), (To, Vec<u8>)>,
    count: u64,
    pub dice: Dice,
    /// Horloge du relais : il a démarré bien avant.
    pub relay_since: Duration,
    /// Plus aucun paquet direct ne passe.
    pub no_direct: bool,
}

pub fn table(name: &str) -> Table {
    Table {
        kind: RoomKind::Game,
        app: "jeu 1".to_owned(),
        name: name.to_owned(),
        hide_address: false,
        can_host: true,
    }
}

impl World {
    pub fn new(seed: u64) -> Self {
        Self::with(seed, RelaySettings::default())
    }

    pub fn with(seed: u64, settings: RelaySettings) -> Self {
        let relay_keys = KeyPair::random();
        Self {
            now: Duration::ZERO,
            relay: Relay::new(relay_keys.clone(), settings),
            relay_keys,
            relay_from: Duration::ZERO,
            relay_on: true,
            relay_addr: SocketAddr::from(([203, 0, 113, 1], 4_700)),
            machines: Vec::new(),
            nats: Vec::new(),
            flying: BTreeMap::new(),
            count: 0,
            dice: Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            relay_since: Duration::from_secs(5_000),
            no_direct: false,
        }
    }

    fn nat(&mut self, filter: Filter, carrier: bool) -> usize {
        let [high, low] = (self.nats.len() as u16 + 1).to_be_bytes();
        let public = if carrier {
            Ipv4Addr::new(100, 64, high, low)
        } else {
            Ipv4Addr::new(198, 51, high, low)
        };
        let next = self.dice.between(2_000, 60_000) as u16;
        self.nats.push(Nat {
            public,
            filter,
            ports: HashMap::new(),
            back: HashMap::new(),
            contacted: HashSet::new(),
            next,
        });
        self.nats.len() - 1
    }

    /// Branche un joueur. `house` : machine dont il partage la maison.
    pub fn plug(&mut self, player: Player, network: Network, house: usize) -> usize {
        let index = self.machines.len();
        let [high, low] = (index as u16 + 10).to_be_bytes();
        let private = SocketAddr::from(([192, 168, high, low], 50_000));
        let (addr, lan, nats) = match network {
            Network::Open => {
                let addr = SocketAddr::from(([203, 1, high, low], 50_000));
                (addr, 1_000 + index, Vec::new())
            }
            Network::SameHouse => {
                let host = &self.machines[house];
                (private, host.lan, host.nats.clone())
            }
            Network::DoubleNat => {
                let inner = self.nat(Filter::KnownPort, true);
                let outer = self.nat(Filter::KnownPort, false);
                (private, 1_000 + index, vec![inner, outer])
            }
            other => {
                let filter = match other {
                    Network::FullCone => Filter::Anyone,
                    Network::Restricted => Filter::KnownAddress,
                    Network::PerDestination => Filter::PerDestination,
                    _ => Filter::KnownPort,
                };
                (private, 1_000 + index, vec![self.nat(filter, false)])
            }
        };
        let mut player = player;
        let key = self.relay.public();
        match &mut player {
            Player::Host(host) => {
                host.add_relay(key, false);
                host.set_places(vec![addr]);
            }
            Player::Guest(guest) => {
                guest.add_relay(key, false);
                guest.set_places(vec![addr]);
            }
        }
        self.machines.push(Machine {
            player: Some(player),
            addr,
            lan,
            nats,
            web: network == Network::WebOnly,
            half: 10,
            loss: 0.0,
            cut: false,
            born: self.now,
            bytes: 0,
        });
        index
    }

    /// Le relais s'arrête, puis redémarre sans rien savoir (même clé, dans son fichier).
    pub fn restart_relay(&mut self, down: Duration) {
        self.relay_on = false;
        self.run(down);
        let keys = KeyPair::from_secret(self.relay_keys.secret());
        self.relay = Relay::new(keys, RelaySettings::default());
        self.relay_since = Duration::ZERO;
        self.relay_from = self.now;
        self.relay_on = true;
    }

    /// Change la machine de réseau, sans prévenir le jeu (Wi-Fi puis 4G).
    pub fn move_to(&mut self, index: usize, network: Network) {
        let filter = match network {
            Network::PerDestination => Filter::PerDestination,
            _ => Filter::KnownPort,
        };
        let nat = self.nat(filter, false);
        self.machines[index].nats = vec![nat];
        self.machines[index].lan = 2_000 + index;
    }

    /// Heure du relais.
    pub fn relay_clock(&self) -> Duration {
        self.now - self.relay_from + self.relay_since
    }

    pub fn host(&mut self, index: usize) -> &mut Host {
        match &mut self.machines[index].player {
            Some(Player::Host(host)) => host,
            _ => panic!("la machine {index} n'est pas l'hôte"),
        }
    }

    pub fn guest(&mut self, index: usize) -> &mut Guest {
        match &mut self.machines[index].player {
            Some(Player::Guest(guest)) => guest,
            _ => panic!("la machine {index} n'est pas un invité"),
        }
    }

    pub fn state(&mut self, index: usize) -> GuestState {
        self.guest(index).state().clone()
    }

    fn fly(&mut self, delay: u64, to: To, packet: Vec<u8>) {
        let jitter = self.dice.between(0, 4);
        self.count += 1;
        let at = self.now + ms(delay + jitter);
        self.flying.insert((at, self.count), (to, packet));
    }

    fn post(&mut self, index: usize, posts: Posts) {
        for (hop, packet) in posts {
            let machine = &mut self.machines[index];
            machine.bytes += packet.len() as u64 + 28;
            let (loss, half, web, cut) = (machine.loss, machine.half, machine.web, machine.cut);
            if cut || (!web && self.dice.chance(loss)) {
                continue;
            }
            match hop {
                Hop::Relay(_) if web => {
                    // L'UDP n'a pas répondu, la connexion web met une seconde à s'ouvrir.
                    let ip = IpAddr::from([198, 52, 0, 1]);
                    if self.now >= self.machines[index].born + ms(1_000) {
                        // Une perte sur une connexion web devient un retard.
                        let late = if self.dice.chance(loss) { 4 * half } else { 0 };
                        self.fly(half + late, To::Relay(Place::Web(index as u64, ip)), packet);
                    }
                }
                Hop::Relay(_) => {
                    let from = self.leave(index, self.relay_addr);
                    self.fly(half, To::Relay(Place::Udp(from)), packet);
                }
                Hop::Direct(_) if web || self.no_direct => {}
                Hop::Direct(to) => {
                    if let Some((other, from)) = self.cross(index, to) {
                        let half = half + self.machines[other].half;
                        self.fly(half, To::Machine(other, Hop::Direct(from)), packet);
                    }
                }
            }
        }
    }

    fn leave(&mut self, index: usize, to: SocketAddr) -> SocketAddr {
        let mut from = self.machines[index].addr;
        for nat in self.machines[index].nats.clone() {
            from = self.nats[nat].out(from, to);
        }
        from
    }

    /// Où arrive un paquet direct, et de quelle adresse il semble venir.
    fn cross(&mut self, index: usize, to: SocketAddr) -> Option<(usize, SocketAddr)> {
        let lan = self.machines[index].lan;
        let near = |m: &Machine| m.addr == to && (m.lan == lan || m.nats.is_empty());
        if let Some(other) = self.machines.iter().position(near) {
            let near = self.machines[other].lan == lan;
            let from = if near {
                self.machines[index].addr
            } else {
                self.leave(index, to)
            };
            return Some((other, from));
        }
        let from = self.leave(index, to);
        let (mut addr, mut found) = (to, None);
        // De la box extérieure vers l'intérieur.
        while let Some(nat) = self
            .nats
            .iter()
            .find(|nat| IpAddr::V4(nat.public) == addr.ip())
        {
            addr = nat.enter(from, addr.port())?;
            found = Some(addr);
        }
        let last = found?;
        let own = self.machines[index].nats.clone();
        let other = self.machines.iter().position(|m| {
            m.addr == last
                && m.nats
                    .last()
                    .is_some_and(|n| IpAddr::V4(self.nats[*n].public) == to.ip())
        })?;
        // Une box courante ne sait pas se renvoyer un paquet à elle-même.
        (self.machines[other].nats != own).then_some((other, from))
    }

    pub fn step(&mut self) {
        self.now += STEP;
        let now = self.now;
        let relay_now = self.relay_clock();
        let later = self.flying.split_off(&(now, u64::MAX));
        let landed = std::mem::replace(&mut self.flying, later);
        for (to, packet) in landed.into_values() {
            match to {
                To::Relay(place) if self.relay_on => {
                    let mut out = Vec::new();
                    self.relay.receive(place, &packet, relay_now, &mut out);
                    self.relay_posts(out);
                }
                To::Relay(_) => {}
                To::Machine(index, hop) => {
                    let machine = &mut self.machines[index];
                    if machine.cut {
                        continue;
                    }
                    machine.bytes += packet.len() as u64 + 28;
                    let mut out = Vec::new();
                    match &mut machine.player {
                        Some(Player::Host(p)) => p.receive(hop, &packet, now, &mut out),
                        Some(Player::Guest(p)) => p.receive(hop, &packet, now, &mut out),
                        None => {}
                    }
                    self.post(index, out);
                }
            }
        }
        if self.relay_on {
            let mut out = Vec::new();
            self.relay.tick(relay_now, &mut out);
            self.relay_posts(out);
        }
        for index in 0..self.machines.len() {
            let mut out = Vec::new();
            match &mut self.machines[index].player {
                Some(Player::Host(p)) => p.tick(now, &mut out),
                Some(Player::Guest(p)) => p.tick(now, &mut out),
                None => {}
            }
            self.post(index, out);
        }
    }

    fn relay_posts(&mut self, out: Vec<(Place, Vec<u8>)>) {
        for (place, packet) in out {
            let index = match place {
                Place::Web(id, _) => id as usize,
                Place::Udp(to) => {
                    let from = self.relay_addr;
                    match self.back_relay_posts(from, to) {
                        Some(index) => index,
                        None => continue,
                    }
                }
            };
            let machine = &self.machines[index];
            let (half, web, loss) = (machine.half, machine.web, machine.loss);
            let lost = self.dice.chance(loss);
            if lost && !web {
                continue;
            }
            let late = if lost { 4 * half } else { 0 };
            self.fly(half + late, To::Machine(index, Hop::Relay(0)), packet);
        }
    }

    fn back_relay_posts(&self, from: SocketAddr, to: SocketAddr) -> Option<usize> {
        let mut addr = to;
        while let Some(nat) = self
            .nats
            .iter()
            .find(|nat| IpAddr::V4(nat.public) == addr.ip())
        {
            addr = nat.enter(from, addr.port())?;
        }
        self.machines.iter().position(|m| {
            m.addr == addr
                && m.nats
                    .last()
                    .is_none_or(|n| IpAddr::V4(self.nats[*n].public) == to.ip())
        })
    }

    pub fn run(&mut self, time: Duration) {
        let end = self.now + time;
        while self.now < end {
            self.step();
        }
    }

    /// Avance jusqu'à ce que `done` soit vrai. Rend le temps passé.
    pub fn until(
        &mut self,
        limit: Duration,
        mut done: impl FnMut(&mut Self) -> bool,
    ) -> Option<Duration> {
        let start = self.now;
        while self.now - start < limit {
            self.step();
            if done(self) {
                return Some(self.now - start);
            }
        }
        None
    }

    /// Ouvre une partie et rend l'hôte avec son invitation.
    pub fn open(&mut self, network: Network, resume: Option<Handover>) -> (usize, Invitation) {
        let host = Host::new(table("Zoé"), 8, resume);
        let index = self.plug(Player::Host(host), network, 0);
        let took = self.until(ms(5_000), |w| w.host(index).invitation().is_some());
        assert!(took.is_some(), "pas de code");
        let invitation = self.host(index).invitation().unwrap();
        (index, invitation)
    }

    pub fn invite(&mut self, name: &str, invitation: Invitation, network: Network) -> usize {
        self.plug(
            Player::Guest(Guest::new(table(name), invitation)),
            network,
            0,
        )
    }

    pub fn is_open(&mut self, index: usize) -> bool {
        matches!(self.state(index), GuestState::Open(_))
    }

    pub fn send_from_guest(&mut self, index: usize, port: u16, payload: &[u8]) {
        let now = self.now;
        let mut out = Vec::new();
        self.guest(index).send(port, payload, now, &mut out);
        self.post(index, out);
    }

    pub fn send_from_host(&mut self, index: usize, guest: u32, port: u16, payload: &[u8]) {
        let now = self.now;
        let mut out = Vec::new();
        self.host(index).send(guest, port, payload, now, &mut out);
        self.post(index, out);
    }

    pub fn dismiss(&mut self, index: usize, guest: u32) {
        let now = self.now;
        let mut out = Vec::new();
        self.host(index).dismiss(guest, now, &mut out);
        self.post(index, out);
    }

    pub fn events(&mut self, index: usize) -> Vec<HostEvent> {
        let host = self.host(index);
        std::iter::from_fn(|| host.event()).collect()
    }
}
