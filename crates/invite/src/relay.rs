//! Le relais : il met en relation par code, transporte les parties qui ne passent pas en direct
//! et désigne le prochain hôte.
//!
//! Ce module ne touche ni au réseau ni à l'horloge : [`crate::service`] lui donne les paquets
//! reçus et envoie ses réponses. Les essais rejouent ainsi des heures en quelques millisecondes.
//!
//! Le relais ne garde rien sur disque, ne lit pas la partie, et ne dit jamais à un joueur
//! l'adresse d'un autre : les joueurs se l'échangent chiffrée, de moteur à moteur.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use crate::InviteCode;
use crate::arq::Reliable;
use crate::crypto::{
    Channel, KeyPair, PublicKey, fingerprint, open_first, random_bytes, seal_first,
};
use crate::limits::{Attempts, Bucket, network_of};
use crate::wire::{
    COOKIE, COOKIE_BYTES, FromRelay, HELLO, HELLO_BYTES, INVITE_VERSION, RELAYED, RoomKind,
    SERVICE, Ticket, ToRelay, WELCOME, json, u32_at,
};

/// Par où un joueur est joint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    /// Paquets UDP.
    Udp(SocketAddr),
    /// Connexion WebSocket (navigateur, réseau qui bloque l'UDP) et adresse d'où elle vient.
    Web(u64, IpAddr),
}

impl Place {
    fn ip(self) -> IpAddr {
        match self {
            Self::Udp(addr) => addr.ip(),
            Self::Web(_, ip) => ip,
        }
    }
}

/// Réglages du relais.
#[derive(Debug, Clone, PartialEq)]
pub struct RelaySettings {
    /// Durée de vie d'un code.
    pub code_life: Duration,
    /// Attente d'un hôte disparu, partie en pause.
    pub pause: Duration,
    /// Liaisons ouvertes, au plus.
    pub links: usize,
    /// Liaisons d'un même réseau, au plus.
    pub links_per_network: usize,
    /// Parties ouvertes d'un même réseau, au plus.
    pub rooms_per_network: usize,
    /// Débit transporté pour un invité, dans chaque sens (octets par seconde).
    pub bytes_per_second: f64,
    /// Avance permise au-delà de ce débit : chargement de la partie, copie pour le successeur.
    pub burst_bytes: f64,
}

impl Default for RelaySettings {
    fn default() -> Self {
        Self {
            code_life: Duration::from_secs(4 * 3_600),
            pause: Duration::from_secs(15 * 60),
            links: 20_000,
            links_per_network: 64,
            rooms_per_network: 16,
            bytes_per_second: 64.0 * 1024.0,
            burst_bytes: 32.0 * 1024.0 * 1024.0,
        }
    }
}

/// Une liaison muette depuis ce délai est coupée.
const LINK_SILENCE: Duration = Duration::from_secs(15);
/// Un hôte muet depuis ce délai est remplacé. Il se signale chaque seconde.
pub const HOST_SILENCE: Duration = Duration::from_millis(3_000);
/// Un successeur désigné a ce délai pour reprendre, sinon on demande au suivant.
const HEIR_TIME: Duration = Duration::from_secs(20);
/// Un invité parti sans prévenir garde sa place ce délai.
const SEAT_KEPT: Duration = Duration::from_secs(60);
/// Demandes en attente de l'accord de l'hôte, au plus.
const ASKING: usize = 4;
/// Après un redémarrage, un hôte peut redemander son ancien code pendant ce délai.
const RECLAIM: Duration = Duration::from_secs(600);
/// Codes périmés qui ne ressortent pas tout de suite.
const RETIRED: usize = 100_000;
/// Un témoin vaut pour la période en cours et la suivante.
const COOKIE_PERIOD: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    None,
    Host(u64),
    Guest(u64, u16),
}

#[derive(Debug)]
struct Link {
    place: Place,
    channel: Channel,
    reliable: Reliable,
    heard: Duration,
    caller: PublicKey,
    /// Bienvenue déjà envoyée, à répéter si elle s'est perdue.
    welcome: Vec<u8>,
    role: Role,
}

#[derive(Debug)]
struct Guest {
    link: Option<u32>,
    left: Duration,
    seat: Ticket,
    seated: bool,
    up: Bucket,
    down: Bucket,
}

#[derive(Debug)]
struct Room {
    code: Option<InviteCode>,
    code_until: Duration,
    kind: RoomKind,
    app: String,
    key: String,
    places: u16,
    host: Option<u32>,
    /// Réseau qui a ouvert la partie.
    network: IpAddr,
    ticket: Ticket,
    epoch: u32,
    guests: HashMap<u16, Guest>,
    next_channel: u16,
    heirs: Vec<u16>,
    /// Sans hôte depuis cet instant.
    lost: Option<Duration>,
    /// Successeur désigné : canal, droit, date limite.
    asked: Option<(u16, Ticket, Duration)>,
    paused_told: bool,
}

/// État du relais, sans aucune donnée de joueur.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct RelayStatus {
    /// Parties ouvertes.
    pub rooms: usize,
    /// Invités dans ces parties.
    pub guests: usize,
    /// Liaisons ouvertes.
    pub links: usize,
    /// Octets de partie transportés depuis le démarrage.
    pub relayed_bytes: u64,
    /// Codes inconnus depuis le démarrage.
    pub wrong_codes: u64,
    /// Changements d'hôte réussis depuis le démarrage.
    pub handovers: u64,
    /// Des codes sont essayés au hasard en ce moment.
    pub alert: bool,
}

/// Paquets à envoyer.
pub type Outgoing = Vec<(Place, Vec<u8>)>;

/// Cœur du relais.
#[derive(Debug)]
pub struct Relay {
    keys: KeyPair,
    settings: RelaySettings,
    cookie_key: [u8; 32],
    links: HashMap<u32, Link>,
    places: HashMap<Place, u32>,
    callers: HashMap<[u8; 32], u32>,
    networks: HashMap<IpAddr, usize>,
    rooms: HashMap<u64, Room>,
    codes: HashMap<InviteCode, u64>,
    retired: VecDeque<InviteCode>,
    retired_set: HashSet<InviteCode>,
    next_room: u64,
    attempts: Attempts,
    status: RelayStatus,
    /// Partie sans internet : l'hôte choisit le code.
    trusts_host: bool,
}

impl Relay {
    /// Relais de clé fixe `keys`.
    #[must_use]
    pub fn new(keys: KeyPair, settings: RelaySettings) -> Self {
        Self {
            keys,
            settings,
            cookie_key: random_bytes(),
            links: HashMap::new(),
            places: HashMap::new(),
            callers: HashMap::new(),
            networks: HashMap::new(),
            rooms: HashMap::new(),
            codes: HashMap::new(),
            retired: VecDeque::new(),
            retired_set: HashSet::new(),
            next_room: 1,
            attempts: Attempts::default(),
            status: RelayStatus::default(),
            trusts_host: false,
        }
    }

    /// Relais embarqué dans une partie sans internet : l'hôte y garde le code de son choix.
    #[must_use]
    pub fn embedded(keys: KeyPair) -> Self {
        Self {
            trusts_host: true,
            ..Self::new(keys, RelaySettings::default())
        }
    }

    /// Clé publique, à mettre dans l'adresse du relais.
    #[must_use]
    pub fn public(&self) -> PublicKey {
        self.keys.public()
    }

    /// Chiffres du relais.
    #[must_use]
    pub fn status(&self, now: Duration) -> RelayStatus {
        RelayStatus {
            rooms: self.rooms.len(),
            guests: self.rooms.values().map(|r| r.guests.len()).sum(),
            links: self.links.len(),
            alert: self.attempts.on_alert(now),
            ..self.status
        }
    }

    /// `true` si `code` ouvre une partie ici (recherche sur le réseau local).
    #[must_use]
    pub fn has(&self, code: InviteCode, now: Duration) -> bool {
        self.codes
            .get(&code)
            .and_then(|id| self.rooms.get(id))
            .is_some_and(|room| room.code_until > now)
    }

    /// Cherche la partie de `code` pour quelqu'un à l'adresse `ip`, en comptant ses erreurs.
    /// Rend la partie, et `true` s'il faut l'accord de l'hôte pour entrer.
    fn look_up(
        &mut self,
        code: InviteCode,
        ip: IpAddr,
        now: Duration,
    ) -> Result<(u64, bool), FromRelay> {
        if let Err(wait) = self.attempts.check(ip, now) {
            let seconds = wait.as_secs_f32().ceil() as u32;
            return Err(FromRelay::Wait { seconds });
        }
        if let Some(room) = self.codes.get(&code).copied()
            && self.has(code, now)
        {
            return Ok((room, self.attempts.on_alert(now)));
        }
        self.attempts.failed(ip, now);
        self.status.wrong_codes += 1;
        Err(FromRelay::Unknown)
    }

    /// Recherche hors liaison, sur le réseau local : mêmes limites que pour entrer. `Some(true)` :
    /// la partie est ici, mais l'hôte devra accepter.
    pub fn seek(&mut self, code: InviteCode, ip: IpAddr, now: Duration) -> Option<bool> {
        self.look_up(code, ip, now).ok().map(|(_, ask)| ask)
    }

    /// Traite un paquet reçu.
    pub fn receive(&mut self, from: Place, packet: &[u8], now: Duration, out: &mut Outgoing) {
        match packet.first() {
            Some(&HELLO) => self.hello(from, packet, now, out),
            Some(&SERVICE) => self.service(from, packet, now, out),
            Some(&RELAYED) => self.relay(from, packet, now, out),
            _ => {}
        }
    }

    fn cookie(&self, from: Place, caller: &[u8], period: u64) -> [u8; COOKIE_BYTES] {
        let place = match from {
            Place::Udp(addr) => addr.to_string(),
            Place::Web(id, _) => format!("web {id}"),
        };
        let parts = [
            &self.cookie_key[..],
            place.as_bytes(),
            caller,
            &period.to_le_bytes(),
        ];
        let print = fingerprint("se-invite 1 temoin", &parts);
        std::array::from_fn(|i| print[i])
    }

    /// Bonjour : clé jetable et témoin. Rien n'est gardé en mémoire tant que le joueur n'a pas
    /// prouvé, en répétant le témoin, qu'il reçoit bien à cette adresse.
    fn hello(&mut self, from: Place, packet: &[u8], now: Duration, out: &mut Outgoing) {
        if packet.len() != HELLO_BYTES {
            return;
        }
        let Some(caller) = packet[2..].first_chunk::<32>() else {
            return;
        };
        let given = &packet[34..34 + COOKIE_BYTES];
        let period = now.as_secs() / COOKIE_PERIOD;
        let good = packet[1] == INVITE_VERSION
            && [period, period.saturating_sub(1)]
                .iter()
                .any(|p| self.cookie(from, caller, *p) == given);
        if !good {
            // Une autre version reçoit un témoin vide : elle sait qu'elle doit se mettre à jour.
            let mut answer = vec![COOKIE, INVITE_VERSION];
            answer.extend_from_slice(&caller[..8]);
            answer.extend_from_slice(&self.cookie(from, caller, period));
            out.push((from, answer));
            return;
        }
        if let Some(link) = self.callers.get(caller).and_then(|id| self.links.get(id)) {
            if link.place == from {
                out.push((from, link.welcome.clone()));
            }
            return;
        }
        if let Some(old) = self.places.get(&from).copied() {
            self.drop_link(old, now);
        }
        let network = network_of(from.ip());
        let used = self.networks.get(&network).copied().unwrap_or(0);
        if self.links.len() >= self.settings.links || used >= self.settings.links_per_network {
            return;
        }
        let caller = PublicKey(*caller);
        let fresh = KeyPair::random();
        let Some(channel) = Channel::callee(&self.keys, &fresh, caller, b"") else {
            return;
        };
        let id = channel.id();
        let seen = match from {
            Place::Udp(addr) => addr.to_string(),
            Place::Web(..) => String::new(),
        };
        let Some(sealed) = seal_first(&fresh, &caller, seen.as_bytes()) else {
            return;
        };
        if self.links.contains_key(&id) {
            return;
        }
        let mut welcome = vec![WELCOME, INVITE_VERSION];
        welcome.extend_from_slice(&caller.0[..8]);
        welcome.extend_from_slice(&fresh.public().0);
        welcome.extend_from_slice(&sealed);
        out.push((from, welcome.clone()));
        *self.networks.entry(network).or_default() += 1;
        self.callers.insert(caller.0, id);
        self.places.insert(from, id);
        self.links.insert(
            id,
            Link {
                place: from,
                channel,
                reliable: Reliable::default(),
                heard: now,
                caller,
                welcome,
                role: Role::None,
            },
        );
    }

    fn service(&mut self, from: Place, packet: &[u8], now: Duration, out: &mut Outgoing) {
        let Some(id) = u32_at(packet, 1) else {
            return;
        };
        let Some(link) = self.links.get_mut(&id) else {
            return;
        };
        let Some(frame) = link.channel.open(&packet[..5], &packet[5..]) else {
            return;
        };
        link.heard = now;
        if link.place != from {
            // Même liaison, autre adresse : le téléphone est passé du Wi-Fi à la 4G.
            let (old, new) = (network_of(link.place.ip()), network_of(from.ip()));
            self.places.remove(&link.place);
            link.place = from;
            self.places.insert(from, id);
            self.release_network(old);
            *self.networks.entry(new).or_default() += 1;
        }
        let messages = match self.links.get_mut(&id) {
            Some(link) => link.reliable.receive(&frame),
            None => return,
        };
        for message in messages {
            if let Ok(message) = serde_json::from_slice::<ToRelay>(&message) {
                self.message(id, message, now);
            }
        }
        // Un message vide demande « toujours là ? ».
        self.flush(id, frame.len() <= 8, now, out);
    }

    /// Transporte un paquet de partie, sans l'ouvrir.
    fn relay(&mut self, from: Place, packet: &[u8], now: Duration, out: &mut Outgoing) {
        let Some(link) = self.places.get(&from).and_then(|id| self.links.get(id)) else {
            return;
        };
        let (Some(channel), role) = (packet.get(1..3), link.role) else {
            return;
        };
        let channel = u16::from_le_bytes([channel[0], channel[1]]);
        let (room, guest_channel, to_host) = match role {
            Role::Host(room) => (room, channel, false),
            Role::Guest(room, own) => (room, own, true),
            Role::None => return,
        };
        let Some(room) = self.rooms.get_mut(&room) else {
            return;
        };
        let Some(guest) = room.guests.get_mut(&guest_channel) else {
            return;
        };
        let bucket = if to_host {
            &mut guest.up
        } else {
            &mut guest.down
        };
        let target = if to_host { room.host } else { guest.link };
        let Some(target) = target.and_then(|id| self.links.get(&id)) else {
            return;
        };
        if !bucket.take(packet.len() as f64, now) {
            return;
        }
        let mut forwarded = packet.to_vec();
        forwarded[1..3].copy_from_slice(&if to_host { guest_channel } else { 0 }.to_le_bytes());
        self.status.relayed_bytes += forwarded.len() as u64;
        out.push((target.place, forwarded));
    }

    fn message(&mut self, id: u32, message: ToRelay, now: Duration) {
        let Some(link) = self.links.get(&id) else {
            return;
        };
        let (role, ip) = (link.role, link.place.ip());
        // Une demande d'ouverture n'a que des champs de taille normale.
        if let ToRelay::Open { app, key, .. } = &message
            && (app.len() > 200 || crate::wire::key_from_hex(key).is_none())
        {
            return;
        }
        match (role, message) {
            (
                Role::None,
                ToRelay::Open {
                    kind,
                    app,
                    key,
                    places,
                    ticket,
                    code,
                },
            ) => {
                let resumed = ticket
                    .as_ref()
                    .is_some_and(|ticket| self.resume(id, ticket, &key, now));
                if resumed {
                    return;
                }
                // Le relais a redémarré : personne ne connaît plus ce droit, le code est libre.
                let code = code.filter(|code| {
                    !self.codes.contains_key(code)
                        && (self.trusts_host || (ticket.is_some() && now < RECLAIM))
                });
                if ticket.is_some() && code.is_none() {
                    self.tell(id, &FromRelay::NotYours);
                    return;
                }
                let network = network_of(ip);
                let open = self.rooms.values().filter(|r| r.network == network);
                if open.count() >= self.settings.rooms_per_network {
                    self.tell(id, &FromRelay::TooManyRooms);
                    return;
                }
                let room = Room {
                    code: None,
                    code_until: now,
                    kind,
                    app,
                    key,
                    places: places.clamp(1, 255),
                    host: Some(id),
                    network,
                    ticket: Ticket::random(),
                    epoch: 0,
                    guests: HashMap::new(),
                    next_channel: 1,
                    heirs: Vec::new(),
                    lost: None,
                    asked: None,
                    paused_told: false,
                };
                let room_id = self.next_room;
                self.next_room += 1;
                self.rooms.insert(room_id, room);
                self.set_role(id, Role::Host(room_id));
                self.give_code(room_id, code, now);
            }
            (Role::None, ToRelay::Join { code, kind, app }) => {
                self.join(id, ip, code, kind, &app, now);
            }
            (Role::None, ToRelay::Return { seat }) => self.come_back(id, &seat),
            (Role::Host(room), message) => self.host_message(id, room, message, now),
            (Role::Guest(room, channel), ToRelay::Leave) => {
                self.set_role(id, Role::None);
                self.remove_guest(room, channel);
            }
            _ => {}
        }
    }

    fn host_message(&mut self, id: u32, room_id: u64, message: ToRelay, now: Duration) {
        let Some(room) = self.rooms.get_mut(&room_id) else {
            return;
        };
        match message {
            ToRelay::Renew { code } => {
                let code = code.filter(|c| self.trusts_host && !self.codes.contains_key(c));
                self.give_code(room_id, code, now);
            }
            ToRelay::Revoke => self.retire_code(room_id),
            ToRelay::Heirs { channels } => room.heirs = channels,
            ToRelay::Leaving => {
                room.host = None;
                room.lost = Some(now);
                self.set_role(id, Role::None);
                self.succeed(room_id, now);
            }
            ToRelay::Seated { channel } => {
                if let Some(guest) = room.guests.get_mut(&channel) {
                    guest.seated = true;
                }
            }
            ToRelay::Dismiss { channel } => {
                if let Some(link) = room.guests.get(&channel).and_then(|g| g.link) {
                    self.tell(link, &FromRelay::Closed);
                    self.set_role(link, Role::None);
                }
                if let Some(room) = self.rooms.get_mut(&room_id) {
                    room.guests.remove(&channel);
                }
            }
            ToRelay::Close => self.close(room_id),
            _ => {}
        }
    }

    fn join(
        &mut self,
        id: u32,
        ip: IpAddr,
        code: InviteCode,
        kind: RoomKind,
        app: &str,
        now: Duration,
    ) {
        let (room_id, ask) = match self.look_up(code, ip, now) {
            Ok(found) => found,
            Err(answer) => {
                self.tell(id, &answer);
                return;
            }
        };
        let settings = &self.settings;
        let bucket = || Bucket::new(settings.burst_bytes, settings.bytes_per_second);
        let (up, down) = (bucket(), bucket());
        let Some(room) = self.rooms.get_mut(&room_id) else {
            return;
        };
        if room.kind != kind || room.app != app {
            let other = FromRelay::Other {
                kind: room.kind,
                app: room.app.clone(),
            };
            self.tell(id, &other);
            return;
        }
        let asking = room.guests.values().filter(|g| !g.seated).count();
        if room.guests.len() >= usize::from(room.places) || (ask && asking >= ASKING) {
            self.tell(id, &FromRelay::Full);
            return;
        }
        while room.next_channel == 0 || room.guests.contains_key(&room.next_channel) {
            room.next_channel = room.next_channel.wrapping_add(1);
        }
        let channel = room.next_channel;
        room.next_channel = channel.wrapping_add(1);
        let seat = Ticket::random();
        room.guests.insert(
            channel,
            Guest {
                link: Some(id),
                left: now,
                seat: seat.clone(),
                seated: false,
                up,
                down,
            },
        );
        let (host, paused) = (room.host, room.host.is_none());
        let found = FromRelay::Found {
            key: room.key.clone(),
            seat,
            epoch: room.epoch,
        };
        self.set_role(id, Role::Guest(room_id, channel));
        if let Some(host) = host {
            self.tell(host, &FromRelay::Knock { channel, ask });
        }
        self.tell(id, &found);
        if paused {
            self.tell(id, &FromRelay::Paused);
        }
    }

    /// Un invité revient par une autre connexion, avec sa place.
    fn come_back(&mut self, id: u32, seat: &Ticket) {
        let found = self.rooms.iter_mut().find_map(|(room_id, room)| {
            let (channel, guest) = room.guests.iter_mut().find(|(_, g)| g.seat.matches(seat))?;
            let old = guest.link.replace(id);
            let host = FromRelay::Host {
                key: room.key.clone(),
                epoch: room.epoch,
            };
            Some((*room_id, *channel, old, host, room.host.is_none()))
        });
        let Some((room, channel, old, host, paused)) = found else {
            self.tell(id, &FromRelay::Closed);
            return;
        };
        if let Some(old) = old.filter(|old| *old != id) {
            self.set_role(old, Role::None);
        }
        self.set_role(id, Role::Guest(room, channel));
        self.tell(id, &host);
        if paused {
            self.tell(id, &FromRelay::Paused);
        }
    }

    /// L'hôte d'origine ou le successeur désigné reprend la partie. `false` : droit inconnu.
    fn resume(&mut self, id: u32, ticket: &Ticket, key: &str, now: Duration) -> bool {
        let found = self.rooms.iter_mut().find(|(_, room)| {
            let heir = matches!(&room.asked, Some((_, given, _)) if given.matches(ticket));
            heir || room.ticket.matches(ticket)
        });
        let Some((room_id, room)) = found else {
            return false;
        };
        let room_id = *room_id;
        let same_host = room.key == key;
        if !same_host {
            room.epoch += 1;
            self.status.handovers += 1;
        }
        let old = room.host.replace(id);
        room.key = key.to_owned();
        room.ticket = Ticket::random();
        room.lost = None;
        room.asked = None;
        room.paused_told = false;
        room.heirs.clear();
        // Le code reste celui que les amis connaissent.
        if room.code.is_some() {
            room.code_until = room.code_until.max(now + self.settings.code_life);
        }
        let host = FromRelay::Host {
            key: room.key.clone(),
            epoch: room.epoch,
        };
        let guests: Vec<(u16, Option<u32>)> =
            room.guests.iter().map(|(c, g)| (*c, g.link)).collect();
        if let Some(old) = old.filter(|old| *old != id) {
            self.set_role(old, Role::None);
            self.tell(old, &FromRelay::NotYours);
        }
        self.set_role(id, Role::Host(room_id));
        self.tell_opened(room_id, now);
        for (channel, link) in guests {
            let knock = FromRelay::Knock {
                channel,
                ask: false,
            };
            self.tell(id, &knock);
            if let Some(link) = link {
                self.tell(link, &host);
            }
        }
        true
    }

    fn give_code(&mut self, room_id: u64, wanted: Option<InviteCode>, now: Duration) {
        self.retire_code(room_id);
        let mut code = wanted.unwrap_or_else(InviteCode::random);
        while self.codes.contains_key(&code)
            || (wanted.is_none() && self.retired_set.contains(&code))
        {
            code = InviteCode::random();
        }
        self.codes.insert(code, room_id);
        if let Some(room) = self.rooms.get_mut(&room_id) {
            room.code = Some(code);
            room.code_until = now + self.settings.code_life;
        }
        self.tell_opened(room_id, now);
    }

    fn tell_opened(&mut self, room_id: u64, now: Duration) {
        let Some(room) = self.rooms.get(&room_id) else {
            return;
        };
        if let (Some(host), Some(code)) = (room.host, room.code) {
            let opened = FromRelay::Opened {
                code,
                seconds: room.code_until.saturating_sub(now).as_secs() as u32,
                ticket: room.ticket.clone(),
                epoch: room.epoch,
            };
            self.tell(host, &opened);
        }
    }

    fn retire_code(&mut self, room_id: u64) {
        let Some(code) = self.rooms.get_mut(&room_id).and_then(|r| r.code.take()) else {
            return;
        };
        self.codes.remove(&code);
        self.retired.push_back(code);
        self.retired_set.insert(code);
        if self.retired.len() > RETIRED
            && let Some(old) = self.retired.pop_front()
        {
            self.retired_set.remove(&old);
        }
    }

    /// Cherche un successeur, ou met la partie en pause.
    fn succeed(&mut self, room_id: u64, now: Duration) {
        let Some(room) = self.rooms.get_mut(&room_id) else {
            return;
        };
        let mut heir = None;
        while heir.is_none() && !room.heirs.is_empty() {
            let channel = room.heirs.remove(0);
            heir = room
                .guests
                .get(&channel)
                .and_then(|g| g.link)
                .map(|link| (channel, link));
        }
        let guests: Vec<u32> = room.guests.values().filter_map(|g| g.link).collect();
        let first = !std::mem::replace(&mut room.paused_told, true);
        room.asked = heir.map(|(channel, _)| (channel, Ticket::random(), now + HEIR_TIME));
        let take = room
            .asked
            .as_ref()
            .map(|(_, ticket, _)| FromRelay::TakeOver {
                ticket: ticket.clone(),
            });
        if first {
            for link in guests {
                self.tell(link, &FromRelay::Paused);
            }
        }
        if let (Some((_, link)), Some(take)) = (heir, take) {
            self.tell(link, &take);
        }
    }

    fn remove_guest(&mut self, room_id: u64, channel: u16) {
        let Some(room) = self.rooms.get_mut(&room_id) else {
            return;
        };
        room.guests.remove(&channel);
        if let Some(host) = room.host {
            self.tell(host, &FromRelay::Gone { channel });
        }
    }

    fn close(&mut self, room_id: u64) {
        self.retire_code(room_id);
        let Some(room) = self.rooms.remove(&room_id) else {
            return;
        };
        for link in room.guests.values().filter_map(|g| g.link) {
            self.tell(link, &FromRelay::Closed);
            self.set_role(link, Role::None);
        }
        if let Some(host) = room.host {
            self.set_role(host, Role::None);
        }
    }

    fn set_role(&mut self, id: u32, role: Role) {
        if let Some(link) = self.links.get_mut(&id) {
            link.role = role;
        }
    }

    fn tell(&mut self, id: u32, message: &FromRelay) {
        if let Some(link) = self.links.get_mut(&id) {
            link.reliable.send(json(message));
        }
    }

    fn release_network(&mut self, network: IpAddr) {
        if let Some(used) = self.networks.get_mut(&network) {
            *used -= 1;
            if *used == 0 {
                self.networks.remove(&network);
            }
        }
    }

    /// Connexion WebSocket fermée.
    pub fn web_closed(&mut self, connection: u64, ip: IpAddr, now: Duration) {
        if let Some(id) = self.places.get(&Place::Web(connection, ip)).copied() {
            self.drop_link(id, now);
        }
    }

    fn drop_link(&mut self, id: u32, now: Duration) {
        let Some(link) = self.links.remove(&id) else {
            return;
        };
        self.places.remove(&link.place);
        self.callers.remove(&link.caller.0);
        self.release_network(network_of(link.place.ip()));
        match link.role {
            Role::Host(room_id) => {
                if let Some(room) = self.rooms.get_mut(&room_id) {
                    room.host = None;
                    room.lost.get_or_insert(now);
                    self.succeed(room_id, now);
                }
            }
            Role::Guest(room, channel) => {
                if let Some(guest) = self
                    .rooms
                    .get_mut(&room)
                    .and_then(|r| r.guests.get_mut(&channel))
                {
                    guest.link = None;
                    guest.left = now;
                }
            }
            Role::None => {}
        }
    }

    fn flush(&mut self, id: u32, answer: bool, now: Duration, out: &mut Outgoing) {
        let Some(link) = self.links.get_mut(&id) else {
            return;
        };
        let frame = match link.reliable.poll(now) {
            None if answer => Some(link.reliable.frame(now)),
            frame => frame,
        };
        if let Some(frame) = frame {
            let mut packet = vec![SERVICE];
            packet.extend_from_slice(&id.to_le_bytes());
            let header = packet.clone();
            link.channel.seal(&header, &frame, &mut packet);
            out.push((link.place, packet));
        }
    }

    /// Temps qui passe : silences, codes périmés, renvois. À appeler plusieurs fois par seconde.
    pub fn tick(&mut self, now: Duration, out: &mut Outgoing) {
        let silent: Vec<u32> = self
            .links
            .iter()
            .filter(|(_, link)| {
                let limit = match link.role {
                    Role::Host(_) => HOST_SILENCE,
                    _ => LINK_SILENCE,
                };
                now.saturating_sub(link.heard) >= limit
            })
            .map(|(id, _)| *id)
            .collect();
        for id in silent {
            self.drop_link(id, now);
        }
        let rooms: Vec<u64> = self.rooms.keys().copied().collect();
        for id in rooms {
            self.tick_room(id, now);
        }
        let links: Vec<u32> = self.links.keys().copied().collect();
        for id in links {
            self.flush(id, false, now, out);
        }
    }

    fn tick_room(&mut self, id: u64, now: Duration) {
        let Some(room) = self.rooms.get_mut(&id) else {
            return;
        };
        if room.code.is_some() && room.code_until <= now {
            self.retire_code(id);
        }
        let Some(room) = self.rooms.get_mut(&id) else {
            return;
        };
        if room
            .lost
            .is_some_and(|at| now.saturating_sub(at) >= self.settings.pause)
        {
            self.close(id);
            return;
        }
        let gone: Vec<u16> = room
            .guests
            .iter()
            .filter(|(_, g)| {
                let away = now.saturating_sub(g.left);
                (g.link.is_none() || !g.seated) && away >= SEAT_KEPT
            })
            .map(|(channel, _)| *channel)
            .collect();
        let late = matches!(room.asked, Some((_, _, until)) if until <= now);
        for channel in gone {
            let link = self
                .rooms
                .get(&id)
                .and_then(|r| r.guests.get(&channel))
                .and_then(|g| g.link);
            if let Some(link) = link {
                self.tell(link, &FromRelay::Closed);
                self.set_role(link, Role::None);
            }
            self.remove_guest(id, channel);
        }
        if late {
            self.succeed(id, now);
        }
    }
}

/// Lit l'adresse vue par le relais, dans son message de bienvenue.
pub(crate) fn seen_address(mine: &KeyPair, fresh: &PublicKey, sealed: &[u8]) -> Option<String> {
    String::from_utf8(open_first(mine, fresh, sealed)?).ok()
}
