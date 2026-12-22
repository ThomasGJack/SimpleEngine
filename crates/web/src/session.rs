//! Partie vue du navigateur : handshake, apparitions, instantanés, entrées.
//!
//! Indépendant du transport : le navigateur branche une socket WebTransport ou WebSocket,
//! les tests une socket UDP. Même protocole que le client PC (`se_net::NetClient`) :
//! `hello` sur le canal fiable, instantanés sur le canal non fiable, entrées redondantes
//! à chaque tick. Le joueur local est prédit (même règle de déplacement que le serveur) et
//! recalé sur sa position serveur ; les autres sont interpolés.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use glam::{Vec2, Vec3};
use renet2::RenetClient;
use se_ecs::{DirectionalLight, Model3d, SerializedComponents, Sprite, Transform, Transform3d};
use se_net::protocol::{
    CHANNEL_RELIABLE, CHANNEL_UNRELIABLE, KIND_VOICE_DOWN, decode_json, encode_json,
};
use se_net::{
    ClientMessage, FLAG_AVATAR, FLAG_MOVING, InputFrame, InterpolationBuffer, MoveInput, NetPose,
    PROTOCOL_VERSION, PacketCodec, ServerClock, ServerMessage, Snapshot, apply_input,
    connection_config, from_plane, plane_of,
};
use serde::Serialize;

/// Entrées renvoyées dans chaque paquet (pertes tolérées).
const INPUT_REDUNDANCY: usize = 4;
/// Entrées non confirmées gardées pour la prédiction.
const MAX_PENDING: usize = 64;
/// Retard d'affichage des autres entités (ticks) : de quoi interpoler entre deux instantanés.
const INTERPOLATION_TICKS: f64 = 2.0;
/// Écart (m) au-delà duquel la prédiction est recalée d'un coup sur le serveur.
const SNAP_DISTANCE: f32 = 1.5;

/// État de la session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
pub enum SessionState {
    /// Connexion `netcode` en cours.
    Connecting,
    /// Accueilli par le serveur.
    Connected,
    /// Refusé (version, liste blanche, serveur plein…) : message lisible.
    Rejected(String),
    /// Connexion perdue.
    Disconnected(String),
}

/// Entité vue par le navigateur.
#[derive(Debug, Clone, Default)]
struct WebEntity {
    name: Option<String>,
    buffer: InterpolationBuffer,
    /// Composants répliqués (même JSON que les scènes), mis à jour par `update`.
    components: SerializedComponents,
    /// Drapeaux 3D du dernier instantané (avatar, en marche).
    flags: u8,
    /// Temps local de l'animation (s) : le serveur n'envoie que le nom du clip.
    anim_time: f32,
    /// Clip joué au dernier appel (le temps repart de 0 quand il change).
    anim_clip: Option<String>,
}

impl WebEntity {
    fn component<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        self.components
            .get(name)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
    }
}

/// Entité à dessiner.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ViewEntity {
    /// Identifiant réseau.
    pub net_id: u32,
    /// Nom affiché, s'il est répliqué.
    pub name: Option<String>,
    /// Position au sol (m) ; en 3D, plan X / −Z.
    pub position: [f32; 2],
    /// C'est le joueur de ce navigateur.
    pub own: bool,
    /// Image du `Sprite` répliqué, s'il y en a un.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sprite: Option<String>,
    /// Modèle `.glb` du `Model3d` répliqué, s'il y en a un.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// Animation à jouer sur un modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawAnimation {
    /// Nom du clip.
    pub clip: String,
    /// Temps (s).
    pub time: f32,
    /// En boucle.
    pub looping: bool,
}

/// Entité à dessiner avec ses composants visibles (rendu du navigateur).
#[derive(Debug, Clone, PartialEq)]
pub struct DrawEntity {
    /// Identifiant réseau.
    pub net_id: u32,
    /// C'est le joueur de ce navigateur.
    pub own: bool,
    /// Pose 2D affichée (en 3D : projection au sol, plan X / −Z).
    pub transform: Transform,
    /// Pose 3D affichée (entités qui ont un `Transform3d`).
    pub transform3d: Option<Transform3d>,
    /// Sprite répliqué.
    pub sprite: Option<Sprite>,
    /// Modèle répliqué.
    pub model: Option<Model3d>,
    /// Animation du modèle (composant `Animator`, ou marche / repos des avatars).
    pub animation: Option<DrawAnimation>,
}

/// Ce que le navigateur dessine à une image.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WebScene {
    /// Entités, dans l'ordre des identifiants réseau (ordre de la scène).
    pub entities: Vec<DrawEntity>,
    /// Soleil répliqué (`DirectionalLight` de la carte).
    pub sun: Option<DirectionalLight>,
    /// Le monde est en 3D (au moins un `Model3d` ou un `Transform3d`).
    pub is_3d: bool,
}

impl WebScene {
    /// Entité du joueur local.
    #[must_use]
    pub fn own(&self) -> Option<&DrawEntity> {
        self.entities.iter().find(|e| e.own)
    }

    /// Position 3D du joueur local (monde 3D).
    #[must_use]
    pub fn own_position_3d(&self) -> Option<Vec3> {
        self.own()
            .and_then(|e| e.transform3d)
            .map(|t| t.translation)
    }
}

/// Résumé lisible (page de test, console du navigateur).
#[derive(Debug, Clone, Serialize)]
pub struct SessionStatus {
    /// État.
    #[serde(flatten)]
    pub state: SessionState,
    /// Entité du joueur local.
    pub player: Option<u32>,
    /// Instantanés reçus.
    pub snapshots: u32,
    /// Entités vues.
    pub entities: Vec<ViewEntity>,
}

struct Welcome {
    player: u32,
    tick_rate: f64,
    speed: f32,
    /// Avatars 3D : clips de marche et de repos.
    walk_clip: Option<String>,
    idle_clip: Option<String>,
}

/// Partie en cours côté navigateur.
pub struct WebSession {
    /// Client `renet2` (le transport, propre à la plateforme, le met à jour).
    pub client: RenetClient,
    codec: PacketCodec,
    name: String,
    hello_sent: bool,
    state: SessionState,
    welcome: Option<Welcome>,
    entities: BTreeMap<u32, WebEntity>,
    clock: ServerClock,
    last_tick: u32,
    snapshots: u32,
    accumulator: Duration,
    input_seq: u32,
    pending: VecDeque<(u32, MoveInput)>,
    predicted: Option<Vec2>,
}

impl WebSession {
    /// Nouvelle session pour le joueur `name`. `reliable_transport` : la socket garantit
    /// déjà l'ordre et la livraison (WebSocket) ; `false` pour UDP et WebTransport.
    #[must_use]
    pub fn new(name: impl Into<String>, reliable_transport: bool) -> Self {
        Self {
            client: RenetClient::new(connection_config(), reliable_transport),
            codec: PacketCodec::new(),
            name: name.into(),
            hello_sent: false,
            state: SessionState::Connecting,
            welcome: None,
            entities: BTreeMap::new(),
            clock: ServerClock::default(),
            last_tick: 0,
            snapshots: 0,
            accumulator: Duration::ZERO,
            input_seq: 0,
            pending: VecDeque::new(),
            predicted: None,
        }
    }

    /// État actuel.
    #[must_use]
    pub fn state(&self) -> &SessionState {
        &self.state
    }

    /// Entité du joueur local, une fois accueilli.
    #[must_use]
    pub fn player(&self) -> Option<u32> {
        self.welcome.as_ref().map(|w| w.player)
    }

    /// La connexion est perdue (à appeler quand le transport tombe).
    pub fn lost(&mut self, reason: impl Into<String>) {
        if !matches!(self.state, SessionState::Rejected(_)) {
            self.state = SessionState::Disconnected(reason.into());
        }
    }

    /// Une image : messages reçus, puis entrées à envoyer. À appeler après la mise à jour
    /// du transport et avant l'envoi de ses paquets.
    pub fn update(&mut self, dt: Duration, input: MoveInput) {
        self.client.update(dt);
        if self.client.is_connected() && !self.hello_sent {
            let hello = ClientMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                name: self.name.clone(),
                session_token: None,
                account: None,
                password: None,
                mods: Vec::new(),
            };
            self.client
                .send_message(CHANNEL_RELIABLE, encode_json(&hello));
            self.hello_sent = true;
        }
        while let Some(bytes) = self.client.receive_message(CHANNEL_RELIABLE) {
            if let Ok(messages) = self.codec.unpack_reliable(&bytes) {
                for message in messages {
                    self.on_reliable(&message);
                }
            }
        }
        while let Some(bytes) = self.client.receive_message(CHANNEL_UNRELIABLE) {
            let bytes = self.codec.unpack_unreliable(&bytes).unwrap_or_default();
            if bytes.first() == Some(&KIND_VOICE_DOWN) {
                continue; // pas de voix dans le navigateur pour l'instant
            }
            if let Ok(snapshot) = Snapshot::decode(&bytes) {
                self.on_snapshot(&snapshot);
            }
        }
        let Some(welcome) = &self.welcome else {
            return;
        };
        let walk = welcome.walk_clip.clone();
        let idle = welcome.idle_clip.clone();
        for entity in self.entities.values_mut() {
            let clip = animation_of(entity, walk.as_deref(), idle.as_deref());
            let clip_name = clip.as_ref().map(|(c, _, _)| c.clone());
            if clip_name != entity.anim_clip {
                entity.anim_clip = clip_name;
                entity.anim_time = 0.0;
            }
            if let Some((_, speed, _)) = clip {
                entity.anim_time += dt.as_secs_f32() * speed;
            }
        }
        let Some(welcome) = &self.welcome else {
            return;
        };
        let rate = welcome.tick_rate.max(1.0);
        self.clock.advance(dt.as_secs_f64() * rate);
        let step = Duration::from_secs_f64(1.0 / rate);
        self.accumulator += dt;
        let mut ticks = 0;
        while self.accumulator >= step {
            self.accumulator -= step;
            ticks += 1;
            if ticks <= 5 {
                self.fixed_tick(input, step.as_secs_f32());
            }
        }
    }

    fn fixed_tick(&mut self, input: MoveInput, dt: f32) {
        let Some(welcome) = &self.welcome else {
            return;
        };
        if self.state != SessionState::Connected {
            return;
        }
        let speed = welcome.speed;
        self.input_seq = self.input_seq.wrapping_add(1);
        self.pending.push_back((self.input_seq, input));
        while self.pending.len() > MAX_PENDING {
            self.pending.pop_front();
        }
        if let Some(p) = self.predicted {
            let t = apply_input(
                Transform {
                    translation: p,
                    ..Default::default()
                },
                input,
                dt,
                speed,
            );
            self.predicted = Some(t.translation);
        }
        let recent: Vec<(u32, MoveInput)> = self
            .pending
            .iter()
            .rev()
            .take(INPUT_REDUNDANCY)
            .rev()
            .copied()
            .collect();
        if let Some((first_seq, _)) = recent.first() {
            let frame = InputFrame {
                first_seq: *first_seq,
                inputs: recent.iter().map(|(_, i)| *i).collect(),
            };
            self.client.send_message(CHANNEL_UNRELIABLE, frame.encode());
        }
    }

    fn on_reliable(&mut self, bytes: &[u8]) {
        let Ok(message) = decode_json::<ServerMessage>(bytes, "message serveur") else {
            return;
        };
        match message {
            ServerMessage::Welcome {
                player,
                tick_rate,
                player_speed,
                walk_clip,
                idle_clip,
                ..
            } => {
                if let Err(message) = se_net::protocol::check_welcome(tick_rate, player_speed) {
                    self.state = SessionState::Rejected(message);
                    self.client.disconnect();
                    return;
                }
                self.welcome = Some(Welcome {
                    player,
                    tick_rate,
                    speed: player_speed,
                    walk_clip,
                    idle_clip,
                });
                self.state = SessionState::Connected;
            }
            ServerMessage::Reject { message, .. } => {
                self.state = SessionState::Rejected(message);
                self.client.disconnect();
            }
            ServerMessage::Spawn { net_id, components } => {
                let mut entity = WebEntity {
                    name: name_of(&components),
                    buffer: InterpolationBuffer::default(),
                    components: SerializedComponents::new(),
                    flags: 0,
                    anim_time: 0.0,
                    anim_clip: None,
                };
                if let Some(pose) = pose_of(&components) {
                    entity.buffer.push_pose(f64::from(self.last_tick), pose);
                    if Some(net_id) == self.player() && self.predicted.is_none() {
                        self.predicted = Some(pose.transform.translation);
                    }
                }
                entity.components = components;
                self.entities.insert(net_id, entity);
            }
            ServerMessage::Update { net_id, components } => {
                if let Some(entity) = self.entities.get_mut(&net_id) {
                    if let Some(name) = name_of(&components) {
                        entity.name = Some(name);
                    }
                    // `null` : composant retiré par le serveur.
                    for (name, value) in components {
                        if value.is_null() {
                            entity.components.remove(&name);
                        } else {
                            entity.components.insert(name, value);
                        }
                    }
                }
            }
            ServerMessage::Despawn { net_id } => {
                self.entities.remove(&net_id);
            }
            _ => {}
        }
    }

    fn on_snapshot(&mut self, snapshot: &Snapshot) {
        if snapshot.tick <= self.last_tick {
            return;
        }
        self.last_tick = snapshot.tick;
        self.snapshots += 1;
        let tick = f64::from(snapshot.tick);
        self.clock.observe(tick);
        let player = self.player();
        for e in snapshot.own.iter().chain(&snapshot.entities) {
            let Some(entity) = self.entities.get_mut(&e.net_id) else {
                continue; // apparition pas encore reçue
            };
            let mut pose = NetPose::default();
            pose.transform.translation = e.position;
            pose.transform.rotation = e.rotation;
            pose.height = e.height;
            entity.buffer.push_pose(tick, pose);
            entity.flags = e.flags;
            if Some(e.net_id) == player {
                self.reconcile(e.position, snapshot.ack_input);
            }
        }
    }

    /// Recale la prédiction : position serveur + entrées pas encore appliquées par lui.
    fn reconcile(&mut self, server: Vec2, ack: u32) {
        let Some(welcome) = &self.welcome else {
            return;
        };
        while self
            .pending
            .front()
            .is_some_and(|(seq, _)| seq.wrapping_sub(ack) as i32 <= 0)
        {
            self.pending.pop_front();
        }
        let dt = (1.0 / welcome.tick_rate.max(1.0)) as f32;
        let mut t = Transform {
            translation: server,
            ..Default::default()
        };
        for (_, input) in &self.pending {
            t = apply_input(t, *input, dt, welcome.speed);
        }
        self.predicted = Some(match self.predicted {
            Some(p) if p.distance(t.translation) < SNAP_DISTANCE => p.lerp(t.translation, 0.3),
            _ => t.translation,
        });
    }

    /// Entités à dessiner : le joueur local prédit, les autres interpolés.
    #[must_use]
    pub fn view(&self) -> Vec<ViewEntity> {
        let render_tick = self.clock.now().map(|now| now - INTERPOLATION_TICKS);
        let player = self.player();
        self.entities
            .iter()
            .filter_map(|(net_id, e)| {
                let own = Some(*net_id) == player;
                let position = if own {
                    self.predicted
                } else {
                    render_tick
                        .and_then(|t| e.buffer.sample_pose(t))
                        .map(|p| p.transform.translation)
                }?;
                Some(ViewEntity {
                    net_id: *net_id,
                    name: e.name.clone(),
                    position: position.to_array(),
                    own,
                    sprite: e.component::<Sprite>("Sprite").map(|s| s.image),
                    model: e.component::<Model3d>("Model3d").map(|m| m.model),
                })
            })
            .collect()
    }

    /// Tout ce qu'il faut dessiner : poses affichées (joueur local prédit, autres
    /// interpolés) et composants visibles répliqués (`Sprite`, `Model3d`, `Animator`,
    /// `DirectionalLight`).
    #[must_use]
    pub fn scene(&self) -> WebScene {
        let render_tick = self.clock.now().map(|now| now - INTERPOLATION_TICKS);
        let latest = |e: &WebEntity| e.buffer.latest_tick().and_then(|t| e.buffer.sample_pose(t));
        let player = self.player();
        let mut scene = WebScene::default();
        for (net_id, e) in &self.entities {
            if scene.sun.is_none() {
                scene.sun = e.component::<DirectionalLight>("DirectionalLight");
            }
            let own = Some(*net_id) == player;
            let sampled = if own {
                latest(e)
            } else {
                render_tick
                    .and_then(|t| e.buffer.sample_pose(t))
                    .or_else(|| latest(e))
            };
            let Some(mut pose) = sampled else {
                continue;
            };
            if own && let Some(p) = self.predicted {
                pose.transform.translation = p;
            }
            let base2d = e.component::<Transform>("Transform").unwrap_or_default();
            let transform = Transform {
                translation: pose.transform.translation,
                rotation: pose.transform.rotation,
                scale: base2d.scale,
            };
            let transform3d = e
                .component::<Transform3d>("Transform3d")
                .map(|base| from_plane(&base, &pose.transform, pose.height));
            let model = e.component::<Model3d>("Model3d");
            scene.is_3d |= transform3d.is_some() || model.is_some();
            let animation = self
                .welcome
                .as_ref()
                .and_then(|w| animation_of(e, w.walk_clip.as_deref(), w.idle_clip.as_deref()));
            scene.entities.push(DrawEntity {
                net_id: *net_id,
                own,
                transform,
                transform3d,
                sprite: e.component::<Sprite>("Sprite"),
                model,
                animation: animation.map(|(clip, _, looping)| DrawAnimation {
                    clip,
                    time: e.anim_time,
                    looping,
                }),
            });
        }
        scene
    }

    /// Résumé (état, joueur, entités vues).
    #[must_use]
    pub fn status(&self) -> SessionStatus {
        SessionStatus {
            state: self.state.clone(),
            player: self.player(),
            snapshots: self.snapshots,
            entities: self.view(),
        }
    }
}

/// Clip à jouer (nom, vitesse, boucle) : marche / repos pour un avatar selon l'instantané,
/// sinon le composant `Animator` répliqué.
fn animation_of(
    entity: &WebEntity,
    walk: Option<&str>,
    idle: Option<&str>,
) -> Option<(String, f32, bool)> {
    if entity.flags & FLAG_AVATAR != 0
        && let (Some(walk), Some(idle)) = (walk, idle)
    {
        let clip = if entity.flags & FLAG_MOVING != 0 {
            walk
        } else {
            idle
        };
        return Some((clip.to_owned(), 1.0, true));
    }
    entity
        .component::<se_ecs::Animator>("Animator")
        .map(|a| (a.clip, a.speed, a.looping))
}

fn name_of(components: &SerializedComponents) -> Option<String> {
    components
        .get("Name")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
}

/// Pose au sol d'après les composants (3D projetée sur le plan X / −Z).
fn pose_of(components: &SerializedComponents) -> Option<NetPose> {
    if let Some(t3) = components
        .get("Transform3d")
        .and_then(|v| serde_json::from_value::<Transform3d>(v.clone()).ok())
    {
        let (transform, height) = plane_of(&t3);
        return Some(NetPose { transform, height });
    }
    components
        .get("Transform")
        .and_then(|v| serde_json::from_value::<Transform>(v.clone()).ok())
        .map(NetPose::flat)
}
