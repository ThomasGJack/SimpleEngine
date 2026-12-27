//! Tuyau fiable par-dessus une invitation : l'éditeur à deux (phase 58) parle en TCP, et une
//! invitation ne transporte que des paquets.
//!
//! Chez l'hôte, [`HostPipe`] ouvre une connexion à la session d'édition pour chaque ami. Chez
//! l'ami, [`GuestPipe`] écoute sur 127.0.0.1 : son éditeur s'y connecte comme à une session
//! voisine. Le jeton de la session voyage dans le tuyau, donc chiffré.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::bulk::{Receiver, Sender};
use crate::error::InviteError;

const DATA: u8 = 0;
const ACK: u8 = 1;
const ALIVE: u8 = 2;
const END: u8 = 3;
/// L'éditeur de l'ami s'est connecté : premier octet de son premier envoi.
const OPENED: u8 = 1;
const TURN: Duration = Duration::from_millis(3);
const ALIVE_EVERY: Duration = Duration::from_secs(2);
/// Sans nouvelles depuis ce délai, le tuyau est rompu.
const QUIET: Duration = Duration::from_secs(20);
/// Un envoi à la fois ; le reste attend dans la prise.
const CHUNK: usize = 256 * 1024;
/// Sous le débit que le relais laisse à un ami.
const RATE: f64 = 400_000.0;
const PING: Duration = Duration::from_millis(120);
const PIPES: usize = 16;

const WHAT: &str = "tuyau de l'édition à deux";

/// Un bout du tuyau.
struct End {
    tcp: Option<TcpStream>,
    out: Option<Sender>,
    number: u32,
    taking: Receiver,
    to_tcp: Vec<u8>,
    heard: Duration,
    said: Option<Duration>,
    over: bool,
}

impl End {
    fn new(now: Duration) -> Self {
        Self {
            tcp: None,
            out: None,
            number: 0,
            taking: Receiver::default(),
            to_tcp: Vec::new(),
            heard: now,
            said: None,
            over: false,
        }
    }

    fn give(&mut self, bytes: Vec<u8>) {
        self.number = self.number.wrapping_add(1);
        self.out = Some(Sender::new(self.number, bytes, RATE));
    }

    /// Lit un paquet. Rend un envoi complet.
    fn take(&mut self, packet: &[u8], now: Duration) -> Option<Vec<u8>> {
        self.heard = now;
        let (kind, body) = packet.split_first()?;
        match *kind {
            DATA => return self.taking.take(body, now),
            ACK => {
                if let Some(out) = &mut self.out {
                    out.acked(body);
                }
            }
            END => self.over = true,
            _ => {}
        }
        None
    }

    /// Fait avancer les deux sens.
    fn turn(&mut self, now: Duration, send: &mut dyn FnMut(&[u8])) {
        if self.out.as_ref().is_some_and(Sender::is_done) {
            self.out = None;
        }
        if self.out.is_none() {
            let read = self.read();
            if !read.is_empty() {
                self.give(read);
            }
        }
        self.write();
        let mut say = |kind: u8, body: &[u8]| {
            let mut packet = Vec::with_capacity(body.len() + 1);
            packet.push(kind);
            packet.extend_from_slice(body);
            send(&packet);
        };
        if let Some(out) = &mut self.out {
            for piece in out.poll(PING, now) {
                say(DATA, &piece);
            }
        }
        if let Some(ack) = self.taking.ack(now) {
            say(ACK, &ack);
        }
        if self.said.is_none_or(|at| now - at >= ALIVE_EVERY) {
            self.said = Some(now);
            say(ALIVE, &[]);
        }
        if now.saturating_sub(self.heard) >= QUIET {
            self.over = true;
        }
        if self.over {
            // Trois fois : personne ne le répétera.
            for _ in 0..3 {
                say(END, &[]);
            }
        }
    }

    fn read(&mut self) -> Vec<u8> {
        let mut found = Vec::new();
        let Some(tcp) = &mut self.tcp else {
            return found;
        };
        let mut part = [0; 16 * 1024];
        while found.len() < CHUNK {
            match tcp.read(&mut part) {
                Ok(0) => {
                    self.over = found.is_empty();
                    break;
                }
                Ok(n) => found.extend_from_slice(&part[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => {
                    self.over = true;
                    break;
                }
            }
        }
        found
    }

    fn write(&mut self) {
        let Some(tcp) = &mut self.tcp else { return };
        while !self.to_tcp.is_empty() {
            match tcp.write(&self.to_tcp) {
                Ok(0) => break,
                Ok(n) => drop(self.to_tcp.drain(..n)),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => {
                    self.over = true;
                    break;
                }
            }
        }
    }

    fn connect(&mut self, tcp: TcpStream) {
        let _ = tcp.set_nodelay(true);
        self.over |= tcp.set_nonblocking(true).is_err();
        self.tcp = Some(tcp);
    }
}

fn spawn(work: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, InviteError> {
    std::thread::Builder::new()
        .name("invitation : tuyau".to_owned())
        .spawn(work)
        .map_err(|e| InviteError::system("lancement d'un fil", e))
}

fn udp() -> std::io::Result<UdpSocket> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_read_timeout(Some(TURN))?;
    Ok(socket)
}

/// Fil du tuyau, arrêté quand son bout est lâché.
struct Running {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Bout de l'hôte : relie chaque ami à la session d'édition.
pub struct HostPipe {
    address: SocketAddr,
    _running: Running,
}

impl HostPipe {
    /// `session` : adresse TCP de la session sur cet ordinateur ; `token` : son jeton.
    ///
    /// # Errors
    /// Prise réseau ou fil refusés.
    pub fn open(session: SocketAddr, token: &str) -> Result<Self, InviteError> {
        let socket = udp().map_err(|e| InviteError::system(WHAT, e))?;
        let address = socket
            .local_addr()
            .map_err(|e| InviteError::system(WHAT, e))?;
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, token) = (Arc::clone(&stop), token.as_bytes().to_vec());
        let thread = spawn(move || {
            serve(&socket, session, &token, &stopped);
        })?;
        Ok(Self {
            address,
            _running: Running {
                stop,
                thread: Some(thread),
            },
        })
    }

    /// Adresse à donner à [`crate::HostService::open`] comme serveur de jeu.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

fn serve(socket: &UdpSocket, session: SocketAddr, token: &[u8], stop: &AtomicBool) {
    let start = Instant::now();
    let mut ends: HashMap<SocketAddr, End> = HashMap::new();
    let mut packet = [0; 2_048];
    let mut turned = Duration::ZERO;
    loop {
        let stopping = stop.load(Ordering::Relaxed);
        let read = socket.recv_from(&mut packet);
        let now = start.elapsed();
        if let Ok((size, from)) = read
            && (ends.contains_key(&from) || (ends.len() < PIPES && packet[0] != END))
        {
            let end = ends.entry(from).or_insert_with(|| {
                let mut end = End::new(now);
                end.give(token.to_vec());
                end
            });
            if let Some(mut bytes) = end.take(&packet[..size], now) {
                if end.tcp.is_none() && bytes.first() == Some(&OPENED) {
                    bytes.remove(0);
                    match TcpStream::connect_timeout(&session, Duration::from_secs(1)) {
                        Ok(tcp) => end.connect(tcp),
                        Err(_) => end.over = true,
                    }
                }
                end.to_tcp.extend_from_slice(&bytes);
            }
        }
        if now - turned >= TURN || stopping {
            turned = now;
            ends.retain(|to, end| {
                end.over |= stopping;
                end.turn(now, &mut |packet| drop(socket.send_to(packet, to)));
                !end.over
            });
        }
        if stopping {
            return;
        }
    }
}

/// Bout de l'ami : une session d'édition sur 127.0.0.1.
pub struct GuestPipe {
    address: SocketAddr,
    token: Arc<Mutex<Option<String>>>,
    _running: Running,
}

impl GuestPipe {
    /// `invitation` : adresse de [`crate::GuestService::address`].
    ///
    /// # Errors
    /// Prise réseau ou fil refusés.
    pub fn open(invitation: SocketAddr) -> Result<Self, InviteError> {
        let socket = udp().map_err(|e| InviteError::system(WHAT, e))?;
        socket
            .connect(invitation)
            .map_err(|e| InviteError::system(WHAT, e))?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|e| InviteError::system(WHAT, e))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| InviteError::system(WHAT, e))?;
        let address = listener
            .local_addr()
            .map_err(|e| InviteError::system(WHAT, e))?;
        let stop = Arc::new(AtomicBool::new(false));
        let token = Arc::new(Mutex::new(None));
        let (stopped, told) = (Arc::clone(&stop), Arc::clone(&token));
        let thread = spawn(move || {
            follow(&socket, &listener, &told, &stopped);
        })?;
        Ok(Self {
            address,
            token,
            _running: Running {
                stop,
                thread: Some(thread),
            },
        })
    }

    /// Adresse et jeton de la session, quand l'hôte a répondu.
    #[must_use]
    pub fn session(&self) -> Option<(SocketAddr, String)> {
        let token = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        token.clone().map(|token| (self.address, token))
    }
}

fn follow(
    socket: &UdpSocket,
    listener: &TcpListener,
    told: &Mutex<Option<String>>,
    stop: &AtomicBool,
) {
    let start = Instant::now();
    let mut end = End::new(Duration::ZERO);
    let mut packet = [0; 2_048];
    let (mut known, mut turned) = (false, Duration::ZERO);
    loop {
        let stopping = stop.load(Ordering::Relaxed);
        let read = socket.recv(&mut packet);
        let now = start.elapsed();
        if let Ok(size) = read
            && let Some(bytes) = end.take(&packet[..size], now)
        {
            if known {
                end.to_tcp.extend_from_slice(&bytes);
            } else {
                known = true;
                *told.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(String::from_utf8_lossy(&bytes).into_owned());
            }
        }
        if !known {
            // L'hôte peut faire attendre l'ami avant de le laisser entrer.
            end.heard = now;
            if end
                .said
                .is_some_and(|at| now - at >= Duration::from_millis(200))
            {
                end.said = None;
            }
        }
        if known
            && end.tcp.is_none()
            && let Ok((tcp, _)) = listener.accept()
        {
            end.connect(tcp);
            end.give(vec![OPENED]);
        }
        end.over |= stopping;
        if now - turned >= TURN || stopping {
            turned = now;
            end.turn(now, &mut |packet| drop(socket.send(packet)));
        }
        if end.over {
            return;
        }
    }
}
