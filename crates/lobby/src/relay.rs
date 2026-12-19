//! Steam Datagram Relay (SDR) : abstraction de transport.
//!
//! Le serveur de jeu parle `netcode` / `renet2` au-dessus d'une ou plusieurs « sockets »
//! (`renet2_netcode::ServerSocket`). La socket UDP native reste la voie par défaut ; avec
//! la feature `steam`, [`SdrServerSocket`] / [`SdrClientSocket`] font passer les mêmes
//! paquets par le réseau relais de Valve (`ISteamNetworkingMessages`) : IP du serveur
//! cachée, protection DDoS, NAT traversé. Les pairs sont désignés par leur SteamID,
//! traduit en une adresse IPv6 privée stable ([`relay_addr`]) pour `netcode`.
//!
//! Sans la feature `steam`, [`require_steam`] renvoie une erreur claire.
//! L'appelant doit appeler `run_callbacks` de Steam à chaque image (déjà fait par
//! `se_platform::Platform::run_callbacks`).

use std::net::{Ipv6Addr, SocketAddr, SocketAddrV6};

use serde::{Deserialize, Serialize};

use crate::LobbyError;

/// Transport réseau du serveur.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportKind {
    /// UDP direct (défaut).
    #[default]
    Udp,
    /// Steam Datagram Relay (feature `steam`, client Steam lancé).
    SteamRelay,
    /// Les deux : UDP + SDR sur le même serveur.
    Both,
}

impl TransportKind {
    /// Vrai si SDR est demandé.
    #[must_use]
    pub fn uses_relay(self) -> bool {
        matches!(self, Self::SteamRelay | Self::Both)
    }

    /// Vrai si l'UDP direct est ouvert.
    #[must_use]
    pub fn uses_udp(self) -> bool {
        matches!(self, Self::Udp | Self::Both)
    }
}

/// Préfixe IPv6 privé (`fd53:4452::/64`, « SDR ») des adresses relais.
const RELAY_PREFIX: [u16; 4] = [0xfd53, 0x4452, 0, 0];
/// Port fictif des adresses relais.
pub const RELAY_PORT: u16 = 27_480;

/// Adresse fictive (stable, réversible) d'un pair SDR désigné par son SteamID64.
#[must_use]
pub fn relay_addr(steam_id: u64) -> SocketAddr {
    let s = steam_id;
    let ip = Ipv6Addr::new(
        RELAY_PREFIX[0],
        RELAY_PREFIX[1],
        RELAY_PREFIX[2],
        RELAY_PREFIX[3],
        (s >> 48) as u16,
        (s >> 32) as u16,
        (s >> 16) as u16,
        s as u16,
    );
    SocketAddr::V6(SocketAddrV6::new(ip, RELAY_PORT, 0, 0))
}

/// SteamID64 d'une adresse relais, `None` pour une vraie adresse.
#[must_use]
pub fn steam_id_of(addr: SocketAddr) -> Option<u64> {
    let SocketAddr::V6(v6) = addr else {
        return None;
    };
    let seg = v6.ip().segments();
    if seg[..4] != RELAY_PREFIX || v6.port() != RELAY_PORT {
        return None;
    }
    Some(
        seg[4..]
            .iter()
            .fold(0u64, |acc, s| (acc << 16) | u64::from(*s)),
    )
}

/// Vérifie que SDR est disponible dans cette compilation.
///
/// # Errors
/// [`LobbyError::SteamUnavailable`] sans la feature `steam`.
pub fn require_steam(what: &str) -> Result<(), LobbyError> {
    if cfg!(feature = "steam") {
        Ok(())
    } else {
        Err(LobbyError::SteamUnavailable {
            what: what.to_owned(),
            reason: "SimpleEngine a été compilé sans la feature `steam`".into(),
        })
    }
}

#[cfg(feature = "steam")]
pub use sdr::{SdrClientSocket, SdrServerSocket};

#[cfg(feature = "steam")]
mod sdr {
    use std::collections::VecDeque;
    use std::fmt;
    use std::io;
    use std::net::SocketAddr;

    use renet2_netcode::{ClientSocket, NetcodeTransportError, ServerSocket};
    use steamworks::SteamId;
    use steamworks::networking_messages::NetworkingMessages;
    use steamworks::networking_types::{NetworkingIdentity, SendFlags};

    use super::{relay_addr, steam_id_of};

    /// Canal `ISteamNetworkingMessages` utilisé par SimpleEngine.
    const CHANNEL: u32 = 0;
    /// Messages lus au plus par appel.
    const BATCH: usize = 256;

    struct Inner {
        messages: NetworkingMessages,
        own: SocketAddr,
        inbox: VecDeque<(Vec<u8>, SocketAddr)>,
        closed: bool,
    }

    impl Inner {
        fn new(messages: NetworkingMessages, own_steam_id: u64) -> Self {
            // Toute demande de session est acceptée : `netcode` fait le tri ensuite.
            messages.session_request_callback(|request| {
                let _ = request.accept();
            });
            Self {
                messages,
                own: relay_addr(own_steam_id),
                inbox: VecDeque::new(),
                closed: false,
            }
        }

        fn try_recv(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
            if self.inbox.is_empty() {
                for message in self.messages.receive_messages_on_channel(CHANNEL, BATCH) {
                    if let Some(id) = message.identity_peer().steam_id() {
                        self.inbox
                            .push_back((message.data().to_vec(), relay_addr(id.raw())));
                    }
                }
            }
            match self.inbox.pop_front() {
                Some((data, from)) => {
                    let n = data.len().min(buffer.len());
                    buffer[..n].copy_from_slice(&data[..n]);
                    Ok((n, from))
                }
                None => Err(io::ErrorKind::WouldBlock.into()),
            }
        }

        fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
            let id = steam_id_of(addr).ok_or_else(|| {
                NetcodeTransportError::IO(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{addr} n'est pas une adresse relais Steam"),
                ))
            })?;
            let peer = NetworkingIdentity::new_steam_id(SteamId::from_raw(id));
            self.messages
                .send_message_to_user(peer, SendFlags::UNRELIABLE_NO_NAGLE, packet, CHANNEL)
                .map_err(|e| {
                    NetcodeTransportError::IO(io::Error::new(
                        io::ErrorKind::ConnectionAborted,
                        format!("SDR : {e}"),
                    ))
                })
        }
    }

    /// Socket serveur par Steam Datagram Relay.
    pub struct SdrServerSocket(Inner);

    impl fmt::Debug for SdrServerSocket {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("SdrServerSocket")
                .field("addr", &self.0.own)
                .finish()
        }
    }

    impl SdrServerSocket {
        /// À partir de `server.networking_messages()` (ou du client Steam) et du SteamID
        /// du serveur. Les clients visent [`super::relay_addr`] de ce SteamID.
        #[must_use]
        pub fn new(messages: NetworkingMessages, own_steam_id: u64) -> Self {
            Self(Inner::new(messages, own_steam_id))
        }

        /// Adresse publique à déclarer à `netcode`.
        #[must_use]
        pub fn public_addr(&self) -> SocketAddr {
            self.0.own
        }
    }

    impl ServerSocket for SdrServerSocket {
        fn is_encrypted(&self) -> bool {
            false
        }
        fn is_reliable(&self) -> bool {
            false
        }
        fn addr(&self) -> io::Result<SocketAddr> {
            Ok(self.0.own)
        }
        fn is_closed(&mut self) -> bool {
            self.0.closed
        }
        fn close(&mut self) {
            self.0.closed = true;
        }
        fn connection_denied(&mut self, _addr: SocketAddr) {}
        fn connection_accepted(&mut self, _client_id: u64, _addr: SocketAddr) {}
        fn disconnect(&mut self, _addr: SocketAddr) {}
        fn preupdate(&mut self) {}
        fn try_recv(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
            self.0.try_recv(buffer)
        }
        fn postupdate(&mut self) {}
        fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
            self.0.send(addr, packet)
        }
    }

    /// Socket client par Steam Datagram Relay.
    pub struct SdrClientSocket(Inner);

    impl fmt::Debug for SdrClientSocket {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("SdrClientSocket")
                .field("addr", &self.0.own)
                .finish()
        }
    }

    impl SdrClientSocket {
        /// À partir de `client.networking_messages()` et du SteamID du joueur.
        #[must_use]
        pub fn new(messages: NetworkingMessages, own_steam_id: u64) -> Self {
            Self(Inner::new(messages, own_steam_id))
        }
    }

    impl ClientSocket for SdrClientSocket {
        fn is_encrypted(&self) -> bool {
            false
        }
        fn is_reliable(&self) -> bool {
            false
        }
        fn addr(&self) -> io::Result<SocketAddr> {
            Ok(self.0.own)
        }
        fn is_closed(&mut self) -> bool {
            self.0.closed
        }
        fn close(&mut self) {
            self.0.closed = true;
        }
        fn preupdate(&mut self) {}
        fn try_recv(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
            self.0.try_recv(buffer)
        }
        fn postupdate(&mut self) {}
        fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
            self.0.send(addr, packet)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_addresses_roundtrip() {
        let id = 76_561_198_000_000_042;
        let addr = relay_addr(id);
        assert_eq!(steam_id_of(addr), Some(id));
        assert_eq!(steam_id_of("127.0.0.1:5000".parse().unwrap()), None);
        assert!(TransportKind::Both.uses_relay() && TransportKind::Both.uses_udp());
        if !cfg!(feature = "steam") {
            let err = require_steam("Steam Datagram Relay")
                .unwrap_err()
                .to_string();
            assert!(err.contains("--features steam"), "{err}");
        }
    }
}
