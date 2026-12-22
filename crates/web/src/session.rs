//! Partie vue du navigateur : handshake, apparitions, instantanés, entrées.
//!
//! Indépendant du transport : le navigateur branche une socket WebTransport ou WebSocket,
//! les tests une socket UDP. Même protocole que le client PC (`se_net::NetClient`) :
//! `hello` sur le canal fiable, instantanés sur le canal non fiable, entrées redondantes
//! à chaque tick. Le joueur local est prédit avec la marche solide du serveur (`se_walk` :
//! murs, marches, saut, accroupi, plateformes) contre les obstacles reçus ; les autres sont
//! interpolés.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use bevy_ecs::entity::Entity;
use glam::Vec3;
use renet2::RenetClient;
use se_ecs::{DirectionalLight, Model3d, SerializedComponents, Sprite, Transform, Transform3d};
use se_net::ClientWalker;
use se_net::protocol::FIELDS_ALL;
use se_net::protocol::{
    CHANNEL_RELIABLE, CHANNEL_UNRELIABLE, KIND_VOICE_DOWN, decode_json, encode_json,
};
use se_net::{
    ClientMessage, FLAG_AVATAR, FLAG_MOVING, InputFrame, InterpolationBuffer, MoveInput, NetPose,
    PROTOCOL_VERSION, PacketCodec, Ride, RideView, ServerClock, ServerMessage, SmoothingSettings,
    Snapshot, SnapshotEntity, WalkState, connection_config,
};
use se_terrain::{TerrainComponent, TerrainSolids, terrain_solids_system};
use se_walk::Colliders;
use serde::Serialize;

/// Entrées non confirmées gardées pour la prédiction.
const MAX_PENDING: usize = 64;
/// Écart (m) au-delà duquel l'affichage est recalé d'un coup sur le serveur.
const SNAP_DISTANCE: f32 = 3.0;
/// Temps (s) au bout duquel il ne reste que 37 % d'un écart de prédiction à l'écran.
const CORRECTION_SECONDS: f32 = 0.1;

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
    /// Pose exacte de l'apparition, puis de chaque arrêt d'un obstacle.
    rest: Option<NetPose>,
    /// Drapeaux 3D du dernier instantané (avatar, en marche).
    flags: u8,
    /// Dernières valeurs reçues (un instantané ne porte que ce qui a changé).
    last: Option<SnapshotEntity>,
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
    /// Plus grand écart de prédiction corrigé (m).
    pub max_correction: f32,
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
    /// Fluidité demandée par le serveur (phase 140).
    smoothing: SmoothingSettings,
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
    /// Pose prédite au dernier tick, et à celui d'avant (affichage entre les deux).
    predicted: Option<NetPose>,
    previous: Option<NetPose>,
    /// Écart de prédiction pas encore résorbé à l'écran.
    correction: Vec3,
    max_correction: f32,
    walk: WalkState,
    ride: Option<Ride>,
    ride_view: RideView,
    /// Au volant : le joueur suit son véhicule, sans marcher.
    driving: bool,
    colliders: Colliders,
    walker: Box<dyn ClientWalker>,
    /// Porte les murs de la ville vivante, calculés ici d'après ses réglages.
    city: Option<Entity>,
    /// Réglages de ville reçus, bâtie à l'image suivante.
    new_city: Option<serde_json::Value>,
    /// Terrains de la carte, dans le monde des obstacles.
    terrains: BTreeMap<u32, Entity>,
}

impl WebSession {
    /// Nouvelle session pour le joueur `name`. `reliable_transport` : la socket garantit
    /// déjà l'ordre et la livraison (WebSocket) ; `false` pour UDP et WebTransport.
    #[must_use]
    pub fn new(name: impl Into<String>, reliable_transport: bool) -> Self {
        let mut colliders = Colliders::new();
        colliders
            .world_mut()
            .insert_resource(TerrainSolids::delivered());
        Self {
            terrains: BTreeMap::new(),
            previous: None,
            correction: Vec3::ZERO,
            max_correction: 0.0,
            walk: WalkState::STANDING,
            ride: None,
            ride_view: RideView::default(),
            driving: false,
            walker: colliders.walker(),
            colliders,
            city: None,
            new_city: None,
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

    /// `true` quand la carte est prête : joueur accueilli, murs en place, vent calculé autour.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.has_walls() && !self.colliders.is_settling()
    }

    /// `true` quand le joueur est là et que les murs de la ville sont bâtis. Le plan de la ville
    /// part juste après l'accueil, avant l'apparition du joueur : l'avatar reçu, le plan l'est
    /// aussi.
    fn has_walls(&self) -> bool {
        self.state == SessionState::Connected && self.predicted.is_some() && self.new_city.is_none()
    }

    /// La connexion est perdue (à appeler quand le transport tombe).
    pub fn lost(&mut self, reason: impl Into<String>) {
        if !matches!(self.state, SessionState::Rejected(_)) {
            self.state = SessionState::Disconnected(reason.into());
        }
    }

    /// Une image : messages reçus, puis entrées à envoyer. À appeler après la mise à jour
    /// du transport et avant l'envoi de ses paquets.
    pub fn update(&mut self, dt: Duration, mut input: MoveInput) {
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
        // Avant de prêter le monde physique : une ville bâtie pendant le prêt serait perdue.
        if let Some(settings) = self.new_city.take()
            && let Err(e) = self.build_city(settings)
        {
            eprintln!("ville : {e}");
        }
        self.place_obstacles();
        self.place_terrains();
        // Un pas fait avant que les murs existent ici les traverserait, puis serait corrigé.
        if !self.has_walls() {
            input = MoveInput::default();
        }
        self.colliders.lend();
        self.receive(dt, input);
        self.colliders.take_back();
        self.correction *= (-dt.as_secs_f32() / CORRECTION_SECONDS).exp();
        let step = self.step();
        let shown = self.ride_view.net_id(self.ride.as_ref());
        let late = shown.and_then(|id| self.late_pose(self.entities.get(&id)?));
        self.ride_view.follow(
            self.ride.as_ref(),
            late,
            step * (1.0 - self.alpha()),
            self.correction,
            dt.as_secs_f32(),
        );
    }

    /// Durée d'un tick (s).
    fn step(&self) -> f32 {
        let rate = self.welcome.as_ref().map_or(20.0, |w| w.tick_rate.max(1.0));
        (1.0 / rate) as f32
    }

    /// Avancée (0 à 1) entre les deux derniers ticks prédits.
    fn alpha(&self) -> f32 {
        (self.accumulator.as_secs_f32() / self.step()).clamp(0.0, 1.0)
    }

    /// Pose d'une autre entité à l'écran, avec le retard d'interpolation.
    fn late_pose(&self, entity: &WebEntity) -> Option<NetPose> {
        self.clock
            .render()
            .and_then(|tick| entity.buffer.sample_pose(tick))
    }

    /// Pose affichée du joueur local.
    fn own_pose(&self) -> Option<NetPose> {
        let now = self.predicted?;
        let mut pose = self.previous.unwrap_or(now).lerp(&now, self.alpha());
        pose.shift(self.correction);
        Some(pose)
    }

    /// Obstacles reçus du serveur, là où on les voit.
    fn place_obstacles(&mut self) {
        let ids: Vec<u32> = self.colliders.ids().collect();
        for id in ids {
            let Some(entity) = self.entities.get(&id) else {
                continue;
            };
            let pose = self
                .late_pose(entity)
                .map(|pose| pose.settled(entity.rest.as_ref()))
                .or(entity.rest);
            if let Some(pose) = pose {
                self.colliders.set_pose(id, &pose, &entity.components);
            }
        }
    }

    /// Sol des terrains de la carte, dès que leurs fichiers sont là.
    fn place_terrains(&mut self) {
        // Un grand relief n'est solide qu'autour de ce qui bouge : ici, le joueur.
        let player = self.predicted.map(|pose| pose.feet().as_vec3());
        let world = self.colliders.world_mut();
        if let Some(mut terrains) = world.get_resource_mut::<TerrainSolids>() {
            terrains.set_focus(player);
        }
        terrain_solids_system(world);
    }

    /// Terrain apparu, changé ou retiré (`null`).
    fn on_terrain(&mut self, net_id: u32, components: &SerializedComponents) {
        let Some(value) = components.get(se_terrain::TERRAIN_COMPONENT) else {
            return;
        };
        self.remove_terrain(net_id);
        if value.is_null() {
            return;
        }
        match serde_json::from_value::<TerrainComponent>(value.clone()) {
            Ok(terrain) => {
                let entity = self.colliders.world_mut().spawn(terrain).id();
                self.terrains.insert(net_id, entity);
            }
            Err(e) => eprintln!("terrain : {e}"),
        }
    }

    fn remove_terrain(&mut self, net_id: u32) {
        if let Some(entity) = self.terrains.remove(&net_id) {
            self.colliders.world_mut().despawn(entity);
        }
    }

    /// Fichiers de terrain à télécharger (relatifs au dossier d'assets) ; répondre par
    /// [`Self::give_file`].
    pub fn wanted_files(&mut self) -> Vec<String> {
        self.colliders
            .world_mut()
            .get_resource_mut::<TerrainSolids>()
            .map(|mut t| t.wanted())
            .unwrap_or_default()
    }

    /// Donne un fichier de [`Self::wanted_files`], ou la raison de son absence.
    pub fn give_file(&mut self, path: &str, content: Result<Vec<u8>, String>) {
        if let Some(mut t) = self
            .colliders
            .world_mut()
            .get_resource_mut::<TerrainSolids>()
        {
            t.give(path, content);
        }
    }

    /// Hauteur du sol sous `at` dans le monde des obstacles (outils, tests).
    #[must_use]
    pub fn ground(&self, at: Vec3) -> Option<f32> {
        self.colliders.ground(at)
    }

    /// Murs, trottoirs et poteaux de la ville vivante : même plan que le serveur.
    fn build_city(&mut self, settings: serde_json::Value) -> Result<(), String> {
        let settings = serde_json::from_value(settings).map_err(|e| e.to_string())?;
        let plan = se_living_city::LivingPlan::new(&settings).map_err(|e| e.to_string())?;
        let ground = se_living_city::CityGround::new(&plan);
        let world = self.colliders.world_mut();
        let owner = match self.city {
            Some(owner) => owner,
            None => world.spawn_empty().id(),
        };
        self.city = Some(owner);
        ground.make_solid(world, owner).map_err(|e| e.to_string())
    }

    /// Messages reçus, puis ticks à prédire et à envoyer.
    fn receive(&mut self, dt: Duration, input: MoveInput) {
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
        if let Some(pose) = self.predicted {
            self.previous = Some(pose);
            self.predicted = Some(self.step_input(pose, input, dt, speed));
        }
        // Toutes les entrées non confirmées, comme le client natif.
        if let Some((first_seq, _)) = self.pending.front() {
            let frame = InputFrame {
                first_seq: *first_seq,
                inputs: self.pending.iter().map(|(_, input)| *input).collect(),
            };
            self.client.send_message(CHANNEL_UNRELIABLE, frame.encode());
        }
    }

    /// `true` si une animation ou un script conduit le joueur (`se_ecs::MoveLock`) : sa pose
    /// est alors celle du serveur, chaque écart se résorbant à l'écran.
    fn locked(&self) -> bool {
        self.player()
            .and_then(|id| self.entities.get(&id)?.components.get("MoveLock"))
            .is_some_and(|lock| !lock.is_null())
    }

    /// Rejoue une entrée avec la règle du serveur.
    fn step_input(&mut self, mut pose: NetPose, input: MoveInput, dt: f32, speed: f32) -> NetPose {
        if self.driving || self.locked() {
            return pose;
        }
        let ride = self.ride.as_ref();
        self.walker
            .walk(&mut pose, &mut self.walk, input, dt, speed, ride);
        if let Some(ride) = &mut self.ride {
            ride.advance(dt);
        }
        pose
    }

    /// Durée (ticks) pendant laquelle un mouvement est prolongé faute de nouvelles.
    fn reach_ticks(&self) -> f64 {
        self.welcome
            .as_ref()
            .map_or(0.0, |w| w.smoothing.reach_ticks(w.tick_rate))
    }

    /// Applique les réglages de fluidité du serveur.
    fn apply_smoothing(&mut self) {
        let Some(welcome) = &self.welcome else {
            return;
        };
        self.clock.configure(&welcome.smoothing, welcome.tick_rate);
        let reach = self.reach_ticks();
        for entity in self.entities.values_mut() {
            entity.buffer.set_reach(reach);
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
                character,
                smoothing,
                ..
            } => {
                if let Err(message) = se_net::protocol::check_welcome(tick_rate, player_speed) {
                    self.state = SessionState::Rejected(message);
                    self.client.disconnect();
                    return;
                }
                if let Some(config) = &character {
                    self.walker.configure(config);
                }
                self.welcome = Some(Welcome {
                    player,
                    tick_rate,
                    speed: player_speed,
                    walk_clip,
                    idle_clip,
                    smoothing: smoothing.unwrap_or_default(),
                });
                self.apply_smoothing();
                self.state = SessionState::Connected;
            }
            ServerMessage::Reject { message, .. } => {
                self.state = SessionState::Rejected(message);
                self.client.disconnect();
            }
            ServerMessage::Spawn { net_id, components } => {
                let mut entity = WebEntity {
                    name: name_of(&components),
                    buffer: InterpolationBuffer::with_reach(self.reach_ticks()),
                    components: SerializedComponents::new(),
                    rest: pose_of(&components),
                    flags: 0,
                    last: None,
                    anim_time: 0.0,
                    anim_clip: None,
                };
                if let Some(pose) = entity.rest {
                    entity.buffer.push_pose(f64::from(self.last_tick), pose);
                    if Some(net_id) == self.player() && self.predicted.is_none() {
                        self.predicted = Some(pose);
                    }
                }
                self.colliders.receive(net_id, &components);
                self.on_terrain(net_id, &components);
                entity.components = components;
                self.entities.insert(net_id, entity);
            }
            ServerMessage::Update { net_id, components } => {
                self.colliders.receive(net_id, &components);
                self.on_terrain(net_id, &components);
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
                    entity.rest = pose_of(&entity.components);
                }
            }
            ServerMessage::Patch { net_id, components } => {
                let patched = components.contains_key(se_terrain::TERRAIN_COMPONENT);
                if let Some(entity) = self.entities.get_mut(&net_id) {
                    for (name, patch) in components {
                        let target = entity
                            .components
                            .entry(name)
                            .or_insert(serde_json::Value::Null);
                        se_net::patch::apply_merge_patch(target, &patch);
                    }
                    if let Some(name) = name_of(&entity.components) {
                        entity.name = Some(name);
                    }
                    entity.rest = pose_of(&entity.components);
                    self.colliders.receive(net_id, &entity.components);
                    if patched {
                        let components = entity.components.clone();
                        self.on_terrain(net_id, &components);
                    }
                }
            }
            ServerMessage::Smoothing(settings) => {
                if let Some(welcome) = &mut self.welcome {
                    welcome.smoothing = settings;
                }
                self.apply_smoothing();
            }
            ServerMessage::Despawn { net_id } => {
                self.colliders.remove(net_id);
                self.remove_terrain(net_id);
                self.entities.remove(&net_id);
            }
            ServerMessage::Environment { environment, .. } => {
                self.colliders.set_environment(environment);
            }
            ServerMessage::Extension { kind, payload }
                if kind == se_living_city::CITY_MESSAGE_KIND =>
            {
                self.new_city = Some(payload);
            }
            _ => {}
        }
    }

    fn on_snapshot(&mut self, snapshot: &Snapshot) {
        if snapshot.tick <= self.last_tick {
            return;
        }
        let previous = (self.last_tick > 0).then(|| f64::from(self.last_tick));
        let shown = self.clock.render();
        self.last_tick = snapshot.tick;
        self.snapshots += 1;
        let tick = f64::from(snapshot.tick);
        self.clock.observe(tick);
        let player = self.player();
        // État joint : celui du joueur à pied (son identifiant) ou du véhicule qu'il conduit.
        let control = snapshot.control.as_ref();
        self.driving = control.is_some_and(|c| Some(c.net_id) != player);
        let walk = control
            .filter(|c| Some(c.net_id) == player)
            .and_then(|c| WalkState::decode(&c.data))
            .unwrap_or(WalkState::STANDING);
        let mut own = None;
        for e in snapshot.own.iter().chain(&snapshot.entities) {
            let Some(entity) = self.entities.get_mut(&e.net_id) else {
                continue; // apparition pas encore reçue
            };
            let start = pose_of(&entity.components).unwrap_or_default();
            let e = e.complete(&entity.last.unwrap_or(SnapshotEntity {
                net_id: e.net_id,
                position: start.transform.translation,
                rotation: start.transform.rotation,
                height: start.height,
                flags: entity.flags,
                fields: FIELDS_ALL,
            }));
            entity.last = Some(e);
            let mut pose = snapshot_pose(&e);
            if Some(e.net_id) == player {
                pose.fine = snapshot.own_fine;
            }
            entity.buffer.push_pose_after(tick, pose, previous, shown);
            entity.flags = e.flags;
            if Some(e.net_id) == player {
                own = Some(pose);
            }
        }
        if let Some(pose) = own {
            let before = self.predicted.zip(self.ride);
            self.ride = walk.ride.and_then(|(net_id, velocity)| {
                let entity = self.entities.get(&net_id)?;
                let pose = entity
                    .last
                    .as_ref()
                    .map(snapshot_pose)
                    .or_else(|| pose_of(&entity.components))?;
                Some(Ride {
                    net_id,
                    pose,
                    velocity,
                })
            });
            self.walk = walk;
            self.reconcile(pose, snapshot.ack_input);
            self.ride_view.rebase(before, self.predicted.zip(self.ride));
        }
    }

    /// Recale la prédiction : position serveur + entrées pas encore appliquées par lui.
    /// L'écart éventuel se résorbe à l'écran en quelques images.
    fn reconcile(&mut self, server: NetPose, ack: u32) {
        let Some(speed) = self.welcome.as_ref().map(|w| w.speed) else {
            return;
        };
        while self
            .pending
            .front()
            .is_some_and(|(seq, _)| seq.wrapping_sub(ack) as i32 <= 0)
        {
            self.pending.pop_front();
        }
        let dt = self.step();
        let mut pose = server;
        for i in 0..self.pending.len() {
            let input = self.pending[i].1;
            pose = self.step_input(pose, input, dt, speed);
        }
        if let Some(old) = self.predicted.replace(pose) {
            let delta = pose.since(&old);
            if let Some(previous) = &mut self.previous {
                previous.shift(delta);
            }
            if delta.length() > SNAP_DISTANCE {
                self.correction = Vec3::ZERO;
            } else {
                self.correction -= delta;
            }
            // Avant le premier instantané, la pose vient de l'apparition : pas un écart.
            if self.snapshots > 1 {
                self.max_correction = self.max_correction.max(delta.length());
            }
        }
    }

    /// Entités à dessiner : le joueur local prédit, les autres interpolés.
    #[must_use]
    pub fn view(&self) -> Vec<ViewEntity> {
        let player = self.player();
        self.entities
            .iter()
            .filter_map(|(net_id, e)| {
                let own = Some(*net_id) == player;
                let position = if own {
                    self.own_pose()
                } else {
                    self.late_pose(e)
                }?
                .transform
                .translation;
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
        let latest = |e: &WebEntity| e.buffer.latest_tick().and_then(|t| e.buffer.sample_pose(t));
        let player = self.player();
        let mut scene = WebScene::default();
        for (net_id, e) in &self.entities {
            if scene.sun.is_none() {
                scene.sun = e.component::<DirectionalLight>("DirectionalLight");
            }
            let own = Some(*net_id) == player;
            let sampled = if own {
                self.own_pose().or_else(|| latest(e))
            } else {
                self.late_pose(e).or_else(|| latest(e))
            };
            let Some(mut pose) = sampled else {
                continue;
            };
            self.ride_view.apply(*net_id, &mut pose);
            let base2d = e.component::<Transform>("Transform").unwrap_or_default();
            let transform = Transform {
                translation: pose.transform.translation,
                rotation: pose.transform.rotation,
                scale: base2d.scale,
            };
            let transform3d = e
                .component::<Transform3d>("Transform3d")
                .map(|base| pose.on_3d(&base));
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
            max_correction: self.max_correction,
            entities: self.view(),
        }
    }
}

fn snapshot_pose(e: &SnapshotEntity) -> NetPose {
    NetPose {
        transform: Transform {
            translation: e.position,
            rotation: e.rotation,
            ..Transform::default()
        },
        height: e.height,
        ..NetPose::default()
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
        return Some(NetPose::from_3d(&t3));
    }
    components
        .get("Transform")
        .and_then(|v| serde_json::from_value::<Transform>(v.clone()).ok())
        .map(NetPose::flat)
}
