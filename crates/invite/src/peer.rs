//! L'hôte et ses invités, sans réseau ni horloge : on leur donne les paquets reçus, ils rendent
//! les paquets à envoyer.

use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::crypto::{Channel, KeyPair, PublicKey, open_first, seal_first};
use crate::link::{LinkEvent, RelayLink};
use crate::tunnel::{ANSWER, ASK, Between, Read, Road, SEALED, Tunnel, Wires, is_reachable};
use crate::wire::{
    DIRECT, FromRelay, HOST_CHANNEL, INVITE_VERSION, RELAYED, ToRelay, json, key_from_hex,
    key_to_hex,
};
use crate::{Invitation, InviteCode, InviteError, LinkSecret, RoomKind, Ticket};

/// Destination ou provenance d'un paquet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hop {
    /// Relais, par son numéro d'ajout.
    Relay(usize),
    /// Autre joueur, en direct.
    Direct(SocketAddr),
}

/// Paquets à envoyer.
pub type Posts = Vec<(Hop, Vec<u8>)>;

/// Répétition d'une demande d'entrée.
const ASK_EVERY: Duration = Duration::from_millis(300);
/// L'invitation passe par le réseau local quand internet n'a pas répondu dans ce délai.
const INTERNET_WAIT: Duration = Duration::from_secs(3);
/// Un code inconnu ici peut être celui d'une partie du réseau local : on cherche ce temps.
const LOCAL_SEARCH: Duration = Duration::from_millis(1_500);
/// Sans aucune réponse, la demande échoue.
const GIVE_UP: Duration = Duration::from_secs(12);
/// Un invité sans nouvelles de la partie la cherche encore ce délai.
const LOST_FOR: Duration = Duration::from_secs(15 * 60);
/// L'hôte est tenu pour disparu.
const HOST_QUIET: Duration = Duration::from_millis(2_500);
/// Un invité muet depuis ce délai est retiré.
const GUEST_QUIET: Duration = Duration::from_secs(60);
/// Rappel d'un hôte qu'on n'entend plus.
const CALL_AGAIN: Duration = Duration::from_secs(4);
/// Temps laissé à chaque successeur d'une partie sans internet.
const LOCAL_TURN: Duration = Duration::from_secs(20);
const NAME_CHARS: usize = 32;

/// Premier message d'un invité à l'hôte.
#[derive(Debug, Serialize, Deserialize)]
struct Request {
    name: String,
    /// Arrive par un lien : le secret est mêlé à la clé.
    link: bool,
    /// Peut reprendre la partie si l'hôte s'en va.
    #[serde(default)]
    can_host: bool,
    /// Revient après une coupure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pass: Option<Ticket>,
}

/// Ce qu'on ouvre ou rejoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// Partie ou éditeur.
    pub kind: RoomKind,
    /// Identifiant du jeu et version : les amis doivent avoir le même.
    pub app: String,
    /// Nom du joueur.
    pub name: String,
    /// Passe toujours par le relais : les amis ne peuvent pas voir l'adresse de ce joueur, même
    /// avec un outil d'analyse réseau.
    pub hide_address: bool,
    /// Ce joueur peut reprendre la partie si l'hôte s'en va : un ordinateur avec le serveur du
    /// jeu, ni un téléphone ni un navigateur.
    pub can_host: bool,
}

/// De quoi reprendre une partie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handover {
    /// Droit donné par le relais. Absent : partie sans internet, que l'on rouvre avec son code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<Ticket>,
    /// Code et secret du lien : ils ne changent pas pour les amis.
    pub invitation: Invitation,
}

/// Ce qui arrive à l'hôte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    /// Le code est prêt, ou a changé.
    Invitation(Invitation),
    /// Quelqu'un tape des codes au hasard en ce moment : l'hôte doit accepter ce joueur.
    Asking {
        /// Numéro de l'invité.
        guest: u32,
        /// Nom qu'il se donne.
        name: String,
    },
    /// Un ami est entré.
    Joined {
        /// Numéro de l'invité.
        guest: u32,
        /// Nom.
        name: String,
    },
    /// Un ami est parti.
    Left {
        /// Numéro de l'invité.
        guest: u32,
    },
    /// La partie a été reprise par un autre pendant une coupure.
    Replaced,
    /// Plus d'invitation possible.
    Failed(InviteError),
}

/// Un invité, vu de l'hôte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuestInfo {
    /// Numéro.
    pub guest: u32,
    /// Nom.
    pub name: String,
    /// Attend l'accord de l'hôte.
    pub asking: bool,
    /// Connexion directe, sinon par le relais.
    pub direct: bool,
    /// Peut reprendre la partie.
    pub can_host: bool,
    /// Aller-retour (ms).
    pub ping_ms: Option<u32>,
}

#[derive(Debug)]
struct Pending {
    caller: PublicKey,
    answer: Vec<u8>,
    tunnel: Tunnel,
    name: String,
    link: bool,
    can_host: bool,
    pass: Option<Ticket>,
}

#[derive(Debug)]
struct Seat {
    relay: usize,
    channel: u16,
    name: String,
    asking: bool,
    can_host: bool,
    pass: Ticket,
    tunnel: Tunnel,
}

#[derive(Debug, Default)]
struct Door {
    ask: bool,
    pending: Option<Pending>,
    callers: Vec<PublicKey>,
}

/// La partie, chez l'hôte.
#[derive(Debug)]
pub struct Host {
    table: Table,
    places: u16,
    keys: KeyPair,
    secret: LinkSecret,
    links: Vec<RelayLink>,
    local: Option<usize>,
    /// Relais où la partie est ouverte.
    opened: Vec<bool>,
    code: Option<InviteCode>,
    revoked: bool,
    ticket: Option<Ticket>,
    doors: BTreeMap<(usize, u16), Door>,
    seats: BTreeMap<u32, Seat>,
    next: u32,
    my_places: Vec<SocketAddr>,
    started: Option<Duration>,
    events: VecDeque<HostEvent>,
    received: VecDeque<(u32, u16, Vec<u8>)>,
}

impl Host {
    /// Partie de `places` invités au plus. `resume` : partie reprise à un autre hôte.
    #[must_use]
    pub fn new(table: Table, places: u16, resume: Option<Handover>) -> Self {
        let (code, secret, ticket) = match resume {
            Some(Handover { ticket, invitation }) => {
                (Some(invitation.code), invitation.secret, ticket)
            }
            None => (None, None, None),
        };
        Self {
            table,
            places,
            keys: KeyPair::random(),
            secret: secret.unwrap_or_else(LinkSecret::random),
            links: Vec::new(),
            local: None,
            opened: Vec::new(),
            code,
            revoked: false,
            ticket,
            doors: BTreeMap::new(),
            seats: BTreeMap::new(),
            next: 1,
            my_places: Vec::new(),
            started: None,
            events: VecDeque::new(),
            received: VecDeque::new(),
        }
    }

    /// Ajoute un relais. `local` : celui que la partie fait tourner pour le réseau de la maison.
    pub fn add_relay(&mut self, relay: PublicKey, local: bool) -> usize {
        self.links.push(RelayLink::new(relay));
        self.opened.push(false);
        let index = self.links.len() - 1;
        if local {
            self.local = Some(index);
        }
        index
    }

    /// Adresses de cette machine sur ses réseaux.
    pub fn set_places(&mut self, places: Vec<SocketAddr>) {
        self.my_places = places;
    }

    /// Invitation à donner, si elle est prête et pas retirée.
    #[must_use]
    pub fn invitation(&self) -> Option<Invitation> {
        let ready = !self.revoked && self.opened.contains(&true);
        self.code.filter(|_| ready).map(|code| Invitation {
            code,
            secret: Some(self.secret),
        })
    }

    /// De quoi rouvrir cette partie après un arrêt.
    #[must_use]
    pub fn handover(&self) -> Option<Handover> {
        Some(Handover {
            ticket: self.ticket.clone(),
            invitation: self.invitation()?,
        })
    }

    /// Le relais d'internet répond.
    #[must_use]
    pub fn is_online(&self) -> bool {
        (0..self.links.len()).any(|i| Some(i) != self.local && self.opened[i])
    }

    /// Prochain événement.
    pub fn event(&mut self) -> Option<HostEvent> {
        self.events.pop_front()
    }

    /// Prochain paquet du jeu : invité, port, contenu.
    pub fn next_packet(&mut self) -> Option<(u32, u16, Vec<u8>)> {
        self.received.pop_front()
    }

    /// Invités présents ou en attente.
    #[must_use]
    pub fn guests(&self) -> Vec<GuestInfo> {
        self.seats
            .iter()
            .map(|(guest, seat)| GuestInfo {
                guest: *guest,
                name: seat.name.clone(),
                asking: seat.asking,
                direct: seat.tunnel.is_direct(),
                can_host: seat.can_host,
                ping_ms: seat.tunnel.ping.map(|p| p.as_millis() as u32),
            })
            .collect()
    }

    /// Laisse entrer un invité qui attend.
    pub fn accept(&mut self, guest: u32) -> bool {
        let waiting = self.seats.get(&guest).is_some_and(|seat| seat.asking);
        if waiting {
            self.seat(guest);
        }
        waiting
    }

    /// Refuse un invité qui attend, ou renvoie un invité présent. Le code change : sinon, il
    /// reviendrait avec.
    pub fn dismiss(&mut self, guest: u32, now: Duration, out: &mut Posts) -> bool {
        let Some(mut seat) = self.seats.remove(&guest) else {
            return false;
        };
        seat.tunnel.say(&if seat.asking {
            Between::Refused
        } else {
            Between::Bye
        });
        let mut wires = Wires::new();
        seat.tunnel.tick(now, &mut wires);
        wrap(seat.relay, seat.channel, wires, out);
        self.doors.remove(&(seat.relay, seat.channel));
        let channel = seat.channel;
        self.links[seat.relay].send(&ToRelay::Dismiss { channel });
        self.events.push_back(HostEvent::Left { guest });
        if !seat.asking && !self.revoked {
            self.renew();
        }
        true
    }

    /// Nouveau code et nouveau lien ; les anciens ne marchent plus. Les invités restent.
    pub fn renew(&mut self) {
        self.revoked = false;
        self.secret = LinkSecret::random();
        for seat in self.seats.values_mut().filter(|s| !s.asking) {
            let secret = self.secret;
            seat.tunnel.say(&Between::Secret { secret });
        }
        let first = (0..self.links.len())
            .filter(|i| self.opened[*i])
            .min_by_key(|i| Some(*i) == self.local);
        if let Some(first) = first {
            self.links[first].send(&ToRelay::Renew { code: None });
        }
    }

    /// Retire le code : plus personne n'entre. [`Self::renew`] en redonne un.
    pub fn revoke(&mut self) {
        self.revoked = true;
        for link in &mut self.links {
            link.send(&ToRelay::Revoke);
        }
    }

    /// Successeurs possibles, le meilleur d'abord.
    pub fn set_heirs(&mut self, guests: &[u32]) {
        for (index, link) in self.links.iter_mut().enumerate() {
            let channels = guests
                .iter()
                .filter_map(|g| self.seats.get(g))
                .filter(|seat| seat.relay == index)
                .map(|seat| seat.channel)
                .collect();
            link.send(&ToRelay::Heirs { channels });
        }
        for (rank, guest) in guests.iter().enumerate() {
            if let Some(seat) = self.seats.get_mut(guest) {
                seat.tunnel.say(&Between::Heir {
                    rank: rank.min(255) as u8,
                });
            }
        }
    }

    /// Envoie un morceau de la copie de la partie à un successeur. `false` : absent, ou l'envoi
    /// précédent n'est pas fini.
    pub fn give_copy(&mut self, guest: u32, copy: Vec<u8>) -> bool {
        self.seats
            .get_mut(&guest)
            .is_some_and(|seat| seat.tunnel.give(copy))
    }

    /// Liaison avec cet invité et envoi en route : une liaison neuve n'a rien reçu.
    #[must_use]
    pub fn copy_state(&self, guest: u32) -> Option<(u32, bool)> {
        let tunnel = &self.seats.get(&guest)?.tunnel;
        Some((tunnel.id(), tunnel.is_giving()))
    }

    /// L'hôte s'en va, un successeur reprend.
    pub fn leave(&mut self) {
        for seat in self.seats.values_mut() {
            seat.tunnel.say(&Between::Leaving);
        }
        for link in &mut self.links {
            link.send(&ToRelay::Leaving);
        }
    }

    /// Fin de la partie pour tout le monde.
    pub fn close(&mut self) {
        for seat in self.seats.values_mut() {
            seat.tunnel.say(&Between::Bye);
        }
        for link in &mut self.links {
            link.send(&ToRelay::Close);
        }
    }

    /// Envoie un paquet du jeu.
    pub fn send(&mut self, guest: u32, port: u16, payload: &[u8], now: Duration, out: &mut Posts) {
        if let Some(seat) = self.seats.get_mut(&guest).filter(|seat| !seat.asking) {
            let mut wires = Wires::new();
            seat.tunnel.data(port, payload, now, &mut wires);
            wrap(seat.relay, seat.channel, wires, out);
        }
    }

    fn open_at(&mut self, relay: usize) {
        let local = Some(relay) == self.local;
        let open = ToRelay::Open {
            kind: self.table.kind,
            app: self.table.app.clone(),
            key: key_to_hex(&self.keys.public().0),
            places: self.places,
            ticket: self.ticket.clone().filter(|_| !local),
            code: self.code.filter(|_| !self.revoked),
        };
        self.links[relay].send(&open);
    }

    fn seat(&mut self, guest: u32) {
        let Some(seat) = self.seats.get_mut(&guest) else {
            return;
        };
        seat.asking = false;
        seat.tunnel.say(&Between::Seated {
            pass: seat.pass.clone(),
            secret: self.secret,
            host: self.table.name.clone(),
        });
        if !self.table.hide_address {
            let places = my_places(&self.my_places, &self.links);
            seat.tunnel.say(&Between::Places { places });
        }
        let channel = seat.channel;
        let name = seat.name.clone();
        self.links[seat.relay].send(&ToRelay::Seated { channel });
        self.events.push_back(HostEvent::Joined { guest, name });
    }

    /// Temps qui passe. À appeler au moins toutes les 50 ms.
    pub fn tick(&mut self, now: Duration, out: &mut Posts) {
        let started = *self.started.get_or_insert(now);
        for index in 0..self.links.len() {
            let (packet, event) = self.links[index].tick(now);
            out.extend(packet.map(|p| (Hop::Relay(index), p)));
            if event.is_some() {
                self.opened[index] = false;
            }
        }
        // Pas d'internet : la partie s'ouvre quand même pour la maison.
        if let Some(local) = self.local
            && !self.opened[local]
            && self.links[local].is_ready()
            && !self.links[local].asked
            && (self.code.is_some()
                || self.links.len() == 1
                || now.saturating_sub(started) >= INTERNET_WAIT)
        {
            self.links[local].asked = true;
            self.open_at(local);
        }
        let mut gone = Vec::new();
        for (guest, seat) in &mut self.seats {
            let mut wires = Wires::new();
            seat.tunnel.tick(now, &mut wires);
            wrap(seat.relay, seat.channel, wires, out);
            if now.saturating_sub(seat.tunnel.heard) >= GUEST_QUIET {
                gone.push(*guest);
            }
        }
        for guest in gone {
            self.remove(guest);
        }
    }

    fn remove(&mut self, guest: u32) {
        if self.seats.remove(&guest).is_some() {
            self.events.push_back(HostEvent::Left { guest });
        }
    }

    /// Lit un paquet reçu.
    pub fn receive(&mut self, from: Hop, packet: &[u8], now: Duration, out: &mut Posts) {
        match (from, packet.first()) {
            (Hop::Direct(addr), Some(&DIRECT)) => {
                let Some(id) = crate::wire::u32_at(packet, 2) else {
                    return;
                };
                let found = self.seats.iter().find(|(_, s)| s.tunnel.id() == id);
                if let Some(guest) = found.map(|(guest, _)| *guest) {
                    self.read(guest, Road::Direct(addr), &packet[1..], now, out);
                }
            }
            (Hop::Relay(index), Some(&RELAYED)) => {
                let Some((channel, inner)) = packet[1..].split_first_chunk::<2>() else {
                    return;
                };
                self.relayed(index, u16::from_le_bytes(*channel), inner, now, out);
            }
            (Hop::Relay(index), Some(_)) if index < self.links.len() => {
                let (answer, events) = self.links[index].receive(packet, now);
                out.extend(answer.map(|p| (from, p)));
                for event in events {
                    self.link_event(index, event);
                }
            }
            _ => {}
        }
    }

    fn link_event(&mut self, index: usize, event: LinkEvent) {
        let local = Some(index) == self.local;
        match event {
            LinkEvent::Ready if !local => self.open_at(index),
            LinkEvent::Version if !local => {
                self.events
                    .push_back(HostEvent::Failed(InviteError::Version));
            }
            LinkEvent::Message(FromRelay::Opened { code, ticket, .. }) => {
                self.opened[index] = true;
                if !local {
                    self.ticket = Some(ticket);
                }
                let online = self.is_online();
                if local && online && self.code.is_some() {
                    return;
                }
                let changed = self.code != Some(code);
                self.code = Some(code);
                if let Some(local) = self.local.filter(|l| changed && *l != index)
                    && self.opened[local]
                {
                    self.links[local].send(&ToRelay::Renew { code: Some(code) });
                }
                if let Some(invitation) = self.invitation() {
                    self.events.push_back(HostEvent::Invitation(invitation));
                }
            }
            LinkEvent::Message(FromRelay::Knock { channel, ask }) => {
                self.doors.entry((index, channel)).or_default().ask = ask;
            }
            LinkEvent::Message(FromRelay::Gone { channel }) => {
                self.doors.remove(&(index, channel));
                let gone = self
                    .seats
                    .iter()
                    .find(|(_, s)| (s.relay, s.channel) == (index, channel))
                    .map(|(guest, _)| *guest);
                if let Some(guest) = gone {
                    self.remove(guest);
                }
            }
            LinkEvent::Message(FromRelay::NotYours) => {
                self.events.push_back(HostEvent::Replaced);
            }
            LinkEvent::Message(FromRelay::TooManyRooms) => {
                let full = "Trop de parties ouvertes depuis cette connexion. En fermer une";
                self.events
                    .push_back(HostEvent::Failed(InviteError::system("Invitation", full)));
            }
            _ => {}
        }
    }

    fn relayed(
        &mut self,
        relay: usize,
        channel: u16,
        inner: &[u8],
        now: Duration,
        out: &mut Posts,
    ) {
        match inner.first() {
            Some(&ASK) => {
                if let Some(answer) = self.asked(relay, channel, inner, now) {
                    wrap(relay, channel, vec![(Road::Relay, answer)], out);
                }
            }
            Some(&SEALED) => {
                let known = self
                    .seats
                    .iter()
                    .find(|(_, s)| (s.relay, s.channel) == (relay, channel))
                    .map(|(guest, s)| (*guest, s.tunnel.id()));
                let id = crate::wire::u32_at(inner, 1);
                match known {
                    Some((guest, mine)) if Some(mine) == id => {
                        self.read(guest, Road::Relay, inner, now, out);
                    }
                    _ => self.first_words(relay, channel, inner, now, out),
                }
            }
            _ => {}
        }
    }

    /// Demande d'entrée : la réponse porte une clé jetable.
    fn asked(
        &mut self,
        relay: usize,
        channel: u16,
        inner: &[u8],
        now: Duration,
    ) -> Option<Vec<u8>> {
        if *inner.get(1)? != INVITE_VERSION {
            return Some(vec![ANSWER, INVITE_VERSION]);
        }
        let (caller, sealed) = inner[2..].split_first_chunk::<32>()?;
        let caller = PublicKey(*caller);
        let door = self.doors.entry((relay, channel)).or_default();
        if let Some(pending) = door.pending.as_ref().filter(|p| p.caller == caller) {
            return Some(pending.answer.clone());
        }
        if door.callers.contains(&caller) {
            return None;
        }
        let request = open_first(&self.keys, &caller, sealed)?;
        let request: Request = serde_json::from_slice(&request).ok()?;
        let fresh = KeyPair::random();
        let extra = if request.link {
            self.secret.bytes()
        } else {
            b""
        };
        let session = Channel::callee(&self.keys, &fresh, caller, extra)?;
        let mut answer = vec![ANSWER, INVITE_VERSION];
        answer.extend_from_slice(&caller.0[..8]);
        answer.extend_from_slice(&fresh.public().0);
        if door.callers.len() >= 8 {
            door.callers.remove(0);
        }
        door.callers.push(caller);
        door.pending = Some(Pending {
            caller,
            answer: answer.clone(),
            tunnel: Tunnel::new(session, self.table.hide_address, now),
            name: clean_name(&request.name),
            link: request.link,
            can_host: request.can_host,
            pass: request.pass,
        });
        Some(answer)
    }

    /// Premier paquet scellé d'une nouvelle liaison : l'invité a bien les clés.
    fn first_words(
        &mut self,
        relay: usize,
        channel: u16,
        inner: &[u8],
        now: Duration,
        out: &mut Posts,
    ) {
        let Some(door) = self.doors.get_mut(&(relay, channel)) else {
            return;
        };
        let ask = door.ask;
        let Some(pending) = door.pending.as_mut() else {
            return;
        };
        let mut wires = Wires::new();
        let Some(read) = pending.tunnel.open(Road::Relay, inner, now, &mut wires) else {
            wrap(relay, channel, wires, out);
            return;
        };
        let Some(pending) = door.pending.take() else {
            return;
        };
        // Un invité qui revient garde son numéro : le jeu ne voit pas de coupure.
        let back = pending.pass.as_ref().and_then(|pass| {
            self.seats
                .iter()
                .find(|(_, s)| !s.asking && s.pass.matches(pass))
                .map(|(guest, _)| *guest)
        });
        let guest = back.unwrap_or_else(|| {
            let guest = self.next;
            self.next += 1;
            guest
        });
        let asking = ask && !pending.link && back.is_none();
        let seat = Seat {
            relay,
            channel,
            name: pending.name.clone(),
            asking,
            can_host: pending.can_host,
            pass: Ticket::random(),
            tunnel: pending.tunnel,
        };
        self.seats.insert(guest, seat);
        if asking {
            if let Some(seat) = self.seats.get_mut(&guest) {
                seat.tunnel.say(&Between::Waiting);
            }
            let name = pending.name;
            self.events.push_back(HostEvent::Asking { guest, name });
        } else {
            self.seat(guest);
            if back.is_some() {
                // Déjà là : pas de seconde arrivée.
                self.events.pop_back();
            }
        }
        wrap(relay, channel, wires, out);
        self.handle(guest, read, now, out);
    }

    fn read(&mut self, guest: u32, road: Road, packet: &[u8], now: Duration, out: &mut Posts) {
        let Some(seat) = self.seats.get_mut(&guest) else {
            return;
        };
        let mut wires = Wires::new();
        let read = seat.tunnel.open(road, packet, now, &mut wires);
        wrap(seat.relay, seat.channel, wires, out);
        if let Some(read) = read {
            self.handle(guest, read, now, out);
        }
    }

    fn handle(&mut self, guest: u32, read: Read, now: Duration, out: &mut Posts) {
        let Some(seat) = self.seats.get_mut(&guest) else {
            return;
        };
        match read {
            Read::Data(port, payload) if !seat.asking => {
                self.received.push_back((guest, port, payload));
            }
            Read::Data(..) | Read::Bulk(_) => {}
            Read::Messages(messages) => {
                let mut left = false;
                for message in messages {
                    match message {
                        Between::Places { places } if !seat.asking => {
                            seat.tunnel.try_places(&places, now);
                        }
                        Between::Bye => left = true,
                        _ => {}
                    }
                }
                let mut wires = Wires::new();
                seat.tunnel.tick(now, &mut wires);
                wrap(seat.relay, seat.channel, wires, out);
                if left {
                    self.remove(guest);
                }
            }
        }
    }
}

/// Où en est un invité.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestState {
    /// Cherche la partie.
    Searching,
    /// Attend l'accord de l'hôte.
    Asking,
    /// Dans la partie. Le numéro change quand un autre hôte la reprend.
    Open(u32),
    /// Plus d'hôte pour l'instant : la partie reprendra.
    Paused,
    /// À ce joueur de devenir l'hôte.
    TakeOver(Handover),
    /// Terminé.
    Failed(InviteError),
}

#[derive(Debug)]
struct Dial {
    mine: KeyPair,
    host: PublicKey,
    epoch: u32,
    packet: Vec<u8>,
    sent: Option<Duration>,
    link: bool,
}

/// La partie, chez un invité.
#[derive(Debug)]
pub struct Guest {
    table: Table,
    invitation: Invitation,
    links: Vec<RelayLink>,
    /// Relais trouvés sur le réseau de la maison.
    local: Vec<bool>,
    /// Rang de ce joueur pour reprendre une partie sans internet.
    rank: Option<u8>,
    /// Relais qui ont dit ne pas connaître le code.
    unknown: Vec<bool>,
    chosen: Option<usize>,
    seat: Option<Ticket>,
    /// Place chez l'hôte, et secret du lien appris de lui.
    pass: Option<Ticket>,
    returning: bool,
    dial: Option<Dial>,
    called: Option<Duration>,
    tunnel: Option<(Tunnel, PublicKey, u32)>,
    state: GuestState,
    host_name: String,
    offer: Option<Handover>,
    my_places: Vec<SocketAddr>,
    started: Option<Duration>,
    lost_since: Option<Duration>,
    /// L'hôte a dit qu'il partait : inutile de l'attendre.
    host_left: bool,
    received: VecDeque<(u16, Vec<u8>)>,
    copies: VecDeque<Vec<u8>>,
}

impl Guest {
    /// Rejoint `invitation`.
    #[must_use]
    pub fn new(table: Table, invitation: Invitation) -> Self {
        Self {
            table,
            invitation,
            links: Vec::new(),
            unknown: Vec::new(),
            local: Vec::new(),
            rank: None,
            chosen: None,
            seat: None,
            pass: None,
            returning: false,
            dial: None,
            called: None,
            tunnel: None,
            state: GuestState::Searching,
            host_name: String::new(),
            offer: None,
            my_places: Vec::new(),
            started: None,
            lost_since: None,
            host_left: false,
            received: VecDeque::new(),
            copies: VecDeque::new(),
        }
    }

    /// Ajoute un relais à interroger (`local` : trouvé sur le réseau de la maison). Un relais
    /// déjà connu garde son numéro.
    pub fn add_relay(&mut self, relay: PublicKey, local: bool) -> usize {
        if let Some(index) = self.links.iter().position(|l| l.relay() == relay) {
            return index;
        }
        self.links.push(RelayLink::new(relay));
        self.unknown.push(false);
        self.local.push(local);
        self.links.len() - 1
    }

    /// Adresses de cette machine sur ses réseaux.
    pub fn set_places(&mut self, places: Vec<SocketAddr>) {
        self.my_places = places;
    }

    /// Où en est la demande.
    #[must_use]
    pub fn state(&self) -> &GuestState {
        &self.state
    }

    /// La partie existe : le code est bon.
    #[must_use]
    pub fn found(&self) -> bool {
        self.chosen.is_some()
    }

    /// Le code n'est pas encore trouvé : il faut aussi le chercher sur le réseau local.
    #[must_use]
    pub fn is_searching(&self) -> bool {
        matches!(self.state, GuestState::Searching | GuestState::Paused)
    }

    /// Code et lien, pour inviter d'autres amis à son tour.
    #[must_use]
    pub fn invitation(&self) -> Invitation {
        self.invitation
    }

    /// Nom de l'hôte, une fois entré.
    #[must_use]
    pub fn host_name(&self) -> &str {
        &self.host_name
    }

    /// Connexion directe avec l'hôte.
    #[must_use]
    pub fn is_direct(&self) -> bool {
        self.tunnel.as_ref().is_some_and(|(t, ..)| t.is_direct())
    }

    /// Aller-retour jusqu'à l'hôte.
    #[must_use]
    pub fn ping(&self) -> Option<Duration> {
        self.tunnel.as_ref().and_then(|(t, ..)| t.ping)
    }

    /// Prochain paquet du jeu : port, contenu.
    pub fn next_packet(&mut self) -> Option<(u16, Vec<u8>)> {
        self.received.pop_front()
    }

    /// Prochain morceau de la copie de la partie tenue pour l'hôte.
    pub fn next_copy(&mut self) -> Option<Vec<u8>> {
        self.copies.pop_front()
    }

    /// Envoie un paquet du jeu.
    pub fn send(&mut self, port: u16, payload: &[u8], now: Duration, out: &mut Posts) {
        if let (Some((tunnel, ..)), Some(relay)) = (&mut self.tunnel, self.chosen) {
            let mut wires = Wires::new();
            tunnel.data(port, payload, now, &mut wires);
            wrap(relay, HOST_CHANNEL, wires, out);
        }
    }

    /// S'en va.
    pub fn leave(&mut self, now: Duration, out: &mut Posts) {
        if let (Some((tunnel, ..)), Some(relay)) = (&mut self.tunnel, self.chosen) {
            let mut wires = Wires::new();
            tunnel.say(&Between::Bye);
            tunnel.tick(now, &mut wires);
            wrap(relay, HOST_CHANNEL, wires, out);
            self.links[relay].send(&ToRelay::Leave);
            let (packet, _) = self.links[relay].tick(now);
            out.extend(packet.map(|p| (Hop::Relay(relay), p)));
        }
        self.state = GuestState::Failed(InviteError::Closed);
    }

    /// Temps qui passe. À appeler au moins toutes les 50 ms.
    pub fn tick(&mut self, now: Duration, out: &mut Posts) {
        if matches!(self.state, GuestState::Failed(_)) {
            return;
        }
        let started = *self.started.get_or_insert(now);
        for index in 0..self.links.len() {
            let (packet, event) = self.links[index].tick(now);
            out.extend(packet.map(|p| (Hop::Relay(index), p)));
            if event.is_some() && self.chosen == Some(index) {
                self.returning = true;
            }
        }
        if let (Some(dial), Some(relay)) = (&mut self.dial, self.chosen) {
            let due = |at| now.saturating_sub(at) >= ASK_EVERY;
            if dial.sent.is_none_or(due) {
                dial.sent = Some(now);
                let packet = dial.packet.clone();
                wrap(relay, HOST_CHANNEL, vec![(Road::Relay, packet)], out);
            }
        }
        if let (Some((tunnel, ..)), Some(relay)) = (&mut self.tunnel, self.chosen) {
            let mut wires = Wires::new();
            tunnel.tick(now, &mut wires);
            wrap(relay, HOST_CHANNEL, wires, out);
        }
        for index in 0..self.links.len() {
            if self.links[index].retry.is_some_and(|at| at <= now) {
                self.links[index].retry = None;
                self.join(index);
            }
        }
        self.call_again(now);
        self.watch(started, now);
    }

    /// Hôte vivant : on l'entend encore.
    fn hears_host(&self, now: Duration) -> bool {
        let heard = |t: &Tunnel| now.saturating_sub(t.heard) < HOST_QUIET;
        !self.host_left && self.tunnel.as_ref().is_some_and(|(t, ..)| heard(t))
    }

    fn watch(&mut self, started: Duration, now: Duration) {
        let hears = self.hears_host(now);
        match &self.state {
            GuestState::Searching => {
                let waited = now.saturating_sub(started);
                let refused = self.unknown.contains(&true)
                    && self
                        .unknown
                        .iter()
                        .zip(&self.links)
                        .all(|(no, l)| *no || !l.is_ready());
                if self.chosen.is_none() && refused && waited >= LOCAL_SEARCH {
                    self.state = GuestState::Failed(InviteError::UnknownCode);
                } else if waited >= GIVE_UP {
                    self.state = GuestState::Failed(match self.chosen {
                        // L'hôte n'a pas pu lire la demande : le lien n'est plus le bon.
                        Some(_) if self.invitation.secret.is_some() => InviteError::UnknownCode,
                        _ => InviteError::Unreachable,
                    });
                }
            }
            GuestState::Open(_) if !hears => {
                self.state = GuestState::Paused;
                self.lost_since = Some(now);
            }
            GuestState::Paused if hears && self.dial.is_none() => {
                if let Some((_, _, epoch)) = &self.tunnel {
                    self.state = GuestState::Open(*epoch);
                    self.lost_since = None;
                    self.offer = None;
                }
            }
            GuestState::Paused => {
                let lost = self.lost_since.map(|at| now.saturating_sub(at));
                if let Some(offer) = self.offer.take().or_else(|| self.local_offer(lost)) {
                    self.state = GuestState::TakeOver(offer);
                } else if self
                    .lost_since
                    .is_some_and(|at| now.saturating_sub(at) >= LOST_FOR)
                {
                    self.state = GuestState::Failed(InviteError::Closed);
                }
            }
            _ => {}
        }
    }

    /// Sans internet, le relais est parti avec l'hôte : chacun son tour, les successeurs
    /// rouvrent la partie avec le même code.
    fn local_offer(&self, lost: Option<Duration>) -> Option<Handover> {
        let relay = self.chosen?;
        if !self.local[relay] || self.links[relay].is_ready() {
            return None;
        }
        let turn = LOCAL_TURN * u32::from(self.rank?);
        (lost? >= turn).then_some(Handover {
            ticket: None,
            invitation: self.invitation,
        })
    }

    /// Rappelle un hôte que le relais dit présent et qu'on n'entend plus.
    fn call_again(&mut self, now: Duration) {
        let due = self
            .called
            .is_none_or(|at| now.saturating_sub(at) >= CALL_AGAIN);
        let ready = self.chosen.is_some_and(|i| self.links[i].is_ready());
        if !(due && ready && self.state == GuestState::Paused && !self.hears_host(now)) {
            return;
        }
        if let Some((_, host, epoch)) = &self.tunnel {
            let (host, epoch) = (key_to_hex(&host.0), *epoch);
            self.dial(&host, epoch, now);
        }
    }

    /// Lit un paquet reçu.
    pub fn receive(&mut self, from: Hop, packet: &[u8], now: Duration, out: &mut Posts) {
        if matches!(self.state, GuestState::Failed(_)) {
            return;
        }
        match (from, packet.first()) {
            (Hop::Direct(addr), Some(&DIRECT)) => {
                self.sealed(Road::Direct(addr), &packet[1..], now, out);
            }
            (Hop::Relay(index), Some(&RELAYED)) if Some(index) == self.chosen => {
                let inner = packet.get(3..).unwrap_or_default();
                match inner.first() {
                    Some(&ANSWER) => self.answered(inner, now),
                    Some(&SEALED) => self.sealed(Road::Relay, inner, now, out),
                    _ => {}
                }
            }
            (Hop::Relay(index), Some(_)) if index < self.links.len() => {
                let (answer, events) = self.links[index].receive(packet, now);
                out.extend(answer.map(|p| (from, p)));
                for event in events {
                    self.link_event(index, event, now);
                }
                let (packet, _) = self.links[index].tick(now);
                out.extend(packet.map(|p| (from, p)));
            }
            _ => {}
        }
    }

    fn join(&mut self, index: usize) {
        let message = match &self.seat {
            Some(seat) if self.returning && self.chosen == Some(index) => {
                ToRelay::Return { seat: seat.clone() }
            }
            _ => ToRelay::Join {
                code: self.invitation.code,
                kind: self.table.kind,
                app: self.table.app.clone(),
            },
        };
        self.links[index].send(&message);
    }

    fn link_event(&mut self, index: usize, event: LinkEvent, now: Duration) {
        let mine = self.chosen == Some(index);
        let free = self.chosen.is_none();
        let message = match event {
            LinkEvent::Ready => {
                if free || mine || !self.hears_host(now) {
                    self.join(index);
                }
                return;
            }
            LinkEvent::Lost => return,
            LinkEvent::Version => {
                self.state = GuestState::Failed(InviteError::Version);
                return;
            }
            LinkEvent::Message(message) => message,
        };
        match message {
            FromRelay::Found { key, seat, epoch } => {
                if !free && !mine && self.hears_host(now) {
                    self.links[index].send(&ToRelay::Leave);
                    return;
                }
                self.chosen = Some(index);
                self.seat = Some(seat);
                self.returning = false;
                self.dial(&key, epoch, now);
            }
            FromRelay::Host { key, epoch } if mine => {
                self.returning = false;
                let same = matches!(&self.tunnel, Some((_, host, _))
                    if key_from_hex(&key) == Some(host.0));
                if !same || !self.hears_host(now) {
                    self.dial(&key, epoch, now);
                }
            }
            FromRelay::Paused if mine && !self.hears_host(now) => {
                self.state = GuestState::Paused;
                self.lost_since.get_or_insert(now);
            }
            FromRelay::TakeOver { ticket } if mine => {
                self.offer = Some(Handover {
                    // Le relais de la maison s'arrête avec l'hôte : son droit ne vaut plus rien.
                    ticket: (!self.local[index]).then_some(ticket),
                    invitation: self.invitation,
                });
            }
            FromRelay::Closed if mine => {
                if self.returning {
                    // Relais redémarré : il ne connaît plus la place, le code marche peut-être
                    // encore.
                    self.returning = false;
                    self.join(index);
                } else {
                    self.state = GuestState::Failed(match self.state {
                        GuestState::Asking => InviteError::Refused,
                        _ => InviteError::Closed,
                    });
                }
            }
            FromRelay::Unknown => {
                if self.pass.is_some() {
                    // La partie va rouvrir avec le même code.
                    self.retry_at(index, now);
                } else {
                    self.unknown[index] = true;
                }
            }
            FromRelay::Wait { seconds } if free => {
                self.state = GuestState::Failed(InviteError::TooManyTries { seconds });
            }
            FromRelay::Full if free => self.state = GuestState::Failed(InviteError::Full),
            FromRelay::Other { kind, app } if free => {
                let name = |kind: RoomKind, app: &str| format!("{} ({app})", kind.label());
                self.state = GuestState::Failed(InviteError::OtherKind {
                    found: name(kind, &app),
                    expected: name(self.table.kind, &self.table.app),
                });
            }
            _ => {}
        }
    }

    /// Redemande la partie un peu plus tard.
    fn retry_at(&mut self, index: usize, now: Duration) {
        self.links[index].retry = Some(now + Duration::from_secs(1));
    }

    /// Appelle l'hôte de clé `key`.
    fn dial(&mut self, key: &str, epoch: u32, now: Duration) {
        let Some(host) = key_from_hex(key).map(PublicKey) else {
            return;
        };
        if self.dial.as_ref().is_some_and(|d| d.host == host) {
            return;
        }
        self.called = Some(now);
        let mine = KeyPair::random();
        let request = Request {
            name: self.table.name.clone(),
            link: self.invitation.secret.is_some(),
            can_host: self.table.can_host,
            pass: self.pass.clone(),
        };
        let Some(sealed) = seal_first(&mine, &host, &json(&request)) else {
            return;
        };
        let mut packet = vec![ASK, INVITE_VERSION];
        packet.extend_from_slice(&mine.public().0);
        packet.extend_from_slice(&sealed);
        self.dial = Some(Dial {
            mine,
            host,
            epoch,
            packet,
            sent: None,
            link: request.link,
        });
    }

    fn answered(&mut self, inner: &[u8], now: Duration) {
        if inner.get(1) != Some(&INVITE_VERSION) {
            self.state = GuestState::Failed(InviteError::Version);
            return;
        }
        let Some(dial) = &self.dial else { return };
        if inner.get(2..10) != Some(&dial.mine.public().0[..8]) {
            return;
        }
        let Some(fresh) = inner[10..].first_chunk::<32>() else {
            return;
        };
        let extra = match &self.invitation.secret {
            Some(secret) if dial.link => secret.bytes(),
            _ => b"",
        };
        let Some(channel) = Channel::caller(&dial.mine, dial.host, PublicKey(*fresh), extra) else {
            return;
        };
        let mut tunnel = Tunnel::new(channel, self.table.hide_address, now);
        tunnel.say(&Between::Here);
        self.tunnel = Some((tunnel, dial.host, dial.epoch));
        self.host_left = false;
        self.dial = None;
    }

    fn sealed(&mut self, road: Road, packet: &[u8], now: Duration, out: &mut Posts) {
        let (Some((tunnel, _, epoch)), Some(relay)) = (&mut self.tunnel, self.chosen) else {
            return;
        };
        let epoch = *epoch;
        let mut wires = Wires::new();
        match tunnel.open(road, packet, now, &mut wires) {
            Some(Read::Data(port, payload)) => self.received.push_back((port, payload)),
            Some(Read::Bulk(copy)) => self.copies.push_back(copy),
            Some(Read::Messages(messages)) => {
                for message in messages {
                    match message {
                        Between::Waiting => self.state = GuestState::Asking,
                        Between::Refused => {
                            self.state = GuestState::Failed(InviteError::Refused);
                        }
                        Between::Seated { pass, secret, host } => {
                            self.pass = Some(pass);
                            self.invitation.secret = Some(secret);
                            self.host_name = clean_name(&host);
                            self.state = GuestState::Open(epoch);
                            self.lost_since = None;
                            self.offer = None;
                            if !self.table.hide_address {
                                let places = my_places(&self.my_places, &self.links);
                                tunnel.say(&Between::Places { places });
                            }
                        }
                        Between::Secret { secret } => self.invitation.secret = Some(secret),
                        Between::Places { places } => tunnel.try_places(&places, now),
                        Between::Bye => self.state = GuestState::Failed(InviteError::Closed),
                        Between::Heir { rank } => self.rank = Some(rank),
                        Between::Leaving => self.host_left = true,
                        Between::Here => {}
                    }
                }
                tunnel.tick(now, &mut wires);
            }
            None => {}
        }
        wrap(relay, HOST_CHANNEL, wires, out);
    }
}

fn wrap(relay: usize, channel: u16, wires: Wires, out: &mut Posts) {
    for (road, packet) in wires {
        match road {
            Road::Direct(to) => out.push((Hop::Direct(to), packet)),
            Road::Relay => {
                let mut wrapped = Vec::with_capacity(packet.len() + 3);
                wrapped.push(RELAYED);
                wrapped.extend_from_slice(&channel.to_le_bytes());
                wrapped.extend_from_slice(&packet);
                out.push((Hop::Relay(relay), wrapped));
            }
        }
    }
}

/// Adresses à proposer : celles de la machine, et celles que les relais ont vues.
fn my_places(own: &[SocketAddr], links: &[RelayLink]) -> Vec<SocketAddr> {
    let seen = links
        .iter()
        .filter_map(|l| l.seen.as_deref()?.parse::<SocketAddr>().ok());
    let mut places: Vec<SocketAddr> = Vec::new();
    for place in own.iter().copied().chain(seen) {
        if is_reachable(&place) && !places.contains(&place) && places.len() < 8 {
            places.push(place);
        }
    }
    places
}

/// Nom affichable : court, sans caractère de contrôle.
fn clean_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME_CHARS)
        .collect();
    match name.trim() {
        "" => "Ami".to_owned(),
        name => name.to_owned(),
    }
}
