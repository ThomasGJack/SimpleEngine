//! Partie d'un ami, rejointe par un code (phase 215) : le navigateur n'a pas d'UDP, il passe par
//! le relais en WebSocket. Les paquets du jeu y voyagent chiffrés jusqu'à l'hôte.
//!
//! `index.html?code=8E9EC9#SECRET`. Le relais et le nom du jeu viennent du build
//! (`[multiplayer] relay` du projet), ou de `&relay=serelais://…&app=NOM`.

use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use renet2_netcode::{
    ClientAuthentication, ClientSocket, NetcodeClientTransport, NetcodeTransportError,
};
use se_invite::peer::{Guest, GuestState, Hop, Posts, Table};
use se_invite::{Invitation, RelayAddress, RoomKind};
use se_net::NETCODE_PROTOCOL_ID;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{BinaryType, MessageEvent, WebSocket};

/// Nom de cette liaison dans l'état publié.
pub(crate) const VIA: &str = "amis";
const AGAIN: Duration = Duration::from_secs(2);
/// Le jeu veut une adresse : l'hôte n'en montre pas.
const SOMEWHERE: SocketAddr = SocketAddr::V4(std::net::SocketAddrV4::new(
    std::net::Ipv4Addr::LOCALHOST,
    1,
));

type Queue = Arc<Mutex<VecDeque<Vec<u8>>>>;

fn push(queue: &Queue, packet: Vec<u8>) {
    let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
    queue.push_back(packet);
}

fn pop(queue: &Queue) -> Option<Vec<u8>> {
    let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
    queue.pop_front()
}

/// Les deux files d'une connexion du jeu.
#[derive(Debug, Clone, Default)]
struct Queues {
    arrived: Queue,
    leaving: Queue,
}

/// Une connexion du jeu, vue par `netcode`.
#[derive(Debug)]
struct FriendSocket {
    queues: Queues,
    closed: bool,
}

impl ClientSocket for FriendSocket {
    fn is_encrypted(&self) -> bool {
        // Comme un joueur UDP : `netcode` chiffre lui-même.
        false
    }

    fn is_reliable(&self) -> bool {
        false
    }

    fn addr(&self) -> std::io::Result<SocketAddr> {
        Err(ErrorKind::AddrNotAvailable.into())
    }

    fn is_closed(&mut self) -> bool {
        self.closed
    }

    fn close(&mut self) {
        self.closed = true;
    }

    fn preupdate(&mut self) {}

    fn try_recv(&mut self, buffer: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        let packet = pop(&self.queues.arrived).ok_or(ErrorKind::WouldBlock)?;
        let room = buffer
            .get_mut(..packet.len())
            .ok_or(ErrorKind::InvalidData)?;
        room.copy_from_slice(&packet);
        Ok((packet.len(), SOMEWHERE))
    }

    fn postupdate(&mut self) {}

    fn send(&mut self, _: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
        push(&self.queues.leaving, packet.to_vec());
        Ok(())
    }
}

/// La partie de l'ami.
pub(crate) struct Friends {
    guest: Guest,
    relay: usize,
    url: String,
    line: Option<WebSocket>,
    opened: Option<Duration>,
    /// Paquets arrivés du relais.
    heard: Queue,
    /// Garde le rappel de la prise en vie.
    listener: Closure<dyn FnMut(MessageEvent)>,
    seats: HashMap<u16, Queues>,
    next: u16,
    /// Numéro de l'hôte à la dernière connexion.
    host: Option<u32>,
}

impl Friends {
    /// `typed` : le code, avec le secret du lien s'il y en a un.
    pub(crate) fn join(
        typed: &str,
        relay: Option<&str>,
        app: Option<String>,
        name: &str,
    ) -> Result<Self, JsValue> {
        let fail = |e: se_invite::InviteError| JsValue::from_str(&e.to_string());
        let invitation: Invitation = typed.parse().map_err(fail)?;
        let relay = relay.ok_or(
            "ce jeu ne s'ouvre pas aux amis dans un navigateur : son créateur doit donner un relais (« relay » dans [multiplayer] du .seproj)",
        )?;
        let relay: RelayAddress = relay.parse().map_err(fail)?;
        let table = Table {
            kind: RoomKind::Game,
            app: app.unwrap_or_default(),
            name: name.to_owned(),
            hide_address: true,
            can_host: false,
        };
        let mut guest = Guest::new(table, invitation);
        let index = guest.add_relay(relay.key, false);
        let heard = Queue::default();
        let arriving = Arc::clone(&heard);
        let listener = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
            push(&arriving, js_sys::Uint8Array::new(&e.data()).to_vec());
        });
        Ok(Self {
            guest,
            relay: index,
            url: relay.web_url(),
            line: None,
            opened: None,
            heard,
            listener,
            seats: HashMap::new(),
            next: 0,
            host: None,
        })
    }

    /// Code, sans le secret.
    pub(crate) fn code(&self) -> String {
        self.guest.invitation().code.to_string()
    }

    pub(crate) fn state(&self) -> &GuestState {
        self.guest.state()
    }

    /// Un autre ami a repris la partie : l'ancienne connexion ne mène plus à rien.
    pub(crate) fn has_moved(&self) -> bool {
        match self.guest.state() {
            GuestState::Open(host) => self.host.is_some_and(|known| known != *host),
            GuestState::Paused | GuestState::Failed(_) => true,
            _ => false,
        }
    }

    /// Ce que le joueur doit savoir, sinon la partie est ouverte.
    pub(crate) fn text(&self) -> Option<String> {
        let host = match self.guest.host_name() {
            "" => "l'hôte",
            name => name,
        };
        match self.guest.state() {
            GuestState::Searching => Some("Recherche de la partie…".to_owned()),
            GuestState::Asking => Some(format!("En attente de l'accord de {host}…")),
            GuestState::Paused | GuestState::TakeOver(_) => Some(format!(
                "{host} n'est plus là. La partie reprend dès qu'un ami la rouvre…"
            )),
            GuestState::Failed(e) => Some(e.to_string()),
            GuestState::Open(_) => None,
        }
    }

    fn connect(&mut self, now: Duration) {
        let up = |line: &WebSocket| line.ready_state() <= WebSocket::OPEN;
        if self.line.as_ref().is_some_and(up) || self.opened.is_some_and(|at| now < at + AGAIN) {
            return;
        }
        self.opened = Some(now);
        self.line = match WebSocket::new(&self.url) {
            Ok(line) => {
                line.set_binary_type(BinaryType::Arraybuffer);
                line.set_onmessage(Some(self.listener.as_ref().unchecked_ref()));
                Some(line)
            }
            Err(e) => {
                crate::log(&format!("Toile : relais « {} » : {e:?}", self.url));
                None
            }
        };
    }

    fn post(&self, posts: Posts) {
        let open = |line: &&WebSocket| line.ready_state() == WebSocket::OPEN;
        let Some(line) = self.line.as_ref().filter(open) else {
            return;
        };
        for (hop, packet) in posts {
            // Un paquet perdu est renvoyé par la suite.
            if matches!(hop, Hop::Relay(_)) {
                let _ = line.send_with_u8_array(&packet);
            }
        }
    }

    /// Fait circuler les paquets. À appeler avant et après chaque étape du jeu.
    pub(crate) fn turn(&mut self, now: Duration) {
        self.connect(now);
        let mut posts = Posts::new();
        while let Some(packet) = pop(&self.heard) {
            self.guest
                .receive(Hop::Relay(self.relay), &packet, now, &mut posts);
        }
        self.guest.tick(now, &mut posts);
        while let Some((port, packet)) = self.guest.next_packet() {
            if let Some(seat) = self.seats.get(&port) {
                push(&seat.arrived, packet);
            }
        }
        for (port, seat) in &self.seats {
            while let Some(packet) = pop(&seat.leaving) {
                self.guest.send(*port, &packet, now, &mut posts);
            }
        }
        // Une connexion abandonnée a rendu ses files.
        self.seats
            .retain(|_, seat| Arc::strong_count(&seat.arrived) > 1);
        self.post(posts);
    }

    /// Nouvelle connexion au serveur de l'hôte.
    pub(crate) fn transport(
        &mut self,
        now: Duration,
    ) -> Result<(NetcodeClientTransport, SocketAddr, &'static str), JsValue> {
        let GuestState::Open(host) = self.guest.state() else {
            return Err(self.text().unwrap_or_default().into());
        };
        self.host = Some(*host);
        self.next = self.next.wrapping_add(1);
        let queues = Queues::default();
        self.seats.insert(self.next, queues.clone());
        let socket = FriendSocket {
            queues,
            closed: false,
        };
        let auth = ClientAuthentication::Unsecure {
            socket_id: 0,
            server_addr: SOMEWHERE,
            client_id: (js_sys::Math::random() * 9.0e15) as u64 + 1,
            user_data: None,
            protocol_id: NETCODE_PROTOCOL_ID,
        };
        let transport = NetcodeClientTransport::new(now, auth, socket)
            .map_err(|e| JsValue::from_str(&format!("transport : {e:?}")))?;
        Ok((transport, SOMEWHERE, VIA))
    }

    /// Dit au revoir : la place se libère tout de suite.
    pub(crate) fn leave(&mut self, now: Duration) {
        self.turn(now);
        let mut posts = Posts::new();
        self.guest.leave(now, &mut posts);
        self.post(posts);
    }
}
