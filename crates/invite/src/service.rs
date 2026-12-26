//! L'invitation prête à l'emploi : un fil s'occupe de tout, le jeu regarde l'état.
//!
//! Le serveur de jeu et le jeu ne changent pas : ils se parlent en UDP sur la machine locale, et
//! ce fil fait le pont. Le serveur ne connaît donc jamais l'adresse d'un joueur.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::address::RelayAddress;
use crate::carrier::{Carrier, Parcel, listen};
use crate::crypto::KeyPair;
use crate::lan;
use crate::peer::{Guest, GuestInfo, GuestState, Handover, Host, HostEvent, Table};
use crate::relay::{Place, Relay};
use crate::{Invitation, InviteError};

const TURN: Duration = Duration::from_millis(5);
/// Une liaison du jeu muette depuis ce délai est oubliée.
const STREAM_KEPT: Duration = Duration::from_secs(60);
/// Liaisons du jeu par invité, au plus.
const STREAMS: usize = 8;
/// Entre deux appels sur le réseau de la maison.
const CALL_EVERY: Duration = Duration::from_millis(500);
/// Internet a ce délai pour répondre avant qu'on cherche aussi dans la maison.
const INTERNET_FIRST: Duration = Duration::from_millis(600);
/// Relais retenus sur le réseau de la maison, au plus.
const NEAR: usize = 8;
const OWN_AGAIN: Duration = Duration::from_secs(10);
/// Temps laissé aux derniers messages.
const GOODBYE: Duration = Duration::from_millis(400);

/// Réglages communs.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Jeu et joueur.
    pub table: Table,
    /// Relais d'internet. Sans lui, l'invitation ne marche que dans la maison.
    pub relay: Option<RelayAddress>,
}

/// Ce que voit l'hôte.
#[derive(Debug, Clone, Default)]
pub struct HostStatus {
    /// Code et lien, quand ils sont prêts.
    pub invitation: Option<Invitation>,
    /// De quoi rouvrir la partie après un arrêt.
    pub handover: Option<Handover>,
    /// Le relais d'internet répond : le code marche de partout, sinon dans la maison seulement.
    pub online: bool,
    /// Amis présents ou qui attendent l'accord.
    pub guests: Vec<GuestInfo>,
    /// La partie a été reprise par un ami pendant une coupure.
    pub replaced: bool,
    /// Dernier problème.
    pub problem: Option<InviteError>,
}

/// Ce que voit un invité.
#[derive(Debug, Clone)]
pub struct GuestStatus {
    /// Où en est la demande.
    pub state: GuestState,
    /// La partie existe (le code est bon).
    pub found: bool,
    /// Nom de l'hôte.
    pub host: String,
    /// Code et lien, pour inviter à son tour.
    pub invitation: Invitation,
    /// Connexion directe, sinon par le relais.
    pub direct: bool,
    /// Aller-retour jusqu'à l'hôte (ms).
    pub ping_ms: Option<u32>,
}

#[derive(Debug, Clone)]
enum Order {
    Renew,
    Revoke,
    Accept(u32),
    Dismiss(u32),
    Heirs(Vec<u32>),
    Leave,
    Close,
}

fn read<T: Clone>(status: &Mutex<T>) -> T {
    status
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn write<T>(status: &Mutex<T>, value: T) {
    *status.lock().unwrap_or_else(PoisonError::into_inner) = value;
}

fn work<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<JoinHandle<T>, InviteError> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .map_err(|e| InviteError::system("lancement de l'invitation", e))
}

/// Prise sur la machine locale, vers le jeu.
fn local_socket() -> Result<UdpSocket, InviteError> {
    UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .map_err(|e| InviteError::system("ouverture d'une prise locale", e))
}

/// Partie ouverte aux amis.
#[derive(Debug)]
pub struct HostService {
    orders: Sender<Order>,
    status: Arc<Mutex<HostStatus>>,
    events: Mutex<Receiver<HostEvent>>,
    thread: Option<JoinHandle<()>>,
}

impl HostService {
    /// Ouvre aux amis le serveur de jeu `game` de cette machine, à `places` invités au plus.
    /// `resume` : partie reprise à un autre hôte, ou après un arrêt.
    ///
    /// # Errors
    /// Le système refuse une prise réseau ou un fil.
    pub fn open(
        settings: Settings,
        places: u16,
        game: SocketAddr,
        resume: Option<Handover>,
    ) -> Result<Self, InviteError> {
        let (parcels, inbox) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let mut carrier = Carrier::open(parcels.clone(), Arc::clone(&stop))?;
        let mut host = Host::new(settings.table, places, resume);
        let near = lan::bind_relay().ok();
        if let Some(address) = settings.relay {
            let index = host.add_relay(address.key, false);
            carrier.add_named(index, address, Duration::ZERO);
        }
        let near = match near {
            Some(socket) => {
                let relay = Relay::embedded(KeyPair::random());
                let index = host.add_relay(relay.public(), true);
                let port = socket.local_addr().map(|a| a.port()).unwrap_or(0);
                let own = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
                carrier.add_near(index, own, Duration::ZERO);
                let parcels = parcels.clone();
                listen(&socket, &stop, move |from, packet| {
                    parcels
                        .send(Parcel::Local(HostLocal::Near(from, packet)))
                        .is_ok()
                })?;
                Some((socket, relay))
            }
            None => None,
        };
        let (orders, orders_in) = channel();
        let (events, events_out) = channel();
        let status = Arc::new(Mutex::new(HostStatus::default()));
        let run = HostRun {
            host,
            carrier,
            near,
            game,
            streams: HashMap::new(),
            parcels,
            stop,
            status: Arc::clone(&status),
            events,
            orders: orders_in,
        };
        Ok(Self {
            orders,
            status,
            events: Mutex::new(events_out),
            thread: Some(work("invitation : hôte", move || run.run(&inbox))?),
        })
    }

    /// État du moment.
    #[must_use]
    pub fn status(&self) -> HostStatus {
        read(&self.status)
    }

    /// Prochain événement, s'il y en a un.
    #[must_use]
    pub fn event(&self) -> Option<HostEvent> {
        let events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        events.try_recv().ok()
    }

    fn order(&self, order: Order) {
        // Fil arrêté : la partie est déjà fermée.
        let _ = self.orders.send(order);
    }

    /// Nouveau code, l'ancien ne marche plus.
    pub fn renew(&self) {
        self.order(Order::Renew);
    }

    /// Retire le code : plus personne n'entre.
    pub fn revoke(&self) {
        self.order(Order::Revoke);
    }

    /// Laisse entrer un joueur qui attend.
    pub fn accept(&self, guest: u32) {
        self.order(Order::Accept(guest));
    }

    /// Refuse ou renvoie un joueur ; le code change s'il était entré.
    pub fn dismiss(&self, guest: u32) {
        self.order(Order::Dismiss(guest));
    }

    /// Qui peut reprendre la partie, le meilleur d'abord.
    pub fn set_heirs(&self, guests: Vec<u32>) {
        self.order(Order::Heirs(guests));
    }

    /// L'hôte s'en va : un successeur reprend, sinon la partie attend.
    pub fn leave(mut self) {
        self.order(Order::Leave);
        self.wait();
    }

    /// Ferme la partie pour tout le monde.
    pub fn close(mut self) {
        self.order(Order::Close);
        self.wait();
    }

    fn wait(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for HostService {
    fn drop(&mut self) {
        // Sans autre précision, l'hôte s'en va et la partie peut continuer sans lui.
        self.order(Order::Leave);
        self.wait();
    }
}

#[derive(Debug)]
enum HostLocal {
    /// Paquet reçu par le relais de la maison.
    Near(SocketAddr, Vec<u8>),
    /// Paquet du serveur de jeu pour la liaison (invité, port).
    Game(u32, u16, Vec<u8>),
}

#[derive(Debug)]
struct Stream {
    socket: UdpSocket,
    used: Duration,
    open: Arc<AtomicBool>,
}

struct HostRun {
    host: Host,
    carrier: Carrier<HostLocal>,
    near: Option<(UdpSocket, Relay)>,
    game: SocketAddr,
    streams: HashMap<(u32, u16), Stream>,
    parcels: Sender<Parcel<HostLocal>>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<HostStatus>>,
    events: Sender<HostEvent>,
    orders: Receiver<Order>,
}

impl HostRun {
    fn run(mut self, inbox: &Receiver<Parcel<HostLocal>>) {
        let start = Instant::now();
        let (mut ticked, mut placed) = (None::<Duration>, None::<Duration>);
        let mut ends: Option<Duration> = None;
        loop {
            let parcel = match inbox.recv_timeout(TURN) {
                Ok(parcel) => Some(parcel),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let now = start.elapsed();
            if let Some(parcel) = parcel {
                self.take(parcel, now);
            }
            if ticked.is_some_and(|at| now - at < TURN) {
                continue;
            }
            ticked = Some(now);
            if placed.is_none_or(|at| now - at >= OWN_AGAIN) {
                placed = Some(now);
                self.host.set_places(self.carrier.own_addresses());
            }
            if ends.is_none() && self.obey(now) {
                ends = Some(now + GOODBYE);
            }
            self.tick(now);
            if ends.is_some_and(|at| now >= at) {
                return;
            }
        }
    }

    fn take(&mut self, parcel: Parcel<HostLocal>, now: Duration) {
        match parcel {
            Parcel::Local(HostLocal::Near(from, packet)) => self.near(from, &packet, now),
            Parcel::Local(HostLocal::Game(guest, port, packet)) => {
                let mut out = Vec::new();
                if let Some(stream) = self.streams.get_mut(&(guest, port)) {
                    stream.used = now;
                    self.host.send(guest, port, &packet, now, &mut out);
                }
                self.carrier.send(out);
            }
            other => {
                if let Some((hop, packet)) = self.carrier.take(other, now) {
                    let mut out = Vec::new();
                    self.host.receive(hop, &packet, now, &mut out);
                    self.carrier.send(out);
                    self.deliver(now);
                }
            }
        }
    }

    /// Relais de la maison.
    fn near(&mut self, from: SocketAddr, packet: &[u8], now: Duration) {
        let Some((socket, relay)) = &mut self.near else {
            return;
        };
        if !lan::is_home(from.ip()) {
            return;
        }
        if let Some(answer) = lan::answer(packet, relay.public()) {
            let _ = socket.send_to(&answer, from);
            return;
        }
        let mut out = Vec::new();
        relay.receive(Place::Udp(from), packet, now, &mut out);
        post(socket, out);
    }

    /// Donne au serveur de jeu les paquets arrivés.
    fn deliver(&mut self, now: Duration) {
        while let Some((guest, port, packet)) = self.host.next_packet() {
            if !self.streams.contains_key(&(guest, port)) {
                let used = self.streams.keys().filter(|(g, _)| *g == guest).count();
                if used >= STREAMS || self.add_stream(guest, port, now).is_err() {
                    continue;
                }
            }
            if let Some(stream) = self.streams.get_mut(&(guest, port)) {
                stream.used = now;
                let _ = stream.socket.send(&packet);
            }
        }
    }

    fn add_stream(&mut self, guest: u32, port: u16, now: Duration) -> Result<(), InviteError> {
        let socket = local_socket()?;
        socket
            .connect(self.game)
            .map_err(|e| InviteError::system("liaison avec le serveur du jeu", e))?;
        let open = Arc::new(AtomicBool::new(false));
        let parcels = self.parcels.clone();
        listen(&socket, &open, move |_, packet| {
            let parcel = Parcel::Local(HostLocal::Game(guest, port, packet));
            parcels.send(parcel).is_ok()
        })?;
        let stream = Stream {
            socket,
            used: now,
            open,
        };
        self.streams.insert((guest, port), stream);
        Ok(())
    }

    /// Exécute les ordres du jeu. `true` : la partie se ferme.
    fn obey(&mut self, now: Duration) -> bool {
        let mut out = Vec::new();
        let mut ends = false;
        while let Ok(order) = self.orders.try_recv() {
            match order {
                Order::Renew => self.host.renew(),
                Order::Revoke => self.host.revoke(),
                Order::Accept(guest) => {
                    self.host.accept(guest);
                }
                Order::Dismiss(guest) => {
                    self.host.dismiss(guest, now, &mut out);
                }
                Order::Heirs(guests) => self.host.set_heirs(&guests),
                Order::Leave => {
                    self.host.leave();
                    ends = true;
                }
                Order::Close => {
                    self.host.close();
                    ends = true;
                }
            }
        }
        self.carrier.send(out);
        ends
    }

    fn tick(&mut self, now: Duration) {
        let mut out = Vec::new();
        self.carrier.tick(now);
        self.host.tick(now, &mut out);
        self.carrier.send(out);
        if let Some((socket, relay)) = &mut self.near {
            let mut out = Vec::new();
            relay.tick(now, &mut out);
            post(socket, out);
        }
        self.streams.retain(|_, stream| {
            let kept = now.saturating_sub(stream.used) < STREAM_KEPT;
            if !kept {
                stream.open.store(true, Ordering::Relaxed);
            }
            kept
        });
        let mut status = read(&self.status);
        while let Some(event) = self.host.event() {
            match &event {
                HostEvent::Replaced => status.replaced = true,
                HostEvent::Failed(e) => status.problem = Some(e.clone()),
                HostEvent::Invitation(_) => status.problem = None,
                HostEvent::Left { guest } => self.streams.retain(|(g, _), stream| {
                    if g == guest {
                        stream.open.store(true, Ordering::Relaxed);
                    }
                    g != guest
                }),
                _ => {}
            }
            let _ = self.events.send(event);
        }
        status.invitation = self.host.invitation();
        status.handover = self.host.handover();
        status.online = self.host.is_online();
        status.guests = self.host.guests();
        write(&self.status, status);
    }
}

impl Drop for HostRun {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for stream in self.streams.values() {
            stream.open.store(true, Ordering::Relaxed);
        }
    }
}

fn post(socket: &UdpSocket, out: crate::relay::Outgoing) {
    for (place, packet) in out {
        if let Place::Udp(to) = place {
            let _ = socket.send_to(&packet, to);
        }
    }
}

/// Partie d'un ami, rejointe par un code.
#[derive(Debug)]
pub struct GuestService {
    address: SocketAddr,
    status: Arc<Mutex<GuestStatus>>,
    leave: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl GuestService {
    /// Rejoint `invitation`. Le jeu se connecte ensuite à [`Self::address`].
    ///
    /// # Errors
    /// Le système refuse une prise réseau ou un fil.
    pub fn join(settings: Settings, invitation: Invitation) -> Result<Self, InviteError> {
        let (parcels, inbox) = channel();
        let leave = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let mut carrier = Carrier::open(parcels.clone(), Arc::clone(&stop))?;
        let mut guest = Guest::new(settings.table, invitation);
        if let Some(address) = settings.relay {
            let index = guest.add_relay(address.key, false);
            carrier.add_named(index, address, Duration::ZERO);
        }
        let game = local_socket()?;
        let address = game
            .local_addr()
            .map_err(|e| InviteError::system("prise locale", e))?;
        listen(&game, &stop, move |from, packet| {
            parcels.send(Parcel::Local((from, packet))).is_ok()
        })?;
        let status = Arc::new(Mutex::new(GuestStatus {
            state: GuestState::Searching,
            found: false,
            host: String::new(),
            invitation,
            direct: false,
            ping_ms: None,
        }));
        let run = GuestRun {
            guest,
            carrier,
            game,
            ports: Vec::new(),
            next: 0,
            near: Vec::new(),
            called: None,
            own: Vec::new(),
            status: Arc::clone(&status),
            leave: Arc::clone(&leave),
        };
        Ok(Self {
            address,
            status,
            leave,
            thread: Some(work("invitation : invité", move || run.run(&inbox))?),
        })
    }

    /// Adresse locale où le jeu se connecte.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// État du moment.
    #[must_use]
    pub fn status(&self) -> GuestStatus {
        read(&self.status)
    }

    /// Attend que la partie soit trouvée, `limit` au plus.
    ///
    /// # Errors
    /// Code inconnu, partie complète, pas de réponse…
    pub fn wait_found(&self, limit: Duration) -> Result<(), InviteError> {
        let start = Instant::now();
        while start.elapsed() < limit {
            let status = self.status();
            match status.state {
                GuestState::Failed(e) => return Err(e),
                _ if status.found => return Ok(()),
                _ => std::thread::sleep(TURN),
            }
        }
        Err(InviteError::Unreachable)
    }
}

impl Drop for GuestService {
    fn drop(&mut self) {
        self.leave.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct GuestRun {
    guest: Guest,
    carrier: Carrier<(SocketAddr, Vec<u8>)>,
    game: UdpSocket,
    /// Liaisons du jeu : adresse locale et numéro.
    ports: Vec<(SocketAddr, u16)>,
    next: u16,
    near: Vec<IpAddr>,
    called: Option<Duration>,
    own: Vec<SocketAddr>,
    status: Arc<Mutex<GuestStatus>>,
    leave: Arc<AtomicBool>,
}

impl GuestRun {
    fn run(mut self, inbox: &Receiver<Parcel<(SocketAddr, Vec<u8>)>>) {
        let start = Instant::now();
        let (mut ticked, mut placed) = (None::<Duration>, None::<Duration>);
        loop {
            let parcel = match inbox.recv_timeout(TURN) {
                Ok(parcel) => Some(parcel),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let now = start.elapsed();
            if let Some(parcel) = parcel {
                self.take(parcel, now);
            }
            if ticked.is_some_and(|at| now - at < TURN) {
                continue;
            }
            ticked = Some(now);
            if placed.is_none_or(|at| now - at >= OWN_AGAIN) {
                placed = Some(now);
                self.own = self.carrier.own_addresses();
                self.guest.set_places(self.own.clone());
            }
            self.tick(now);
            if self.leave.load(Ordering::Relaxed) {
                self.say_goodbye(now);
                return;
            }
        }
    }

    /// Prévient l'hôte, trois fois : ce fil s'arrête et ne pourra pas répéter.
    fn say_goodbye(&mut self, now: Duration) {
        let mut out = Vec::new();
        self.guest.leave(now, &mut out);
        for _ in 0..3 {
            self.carrier.send(out.clone());
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn take(&mut self, parcel: Parcel<(SocketAddr, Vec<u8>)>, now: Duration) {
        let mut out = Vec::new();
        match parcel {
            Parcel::Local((from, packet)) => {
                let port = self.port(from);
                self.guest.send(port, &packet, now, &mut out);
            }
            Parcel::Udp(from, packet) if lan::heard(&packet).is_some() => {
                let known = self.near.contains(&from.ip());
                if let Some(key) = lan::heard(&packet)
                    && lan::is_home(from.ip())
                    && (known || self.near.len() < NEAR)
                {
                    if !known {
                        self.near.push(from.ip());
                    }
                    let index = self.guest.add_relay(key, true);
                    self.carrier.add_near(index, from, now);
                }
            }
            other => {
                if let Some((hop, packet)) = self.carrier.take(other, now) {
                    self.guest.receive(hop, &packet, now, &mut out);
                }
            }
        }
        self.carrier.send(out);
        while let Some((port, packet)) = self.guest.next_packet() {
            if let Some((to, _)) = self.ports.iter().find(|(_, p)| *p == port) {
                let _ = self.game.send_to(&packet, to);
            }
        }
    }

    fn port(&mut self, from: SocketAddr) -> u16 {
        if let Some((_, port)) = self.ports.iter().find(|(addr, _)| *addr == from) {
            return *port;
        }
        self.next = self.next.wrapping_add(1);
        if self.ports.len() >= STREAMS {
            self.ports.remove(0);
        }
        self.ports.push((from, self.next));
        self.next
    }

    fn tick(&mut self, now: Duration) {
        let mut out = Vec::new();
        self.carrier.tick(now);
        self.guest.tick(now, &mut out);
        self.carrier.send(out);
        let due = self.called.is_none_or(|at| now - at >= CALL_EVERY);
        if self.guest.is_searching() && now >= INTERNET_FIRST && due {
            self.called = Some(now);
            for (to, question) in lan::questions(&self.own) {
                self.carrier.send_to(to, &question);
            }
        }
        let state = self.guest.state().clone();
        write(
            &self.status,
            GuestStatus {
                found: self.guest.found(),
                state,
                host: self.guest.host_name().to_owned(),
                invitation: self.guest.invitation(),
                direct: self.guest.is_direct(),
                ping_ms: self.guest.ping().map(|p| p.as_millis() as u32),
            },
        );
    }
}

/// Cette machine a une adresse sur un réseau.
#[must_use]
pub fn has_network() -> bool {
    !lan::own_addresses(1, None).is_empty()
}
