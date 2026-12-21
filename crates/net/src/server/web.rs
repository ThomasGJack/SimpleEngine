//! Phase 38 (Toile) : joueurs dans le navigateur.
//!
//! Le serveur ouvre, en plus de son UDP, une socket WebSocket et / ou WebTransport
//! (`[web]` du `.seserver`). Ce sont des sockets `netcode` comme les autres : un joueur
//! navigateur et un joueur PC sont dans la même partie, répliquée de la même façon.
//!
//! Les sockets web tournent sur un runtime tokio à elles (2 threads), gardé par
//! [`WebSockets`] tant que le serveur vit. WebTransport utilise un certificat autosigné
//! valable 14 jours : le navigateur le reconnaît par son empreinte SHA-256, donnée dans
//! l'adresse de la page ([`WebAccess::join_query`]).
//!
//! Mode sécurisé (`secure = true`) : comme un joueur PC, le navigateur présente un jeton de
//! connexion signé par la clé du serveur (`NetServer::issue_web_connect_token`, outil
//! d'admin `admin_connect_token`), passé à la page par `token=…` ; le jeton désigne la
//! socket web et l'adresse à joindre.

use std::net::{IpAddr, SocketAddr};

use serde::Serialize;

#[cfg(feature = "web")]
use renet2_netcode::BoxedSocket;

use crate::{NetError, ServerConfig};

/// Comment un navigateur rejoint ce serveur.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct WebAccess {
    /// Adresse WebSocket (`ws://ip:port`) et numéro de socket `netcode`.
    pub websocket: Option<(String, u8)>,
    /// Adresse WebTransport (`https://ip:port`) et numéro de socket `netcode`.
    pub webtransport: Option<(String, u8)>,
    /// Empreinte SHA-256 (hexadécimal) du certificat WebTransport autosigné.
    pub cert_hash: Option<String>,
    /// Mode sécurisé : chaque joueur navigateur a besoin d'un jeton (`token=…`).
    pub secure: bool,
}

/// Transport d'un joueur navigateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WebTransportKind {
    /// WebTransport (QUIC, certificat autosigné).
    WebTransport,
    /// WebSocket (TCP, secours).
    WebSocket,
}

impl WebTransportKind {
    /// Nom lisible (`webtransport`, `websocket`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::WebTransport => "webtransport",
            Self::WebSocket => "websocket",
        }
    }
}

impl WebAccess {
    /// Paramètres de la page du client navigateur (`index.html?…`) : WebTransport d'abord,
    /// WebSocket en secours. Vide si aucun accès web n'est ouvert.
    #[must_use]
    pub fn join_query(&self) -> String {
        let mut parts = Vec::new();
        if let Some((url, socket)) = &self.webtransport {
            parts.push(format!("wt={url}&wt_socket={socket}"));
            if let Some(hash) = &self.cert_hash {
                parts.push(format!("cert={hash}"));
            }
        }
        if let Some((url, socket)) = &self.websocket {
            parts.push(format!("ws={url}&ws_socket={socket}"));
        }
        parts.join("&")
    }
}

/// Adresse que verra un navigateur de la même machine : la boucle locale si le serveur
/// écoute partout.
#[cfg(feature = "web")]
fn visible(ip: IpAddr, port: u16) -> SocketAddr {
    if ip.is_unspecified() {
        SocketAddr::from(([127, 0, 0, 1], port))
    } else {
        SocketAddr::new(ip, port)
    }
}

/// Sockets `netcode` en plus de l'UDP, chacune avec ses adresses publiques.
pub(crate) type ExtraSockets = Vec<(renet2_netcode::BoxedSocket, Vec<SocketAddr>)>;

/// Sockets web ouvertes et leur runtime.
pub(crate) struct WebSockets {
    /// Runtime des sockets (doit vivre aussi longtemps qu'elles).
    #[cfg(feature = "web")]
    _runtime: tokio::runtime::Runtime,
    pub(crate) access: WebAccess,
    /// Pour chaque socket web : transport, numéro `netcode` et adresses publiques (celles
    /// que portent les jetons du mode sécurisé).
    pub(crate) sockets: Vec<(WebTransportKind, u8, Vec<SocketAddr>)>,
}

impl WebSockets {
    /// Socket web du transport `kind`, si elle est ouverte.
    pub(crate) fn socket(&self, kind: WebTransportKind) -> Option<(u8, &[SocketAddr])> {
        self.sockets
            .iter()
            .find(|(k, _, _)| *k == kind)
            .map(|(_, id, addrs)| (*id, addrs.as_slice()))
    }
}

impl WebSockets {
    /// Ouvre les sockets demandées par `config.web`. `first_index` est le numéro de la
    /// première socket `netcode` qu'elles occuperont ; `extra_public` les adresses publiques
    /// à annoncer en plus (réseau local, `public_addresses`).
    #[cfg(feature = "web")]
    pub(crate) fn open(
        config: &ServerConfig,
        first_index: usize,
        extra_public: &[IpAddr],
    ) -> Result<(Self, ExtraSockets), NetError> {
        use renet2_netcode::{
            WebServerDestination, WebSocketAcceptor, WebSocketServer, WebSocketServerConfig,
            WebTransportServer, WebTransportServerConfig,
        };

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("se-web")
            .enable_all()
            .build()
            .map_err(|e| NetError::Transport(format!("runtime des sockets web : {e}")))?;
        let max_clients = config.slots + config.lobby.queue_size;
        let addresses = |port: u16| {
            let mut list = vec![visible(config.bind, port)];
            for ip in extra_public {
                let a = SocketAddr::new(*ip, port);
                if !list.contains(&a) {
                    list.push(a);
                }
            }
            list
        };
        let mut sockets = Vec::new();
        let mut opened = Vec::new();
        let mut access = WebAccess {
            secure: config.secure,
            ..WebAccess::default()
        };
        if config.web.webtransport_port != 0 {
            let listen = SocketAddr::new(config.bind, config.web.webtransport_port);
            let public = addresses(config.web.webtransport_port);
            let destinations: Vec<WebServerDestination> =
                public.iter().map(|a| (*a).into()).collect();
            let (wt_config, hash) = WebTransportServerConfig::new_selfsigned_with_proxies(
                listen,
                destinations,
                max_clients,
            )
            .map_err(|e| NetError::Transport(format!("certificat WebTransport : {e}")))?;
            let server =
                WebTransportServer::new(wt_config, runtime.handle().clone()).map_err(|e| {
                    NetError::Bind {
                        addr: listen,
                        reason: format!("WebTransport : {e}"),
                    }
                })?;
            let index = first_index + sockets.len();
            access.webtransport = Some((format!("https://{}", public[0]), socket_id(index)?));
            access.cert_hash = Some(hash.hash.iter().map(|b| format!("{b:02x}")).collect());
            opened.push((
                WebTransportKind::WebTransport,
                socket_id(index)?,
                public.clone(),
            ));
            sockets.push((BoxedSocket::new(server), public));
        }
        if config.web.websocket_port != 0 {
            let listen = SocketAddr::new(config.bind, config.web.websocket_port);
            let mut ws_config = WebSocketServerConfig::new(listen, max_clients);
            ws_config.acceptor = WebSocketAcceptor::Plain {
                has_tls_proxy: config.web.websocket_tls_proxy,
            };
            let server =
                WebSocketServer::new(ws_config, runtime.handle().clone()).map_err(|e| {
                    NetError::Bind {
                        addr: listen,
                        reason: format!("WebSocket : {e}"),
                    }
                })?;
            let public = addresses(config.web.websocket_port);
            let index = first_index + sockets.len();
            access.websocket = Some((format!("ws://{}", public[0]), socket_id(index)?));
            opened.push((
                WebTransportKind::WebSocket,
                socket_id(index)?,
                public.clone(),
            ));
            sockets.push((BoxedSocket::new(server), public));
        }
        Ok((
            Self {
                _runtime: runtime,
                access,
                sockets: opened,
            },
            sockets,
        ))
    }

    /// Sans la feature `web`, un `[web]` actif est une erreur claire.
    #[cfg(not(feature = "web"))]
    pub(crate) fn open(
        config: &ServerConfig,
        _first_index: usize,
        _extra_public: &[IpAddr],
    ) -> Result<(Self, ExtraSockets), NetError> {
        if config.web.enabled() {
            return Err(NetError::Config {
                path: "[web]".into(),
                reason: "ce serveur est compilé sans la feature `web` de se_net : les joueurs navigateur ne peuvent pas entrer (compiler le binaire `server`, qui l'active, ou retirer la section [web])".into(),
            });
        }
        Ok((
            Self {
                access: WebAccess::default(),
                sockets: Vec::new(),
            },
            Vec::new(),
        ))
    }
}

#[cfg(feature = "web")]
fn socket_id(index: usize) -> Result<u8, NetError> {
    u8::try_from(index)
        .map_err(|_| NetError::Transport("trop de sockets netcode (255 au plus)".into()))
}
