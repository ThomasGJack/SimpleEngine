//! Passage obligé entre le serveur et sa base pendant un essai : il coupe la liaison sans
//! toucher à la base, qui peut servir à d'autres.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// État de la liaison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// Tout passe.
    Open,
    /// Connexions fermées et refusées.
    Closed,
    /// Connexions ouvertes, plus rien ne passe.
    Frozen,
}

#[derive(Debug, Default)]
struct Shared {
    link: AtomicU8,
    stop: AtomicBool,
    streams: Mutex<Vec<TcpStream>>,
}

impl Shared {
    fn link(&self) -> Link {
        match self.link.load(Ordering::SeqCst) {
            0 => Link::Open,
            1 => Link::Closed,
            _ => Link::Frozen,
        }
    }
}

/// Relais TCP local vers la base.
#[derive(Debug)]
pub struct DatabaseProxy {
    shared: Arc<Shared>,
    addr: SocketAddr,
}

impl DatabaseProxy {
    /// Ouvre un relais vers `target` (`hôte:port`).
    ///
    /// # Errors
    /// Adresse introuvable ou port local impossible à ouvrir.
    pub fn start(target: &str) -> std::io::Result<Self> {
        let target = target.to_socket_addrs()?.next().ok_or_else(|| {
            std::io::Error::new(
                ErrorKind::NotFound,
                format!("hôte « {target} » introuvable"),
            )
        })?;
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared::default());
        let accept = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("relais-base".to_owned())
            .spawn(move || {
                while !accept.stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        // Fermée tout de suite : comme une base qui refuse.
                        Ok(_) if accept.link() == Link::Closed => {}
                        Ok((client, _)) => {
                            if let Err(e) = Self::relay(&accept, client, target) {
                                eprintln!("relais vers la base : {e}");
                            }
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                }
            })?;
        Ok(Self { shared, addr })
    }

    /// Adresse à donner au serveur.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Change l'état de la liaison.
    pub fn set(&self, link: Link) {
        self.shared.link.store(
            match link {
                Link::Open => 0,
                Link::Closed => 1,
                Link::Frozen => 2,
            },
            Ordering::SeqCst,
        );
        if link == Link::Closed {
            self.close_all();
        }
    }

    fn close_all(&self) {
        let mut streams = self
            .shared
            .streams
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for stream in streams.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn relay(shared: &Arc<Shared>, client: TcpStream, target: SocketAddr) -> std::io::Result<()> {
        client.set_nonblocking(false)?;
        let server = TcpStream::connect_timeout(&target, Duration::from_secs(5))?;
        for stream in [&client, &server] {
            stream.set_nodelay(true)?;
            // Réveil régulier : la copie voit ainsi l'arrêt du relais.
            stream.set_read_timeout(Some(Duration::from_millis(200)))?;
        }
        {
            let mut streams = shared
                .streams
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            // Les connexions finies ne s'accumulent pas pendant 24 h.
            streams.retain(|s| s.take_error().is_ok() && s.peer_addr().is_ok());
            streams.push(client.try_clone()?);
            streams.push(server.try_clone()?);
        }
        for (from, to) in [(client.try_clone()?, server.try_clone()?), (server, client)] {
            let shared = Arc::clone(shared);
            std::thread::Builder::new()
                .name("relais-base-copie".to_owned())
                .spawn(move || Self::copy(&shared, from, to))?;
        }
        Ok(())
    }

    fn copy(shared: &Shared, mut from: TcpStream, mut to: TcpStream) {
        let mut buffer = vec![0; 16 * 1024];
        while !shared.stop.load(Ordering::SeqCst) {
            if shared.link() == Link::Frozen {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            match from.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    // Figée pendant la lecture : ces octets attendent aussi.
                    while shared.link() == Link::Frozen && !shared.stop.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    if to.write_all(&buffer[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
        let _ = from.shutdown(Shutdown::Both);
        let _ = to.shutdown(Shutdown::Both);
    }
}

impl Drop for DatabaseProxy {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.close_all();
    }
}

/// Sépare `postgres://utilisateur:motdepasse@hôte:port/base` en (début, `hôte:port`, fin).
///
/// # Errors
/// URL sans hôte.
pub fn split_url(url: &str) -> Result<(String, String, String), String> {
    let bad = || {
        "adresse de base illisible : « postgres://utilisateur:motdepasse@hôte:port/base » attendu"
            .to_owned()
    };
    let scheme = url.find("://").ok_or_else(bad)? + 3;
    let end = url[scheme..]
        .find(['/', '?'])
        .map_or(url.len(), |i| scheme + i);
    let host = url[scheme..end]
        .rfind('@')
        .map_or(scheme, |i| scheme + i + 1);
    let name = &url[host..end];
    if name.is_empty() {
        return Err(bad());
    }
    let has_port = name
        .rsplit_once(':')
        .is_some_and(|(_, p)| p.parse::<u16>().is_ok());
    let address = if has_port {
        name.to_owned()
    } else {
        format!("{name}:5432")
    };
    Ok((url[..host].to_owned(), address, url[end..].to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_split_around_the_host() {
        let split = |url| split_url(url).unwrap();
        assert_eq!(
            split("postgres://se:p@ss@127.0.0.1:5433/se?x=1"),
            (
                "postgres://se:p@ss@".to_owned(),
                "127.0.0.1:5433".to_owned(),
                "/se?x=1".to_owned()
            )
        );
        assert_eq!(split("postgres://base/se").1, "base:5432");
        assert!(split_url("rien").is_err());
    }

    #[test]
    fn a_link_can_be_cut_frozen_and_reopened() {
        let echo = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = echo.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in echo.incoming() {
                let mut stream = stream.unwrap();
                std::thread::spawn(move || {
                    let mut buffer = [0; 64];
                    while let Ok(n @ 1..) = stream.read(&mut buffer) {
                        stream.write_all(&buffer[..n]).unwrap();
                    }
                });
            }
        });
        let proxy = DatabaseProxy::start(&target.to_string()).unwrap();
        let connect = || {
            let stream = TcpStream::connect(proxy.addr()).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_millis(400)))
                .unwrap();
            stream
        };
        let say = |stream: &mut TcpStream| -> bool {
            let mut answer = [0; 2];
            stream.write_all(b"ok").is_ok() && stream.read_exact(&mut answer).is_ok()
        };
        let mut stream = connect();
        assert!(say(&mut stream));
        proxy.set(Link::Frozen);
        assert!(!say(&mut stream), "figée");
        proxy.set(Link::Closed);
        assert!(!say(&mut stream), "coupée");
        assert!(!say(&mut connect()), "refusée");
        proxy.set(Link::Open);
        assert!(say(&mut connect()), "rétablie");
    }
}
