//! WebSocket du système, quand un réseau ne laisse pas passer l'UDP jusqu'au relais.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use tungstenite::{Message, WebSocket};

/// Attente d'un paquet avant de regarder s'il y en a à envoyer.
const TURN: Duration = Duration::from_millis(4);
const CONNECT: Duration = Duration::from_secs(5);

enum Pipe {
    Plain(TcpStream),
    Sealed(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(tcp) => tcp.read(buf),
            Self::Sealed(tls) => tls.read(buf),
        }
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(tcp) => tcp.write(buf),
            Self::Sealed(tls) => tls.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(tcp) => tcp.flush(),
            Self::Sealed(tls) => tls.flush(),
        }
    }
}

impl Pipe {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(tcp) => tcp,
            Self::Sealed(tls) => &tls.sock,
        }
    }
}

fn other(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(e.to_string())
}

fn open(url: &str) -> std::io::Result<WebSocket<Pipe>> {
    let (sealed, rest) = match url.strip_prefix("wss://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("ws://").unwrap_or(url)),
    };
    let place = rest.split('/').next().unwrap_or(rest);
    let port = if sealed { 443 } else { 80 };
    let named = match place.rsplit_once(':') {
        Some((_, port)) if port.parse::<u16>().is_ok() => place.to_owned(),
        _ => format!("{place}:{port}"),
    };
    let mut last = other("adresse du relais introuvable");
    let mut found = None;
    for addr in named.to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, CONNECT) {
            Ok(tcp) => {
                found = Some(tcp);
                break;
            }
            Err(e) => last = e,
        }
    }
    let tcp = found.ok_or(last)?;
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(CONNECT))?;
    tcp.set_write_timeout(Some(CONNECT))?;
    let pipe = if sealed {
        let host = named.rsplit_once(':').map_or(place, |(host, _)| host);
        let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(other)?;
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(other)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let session = rustls::ClientConnection::new(Arc::new(config), name).map_err(other)?;
        Pipe::Sealed(Box::new(rustls::StreamOwned::new(session, tcp)))
    } else {
        Pipe::Plain(tcp)
    };
    let (socket, _) = tungstenite::client(url, pipe).map_err(other)?;
    socket.get_ref().tcp().set_read_timeout(Some(TURN))?;
    Ok(socket)
}

/// Tient une connexion jusqu'à sa coupure. `up` est appelé à l'ouverture, `read` pour chaque
/// paquet ; `outgoing` fermé arrête tout.
pub(crate) fn run(
    url: &str,
    outgoing: &Receiver<Vec<u8>>,
    up: impl FnOnce(),
    read: impl Fn(Vec<u8>),
) -> std::io::Result<()> {
    let mut socket = open(url)?;
    up();
    loop {
        loop {
            match outgoing.try_recv() {
                Ok(packet) => socket.write(Message::binary(packet)).map_err(other)?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    return Ok(());
                }
            }
        }
        match socket.flush() {
            Err(tungstenite::Error::Io(e)) if waits(&e) => {}
            flushed => flushed.map_err(other)?,
        }
        match socket.read() {
            Ok(Message::Binary(packet)) => read(packet.to_vec()),
            Ok(Message::Close(_)) => return Ok(()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if waits(&e) => {}
            Err(e) => return Err(other(e)),
        }
    }
}

fn waits(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}
