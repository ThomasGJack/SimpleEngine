//! L'invitation prête à l'emploi : un fil s'occupe de tout, le jeu regarde l'état.
//!
//! Le serveur de jeu et le jeu ne changent pas : ils se parlent en UDP sur la machine locale, et
//! ce fil fait le pont. Le serveur ne connaît donc jamais l'adresse d'un joueur.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::address::RelayAddress;
use crate::carrier::{Carrier, Parcel, listen};
use crate::copy::{Incoming, Outgoing};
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

/// L'hôte qui s'en va attend ce délai que son successeur ait la dernière copie.
const LAST_COPY: Duration = Duration::from_secs(6);
/// Débit moyen de la copie (octets par seconde), pour rester discret par le relais.
const COPY_RATE: f64 = 10_000.0;
/// Entre deux regards sur le fichier de la copie.
const COPY_LOOK: Duration = Duration::from_millis(100);

/// Réglages communs.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Jeu et joueur.
    pub table: Table,
    /// Relais d'internet. Sans lui, l'invitation ne marche que dans la maison.
    pub relay: Option<RelayAddress>,
    /// Copie de la partie : le fichier que tient le serveur de jeu (`--keep`) chez l'hôte, celui
    /// où la garder chez un invité qui peut reprendre la partie (`Table::can_host`).
    pub copy: Option<PathBuf>,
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
    /// Ami qui a la copie de la partie et la reprendrait.
    pub heir: Option<u32>,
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
    Freeze,
    Leave,
    Close,
    Vanish,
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
        let copying = match settings.copy {
            Some(path) => {
                let (ask, asked) = channel();
                let parcels = parcels.clone();
                crate::carrier::spawn("invitation : copie", move || {
                    let mut copy = Outgoing::new(&path);
                    while let Ok(whole) = asked.recv() {
                        if whole {
                            copy = Outgoing::new(&path);
                        }
                        let found = Parcel::Local(HostLocal::Copy(copy.next()));
                        if parcels.send(found).is_err() {
                            return;
                        }
                    }
                })?;
                Some(Copying {
                    ask,
                    waits: false,
                    heir: None,
                    fresh: true,
                    ready: false,
                    last: false,
                    next: Duration::ZERO,
                })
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
            copying,
            frozen: false,
            vanished: false,
            leaving: None,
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

    /// Arrête d'échanger avec le serveur de jeu : les amis attendent. À appeler avant d'arrêter
    /// le serveur, puis [`Self::leave`].
    pub fn freeze(&self) {
        self.order(Order::Freeze);
    }

    /// L'hôte s'en va. L'ami désigné reçoit la dernière copie du serveur (quelques secondes au
    /// plus) et reprend ; sans ami capable de le faire, la partie attend.
    pub fn leave(mut self) {
        self.order(Order::Leave);
        self.wait();
    }

    /// Ferme la partie pour tout le monde.
    pub fn close(mut self) {
        self.order(Order::Close);
        self.wait();
    }

    /// Arrêt net, sans prévenir personne : une panne, pour les essais.
    pub fn vanish(mut self) {
        self.order(Order::Vanish);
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
    /// Copie de la partie à envoyer, si elle a changé ; `true` : la dernière.
    Copy(Option<(Vec<u8>, bool)>),
}

#[derive(Debug)]
struct Stream {
    socket: UdpSocket,
    used: Duration,
    open: Arc<AtomicBool>,
}

/// Suivi de la copie de la partie.
struct Copying {
    /// Demandes au fil qui lit le fichier ; `true` : repartir d'une copie entière.
    ask: Sender<bool>,
    waits: bool,
    /// Successeur : invité, liaison.
    heir: Option<(u32, u32)>,
    fresh: bool,
    /// Le successeur a une copie entière.
    ready: bool,
    /// La copie en route, ou arrivée, est la dernière.
    last: bool,
    next: Duration,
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
    copying: Option<Copying>,
    frozen: bool,
    vanished: bool,
    /// L'hôte s'en va : date limite.
    leaving: Option<Duration>,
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
            if self.vanished {
                return;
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
            Parcel::Local(HostLocal::Copy(found)) => self.copied(found, now),
            Parcel::Local(HostLocal::Game(guest, port, packet)) => {
                let mut out = Vec::new();
                if !self.frozen
                    && let Some(stream) = self.streams.get_mut(&(guest, port))
                {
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
            if self.frozen {
                continue;
            }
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
                Order::Freeze => self.frozen = true,
                Order::Leave => {
                    self.leaving.get_or_insert(now + LAST_COPY);
                }
                Order::Vanish => self.vanished = true,
                Order::Close => {
                    self.host.close();
                    ends = true;
                }
            }
        }
        self.carrier.send(out);
        if self.leaving.is_some_and(|until| now >= until) || self.may_leave() {
            self.leaving = None;
            self.host.leave();
            ends = true;
        }
        ends
    }

    /// L'hôte veut partir, et rien ne le retient : personne à servir, ou dernière copie arrivée.
    fn may_leave(&self) -> bool {
        self.leaving.is_some()
            && match &self.copying {
                Some(copying) if self.frozen => match copying.heir {
                    Some((guest, _)) => {
                        let giving = self.host.copy_state(guest).is_some_and(|(_, g)| g);
                        copying.last && !giving
                    }
                    None => true,
                },
                _ => true,
            }
    }

    /// Le fil de la copie a répondu.
    fn copied(&mut self, found: Option<(Vec<u8>, bool)>, now: Duration) {
        let Some(copying) = &mut self.copying else {
            return;
        };
        copying.waits = false;
        copying.next = now + COPY_LOOK;
        let (Some((bytes, last)), Some((guest, _))) = (found, copying.heir) else {
            return;
        };
        if copying.fresh {
            // Lue pour le successeur précédent : le nouveau attend une copie entière.
            return;
        }
        let pause = Duration::from_secs_f64(bytes.len() as f64 / COPY_RATE);
        if self.leaving.is_none() {
            copying.next = now + pause.clamp(COPY_LOOK, Duration::from_secs(30));
        }
        copying.last = last;
        self.host.give_copy(guest, bytes);
    }

    /// Choisit le successeur et tient sa copie à jour.
    fn keep_copy(&mut self, now: Duration) {
        let Some(copying) = &mut self.copying else {
            return;
        };
        let state = |guest| self.host.copy_state(guest);
        let same = copying
            .heir
            .filter(|(guest, link)| state(*guest).is_some_and(|(id, _)| id == *link));
        if same.is_none() {
            if copying.heir.take().is_some() {
                self.host.set_heirs(&[]);
            }
            let best = self
                .host
                .guests()
                .into_iter()
                .filter(|g| g.can_host && !g.asking)
                .min_by_key(|g| (!g.direct, g.ping_ms.unwrap_or(u32::MAX)));
            let Some(guest) = best.map(|g| g.guest) else {
                return;
            };
            copying.heir = self.host.copy_state(guest).map(|(link, _)| (guest, link));
            (copying.fresh, copying.ready, copying.last) = (true, false, false);
            copying.next = now;
        }
        let Some((guest, _)) = copying.heir else {
            return;
        };
        let giving = self
            .host
            .copy_state(guest)
            .is_some_and(|(_, giving)| giving);
        if giving {
            return;
        }
        if !copying.ready && !copying.fresh && !copying.waits && copying.next > now {
            copying.ready = true;
            self.host.set_heirs(&[guest]);
        }
        let hurry = self.leaving.is_some() && !copying.last;
        if !copying.waits && (now >= copying.next || hurry) {
            copying.waits = true;
            // Fil arrêté : la partie continue sans successeur.
            let _ = copying.ask.send(copying.fresh);
            copying.fresh = false;
        }
    }

    fn tick(&mut self, now: Duration) {
        let mut out = Vec::new();
        self.carrier.tick(now);
        self.keep_copy(now);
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
        status.heir = self
            .copying
            .as_ref()
            .filter(|c| c.ready)
            .and_then(|c| c.heir)
            .map(|(guest, _)| guest);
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
        // « Adresse jamais donnée » : la maison ne sert qu'aux jeux sans relais en ligne.
        let call_home = !(settings.table.hide_address && settings.relay.is_some());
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
        let copies = Arc::new(AtomicUsize::new(0));
        let keep = match settings.copy {
            Some(path) => {
                let (keep, parcels) = channel::<Vec<u8>>();
                let copies = Arc::clone(&copies);
                crate::carrier::spawn("invitation : copie", move || {
                    let mut copy = Incoming::new(&path);
                    while let Ok(parcel) = parcels.recv() {
                        if let Err(e) = copy.apply(&parcel) {
                            eprintln!("copie de la partie : {e}");
                        }
                        copies.fetch_sub(1, Ordering::Release);
                    }
                })?;
                Some(keep)
            }
            None => None,
        };
        let run = GuestRun {
            keep,
            copies,
            guest,
            carrier,
            game,
            ports: Vec::new(),
            next: 0,
            near: Vec::new(),
            called: None,
            call_home,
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
    /// Fil qui écrit la copie de la partie, et ce qu'il lui reste à écrire.
    keep: Option<Sender<Vec<u8>>>,
    copies: Arc<AtomicUsize>,
    guest: Guest,
    carrier: Carrier<(SocketAddr, Vec<u8>)>,
    game: UdpSocket,
    /// Liaisons du jeu : adresse locale et numéro.
    ports: Vec<(SocketAddr, u16)>,
    next: u16,
    near: Vec<IpAddr>,
    called: Option<Duration>,
    /// Demande aussi la partie au réseau de la maison.
    call_home: bool,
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
        if self.call_home && self.guest.is_searching() && now >= INTERNET_FIRST && due {
            self.called = Some(now);
            for (to, question) in lan::questions(&self.own) {
                self.carrier.send_to(to, &question);
            }
        }
        while let Some(copy) = self.guest.next_copy() {
            if let Some(keep) = &self.keep {
                self.copies.fetch_add(1, Ordering::Release);
                let _ = keep.send(copy);
            }
        }
        let state = match self.guest.state() {
            // La partie se reprend avec une copie entièrement écrite.
            GuestState::TakeOver(_) if self.copies.load(Ordering::Acquire) > 0 => {
                GuestState::Paused
            }
            state => state.clone(),
        };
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
