//! Serveur autoritaire : connexions `renet2`, handshake, jetons de session, entrées des
//! joueurs et réplication.
//!
//! Boucle type (un tick logique) :
//!
//! ```text
//! net.receive(dt, &mut world);          // paquets, connexions, hello, entrées
//! net.apply_inputs(&mut world, step);   // une entrée par joueur et par tick
//! engine.tick();                        // logique du jeu
//! net.send(&mut world, &registry);      // apparitions, mises à jour, instantanés
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec2;
use renet2::RenetServer;
use renet2_netcode::{
    NativeSocket, NetcodeServerTransport, ServerAuthentication, ServerSetupConfig,
    generate_random_bytes,
};
use se_ecs::{ComponentRegistry, Name, SerializedComponents, Sprite, Transform};

use crate::movement::{MoveInput, NetId, Player, Replicated, apply_input, player_color};
use crate::protocol::{
    CHANNEL_RELIABLE, CHANNEL_UNRELIABLE, ClientMessage, InputFrame, NETCODE_PROTOCOL_ID,
    PROTOCOL_VERSION, RejectReason, ServerMessage, Snapshot, SnapshotEntity, connection_config,
    decode_json, encode_json,
};
use crate::replication::ReplicationRegistry;
use crate::{NetError, ServerConfig};

/// Délai laissé à un client pour envoyer `hello` après la connexion.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Délai entre un refus et la coupure (le message de refus doit arriver).
const REJECT_GRACE: Duration = Duration::from_millis(500);
/// Entrées en attente au-delà desquelles le serveur en applique deux par tick (rattrapage).
/// Assez haut pour absorber la gigue (≈ 400 ms) sans accélérer le joueur pour les autres.
const INPUT_BACKLOG: usize = 8;
/// Entrées gardées au maximum par client.
const MAX_QUEUED_INPUTS: usize = 64;

/// Jeton de session (hex, 128 bits), renvoyé par le client pour reprendre sa partie.
pub type SessionToken = String;

/// Événements à afficher / journaliser par le binaire serveur.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerEvent {
    /// Un joueur a terminé le handshake.
    PlayerJoined {
        /// Connexion.
        client_id: u64,
        /// Nom choisi.
        name: String,
        /// Entité contrôlée.
        net_id: u32,
        /// Session reprise grâce au jeton.
        resumed: bool,
    },
    /// Handshake refusé.
    Rejected {
        /// Connexion.
        client_id: u64,
        /// Raison.
        reason: RejectReason,
    },
    /// Connexion fermée.
    Disconnected {
        /// Connexion.
        client_id: u64,
        /// Nom du joueur s'il avait terminé le handshake.
        name: Option<String>,
        /// Raison donnée par `renet2`.
        reason: String,
    },
}

#[derive(Debug)]
enum SlotState {
    /// Connecté au niveau `netcode`, `hello` pas encore reçu.
    AwaitingHello { since: Instant },
    /// Refusé : coupure à `at`.
    Rejected { at: Instant },
    /// En jeu.
    Playing { entity: Entity, token: SessionToken },
}

#[derive(Debug)]
struct ClientSlot {
    state: SlotState,
    inputs: BTreeMap<u32, MoveInput>,
    last_applied: u32,
    known: HashSet<u32>,
}

#[derive(Debug, Clone)]
struct Session {
    name: String,
    position: Vec2,
    color_index: u64,
    connected: bool,
}

#[derive(Debug)]
struct Tracked {
    entity: Entity,
    /// Composants répliqués hors `Transform`, tels qu'envoyés la dernière fois.
    components: SerializedComponents,
}

/// Serveur de jeu.
pub struct NetServer {
    server: RenetServer,
    transport: NetcodeServerTransport,
    config: ServerConfig,
    replication: ReplicationRegistry,
    clients: HashMap<u64, ClientSlot>,
    sessions: HashMap<SessionToken, Session>,
    tracked: BTreeMap<u32, Tracked>,
    next_net_id: u32,
    next_color: u64,
    tick: u32,
    events: Vec<ServerEvent>,
    bytes_sent_last_tick: usize,
}

fn now_since_epoch() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn new_token() -> SessionToken {
    generate_random_bytes::<16>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl NetServer {
    /// Ouvre la socket UDP `config.bind:config.port` (port 0 = choisi par le système).
    ///
    /// # Errors
    /// [`NetError::Bind`] si le port est pris, [`NetError::Transport`] sinon.
    pub fn bind(config: &ServerConfig, replication: ReplicationRegistry) -> Result<Self, NetError> {
        let addr = SocketAddr::new(config.bind, config.port);
        let socket = UdpSocket::bind(addr).map_err(|e| NetError::Bind {
            addr,
            reason: e.to_string(),
        })?;
        let local = socket.local_addr().map_err(NetError::transport)?;
        // `netcode` vérifie que l'adresse visée par le client est une des siennes : on
        // déclare l'adresse réelle et, si on écoute partout, la boucle locale.
        let mut public = vec![local];
        if local.ip().is_unspecified() {
            public = vec![SocketAddr::from(([127, 0, 0, 1], local.port()))];
            if let Ok(addrs) = local_interface_addrs(local.port()) {
                public.extend(addrs);
            }
        }
        for addr in &config.public_addresses {
            if !public.contains(addr) {
                public.push(*addr);
            }
        }
        let setup = ServerSetupConfig {
            current_time: now_since_epoch(),
            max_token_lifetime: 30,
            max_clients: config.slots,
            protocol_id: NETCODE_PROTOCOL_ID,
            socket_addresses: vec![public],
            authentication: ServerAuthentication::Unsecure,
        };
        let native = NativeSocket::new(socket).map_err(NetError::transport)?;
        let transport = NetcodeServerTransport::new(setup, native).map_err(NetError::transport)?;
        Ok(Self {
            server: RenetServer::new(connection_config()),
            transport,
            config: config.clone(),
            replication,
            clients: HashMap::new(),
            sessions: HashMap::new(),
            tracked: BTreeMap::new(),
            next_net_id: 1,
            next_color: 0,
            tick: 0,
            events: Vec::new(),
            bytes_sent_last_tick: 0,
        })
    }

    /// Adresse UDP locale réellement ouverte.
    #[must_use]
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.transport.addresses().first().copied()
    }

    /// Événements depuis le dernier appel.
    pub fn drain_events(&mut self) -> Vec<ServerEvent> {
        std::mem::take(&mut self.events)
    }

    /// Joueurs en jeu.
    #[must_use]
    pub fn player_count(&self) -> usize {
        self.clients
            .values()
            .filter(|c| matches!(c.state, SlotState::Playing { .. }))
            .count()
    }

    /// Connexions ouvertes (y compris en cours de handshake).
    #[must_use]
    pub fn connection_count(&self) -> usize {
        self.server.connected_clients()
    }

    /// Tick réseau courant (+1 à chaque [`Self::send`]).
    #[must_use]
    pub fn tick(&self) -> u32 {
        self.tick
    }

    /// Octets d'instantanés envoyés au dernier tick (tous clients).
    #[must_use]
    pub fn bytes_sent_last_tick(&self) -> usize {
        self.bytes_sent_last_tick
    }

    /// Reçoit les paquets, gère connexions, handshakes et entrées.
    pub fn receive(&mut self, dt: Duration, world: &mut World) {
        self.server.update(dt);
        if let Err(errors) = self.transport.update(dt, &mut self.server) {
            for error in errors {
                eprintln!("réseau : {error:?}");
            }
        }
        while let Some(event) = self.server.get_event() {
            match event {
                renet2::ServerEvent::ClientConnected { client_id } => {
                    self.clients.insert(
                        client_id,
                        ClientSlot {
                            state: SlotState::AwaitingHello {
                                since: Instant::now(),
                            },
                            inputs: BTreeMap::new(),
                            last_applied: 0,
                            known: HashSet::new(),
                        },
                    );
                }
                renet2::ServerEvent::ClientDisconnected { client_id, reason } => {
                    self.on_disconnect(client_id, &reason.to_string(), world);
                }
            }
        }
        let ids: Vec<u64> = self.clients.keys().copied().collect();
        for client_id in ids {
            while let Some(bytes) = self.server.receive_message(client_id, CHANNEL_RELIABLE) {
                self.on_reliable(client_id, &bytes, world);
            }
            while let Some(bytes) = self.server.receive_message(client_id, CHANNEL_UNRELIABLE) {
                if let Ok(frame) = InputFrame::decode(&bytes) {
                    self.on_inputs(client_id, &frame);
                }
            }
        }
        self.expire_slots();
    }

    fn expire_slots(&mut self) {
        let now = Instant::now();
        let mut kick = Vec::new();
        for (id, slot) in &self.clients {
            match slot.state {
                SlotState::AwaitingHello { since } if now - since > HELLO_TIMEOUT => {
                    kick.push(*id);
                }
                SlotState::Rejected { at } if now >= at => kick.push(*id),
                _ => {}
            }
        }
        for id in kick {
            self.server.disconnect(id);
        }
    }

    fn on_disconnect(&mut self, client_id: u64, reason: &str, world: &mut World) {
        let Some(slot) = self.clients.remove(&client_id) else {
            return;
        };
        let mut name = None;
        if let SlotState::Playing { entity, token } = slot.state {
            if let Some(session) = self.sessions.get_mut(&token) {
                if let Some(t) = world.get::<Transform>(entity) {
                    session.position = t.translation;
                }
                session.connected = false;
                name = Some(session.name.clone());
            }
            world.despawn(entity);
        }
        self.events.push(ServerEvent::Disconnected {
            client_id,
            name,
            reason: reason.to_owned(),
        });
    }

    /// Envoie un paquet de ressource (JSON d'un `se_resources::ResourceBundle`) à un joueur.
    pub fn send_resource(&mut self, client_id: u64, bundle: &serde_json::Value) {
        let message = ServerMessage::Resource {
            bundle: bundle.clone(),
        };
        self.send_reliable(client_id, &message);
    }

    /// Envoie un paquet de ressource à tous les joueurs en jeu (redémarrage à chaud).
    /// Renvoie le nombre de destinataires.
    pub fn broadcast_resource(&mut self, bundle: &serde_json::Value) -> usize {
        self.broadcast(&ServerMessage::Resource {
            bundle: bundle.clone(),
        })
    }

    fn broadcast(&mut self, message: &ServerMessage) -> usize {
        let bytes = encode_json(message);
        let playing: Vec<u64> = self
            .clients
            .iter()
            .filter(|(_, slot)| matches!(slot.state, SlotState::Playing { .. }))
            .map(|(id, _)| *id)
            .collect();
        for id in &playing {
            self.server
                .send_message(*id, CHANNEL_RELIABLE, bytes.clone());
        }
        playing.len()
    }

    /// Annonce une mise à jour du cœur à tous les joueurs (compte à rebours affiché à
    /// l'écran). Renvoie le nombre de destinataires.
    pub fn announce_update(&mut self, seconds_left: f32, message: &str) -> usize {
        self.broadcast(&ServerMessage::UpdateAnnounce {
            seconds_left: seconds_left.max(0.0),
            message: message.to_owned(),
        })
    }

    /// Prévient les joueurs que le serveur redémarre maintenant, et envoie le message tout
    /// de suite (avant [`Self::shutdown`]). Renvoie le nombre de destinataires.
    pub fn announce_restart(&mut self, message: &str) -> usize {
        let n = self.broadcast(&ServerMessage::Restarting {
            message: message.to_owned(),
        });
        self.transport.send_packets(&mut self.server);
        n
    }

    fn send_reliable(&mut self, client_id: u64, message: &ServerMessage) {
        self.server
            .send_message(client_id, CHANNEL_RELIABLE, encode_json(message));
    }

    fn reject(&mut self, client_id: u64, reason: RejectReason) {
        let message = ServerMessage::Reject {
            message: reason.message(),
            reason: reason.clone(),
        };
        self.send_reliable(client_id, &message);
        if let Some(slot) = self.clients.get_mut(&client_id) {
            slot.state = SlotState::Rejected {
                at: Instant::now() + REJECT_GRACE,
            };
        }
        self.events
            .push(ServerEvent::Rejected { client_id, reason });
    }

    fn on_reliable(&mut self, client_id: u64, bytes: &[u8], world: &mut World) {
        let awaiting = self
            .clients
            .get(&client_id)
            .is_some_and(|s| matches!(s.state, SlotState::AwaitingHello { .. }));
        if !awaiting {
            return;
        }
        let hello: ClientMessage = match decode_json(bytes, "hello") {
            Ok(message) => message,
            Err(err) => {
                // Un ancien client dont le `hello` a changé de forme : on lit au moins la
                // version pour donner le bon message.
                let version = serde_json::from_slice::<serde_json::Value>(bytes)
                    .ok()
                    .and_then(|v| {
                        let hello = v.get("hello").unwrap_or(&v);
                        hello.get("protocol_version")?.as_u64()
                    });
                let reason = match version {
                    Some(v) if v != u64::from(PROTOCOL_VERSION) => {
                        version_reason(u32::try_from(v).unwrap_or(u32::MAX))
                    }
                    _ => RejectReason::InvalidHello {
                        detail: err.to_string(),
                    },
                };
                self.reject(client_id, reason);
                return;
            }
        };
        let ClientMessage::Hello {
            protocol_version,
            name,
            session_token,
        } = hello;
        if protocol_version != PROTOCOL_VERSION {
            self.reject(client_id, version_reason(protocol_version));
            return;
        }
        self.accept(client_id, name, session_token, world);
    }

    fn accept(
        &mut self,
        client_id: u64,
        name: String,
        token: Option<SessionToken>,
        world: &mut World,
    ) {
        let name: String = name.trim().chars().take(32).collect();
        let name = if name.is_empty() {
            format!("Joueur {client_id}")
        } else {
            name
        };
        let resumable = token.filter(|t| self.sessions.get(t).is_some_and(|s| !s.connected));
        let resumed = resumable.is_some();
        let token = resumable.unwrap_or_else(new_token);
        let session = self.sessions.entry(token.clone()).or_insert_with(|| {
            let index = self.next_color;
            self.next_color += 1;
            // Petit décalage pour que les joueurs n'apparaissent pas les uns sur les autres.
            let offset = Vec2::new((index % 5) as f32 * 1.5, (index / 5 % 5) as f32 * -1.5);
            Session {
                name: name.clone(),
                position: self.config.spawn + offset,
                color_index: index,
                connected: false,
            }
        });
        session.connected = true;
        session.name = name.clone();
        let mut sprite = Sprite::new(self.config.player_sprite.clone());
        sprite.color = player_color(session.color_index);
        let position = session.position;
        let net_id = self.next_net_id;
        self.next_net_id += 1;
        let entity = world
            .spawn((
                Transform::from_xy(position.x, position.y),
                sprite,
                Name::new(name.clone()),
                Player {
                    client_id,
                    name: name.clone(),
                },
                Replicated,
                NetId(net_id),
            ))
            .id();
        if let Some(slot) = self.clients.get_mut(&client_id) {
            slot.state = SlotState::Playing {
                entity,
                token: token.clone(),
            };
        }
        let welcome = ServerMessage::Welcome {
            protocol_version: PROTOCOL_VERSION,
            client_id,
            player: net_id,
            session_token: token,
            tick_rate: self.config.tick_rate,
            player_speed: self.config.player_speed,
            resumed,
        };
        self.send_reliable(client_id, &welcome);
        self.events.push(ServerEvent::PlayerJoined {
            client_id,
            name,
            net_id,
            resumed,
        });
    }

    fn on_inputs(&mut self, client_id: u64, frame: &InputFrame) {
        let Some(slot) = self.clients.get_mut(&client_id) else {
            return;
        };
        if !matches!(slot.state, SlotState::Playing { .. }) {
            return;
        }
        for (i, input) in frame.inputs.iter().enumerate() {
            let seq = frame.first_seq.wrapping_add(i as u32);
            if seq > slot.last_applied {
                slot.inputs.entry(seq).or_insert(*input);
            }
        }
        while slot.inputs.len() > MAX_QUEUED_INPUTS {
            slot.inputs.pop_first();
        }
    }

    /// Applique les entrées en attente : une par joueur et par tick (deux en cas de retard).
    ///
    /// Les entrées sont appliquées dans l'ordre de leur numéro ; une entrée perdue (trou
    /// dans la suite) est sautée dès qu'une plus récente est disponible.
    pub fn apply_inputs(&mut self, world: &mut World, dt: f32) {
        let speed = self.config.player_speed;
        for slot in self.clients.values_mut() {
            let SlotState::Playing { entity, .. } = slot.state else {
                continue;
            };
            let count = if slot.inputs.len() > INPUT_BACKLOG {
                2
            } else {
                1
            };
            for _ in 0..count {
                let Some((seq, input)) = slot.inputs.pop_first() else {
                    break;
                };
                slot.last_applied = seq;
                if let Some(mut transform) = world.get_mut::<Transform>(entity) {
                    *transform = apply_input(*transform, input, dt, speed);
                }
            }
        }
    }

    /// Réplique l'état vers les clients puis envoie les paquets.
    pub fn send(&mut self, world: &mut World, registry: &ComponentRegistry) {
        self.tick = self.tick.wrapping_add(1);
        let changes = self.track_entities(world, registry);
        let mut entities: Vec<SnapshotEntity> = Vec::with_capacity(self.tracked.len());
        for (net_id, tracked) in &self.tracked {
            if let Some(t) = world.get::<Transform>(tracked.entity) {
                entities.push(SnapshotEntity {
                    net_id: *net_id,
                    position: t.translation,
                    rotation: t.rotation,
                });
            }
        }
        let mut bytes = 0;
        let ids: Vec<u64> = self.clients.keys().copied().collect();
        for client_id in ids {
            let Some(slot) = self.clients.get_mut(&client_id) else {
                continue;
            };
            if !matches!(slot.state, SlotState::Playing { .. }) {
                continue;
            }
            let mut messages = Vec::new();
            for net_id in &changes.removed {
                if slot.known.remove(net_id) {
                    messages.push(ServerMessage::Despawn { net_id: *net_id });
                }
            }
            for (net_id, tracked) in &self.tracked {
                if slot.known.insert(*net_id) {
                    messages.push(ServerMessage::Spawn {
                        net_id: *net_id,
                        components: self.replication.serialize(
                            world,
                            registry,
                            tracked.entity,
                            true,
                        ),
                    });
                } else if let Some(components) = changes.updated.get(net_id) {
                    messages.push(ServerMessage::Update {
                        net_id: *net_id,
                        components: components.clone(),
                    });
                }
            }
            let snapshot = Snapshot {
                tick: self.tick,
                ack_input: slot.last_applied,
                entities: entities.clone(),
            }
            .encode();
            bytes += snapshot.len();
            for message in &messages {
                self.server
                    .send_message(client_id, CHANNEL_RELIABLE, encode_json(message));
            }
            self.server
                .send_message(client_id, CHANNEL_UNRELIABLE, snapshot);
        }
        self.bytes_sent_last_tick = bytes;
        self.transport.send_packets(&mut self.server);
    }

    /// Attribue les `NetId`, détecte disparitions et composants modifiés.
    fn track_entities(&mut self, world: &mut World, registry: &ComponentRegistry) -> Changes {
        let mut query = world.query::<(Entity, &Replicated, Option<&NetId>)>();
        let found: Vec<(Entity, Option<NetId>)> = query
            .iter(world)
            .map(|(e, _, id)| (e, id.copied()))
            .collect();
        let mut alive = HashSet::with_capacity(found.len());
        for (entity, id) in found {
            let net_id = match id {
                Some(id) => id.0,
                None => {
                    let id = self.next_net_id;
                    self.next_net_id += 1;
                    world.entity_mut(entity).insert(NetId(id));
                    id
                }
            };
            alive.insert(net_id);
            self.tracked.entry(net_id).or_insert_with(|| Tracked {
                entity,
                components: SerializedComponents::new(),
            });
        }
        let removed: Vec<u32> = self
            .tracked
            .keys()
            .filter(|id| !alive.contains(id))
            .copied()
            .collect();
        for id in &removed {
            self.tracked.remove(id);
        }
        let mut updated = HashMap::new();
        for (net_id, tracked) in &mut self.tracked {
            let current = self
                .replication
                .serialize(world, registry, tracked.entity, false);
            if current != tracked.components {
                let changed: SerializedComponents = current
                    .iter()
                    .filter(|(k, v)| tracked.components.get(*k) != Some(*v))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                let first = tracked.components.is_empty();
                tracked.components = current;
                if !first && !changed.is_empty() {
                    updated.insert(*net_id, changed);
                }
            }
        }
        Changes { removed, updated }
    }

    /// Coupe toutes les connexions (arrêt propre du serveur).
    pub fn shutdown(&mut self) {
        self.transport.disconnect_all(&mut self.server);
    }
}

struct Changes {
    removed: Vec<u32>,
    updated: HashMap<u32, SerializedComponents>,
}

fn version_reason(client: u32) -> RejectReason {
    if client < PROTOCOL_VERSION {
        RejectReason::ProtocolTooOld {
            client,
            server: PROTOCOL_VERSION,
        }
    } else {
        RejectReason::ProtocolTooNew {
            client,
            server: PROTOCOL_VERSION,
        }
    }
}

/// Adresses IPv4 des interfaces locales (pour accepter les clients du réseau local quand
/// le serveur écoute sur `0.0.0.0`). Méthode portable : on « connecte » une socket UDP
/// vers une adresse publique (aucun paquet n'est envoyé) pour connaître l'IP de sortie.
fn local_interface_addrs(port: u16) -> std::io::Result<Vec<SocketAddr>> {
    let probe = UdpSocket::bind("0.0.0.0:0")?;
    probe.connect("192.0.2.1:9")?;
    let ip = probe.local_addr()?.ip();
    Ok(if ip.is_unspecified() || ip.is_loopback() {
        Vec::new()
    } else {
        vec![SocketAddr::new(ip, port)]
    })
}
