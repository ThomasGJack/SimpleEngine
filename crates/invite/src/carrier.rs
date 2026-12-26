//! Prises réseau d'un hôte ou d'un invité : UDP d'abord, WebSocket vers le relais si l'UDP ne
//! passe pas.
//!
//! Un fil par prise attend les paquets et les pose dans une file ; le fil de la partie la vide.

use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use crate::InviteError;
use crate::address::RelayAddress;
use crate::lan;
use crate::peer::Hop;

/// Sans réponse du relais en UDP pendant ce délai, on ouvre un WebSocket.
const UDP_WAIT: Duration = Duration::from_millis(700);
/// Relais muet en UDP en cours de partie : même remède.
const UDP_SILENCE: Duration = Duration::from_secs(2);
const WEB_AGAIN: Duration = Duration::from_secs(3);
const NAME_AGAIN: Duration = Duration::from_secs(5);
/// Un fil vérifie à cet intervalle si la partie est finie.
const BREATH: Duration = Duration::from_millis(500);

/// Ce qu'un fil de lecture apporte.
#[derive(Debug)]
pub(crate) enum Parcel<L> {
    /// Paquet UDP d'un relais ou d'un joueur.
    Udp(SocketAddr, Vec<u8>),
    /// Paquet d'un relais par WebSocket.
    Web(usize, Vec<u8>),
    WebUp(usize),
    WebDown(usize),
    /// Adresse d'un relais trouvée, ou pas.
    Named(usize, Option<SocketAddr>),
    /// Propre à l'hôte ou à l'invité.
    Local(L),
}

#[derive(Debug, Default)]
struct Relay {
    address: Option<RelayAddress>,
    udp: Option<SocketAddr>,
    since: Duration,
    udp_heard: Option<Duration>,
    web: Option<Sender<Vec<u8>>>,
    web_up: bool,
    web_tried: Option<Duration>,
    name_tried: Option<Duration>,
}

#[derive(Debug)]
pub(crate) struct Carrier<L> {
    v4: UdpSocket,
    v6: Option<UdpSocket>,
    relays: Vec<Relay>,
    parcels: Sender<Parcel<L>>,
    stop: Arc<AtomicBool>,
}

/// Lit `socket` dans un fil jusqu'à la fin de la partie, ou tant que `take` rend `true`.
pub(crate) fn listen(
    socket: &UdpSocket,
    stop: &Arc<AtomicBool>,
    mut take: impl FnMut(SocketAddr, Vec<u8>) -> bool + Send + 'static,
) -> Result<(), InviteError> {
    let failed = |e| InviteError::system("lecture du réseau", e);
    let socket = socket.try_clone().map_err(failed)?;
    socket.set_read_timeout(Some(BREATH)).map_err(failed)?;
    let stop = Arc::clone(stop);
    let work = move || {
        let mut buffer = vec![0; 2_048];
        while !stop.load(Ordering::Relaxed) {
            match socket.recv_from(&mut buffer) {
                Ok((size, from)) => {
                    if !take(from, buffer[..size].to_vec()) {
                        return;
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                // Windows rapporte ici les refus d'un destinataire absent : la prise reste bonne.
                Err(_) => std::thread::sleep(Duration::from_millis(2)),
            }
        }
    };
    spawn("invitation : réseau", work)
}

pub(crate) fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), InviteError> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .map(drop)
        .map_err(|e| InviteError::system("lancement d'un fil", e))
}

impl<L: Send + 'static> Carrier<L> {
    pub(crate) fn open(
        parcels: Sender<Parcel<L>>,
        stop: Arc<AtomicBool>,
    ) -> Result<Self, InviteError> {
        let v4 = UdpSocket::bind("0.0.0.0:0")
            .map_err(|e| InviteError::system("ouverture d'une prise réseau", e))?;
        // Sans cet accord du système, il reste internet.
        let _ = v4.set_broadcast(true);
        let v6 = UdpSocket::bind("[::]:0").ok();
        for socket in std::iter::once(&v4).chain(&v6) {
            let parcels = parcels.clone();
            listen(socket, &stop, move |from, packet| {
                parcels.send(Parcel::Udp(from, packet)).is_ok()
            })?;
        }
        Ok(Self {
            v4,
            v6,
            relays: Vec::new(),
            parcels,
            stop,
        })
    }

    /// Relais numéro `index`, donné par la partie.
    pub(crate) fn add_named(&mut self, index: usize, address: RelayAddress, now: Duration) {
        *self.slot(index) = Relay {
            address: Some(address),
            since: now,
            ..Relay::default()
        };
    }

    /// Relais du réseau local, d'adresse connue.
    pub(crate) fn add_near(&mut self, index: usize, udp: SocketAddr, now: Duration) {
        // Un autre ami a rouvert la partie sur la même adresse : l'ancien relais n'y est plus.
        for relay in &mut self.relays {
            relay.udp.take_if(|known| *known == udp);
        }
        let slot = self.slot(index);
        slot.udp = Some(udp);
        slot.since = now;
    }

    fn slot(&mut self, index: usize) -> &mut Relay {
        if self.relays.len() <= index {
            self.relays.resize_with(index + 1, Relay::default);
        }
        &mut self.relays[index]
    }

    pub(crate) fn own_addresses(&self) -> Vec<SocketAddr> {
        let port = |s: &UdpSocket| s.local_addr().map(|a| a.port()).unwrap_or(0);
        lan::own_addresses(port(&self.v4), self.v6.as_ref().map(port))
    }

    pub(crate) fn send_to(&self, to: SocketAddr, packet: &[u8]) {
        let socket = match to.ip() {
            IpAddr::V4(_) => Some(&self.v4),
            IpAddr::V6(_) => self.v6.as_ref(),
        };
        if let Some(socket) = socket {
            // Un paquet perdu est renvoyé par la suite, quelle que soit la raison.
            let _ = socket.send_to(packet, to);
        }
    }

    pub(crate) fn send(&mut self, posts: crate::peer::Posts) {
        for (hop, packet) in posts {
            match hop {
                Hop::Direct(to) => self.send_to(to, &packet),
                Hop::Relay(index) => {
                    let Some(relay) = self.relays.get(index) else {
                        continue;
                    };
                    match (&relay.web, relay.udp) {
                        (Some(web), _) if relay.web_up => drop(web.send(packet)),
                        (_, Some(udp)) => self.send_to(udp, &packet),
                        _ => {}
                    }
                }
            }
        }
    }

    /// Range un colis. Rend sa provenance et son contenu si la partie doit le lire.
    pub(crate) fn take(&mut self, parcel: Parcel<L>, now: Duration) -> Option<(Hop, Vec<u8>)> {
        match parcel {
            Parcel::Udp(from, packet) => {
                let relay = self.relays.iter().position(|r| r.udp == Some(from));
                if let Some(index) = relay {
                    self.relays[index].udp_heard = Some(now);
                    return Some((Hop::Relay(index), packet));
                }
                Some((Hop::Direct(from), packet))
            }
            Parcel::Web(index, packet) => Some((Hop::Relay(index), packet)),
            Parcel::WebUp(index) => {
                self.slot(index).web_up = true;
                None
            }
            Parcel::WebDown(index) => {
                let slot = self.slot(index);
                (slot.web, slot.web_up) = (None, false);
                None
            }
            Parcel::Named(index, udp) => {
                let slot = self.slot(index);
                slot.udp = udp;
                None
            }
            Parcel::Local(_) => None,
        }
    }

    pub(crate) fn tick(&mut self, now: Duration) {
        for index in 0..self.relays.len() {
            let relay = &mut self.relays[index];
            let Some(address) = relay.address.clone() else {
                continue;
            };
            let due = |tried: Option<Duration>, wait| {
                tried.is_none_or(|at| now.saturating_sub(at) >= wait)
            };
            if relay.udp.is_none() && due(relay.name_tried, NAME_AGAIN) {
                relay.name_tried = Some(now);
                let (host, port) = (address.host.clone(), address.port);
                let parcels = self.parcels.clone();
                let work = move || {
                    let _ = parcels.send(Parcel::Named(index, find(&host, port)));
                };
                let _ = spawn("invitation : nom du relais", work);
            }
            let relay = &mut self.relays[index];
            let quiet = match relay.udp_heard {
                Some(at) => now.saturating_sub(at) >= UDP_SILENCE,
                None => now.saturating_sub(relay.since) >= UDP_WAIT,
            };
            if quiet && relay.web.is_none() && due(relay.web_tried, WEB_AGAIN) {
                relay.web_tried = Some(now);
                let (send, outgoing) = channel();
                relay.web = Some(send);
                let parcels = self.parcels.clone();
                let work = move || {
                    let _ = crate::websocket::run(
                        &address.web_url(),
                        &outgoing,
                        || drop(parcels.send(Parcel::WebUp(index))),
                        |packet| drop(parcels.send(Parcel::Web(index, packet))),
                    );
                    let _ = parcels.send(Parcel::WebDown(index));
                };
                let _ = spawn("invitation : web", work);
            }
        }
    }
}

impl<L> Drop for Carrier<L> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Première adresse d'un nom, IPv4 de préférence : c'est elle que les box traduisent, donc elle
/// que l'autre joueur doit connaître.
fn find(host: &str, port: u16) -> Option<SocketAddr> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let all: Vec<SocketAddr> = (host, port).to_socket_addrs().ok()?.collect();
    all.iter()
        .find(|a| a.is_ipv4())
        .or_else(|| all.first())
        .copied()
}
