//! Relais public : UDP et WebSocket sur le même port.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

use crate::InviteError;
use crate::crypto::KeyPair;
use crate::relay::{Outgoing, Place, Relay, RelaySettings, RelayStatus};

const TICK: Duration = Duration::from_millis(50);
/// Une connexion web a ce délai pour se présenter.
const HANDSHAKE: Duration = Duration::from_secs(5);
/// Paquets en attente vers un navigateur trop lent : au-delà, ils sont perdus.
const WEB_QUEUE: usize = 1_024;
/// Paquets reçus et pas encore lus, toutes connexions web confondues.
const INBOX: usize = 16_384;
/// Connexions web ouvertes, au plus.
const WEB_LINKS: usize = 10_000;

enum FromWeb {
    Up(u64, mpsc::Sender<Vec<u8>>),
    Packet(u64, IpAddr, Vec<u8>),
    Down(u64, IpAddr),
}

/// Prises d'un relais, ouvertes.
#[derive(Debug)]
pub struct RelayServer {
    udp: Vec<Arc<UdpSocket>>,
    tcp: Vec<TcpListener>,
    keys: KeyPair,
    settings: RelaySettings,
    port: u16,
}

impl RelayServer {
    /// Écoute sur `port` (0 : au choix du système), sur `bind` ou sur toutes les adresses.
    ///
    /// # Errors
    /// Port pris.
    pub async fn bind(
        bind: Option<IpAddr>,
        port: u16,
        keys: KeyPair,
        settings: RelaySettings,
    ) -> Result<Self, InviteError> {
        let failed = |e: std::io::Error| InviteError::system(format!("écoute du port {port}"), e);
        let first = bind.unwrap_or(IpAddr::from([0, 0, 0, 0]));
        let main = UdpSocket::bind((first, port)).await.map_err(failed)?;
        let port = main.local_addr().map_err(failed)?.port();
        let tcp = TcpListener::bind((first, port)).await.map_err(failed)?;
        let (mut udp, mut tcp) = (vec![Arc::new(main)], vec![tcp]);
        if bind.is_none() {
            // Sans IPv6 sur la machine, l'IPv4 suffit.
            if let Ok((six_udp, six_tcp)) = six_only(port) {
                udp.push(Arc::new(six_udp));
                tcp.push(six_tcp);
            }
        }
        Ok(Self {
            udp,
            tcp,
            keys,
            settings,
            port,
        })
    }

    /// Port d'écoute.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Fait tourner le relais. `report` reçoit ses chiffres une fois par minute.
    pub async fn run(self, mut report: impl FnMut(RelayStatus)) {
        let start = Instant::now();
        let mut relay = Relay::new(self.keys, self.settings);
        let (to_core, mut inbox) = mpsc::channel(INBOX);
        for listener in self.tcp {
            tokio::spawn(accept(listener, to_core.clone()));
        }
        // La seconde famille passe par la même file que le web.
        let (six_in, mut six) = mpsc::channel(INBOX);
        if let Some(socket) = self.udp.get(1).cloned() {
            tokio::spawn(async move {
                let mut buffer = vec![0; 2_048];
                loop {
                    if let Ok((size, from)) = socket.recv_from(&mut buffer).await
                        && six_in.send((from, buffer[..size].to_vec())).await.is_err()
                    {
                        return;
                    }
                }
            });
        }
        let main = Arc::clone(&self.udp[0]);
        let mut webs: HashMap<u64, mpsc::Sender<Vec<u8>>> = HashMap::new();
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut reported = Duration::ZERO;
        let mut buffer = vec![0; 2_048];
        loop {
            let mut out = Outgoing::new();
            tokio::select! {
                got = main.recv_from(&mut buffer) => {
                    if let Ok((size, from)) = got {
                        let now = start.elapsed();
                        relay.receive(Place::Udp(from), &buffer[..size], now, &mut out);
                    }
                }
                Some((from, packet)) = six.recv() => {
                    relay.receive(Place::Udp(from), &packet, start.elapsed(), &mut out);
                }
                Some(event) = inbox.recv() => match event {
                    FromWeb::Up(id, send) => {
                        webs.insert(id, send);
                    }
                    FromWeb::Packet(id, ip, packet) => {
                        relay.receive(Place::Web(id, ip), &packet, start.elapsed(), &mut out);
                    }
                    FromWeb::Down(id, ip) => {
                        webs.remove(&id);
                        relay.web_closed(id, ip, start.elapsed());
                    }
                },
                _ = tick.tick() => {
                    let now = start.elapsed();
                    relay.tick(now, &mut out);
                    if now - reported >= Duration::from_secs(60) {
                        reported = now;
                        report(relay.status(now));
                    }
                }
            }
            for (place, packet) in out {
                match place {
                    Place::Udp(to) => {
                        let socket = match (to.is_ipv6(), self.udp.get(1)) {
                            (true, Some(six)) => six,
                            _ => &main,
                        };
                        // File du système pleine : un paquet perdu vaut mieux qu'un relais arrêté.
                        let _ = socket.try_send_to(&packet, to);
                    }
                    Place::Web(id, _) => {
                        if let Some(web) = webs.get(&id) {
                            let _ = web.try_send(packet);
                        }
                    }
                }
            }
        }
    }
}

/// Prises IPv6 du même port. Linux y range aussi l'IPv4 par défaut, et refuse alors le port déjà
/// pris par la première famille : elles ne servent donc que l'IPv6.
fn six_only(port: u16) -> std::io::Result<(UdpSocket, TcpListener)> {
    use socket2::{Domain, Socket, Type};
    let open = |kind: Type| {
        let socket = Socket::new(Domain::IPV6, kind, None)?;
        socket.set_only_v6(true)?;
        socket.set_nonblocking(true)?;
        // Comme la bibliothèque standard : relancer le relais sans attendre d'anciennes connexions.
        #[cfg(unix)]
        if kind == Type::STREAM {
            socket.set_reuse_address(true)?;
        }
        socket.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)).into())?;
        Ok::<_, std::io::Error>(socket)
    };
    let udp = UdpSocket::from_std(open(Type::DGRAM)?.into())?;
    let tcp = open(Type::STREAM)?;
    tcp.listen(1_024)?;
    Ok((udp, TcpListener::from_std(tcp.into())?))
}

async fn accept(listener: TcpListener, core: mpsc::Sender<FromWeb>) {
    let open = Arc::new(tokio::sync::Semaphore::new(WEB_LINKS));
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    loop {
        let Ok((stream, from)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(20)).await;
            continue;
        };
        let Ok(place) = Arc::clone(&open).try_acquire_owned() else {
            continue;
        };
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let core = core.clone();
        tokio::spawn(async move {
            let _place = place;
            web_link(stream, from, id, core).await;
        });
    }
}

/// Une connexion WebSocket. Derrière un serveur web de la même machine (HTTPS), l'adresse du
/// joueur est la dernière de `X-Forwarded-For` ; venue d'ailleurs, cette ligne est ignorée.
async fn web_link(stream: TcpStream, from: SocketAddr, id: u64, core: mpsc::Sender<FromWeb>) {
    let mut ip = from.ip();
    let behind = ip.is_loopback();
    let _ = stream.set_nodelay(true);
    #[allow(clippy::result_large_err, reason = "forme imposée par tungstenite")]
    let read_ip = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
        let given = request
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .and_then(|v| v.trim().parse().ok());
        if let Some(given) = given.filter(|_| behind) {
            ip = given;
        }
        Ok(response)
    };
    let shake = tokio_tungstenite::accept_hdr_async(stream, read_ip);
    let Ok(Ok(socket)) = tokio::time::timeout(HANDSHAKE, shake).await else {
        return;
    };
    let (mut write, mut read) = socket.split();
    let (send, mut outgoing) = mpsc::channel::<Vec<u8>>(WEB_QUEUE);
    if core.send(FromWeb::Up(id, send)).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            packet = outgoing.recv() => {
                let Some(packet) = packet else { break };
                if write.send(Message::binary(packet)).await.is_err() {
                    break;
                }
            }
            message = read.next() => match message {
                Some(Ok(Message::Binary(packet))) if packet.len() <= 2_048 => {
                    let packet = FromWeb::Packet(id, ip, packet.to_vec());
                    if core.send(packet).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => break,
            },
        }
    }
    let _ = core.send(FromWeb::Down(id, ip)).await;
}
