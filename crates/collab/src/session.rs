//! Session de collaboration : hôte ou invité.

use std::collections::{BTreeMap, VecDeque};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use se_command::{Command, CommandHistory, EntityId, IdAllocator, world_snapshot};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, SerializedComponents};

use crate::wire::{
    IO_TIMEOUT, MAX_COMMANDS, MAX_HELLO, MAX_SCENE, Msg, PROTOCOL_VERSION, PeerInfo, PeerKind,
    Snapshot, read_loop, send,
};
use crate::{CollabError, shareable};

/// Port par défaut d'une session (TCP).
pub const DEFAULT_COLLAB_PORT: u16 = 7979;

/// Taille de la plage d'IDs de chaque éditeur : l'éditeur n° `p` crée ses entités à
/// partir de `p × ID_RANGE + 1` (l'hôte, n° 0, garde les IDs de la scène).
pub const ID_RANGE: u64 = 1 << 40;

/// Connexions acceptées en même temps par l'hôte.
const MAX_CONNECTIONS: usize = 32;
/// Numéro d'éditeur le plus grand : ses IDs tiennent dans 63 bits.
const MAX_PEER: u32 = 1 << 22;
/// Longueur d'un nom d'éditeur, en caractères.
const MAX_NAME: usize = 40;

const JOIN_TIMEOUT: Duration = Duration::from_secs(5);

/// Ce qui s'est passé pendant un [`CollabSession::pump`].
#[derive(Debug, Clone, PartialEq)]
pub enum CollabEvent {
    /// Un éditeur a rejoint la session.
    PeerJoined(PeerInfo),
    /// Un éditeur est parti.
    PeerLeft(PeerInfo),
    /// Scène reçue de l'hôte (à l'arrivée) : l'historique local doit être vidé.
    Synced {
        /// Nombre d'entités reçues.
        entities: usize,
    },
    /// Commande d'un autre éditeur appliquée ici.
    Applied {
        /// Éditeur d'origine.
        origin: u32,
        /// Type de commande (`set_component`…).
        kind: &'static str,
    },
    /// (Hôte) commande d'un éditeur refusée ; il a reçu la scène de référence.
    Rejected {
        /// Éditeur concerné.
        peer: u32,
        /// Raison (erreur de la commande).
        reason: String,
    },
    /// (Invité) une de nos commandes a été refusée : scène de l'hôte rechargée.
    Resynced {
        /// Raison donnée par l'hôte.
        reason: String,
    },
    /// (Salon) une de nos commandes a été refusée par le serveur, et défaite ici.
    Undone {
        /// Raison donnée par le serveur.
        reason: String,
        /// Son numéro dans l'historique ([`CommandHistory::forget`]).
        serial: u64,
        /// Elle venait d'une IA.
        ai: bool,
    },
    /// Connexion perdue.
    Disconnected(String),
    /// Message illisible ou refus.
    Error(String),
}

enum Incoming {
    Connected(u64, TcpStream),
    Msg(u64, Result<Msg, String>),
    Closed(u64),
}

struct Conn {
    stream: TcpStream,
    peer: Option<u32>,
}

/// Commande locale envoyée à l'hôte, pas encore revenue.
struct Unacked {
    command: Command,
    /// De quoi la défaire ; `None` si elle n'a pas pu être appliquée ici.
    inverse: Option<Command>,
    ai: bool,
    serial: u64,
}

/// Objet d'une scène partagée : numéro, composants, rang dans la scène.
pub type RoomEntity = (EntityId, SerializedComponents, Option<u64>);

/// Commandes à envoyer au serveur d'équipe ([`CollabSession::take_unsent`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Unsent {
    /// Place de la première dans tout ce que cet éditeur a envoyé.
    pub first: u64,
    /// Chaque commande, et si elle vient d'une IA.
    pub items: Vec<(bool, Command)>,
}

/// Scène à donner aux autres : objets identifiés, dans l'ordre de la scène. Ce que le moteur
/// recalcule n'y est pas.
#[must_use]
pub fn room_scene(world: &mut World, registry: &ComponentRegistry) -> Vec<RoomEntity> {
    se_core::scene_entities(world, registry)
        .into_iter()
        .enumerate()
        .filter_map(|(rank, e)| {
            let order = world.get::<se_core::SceneOrder>(e).map(|o| o.0);
            Some((
                *world.get::<EntityId>(e)?,
                registry.serialize_entity(world, e).ok()?,
                order.or(Some(rank as u64)),
            ))
        })
        .collect()
}

enum Role {
    Host {
        token: String,
        conns: BTreeMap<u64, Conn>,
        next_peer: u32,
    },
    Guest {
        stream: TcpStream,
        connected: bool,
    },
    /// Phase 223 : salon d'un serveur d'équipe. L'appelant porte les messages.
    Room {
        /// Nos commandes déjà revenues dans l'ordre du serveur.
        acked: u64,
        /// Celles de `unacked` déjà parties.
        sent: usize,
    },
}

/// Une session d'édition à plusieurs, vue d'un éditeur.
///
/// À chaque image de l'éditeur : [`Self::before_local`], puis les modifications locales
/// (interface, MCP) par le [`CommandHistory`], puis [`Self::after_local`] et
/// [`Self::pump`].
pub struct CollabSession {
    role: Role,
    rx: Receiver<Incoming>,
    addr: SocketAddr,
    me: u32,
    peers: Vec<PeerInfo>,
    own_next: Option<u64>,
    /// `before_local` a posé notre allocateur d'IDs (et `after_local` doit le relire).
    local_open: bool,
    pending_snapshot: Option<Vec<RoomEntity>>,
    /// (Invité) nos commandes que l'hôte n'a pas encore relayées, dans l'ordre d'envoi.
    unacked: VecDeque<Unacked>,
    /// (Invité) les commandes de `unacked` sont défaites : le monde est celui de l'hôte.
    rolled_back: bool,
    stop: Arc<AtomicBool>,
}

fn io_err(what: impl Into<String>) -> impl FnOnce(std::io::Error) -> CollabError {
    let what = what.into();
    move |e| CollabError::Io {
        what,
        message: e.to_string(),
    }
}

/// Compare sans s'arrêter à la première différence : le temps de réponse ne renseigne pas
/// sur le jeton.
fn same_token(given: &str, expected: &str) -> bool {
    given.len() == expected.len()
        && given
            .bytes()
            .zip(expected.bytes())
            .fold(0, |diff, (a, b)| diff | (a ^ b))
            == 0
}

fn snapshot(world: &mut World, registry: &ComponentRegistry) -> Snapshot {
    world_snapshot(world, registry)
        .map(|s| s.into_iter().collect())
        .unwrap_or_default()
}

fn unranked(snap: Snapshot) -> Vec<RoomEntity> {
    snap.into_iter().map(|(id, c)| (id, c, None)).collect()
}

/// Remplace toutes les entités identifiées du monde par la photographie.
fn apply_snapshot(world: &mut World, registry: &ComponentRegistry, snap: Vec<RoomEntity>) -> usize {
    let mut q = world.query::<(Entity, &EntityId)>();
    let old: Vec<Entity> = q.iter(world).map(|(e, _)| e).collect();
    for e in old {
        world.despawn(e);
    }
    let mut n = 0;
    // Objets attachés : chaque parent existe avant ses enfants.
    let snap = se_ecs::parents_first(snap, |(id, c, _)| (Some(id.0), se_ecs::parent_id(c)));
    for (id, components, scene_order) in snap {
        let create = |components| Command::CreateEntity {
            id: Some(id),
            components,
            scene_order,
        };
        let mut free = components.clone();
        // Parent absent de la scène reçue : l'objet est gardé, sans son lien.
        if create(components).apply(world, registry).is_ok()
            || free.remove(se_ecs::PARENT).is_some() && create(free).apply(world, registry).is_ok()
        {
            n += 1;
        }
    }
    n
}

impl CollabSession {
    /// Héberge une session sur `addr` (ex. `127.0.0.1:7979`, ou `0.0.0.0:7979` pour le
    /// réseau local) ; les invités doivent donner `token`.
    ///
    /// # Errors
    /// [`CollabError::Io`] si l'adresse est prise ou invalide.
    pub fn host(addr: &str, token: &str, name: &str, kind: PeerKind) -> Result<Self, CollabError> {
        let listener = TcpListener::bind(addr).map_err(io_err(format!("écoute sur {addr}")))?;
        let local = listener.local_addr().map_err(io_err("adresse locale"))?;
        listener
            .set_nonblocking(true)
            .map_err(io_err("écoute non bloquante"))?;
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_accept = Arc::clone(&stop);
        thread::Builder::new()
            .name("collab-accept".into())
            .spawn(move || accept_loop(&listener, &tx, &stop_accept))
            .map_err(io_err("fil d'écoute"))?;
        Ok(Self {
            role: Role::Host {
                token: token.to_owned(),
                conns: BTreeMap::new(),
                next_peer: 1,
            },
            rx,
            addr: local,
            me: 0,
            peers: vec![PeerInfo {
                id: 0,
                name: name.to_owned(),
                kind,
                selected: None,
                edits: 0,
            }],
            own_next: None,
            local_open: false,
            pending_snapshot: None,
            unacked: VecDeque::new(),
            rolled_back: false,
            stop,
        })
    }

    /// Rejoint la session de `addr` ; attend la scène de l'hôte (appliquée au prochain
    /// [`Self::pump`]).
    ///
    /// # Errors
    /// [`CollabError::Io`] (hôte injoignable), [`CollabError::Refused`] (jeton, version),
    /// [`CollabError::Timeout`].
    pub fn join(addr: &str, token: &str, name: &str, kind: PeerKind) -> Result<Self, CollabError> {
        let target = addr
            .to_socket_addrs()
            .map_err(io_err(format!("adresse « {addr} »")))?
            .next()
            .ok_or_else(|| CollabError::Timeout(addr.to_owned()))?;
        let mut stream = TcpStream::connect_timeout(&target, JOIN_TIMEOUT)
            .map_err(io_err(format!("connexion à {addr}")))?;
        let _ = stream.set_nodelay(true);
        send(
            &mut stream,
            &Msg::Hello {
                protocol: PROTOCOL_VERSION,
                token: token.to_owned(),
                name: name.to_owned(),
                kind,
            },
        )
        .map_err(io_err("envoi du bonjour"))?;
        let (tx, rx) = channel();
        let reader = stream.try_clone().map_err(io_err("flux"))?;
        let tx_read = tx.clone();
        thread::Builder::new()
            .name("collab-read".into())
            .spawn(move || {
                read_loop(reader, MAX_SCENE, MAX_SCENE, |m| {
                    tx_read.send(Incoming::Msg(0, m)).is_ok()
                });
                let _ = tx_read.send(Incoming::Closed(0));
            })
            .map_err(io_err("fil de lecture"))?;
        drop(tx);
        let deadline = Instant::now() + JOIN_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(Incoming::Msg(
                    _,
                    Ok(Msg::Welcome {
                        peer,
                        snapshot,
                        peers,
                    }),
                )) => {
                    if !(1..=MAX_PEER).contains(&peer) {
                        return Err(CollabError::Refused(format!(
                            "numéro d'éditeur {peer} invalide"
                        )));
                    }
                    return Ok(Self {
                        role: Role::Guest {
                            stream,
                            connected: true,
                        },
                        rx,
                        addr: target,
                        me: peer,
                        peers,
                        own_next: Some(u64::from(peer) * ID_RANGE + 1),
                        local_open: false,
                        pending_snapshot: Some(unranked(snapshot)),
                        unacked: VecDeque::new(),
                        rolled_back: false,
                        stop: Arc::new(AtomicBool::new(false)),
                    });
                }
                Ok(Incoming::Msg(_, Ok(Msg::Refused { reason }))) => {
                    return Err(CollabError::Refused(reason));
                }
                Ok(Incoming::Closed(_)) => {
                    return Err(CollabError::Refused("connexion fermée par l'hôte".into()));
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    return Err(CollabError::Timeout(addr.to_owned()));
                }
            }
        }
    }

    /// Entre dans un salon d'un serveur d'équipe sous le numéro `peer`. `scene` : ce que le
    /// serveur a donné, appliqué au prochain [`Self::pump`] ; `None` : la scène d'ici est celle
    /// du salon. L'appelant porte les messages : [`Self::take_unsent`] pour ce qui part,
    /// [`Self::room_apply`], [`Self::room_refuse`] et [`Self::room_peers`] pour ce qui arrive.
    ///
    /// # Errors
    /// [`CollabError::Refused`] : numéro impossible.
    pub fn room(peer: u32, scene: Option<Vec<RoomEntity>>) -> Result<Self, CollabError> {
        if !(1..=MAX_PEER).contains(&peer) {
            return Err(CollabError::Refused(format!(
                "numéro d'éditeur {peer} invalide"
            )));
        }
        Ok(Self {
            role: Role::Room { acked: 0, sent: 0 },
            rx: channel().1,
            addr: SocketAddr::from(([0, 0, 0, 0], 0)),
            me: peer,
            peers: Vec::new(),
            own_next: Some(u64::from(peer) * ID_RANGE + 1),
            local_open: false,
            pending_snapshot: scene,
            unacked: VecDeque::new(),
            rolled_back: false,
            stop: Arc::new(AtomicBool::new(false)),
        })
    }

    /// `true` dans un salon d'un serveur d'équipe.
    #[must_use]
    pub fn is_room(&self) -> bool {
        matches!(self.role, Role::Room { .. })
    }

    /// `true` si tout ce qui a été fait ici est revenu dans l'ordre du serveur.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.unacked.is_empty() && self.pending_snapshot.is_none()
    }

    /// (Salon) commandes locales pas encore envoyées.
    pub fn take_unsent(&mut self) -> Option<Unsent> {
        let Role::Room { acked, sent } = &mut self.role else {
            return None;
        };
        let items: Vec<(bool, Command)> = self
            .unacked
            .iter()
            .skip(*sent)
            .map(|u| (u.ai, u.command.clone()))
            .collect();
        if items.is_empty() {
            return None;
        }
        let first = *acked + *sent as u64;
        *sent = self.unacked.len();
        Some(Unsent { first, items })
    }

    /// (Salon) connexion reprise : le serveur a déjà pris `taken` de nos commandes.
    pub fn resumed(&mut self, taken: u64) {
        if let Role::Room { acked, sent } = &mut self.role {
            let known = usize::try_from(taken.saturating_sub(*acked)).unwrap_or(usize::MAX);
            *sent = known.min(self.unacked.len());
        }
    }

    fn acknowledged(&mut self) -> Option<Unacked> {
        if let Role::Room { acked, sent } = &mut self.role {
            *acked += 1;
            *sent = sent.saturating_sub(1);
        }
        self.unacked.pop_front()
    }

    /// Pose la scène reçue à l'arrivée.
    fn open_scene(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        events: &mut Vec<CollabEvent>,
    ) {
        if let Some(snap) = self.pending_snapshot.take() {
            let entities = apply_snapshot(world, registry, snap);
            events.push(CollabEvent::Synced { entities });
        }
    }

    /// (Salon) commande acceptée par le serveur, dans son ordre.
    pub fn room_apply(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        origin: u32,
        command: Command,
    ) -> Vec<CollabEvent> {
        let mut events = Vec::new();
        self.open_scene(world, registry, &mut events);
        self.ordered(origin, command, world, registry, &mut events);
        events
    }

    /// (Salon) notre plus ancienne commande en route a été refusée : elle est défaite ici, et
    /// les suivantes remises.
    pub fn room_refuse(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        reason: String,
    ) -> Vec<CollabEvent> {
        let mut events = Vec::new();
        self.open_scene(world, registry, &mut events);
        self.roll_back_unacked(world, registry);
        events.extend(self.acknowledged().map(|own| CollabEvent::Undone {
            reason,
            serial: own.serial,
            ai: own.ai,
        }));
        events
    }

    /// (Salon) personnes présentes.
    pub fn room_peers(&mut self, peers: Vec<PeerInfo>) {
        self.peers = peers;
    }

    /// Adresse d'écoute (hôte) ou de l'hôte (invité).
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// `true` pour l'hôte.
    #[must_use]
    pub fn is_host(&self) -> bool {
        matches!(self.role, Role::Host { .. })
    }

    /// Numéro de cet éditeur dans la session (0 = hôte).
    #[must_use]
    pub fn peer_id(&self) -> u32 {
        self.me
    }

    /// `false` si l'invité a perdu l'hôte.
    #[must_use]
    pub fn connected(&self) -> bool {
        match &self.role {
            Role::Host { .. } | Role::Room { .. } => true,
            Role::Guest { connected, .. } => *connected,
        }
    }

    /// Éditeurs de la session (celui-ci compris).
    #[must_use]
    pub fn peers(&self) -> &[PeerInfo] {
        &self.peers
    }

    /// Indique l'entité sélectionnée ici (présence vue par les autres).
    pub fn set_selected(&mut self, selected: Option<EntityId>) {
        let me = self.me;
        let Some(info) = self.peers.iter_mut().find(|p| p.id == me) else {
            return;
        };
        if info.selected == selected {
            return;
        }
        info.selected = selected;
        match &mut self.role {
            Role::Host { .. } => self.broadcast_roster(),
            Role::Guest { stream, .. } => {
                let _ = send(stream, &Msg::Presence { selected });
            }
            // L'appelant la donne au serveur.
            Role::Room { .. } => {}
        }
    }

    /// À appeler avant les modifications locales : les créations prendront leurs IDs dans
    /// la plage de cet éditeur.
    pub fn before_local(&mut self, world: &mut World) {
        let next = *self.own_next.get_or_insert_with(|| {
            // Hôte : à la suite des IDs de la scène (hors plages des invités).
            let mut q = world.query::<&EntityId>();
            q.iter(world)
                .map(|id| id.0)
                .filter(|id| *id < ID_RANGE)
                .max()
                .unwrap_or(0)
                + 1
        });
        let end = (next / ID_RANGE + 1) * ID_RANGE;
        world.insert_resource(IdAllocator::within(next, end));
        self.local_open = true;
    }

    /// À la place de [`Self::after_local`] pendant un essai du jeu : ce que la partie change
    /// disparaîtra à l'arrêt et ne part donc pas chez les autres.
    pub fn after_play(&mut self, world: &World, history: &mut CommandHistory) {
        if std::mem::take(&mut self.local_open)
            && let Some(alloc) = world.get_resource::<IdAllocator>()
        {
            self.own_next = Some(alloc.peek());
        }
        history.take_applied();
    }

    /// À appeler après les modifications locales : envoie les commandes appliquées par
    /// `history` (enregistrement activé ici au besoin).
    pub fn after_local(&mut self, world: &mut World, history: &mut CommandHistory) {
        history.set_record_applied(true);
        // Sans `before_local` avant (premier appel, juste après `join`), l'allocateur du
        // monde est celui de la scène locale : ne pas le prendre pour le nôtre.
        if std::mem::take(&mut self.local_open)
            && let Some(alloc) = world.get_resource::<IdAllocator>()
        {
            self.own_next = Some(alloc.peek());
        }
        let applied: Vec<Unacked> = history
            .take_applied()
            .into_iter()
            .filter_map(|a| {
                Some(Unacked {
                    command: shareable(a.command)?,
                    inverse: shareable(a.inverse),
                    ai: a.source.is_ai(),
                    serial: a.serial,
                })
            })
            .collect();
        if applied.is_empty() {
            return;
        }
        let me = self.me;
        if let Some(info) = self.peers.iter_mut().find(|p| p.id == me) {
            info.edits += applied.len() as u64;
        }
        match &mut self.role {
            Role::Host { conns, .. } => {
                for Unacked { command, .. } in applied {
                    let msg = Msg::Apply { origin: 0, command };
                    broadcast(conns, &msg);
                }
            }
            Role::Room { .. } => self.unacked.extend(applied),
            Role::Guest { stream, connected } => {
                let commands = applied.iter().map(|a| a.command.clone()).collect();
                self.unacked.extend(applied);
                if send(stream, &Msg::Commands { commands }).is_err() {
                    *connected = false;
                }
            }
        }
    }

    fn broadcast_roster(&mut self) {
        if let Role::Host { conns, .. } = &mut self.role {
            let msg = Msg::Roster {
                peers: self.peers.clone(),
            };
            broadcast(conns, &msg);
        }
    }

    /// Traite les messages reçus : arrivées, commandes des autres, présence.
    pub fn pump(&mut self, world: &mut World, registry: &ComponentRegistry) -> Vec<CollabEvent> {
        let mut events = Vec::new();
        self.open_scene(world, registry, &mut events);
        while let Ok(incoming) = self.rx.try_recv() {
            if self.is_host() {
                self.host_message(incoming, world, registry, &mut events);
            } else {
                self.guest_message(incoming, world, registry, &mut events);
            }
        }
        self.replay_unacked(world, registry);
        events
    }

    #[allow(clippy::too_many_lines)]
    fn host_message(
        &mut self,
        incoming: Incoming,
        world: &mut World,
        registry: &ComponentRegistry,
        events: &mut Vec<CollabEvent>,
    ) {
        let Role::Host {
            token,
            conns,
            next_peer,
        } = &mut self.role
        else {
            return;
        };
        match incoming {
            Incoming::Connected(_, stream) if conns.len() >= MAX_CONNECTIONS => {
                let _ = stream.shutdown(Shutdown::Both);
            }
            Incoming::Connected(conn, stream) => {
                conns.insert(conn, Conn { stream, peer: None });
            }
            Incoming::Closed(conn) => {
                if let Some(Conn {
                    peer: Some(peer), ..
                }) = conns.remove(&conn)
                    && let Some(pos) = self.peers.iter().position(|p| p.id == peer)
                {
                    let info = self.peers.remove(pos);
                    events.push(CollabEvent::PeerLeft(info));
                    broadcast(
                        conns,
                        &Msg::Roster {
                            peers: self.peers.clone(),
                        },
                    );
                }
            }
            Incoming::Msg(_, Err(e)) => events.push(CollabEvent::Error(e)),
            Incoming::Msg(conn, Ok(msg)) => {
                let Some(c) = conns.get_mut(&conn) else {
                    return;
                };
                match (msg, c.peer) {
                    (
                        Msg::Hello {
                            protocol,
                            token: given,
                            name,
                            kind,
                        },
                        None,
                    ) => {
                        let name: String = name
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(MAX_NAME)
                            .collect();
                        let refusal = if protocol != PROTOCOL_VERSION {
                            Some(format!(
                                "protocole {protocol} ; l'hôte parle le protocole {PROTOCOL_VERSION} (mettre l'éditeur à jour)"
                            ))
                        } else if !same_token(&given, token) {
                            Some("jeton de session invalide".to_owned())
                        } else if *next_peer > MAX_PEER {
                            Some("trop d'éditeurs sont passés, relancer la session".to_owned())
                        } else {
                            None
                        };
                        if let Some(reason) = refusal {
                            let _ = send(
                                &mut c.stream,
                                &Msg::Refused {
                                    reason: reason.clone(),
                                },
                            );
                            let _ = c.stream.shutdown(Shutdown::Both);
                            events.push(CollabEvent::Error(format!("{name} refusé : {reason}")));
                            return;
                        }
                        let peer = *next_peer;
                        *next_peer += 1;
                        c.peer = Some(peer);
                        let info = PeerInfo {
                            id: peer,
                            name,
                            kind,
                            selected: None,
                            edits: 0,
                        };
                        self.peers.push(info.clone());
                        let welcome = Msg::Welcome {
                            peer,
                            snapshot: snapshot(world, registry),
                            peers: self.peers.clone(),
                        };
                        let _ = send(&mut c.stream, &welcome);
                        events.push(CollabEvent::PeerJoined(info));
                        broadcast(
                            conns,
                            &Msg::Roster {
                                peers: self.peers.clone(),
                            },
                        );
                    }
                    (Msg::Commands { commands }, Some(peer)) => {
                        for command in commands {
                            // Un éditeur normal n'envoie jamais d'écriture de fichier.
                            let Some(command) = shareable(command) else {
                                events.push(CollabEvent::Error(format!(
                                    "l'éditeur n° {peer} a demandé une écriture de fichier : refusée"
                                )));
                                continue;
                            };
                            let kind = command.kind();
                            match command.clone().apply(world, registry) {
                                Ok(_) => {
                                    if let Some(p) = self.peers.iter_mut().find(|p| p.id == peer) {
                                        p.edits += 1;
                                    }
                                    broadcast(
                                        conns,
                                        &Msg::Apply {
                                            origin: peer,
                                            command,
                                        },
                                    );
                                    events.push(CollabEvent::Applied { origin: peer, kind });
                                }
                                Err(e) => {
                                    let reason = e.to_string();
                                    if let Some(c) = conns.get_mut(&conn) {
                                        let _ = send(
                                            &mut c.stream,
                                            &Msg::Resync {
                                                reason: reason.clone(),
                                                snapshot: snapshot(world, registry),
                                            },
                                        );
                                    }
                                    events.push(CollabEvent::Rejected { peer, reason });
                                }
                            }
                        }
                    }
                    (Msg::Presence { selected }, Some(peer)) => {
                        if let Some(p) = self.peers.iter_mut().find(|p| p.id == peer) {
                            p.selected = selected;
                        }
                        broadcast(
                            conns,
                            &Msg::Roster {
                                peers: self.peers.clone(),
                            },
                        );
                    }
                    (other, _) => {
                        let _ = other;
                        events.push(CollabEvent::Error(format!(
                            "message inattendu de la connexion {conn}"
                        )));
                    }
                }
            }
        }
    }

    /// (Invité) Défait nos commandes que l'hôte n'a pas encore relayées, de la dernière à la
    /// première : le monde redevient exactement celui de l'hôte.
    fn roll_back_unacked(&mut self, world: &mut World, registry: &ComponentRegistry) {
        if std::mem::replace(&mut self.rolled_back, true) {
            return;
        }
        for own in self.unacked.iter_mut().rev() {
            if let Some(inverse) = own.inverse.take() {
                let _ = inverse.apply(world, registry);
            }
        }
    }

    /// (Invité) Remet nos commandes en route par-dessus l'état de l'hôte. Une commande devenue
    /// impossible sera refusée par l'hôte aussi.
    fn replay_unacked(&mut self, world: &mut World, registry: &ComponentRegistry) {
        if !std::mem::take(&mut self.rolled_back) {
            return;
        }
        for own in &mut self.unacked {
            own.inverse = own
                .command
                .clone()
                .apply(world, registry)
                .ok()
                .map(|(_, inverse)| inverse);
        }
    }

    /// Applique une commande à sa place dans l'ordre qui fait foi.
    fn ordered(
        &mut self,
        origin: u32,
        command: Command,
        world: &mut World,
        registry: &ComponentRegistry,
        events: &mut Vec<CollabEvent>,
    ) {
        let Some(command) = shareable(command) else {
            events.push(CollabEvent::Error(
                "l'hôte a demandé une écriture de fichier : refusée".into(),
            ));
            return;
        };
        if origin == self.me {
            // Notre commande : déjà appliquée ici, sauf si une commande d'un autre vient de la
            // faire défaire.
            self.acknowledged();
            if self.rolled_back {
                let _ = command.apply(world, registry);
            }
        } else {
            // L'autre est passé avant nos commandes encore en route : on les défait, et
            // `replay_unacked` les remettra par-dessus.
            self.roll_back_unacked(world, registry);
            let kind = command.kind();
            let _ = command.apply(world, registry);
            events.push(CollabEvent::Applied { origin, kind });
        }
    }

    fn guest_message(
        &mut self,
        incoming: Incoming,
        world: &mut World,
        registry: &ComponentRegistry,
        events: &mut Vec<CollabEvent>,
    ) {
        match incoming {
            Incoming::Msg(_, Ok(Msg::Apply { origin, command })) => {
                self.ordered(origin, command, world, registry, events);
            }
            Incoming::Msg(_, Ok(Msg::Resync { reason, snapshot })) => {
                // La scène reçue date du refus de notre plus ancienne commande en route ; les
                // suivantes arriveront chez l'hôte après.
                apply_snapshot(world, registry, unranked(snapshot));
                self.unacked.pop_front();
                self.rolled_back = true;
                events.push(CollabEvent::Resynced { reason });
            }
            Incoming::Msg(_, Ok(Msg::Roster { peers })) => self.peers = peers,
            Incoming::Msg(_, Ok(Msg::Refused { reason })) => {
                events.push(CollabEvent::Error(reason))
            }
            Incoming::Msg(_, Ok(_)) | Incoming::Connected(..) => {}
            Incoming::Msg(_, Err(e)) => events.push(CollabEvent::Error(e)),
            Incoming::Closed(_) => {
                if let Role::Guest { connected, .. } = &mut self.role {
                    *connected = false;
                }
                events.push(CollabEvent::Disconnected(format!(
                    "l'hôte {} a fermé la session",
                    self.addr
                )));
            }
        }
    }
}

fn broadcast(conns: &mut BTreeMap<u64, Conn>, msg: &Msg) {
    for c in conns.values_mut().filter(|c| c.peer.is_some()) {
        if send(&mut c.stream, msg).is_err() {
            // Le fil de lecture voit la fermeture et annonce le départ.
            let _ = c.stream.shutdown(Shutdown::Both);
        }
    }
}

fn accept_loop(listener: &TcpListener, tx: &Sender<Incoming>, stop: &AtomicBool) {
    let mut next = 1u64;
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_nodelay(true);
                let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                let conn = next;
                next += 1;
                let (Ok(reader), Ok(writer)) = (stream.try_clone(), stream.try_clone()) else {
                    continue;
                };
                if tx.send(Incoming::Connected(conn, writer)).is_err() {
                    return;
                }
                let tx = tx.clone();
                let _ = thread::Builder::new()
                    .name(format!("collab-peer-{conn}"))
                    .spawn(move || {
                        read_loop(reader, MAX_HELLO, MAX_COMMANDS, |m| {
                            tx.send(Incoming::Msg(conn, m)).is_ok()
                        });
                        let _ = tx.send(Incoming::Closed(conn));
                    });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

impl Drop for CollabSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        match &mut self.role {
            Role::Host { conns, .. } => {
                for c in conns.values() {
                    let _ = c.stream.shutdown(Shutdown::Both);
                }
            }
            Role::Guest { stream, .. } => {
                let _ = stream.shutdown(Shutdown::Both);
            }
            Role::Room { .. } => {}
        }
    }
}
