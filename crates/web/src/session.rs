//! Partie vue du navigateur : handshake, apparitions, instantanés, entrées.
//!
//! Indépendant du transport : le navigateur branche une socket WebTransport ou WebSocket,
//! les tests une socket UDP. Même protocole que le client PC (`se_net::NetClient`) :
//! `hello` sur le canal fiable, instantanés sur le canal non fiable, entrées redondantes
//! à chaque tick. Le joueur local est prédit avec la marche solide du serveur (`se_walk` :
//! murs, marches, saut, accroupi, plateformes) contre les obstacles reçus ; les autres sont
//! interpolés.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use glam::Vec3;
use renet2::RenetClient;
use se_ecs::entity::Entity;
use se_ecs::{
    Animator, BakedLighting, Camera3d, Decal3d, DirectionalLight, EffectStart, Environment,
    GrassField, Heat, LivingSky, LocalTransform, Material3d, Model3d, ParticleEmitter, PhotoCamera,
    PointLight, RenderStyle, SerializedComponents, SmokeFire, Sprite, Transform, Transform3d,
};
use se_net::ClientWalker;
use se_net::attach::{self, Follow, parent_link};
use se_net::protocol::FIELDS_ALL;
use se_net::protocol::{
    CHANNEL_RELIABLE, CHANNEL_UNRELIABLE, KIND_MODULE_DOWN, KIND_VOICE_DOWN, SCRIPT_MESSAGE_KIND,
    decode_json, encode_json,
};
use se_net::tilt::{self, Tilt, TiltBuffer};
use se_net::{
    ClientMessage, FLAG_AVATAR, FLAG_MOVING, InputFrame, InterpolationBuffer, MoveInput, NetPose,
    NoticeKind, PROTOCOL_VERSION, PacketCodec, Ride, RideView, ServerClock, ServerMessage,
    SmoothingSettings, Snapshot, SnapshotEntity, WalkState, connection_config,
};
use se_terrain::{TerrainComponent, TerrainSolids, terrain_solids_system};
use se_walk::Colliders;
use se_wind::WindField;
use serde::{Deserialize as _, Serialize};

/// Parents en chaîne suivis au plus.
const MAX_PARENTS: u32 = 32;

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

/// Son placé dans le monde : le composant `AudioEmitter`, avec ses valeurs par défaut (le moteur
/// audio du bureau n'est pas dans la page).
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct SoundSource {
    /// Fichier, relatif aux assets.
    pub sound: String,
    /// Volume propre (0 à 1).
    pub volume: f32,
    /// En boucle, ou une seule fois.
    pub looping: bool,
    /// Volume plein en dessous de cette distance (m).
    pub min_distance: f32,
    /// Silence au-delà (m).
    pub max_distance: f32,
    /// `false` coupe la source.
    pub playing: bool,
    /// Vitesse de lecture.
    pub pitch: f32,
}

impl Default for SoundSource {
    fn default() -> Self {
        Self {
            sound: String::new(),
            volume: 1.0,
            looping: true,
            min_distance: 1.0,
            max_distance: 30.0,
            playing: true,
            pitch: 1.0,
        }
    }
}

impl SoundSource {
    /// Volume à `distance` mètres : même courbe que `se_audio::acoustics::distance_attenuation`.
    #[must_use]
    pub fn gain(&self, distance: f32) -> f32 {
        let min = self.min_distance.max(0.01);
        let max = self.max_distance.max(min + 0.01);
        let near = if distance <= min {
            1.0
        } else if distance >= max {
            0.0
        } else {
            min / distance * (1.0 - (distance - min) / (max - min)).sqrt()
        };
        near * self.volume.clamp(0.0, 1.0)
    }
}

/// Composants visibles d'une entité, lus une fois à chaque changement (et non à chaque image).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    /// Image 2D.
    pub sprite: Option<Sprite>,
    /// Modèle 3D.
    pub model: Option<Model3d>,
    /// Matière de l'objet.
    pub material: Option<Material3d>,
    /// Lampe.
    pub light: Option<PointLight>,
    /// Soleil de la carte.
    pub sun: Option<DirectionalLight>,
    /// Lumière précalculée du décor.
    pub baked: Option<BakedLighting>,
    /// Feu, fumée ou explosion.
    pub fire: Option<SmokeFire>,
    /// Objet chaud ou en feu.
    pub heat: Option<Heat>,
    /// Particules.
    pub emitter: Option<ParticleEmitter>,
    /// Marque au sol ou sur un mur.
    pub decal: Option<Decal3d>,
    /// Herbe.
    pub grass: Option<GrassField>,
    /// Son de l'objet.
    pub sound: Option<SoundSource>,
    /// Style de l'image.
    pub style: Option<RenderStyle>,
    /// Caméra 3D de la carte (vue tant que le joueur n'est pas là).
    pub camera: Option<Camera3d>,
    /// Appareil photo de cette caméra.
    pub photo: Option<PhotoCamera>,
    /// Engin à hélices ou à rotors : vrai s'il vole, faux si son hélice est dans l'eau.
    pub flies: Option<bool>,
    /// Engin qu'il conduit (identifiant réseau).
    pub drives: Option<u32>,
    /// Départ de l'effet (feu, gerbe d'étincelles), en temps du serveur.
    pub start: Option<EffectStart>,
    animator: Option<Animator>,
    base2d: Transform,
    base3d: Option<Transform3d>,
    /// Parent (identifiant réseau) et placement local.
    parent: Option<(u32, LocalTransform)>,
}

/// Un engin à hélices ou à rotors vole-t-il ? `None` pour les autres véhicules.
fn flies(components: &SerializedComponents) -> Option<bool> {
    let params = components.get("Vehicle")?.get("params")?.as_object()?;
    let (sort, plan) = params.iter().next()?;
    // Un engin fait de pièces porte sa famille dans son plan.
    let family = if sort == "built" {
        plan.get("family")?.as_str()?
    } else {
        sort
    };
    match family {
        "plane" | "helicopter" | "aerostat" => Some(true),
        "boat" | "submarine" => Some(false),
        _ => None,
    }
}

/// Engin dont cette entité tient les commandes. Le serveur envoie la place de chaque occupant
/// (`Seated`), pas la liste des places de l'engin.
fn drives(components: &SerializedComponents) -> Option<u32> {
    let seated = components.get("Seated")?;
    (seated["seat"].as_u64() == Some(0))
        .then(|| seated["vehicle"].as_u64())
        .flatten()
        .and_then(|id| u32::try_from(id).ok())
}

impl Look {
    /// `before` : aspect précédent ; `now` : temps du jeu (s).
    fn read(components: &SerializedComponents, before: &Self, now: f32) -> Self {
        fn get<T: serde::de::DeserializeOwned>(c: &SerializedComponents, name: &str) -> Option<T> {
            c.get(name)
                .filter(|v| !v.is_null())
                .and_then(|v| T::deserialize(v).ok())
        }
        let fire: Option<SmokeFire> = get(components, "SmokeFire");
        let emitter: Option<ParticleEmitter> = get(components, "ParticleEmitter");
        // Même règle que le moteur : le feu décide du départ de ses étincelles.
        let lit = fire
            .map(|f| f.enabled)
            .or_else(|| emitter.as_ref().filter(|e| e.burst > 0).map(|e| e.enabled));
        Self {
            sprite: get(components, "Sprite"),
            model: get(components, "Model3d"),
            material: get(components, "Material3d"),
            light: get(components, "PointLight"),
            sun: get(components, "DirectionalLight"),
            baked: get(components, "BakedLighting").filter(|b: &BakedLighting| b.enabled),
            heat: get(components, "Heat"),
            decal: get(components, "Decal3d"),
            grass: get(components, "GrassField"),
            sound: get::<SoundSource>(components, "AudioEmitter").filter(|s| !s.sound.is_empty()),
            style: get(components, "RenderStyle"),
            camera: get(components, "Camera3d"),
            photo: get(components, "PhotoCamera"),
            start: lit.map(|lit| EffectStart::updated(before.start, lit, now)),
            flies: flies(components),
            drives: drives(components),
            animator: get(components, "Animator"),
            base2d: get(components, "Transform").unwrap_or_default(),
            base3d: get(components, "Transform3d"),
            parent: parent_link(components),
            fire,
            emitter,
        }
    }

    /// Aspect d'une entité d'un monde simulé dans la page.
    pub(crate) fn of(e: se_ecs::world::EntityRef<'_>) -> Self {
        Self {
            sprite: e.get().cloned(),
            model: e.get().cloned(),
            material: e.get().cloned(),
            light: e.get().cloned(),
            sun: e.get().copied(),
            heat: e.get().cloned(),
            decal: e.get().cloned(),
            grass: e.get().cloned(),
            style: e.get().copied(),
            camera: e.get().copied(),
            photo: e.get().cloned(),
            start: e.get().copied(),
            fire: e.get().cloned(),
            emitter: e.get().cloned(),
            ..Self::default()
        }
    }

    /// Rien à dessiner.
    pub(crate) fn is_empty(&self) -> bool {
        self.sprite.is_none()
            && self.model.is_none()
            && self.light.is_none()
            && self.sun.is_none()
            && self.heat.is_none()
            && self.decal.is_none()
            && self.grass.is_none()
            && self.style.is_none()
            && self.camera.is_none()
            && self.fire.is_none()
            && self.emitter.is_none()
    }
}

/// Entité vue par le navigateur.
#[derive(Debug, Clone, Default)]
struct WebEntity {
    name: Option<String>,
    buffer: InterpolationBuffer,
    /// Composants répliqués (même JSON que les scènes), mis à jour par `update`.
    components: SerializedComponents,
    /// Les mêmes, prêts à dessiner.
    look: Arc<Look>,
    /// Pose exacte de l'apparition, puis de chaque arrêt d'un obstacle.
    rest: Option<NetPose>,
    /// Rotation complète et taille d'un objet qui bascule ou grandit.
    tilt: TiltBuffer,
    /// Placement dans le repère du parent, si elle est attachée.
    follow: Option<Follow>,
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
    /// À appeler quand les composants ont changé. `now` : temps du jeu (s).
    fn refresh(&mut self, now: f32) {
        self.look = Arc::new(Look::read(&self.components, &self.look, now));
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
#[derive(Debug, Clone)]
pub struct DrawEntity {
    /// Identifiant réseau.
    pub net_id: u32,
    /// C'est le joueur de ce navigateur.
    pub own: bool,
    /// Pose 2D affichée (en 3D : projection au sol, plan X / −Z).
    pub transform: Transform,
    /// Pose 3D affichée (entités qui ont un `Transform3d`).
    pub transform3d: Option<Transform3d>,
    /// Composants visibles.
    pub look: Arc<Look>,
    /// Animation du modèle (composant `Animator`, ou marche / repos des avatars).
    pub animation: Option<DrawAnimation>,
}

/// Ce que le navigateur dessine à une image.
#[derive(Clone, Default)]
pub struct WebScene {
    /// Entités, dans l'ordre des identifiants réseau (ordre de la scène).
    pub entities: Vec<DrawEntity>,
    /// Soleil répliqué (`DirectionalLight` de la carte).
    pub sun: Option<DirectionalLight>,
    /// Fichier de la lumière précalculée du décor.
    pub baked: Option<String>,
    /// Heure et météo du serveur.
    pub environment: Option<Environment>,
    /// Ciel vivant : nuages, averses et orages.
    pub living_sky: Option<LivingSky>,
    /// Vent autour du décor.
    pub wind: Option<WindField>,
    /// Temps du jeu (s) à l'instant affiché.
    pub time: f32,
    /// Le monde est en 3D (au moins un `Model3d` ou un `Transform3d`).
    pub is_3d: bool,
}

impl WebScene {
    /// Entité du joueur local.
    #[must_use]
    pub fn own(&self) -> Option<&DrawEntity> {
        self.entities.iter().find(|e| e.own)
    }

    /// Sources sonores et leur place par rapport au joueur (X à sa droite).
    #[must_use]
    pub fn sounds(&self) -> Vec<(u32, Vec3, SoundSource)> {
        let at = |e: &DrawEntity| match &e.transform3d {
            Some(t) => t.position(),
            None => e.transform.translation.extend(0.0).as_dvec3(),
        };
        let ear = self.own().map(at).unwrap_or_default();
        self.entities
            .iter()
            .filter_map(|e| Some((e.net_id, (at(e) - ear).as_vec3(), e.look.sound.clone()?)))
            .collect()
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

/// Message du serveur montré au joueur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    /// Texte.
    pub text: String,
    /// Temps restant à l'écran (s).
    pub seconds: f32,
    /// Remplacé par le message suivant de même sorte (place dans la file, redémarrage).
    #[serde(skip)]
    topic: Option<&'static str>,
}

/// Ordres d'écrans gardés entre deux images.
const MAX_ORDERS: usize = 64;
/// Messages montrés en même temps.
const MAX_NOTES: usize = 6;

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
    /// Heure et météo reçues, avancées entre deux messages.
    environment: Option<Environment>,
    /// Ciel vivant reçu, et le tick du serveur où il était ainsi.
    living_sky: Option<(Box<LivingSky>, u32)>,
    /// Messages du serveur au joueur, le plus récent à la fin.
    notes: VecDeque<Note>,
    /// Jeton de la partie en cours, à redonner pour la reprendre.
    token: Option<String>,
    /// Poses exactes arrivées alors que les instantanés parlaient encore de l'entité, avec leur
    /// tick : si elle vient de sortir de leur portée, aucune autre ne viendra.
    far_poses: Vec<(u32, f64)>,
    /// Terrains de la carte, dans le monde des obstacles.
    terrains: BTreeMap<u32, Entity>,
    /// Écrans commandés par les scripts du serveur, pas encore pris.
    screen_orders: Vec<serde_json::Value>,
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
            screen_orders: Vec::new(),
            far_poses: Vec::new(),
            environment: None,
            living_sky: None,
            notes: VecDeque::new(),
            token: None,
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

    /// Reprend la partie laissée avec ce jeton ([`Self::token`]) : à appeler avant la première
    /// mise à jour. Un jeton que le serveur ne connaît plus donne une nouvelle partie.
    pub fn resume(&mut self, token: String) {
        self.token = Some(token);
    }

    /// Jeton de la partie en cours, à garder pour la reprendre après un rechargement.
    #[must_use]
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// Nouvelle session du même joueur, qui reprendra cette partie après une coupure.
    #[must_use]
    pub fn again(&self, reliable_transport: bool) -> Self {
        let mut next = Self::new(self.name.clone(), reliable_transport);
        next.token.clone_from(&self.token);
        next.notes.clone_from(&self.notes);
        next
    }

    /// Messages du serveur à montrer au joueur, du plus ancien au plus récent.
    pub fn notes(&self) -> impl Iterator<Item = &Note> {
        self.notes.iter()
    }

    fn note(&mut self, topic: Option<&'static str>, text: String, seconds: f32) {
        if topic.is_some() {
            self.notes.retain(|n| n.topic != topic);
        }
        self.notes.push_back(Note {
            text,
            seconds,
            topic,
        });
        while self.notes.len() > MAX_NOTES {
            self.notes.pop_front();
        }
    }

    /// Temps du jeu (s) au dernier tick reçu.
    fn game_time(&self) -> f32 {
        self.last_tick as f32 * self.step()
    }

    /// Écrans que les scripts du serveur ouvrent, remplissent ou ferment, dans l'ordre reçu.
    pub fn take_screen_orders(&mut self) -> Vec<serde_json::Value> {
        std::mem::take(&mut self.screen_orders)
    }

    /// Envoie un message aux scripts du serveur (`net.on`).
    pub fn tell_scripts(&mut self, payload: serde_json::Value) {
        let kind = SCRIPT_MESSAGE_KIND.to_owned();
        self.send(&ClientMessage::Extension { kind, payload });
    }

    /// Envoie une ligne de chat ou une commande (`/aide`).
    pub fn send_chat(&mut self, text: &str) {
        let text = text.trim().to_owned();
        if !text.is_empty() {
            self.send(&ClientMessage::Chat { text });
        }
    }

    fn send(&mut self, message: &ClientMessage) {
        if self.state == SessionState::Connected {
            self.client
                .send_message(CHANNEL_RELIABLE, encode_json(message));
        }
    }

    /// Valeur répliquée `Entité.Composant.champ` pour les écrans ; `@joueur` désigne le joueur de
    /// ce navigateur.
    #[must_use]
    pub fn resolve(&self, path: &str) -> Option<serde_json::Value> {
        let mut parts = path.split('.');
        let (name, component) = (parts.next()?, parts.next()?);
        let entity = if name == se_ui::orders::PLAYER {
            self.entities.get(&self.player()?)?
        } else {
            self.entities
                .values()
                .find(|e| e.name.as_deref() == Some(name))?
        };
        se_ui::field_at(entity.components.get(component)?, parts).cloned()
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
        // La première raison dit pourquoi ; les suivantes n'en sont que les suites.
        if !matches!(
            self.state,
            SessionState::Rejected(_) | SessionState::Disconnected(_)
        ) {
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
                session_token: self.token.clone(),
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
        for note in &mut self.notes {
            note.seconds -= dt.as_secs_f32();
        }
        self.notes.retain(|n| n.seconds > 0.0);
        if let Some(environment) = &mut self.environment {
            environment.advance(dt.as_secs_f32());
        }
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
            if let [KIND_MODULE_DOWN, kind, payload @ ..] = bytes.as_slice() {
                if *kind == tilt::TILT_FRAME {
                    self.on_tilts(payload);
                }
                continue;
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
        self.follow_parents();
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
        // Serveur trop en retard : le joueur attend, comme sur le client natif, au lieu de perdre
        // ses plus anciennes entrées et de sauter à la réponse suivante.
        if self.pending.len() >= MAX_PENDING {
            self.previous = self.predicted;
            self.send_inputs();
            return;
        }
        self.input_seq = self.input_seq.wrapping_add(1);
        self.pending.push_back((self.input_seq, input));
        if let Some(pose) = self.predicted {
            self.previous = Some(pose);
            self.predicted = Some(self.step_input(pose, input, dt, speed));
        }
        self.send_inputs();
    }

    /// Envoie toutes les entrées non confirmées, comme le client natif.
    fn send_inputs(&mut self) {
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
                session_token,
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
                self.token = Some(session_token);
                self.notes.retain(|n| n.topic.is_none());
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
                    look: Arc::default(),
                    rest: pose_of(&components),
                    tilt: TiltBuffer::default(),
                    follow: None,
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
                entity.refresh(self.game_time());
                self.entities.insert(net_id, entity);
            }
            ServerMessage::Update { net_id, components } => {
                self.colliders.receive(net_id, &components);
                self.on_terrain(net_id, &components);
                let now = self.game_time();
                let (latest, shown) = (f64::from(self.last_tick), self.clock.render());
                let moved = has_transform(&components);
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
                    entity.refresh(now);
                    if let Some(pose) = entity.rest.filter(|_| moved)
                        && !attach::follow_far_pose(&mut entity.buffer, pose, latest, latest, shown)
                    {
                        self.far_poses.push((net_id, latest));
                    }
                }
            }
            ServerMessage::Patch { net_id, components } => {
                let patched = components.contains_key(se_terrain::TERRAIN_COMPONENT);
                let now = self.game_time();
                let (latest, shown) = (f64::from(self.last_tick), self.clock.render());
                let moved = has_transform(&components);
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
                    entity.refresh(now);
                    if let Some(pose) = entity.rest.filter(|_| moved)
                        && !attach::follow_far_pose(&mut entity.buffer, pose, latest, latest, shown)
                    {
                        self.far_poses.push((net_id, latest));
                    }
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
            ServerMessage::Character(config) => {
                self.walker.configure(&config);
            }
            ServerMessage::Despawn { net_id } => {
                self.colliders.remove(net_id);
                self.remove_terrain(net_id);
                self.entities.remove(&net_id);
            }
            ServerMessage::Environment {
                environment,
                tick,
                sky,
            } => {
                self.environment = Some(environment);
                self.colliders
                    .set_environment(environment, sky.as_deref().cloned());
                self.living_sky = sky.map(|sky| (sky, tick));
            }
            ServerMessage::Extension { kind, payload }
                if kind == se_living_city::CITY_MESSAGE_KIND =>
            {
                self.new_city = Some(payload);
            }
            ServerMessage::Extension { kind, payload }
                if kind == SCRIPT_MESSAGE_KIND
                    && se_ui::orders::is_order(&payload)
                    && self.screen_orders.len() < MAX_ORDERS =>
            {
                self.screen_orders.push(payload);
            }
            ServerMessage::Notice { kind, message } => {
                if matches!(kind, NoticeKind::Kick | NoticeKind::Ban) {
                    // Expulsé : pas de reconnexion automatique avec le jeton.
                    self.state = SessionState::Rejected(message.clone());
                    self.client.disconnect();
                }
                self.note(None, message, 10.0);
            }
            ServerMessage::Chat { from, text } => self.note(None, format!("{from} : {text}"), 12.0),
            ServerMessage::ChatMessage { message } => {
                let read = |name: &str| message.get(name).and_then(|v| v.as_str());
                if let Some(text) = read("text") {
                    let text = match read("from_name").filter(|f| !f.is_empty()) {
                        Some(from) => format!("{from} : {text}"),
                        None => text.to_owned(),
                    };
                    self.note(None, text, 12.0);
                }
            }
            ServerMessage::Queued {
                position, total, ..
            } => self.note(
                Some("queue"),
                format!("Serveur plein : place {position} sur {total} dans la file d'attente"),
                f32::MAX,
            ),
            ServerMessage::UpdateAnnounce {
                seconds_left,
                message,
            } => self.note(
                Some("update"),
                format!("{message} ({:.0} s)", seconds_left.max(0.0)),
                15.0,
            ),
            ServerMessage::Restarting { message } => {
                self.note(Some("update"), message, 60.0);
            }
            _ => {}
        }
    }

    /// Orientations complètes d'objets qui penchent.
    fn on_tilts(&mut self, payload: &[u8]) {
        let Ok((tick, tilts)) = tilt::decode(payload) else {
            return;
        };
        for (net_id, tilt) in tilts {
            // Objet pas encore apparu : sa pose exacte viendra avec lui.
            if let Some(entity) = self.entities.get_mut(&net_id) {
                let before = entity.look.base3d.as_ref().map(Tilt::of);
                entity.tilt.push(f64::from(tick), tilt, before);
            }
        }
    }

    /// Placement affiché des entités attachées, avancé à chaque image.
    fn follow_parents(&mut self) {
        let tick = self.clock.render().unwrap_or_default();
        let reach = self.reach_ticks();
        for (net_id, entity) in &mut self.entities {
            match entity.look.parent {
                Some((_, local)) => {
                    let follow = entity.follow.get_or_insert(Follow::new(local, tick));
                    follow.aim(local, tick);
                }
                None => {
                    // Détachée : repart de l'endroit où elle est affichée.
                    if let Some(pose) = entity.follow.take().and_then(|f| f.shown) {
                        entity.buffer = InterpolationBuffer::with_reach(reach);
                        let latest = f64::from(self.last_tick);
                        entity.buffer.push_pose(latest, pose);
                        // Au loin, sa place exacte a pu arriver pendant l'attache.
                        self.far_poses.push((*net_id, latest));
                    }
                }
            }
        }
        let attached: Vec<u32> = self
            .entities
            .iter()
            .filter(|(_, e)| e.follow.is_some())
            .map(|(id, _)| *id)
            .collect();
        let mut poses = BTreeMap::new();
        for net_id in attached {
            let shown = self.place(net_id, &mut poses, 0).map(|t| match t {
                LocalTransform::D3(t) => NetPose::from_3d(&t),
                LocalTransform::D2(t) => NetPose::flat(t),
            });
            if let Some(follow) = self
                .entities
                .get_mut(&net_id)
                .and_then(|e| e.follow.as_mut())
            {
                follow.shown = shown.or(follow.shown);
            }
        }
    }

    /// Placement affiché de `net_id` dans le monde, celui de ses parents compris. `known` :
    /// placements déjà calculés pour cette image.
    fn place(
        &self,
        net_id: u32,
        known: &mut BTreeMap<u32, LocalTransform>,
        depth: u32,
    ) -> Option<LocalTransform> {
        if let Some(done) = known.get(&net_id) {
            return Some(*done);
        }
        let entity = self.entities.get(&net_id)?;
        // Une boucle de parents (serveur malveillant) s'arrête là.
        let carried = entity.follow.as_ref().zip(entity.look.parent);
        let attached = carried
            .filter(|_| depth < MAX_PARENTS)
            .and_then(|(f, (parent, _))| {
                let local = f.at(self.clock.render().unwrap_or_default());
                self.place(parent, known, depth + 1)?.compose(&local)
            });
        let placed = match attached {
            Some(placed) => placed,
            None => self.free_place(net_id, entity)?,
        };
        known.insert(net_id, placed);
        Some(placed)
    }

    /// Placement affiché d'une entité libre : prédit pour le joueur, interpolé pour les autres.
    fn free_place(&self, net_id: u32, entity: &WebEntity) -> Option<LocalTransform> {
        let latest = || {
            let tick = entity.buffer.latest_tick()?;
            entity.buffer.sample_pose(tick)
        };
        let own = Some(net_id) == self.player();
        let moving = if own {
            self.own_pose()
        } else {
            self.late_pose(entity)
        };
        let mut pose = moving.or_else(latest)?;
        self.ride_view.apply(net_id, &mut pose);
        let Some(base) = &entity.look.base3d else {
            return Some(LocalTransform::D2(Transform {
                scale: entity.look.base2d.scale,
                ..pose.transform
            }));
        };
        let mut placed = pose.on_3d(base);
        if let Some(tilt) = self
            .clock
            .render()
            .filter(|tick| !entity.tilt.is_over(*tick))
            .and_then(|tick| entity.tilt.sample(tick))
        {
            tilt.apply(&mut placed);
        }
        Some(LocalTransform::D3(placed))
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
            let start = entity.rest.unwrap_or_default();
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
        let entities = &mut self.entities;
        self.far_poses.retain(|(net_id, since)| {
            entities.get_mut(net_id).is_some_and(|e| {
                e.rest.is_some_and(|pose| {
                    !attach::follow_far_pose(&mut e.buffer, pose, *since, tick, shown)
                })
            })
        });
        if let Some(pose) = own {
            let before = self.predicted.zip(self.ride);
            self.ride = walk.ride.and_then(|(net_id, velocity)| {
                let entity = self.entities.get(&net_id)?;
                let pose = entity.last.as_ref().map(snapshot_pose).or(entity.rest)?;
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
                    sprite: e.look.sprite.as_ref().map(|s| s.image.clone()),
                    model: e.look.model.as_ref().map(|m| m.model.clone()),
                })
            })
            .collect()
    }

    /// Ciel vivant au tick affiché : le même nuage au même endroit que chez les joueurs PC.
    fn living_sky(&self) -> Option<LivingSky> {
        let (sky, tick) = self.living_sky.as_ref()?;
        let mut sky = LivingSky::clone(sky);
        if let Some(shown) = self.clock.render() {
            let age = (shown - f64::from(*tick)) as f32 * self.step();
            sky.advance(age, &self.environment?);
        }
        Some(sky)
    }

    /// Tout ce qu'il faut dessiner : poses affichées (joueur local prédit, autres
    /// interpolés) et composants visibles répliqués (`Sprite`, `Model3d`, `Animator`,
    /// `DirectionalLight`).
    #[must_use]
    pub fn scene(&self) -> WebScene {
        let player = self.player();
        let time = self.clock.render().map_or(0.0, |tick| tick as f32) * self.step();
        let mut scene = WebScene {
            environment: self.environment,
            living_sky: self.living_sky(),
            wind: self.colliders.wind(),
            time,
            ..WebScene::default()
        };
        let mut known = BTreeMap::new();
        for (net_id, e) in &self.entities {
            if scene.sun.is_none() {
                scene.sun = e.look.sun;
            }
            if scene.baked.is_none() {
                scene.baked = e.look.baked.as_ref().map(|b| b.file.clone());
            }
            let own = Some(*net_id) == player;
            let (transform, transform3d) = match self.place(*net_id, &mut known, 0) {
                Some(LocalTransform::D3(t)) => (NetPose::from_3d(&t).transform, Some(t)),
                Some(LocalTransform::D2(t)) => (t, None),
                None => continue,
            };
            scene.is_3d |= transform3d.is_some() || e.look.model.is_some();
            let animation = self
                .welcome
                .as_ref()
                .and_then(|w| animation_of(e, w.walk_clip.as_deref(), w.idle_clip.as_deref()));
            scene.entities.push(DrawEntity {
                net_id: *net_id,
                own,
                transform,
                transform3d,
                look: e.look.clone(),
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
        .look
        .animator
        .as_ref()
        .map(|a| (a.clip.clone(), a.speed, a.looping))
}

fn has_transform(components: &SerializedComponents) -> bool {
    components.contains_key("Transform3d") || components.contains_key("Transform")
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
        .and_then(|v| Transform3d::deserialize(v).ok())
    {
        return Some(NetPose::from_3d(&t3));
    }
    components
        .get("Transform")
        .and_then(|v| Transform::deserialize(v).ok())
        .map(NetPose::flat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_craft_with_a_pilot_turns_its_blades() {
        let craft = |params: serde_json::Value| {
            let mut c = SerializedComponents::new();
            c.insert("Vehicle".to_owned(), json!({ "params": params }));
            flies(&c)
        };
        let helicopter = json!({"built": {"family": "helicopter", "parts": []}});
        assert_eq!(craft(helicopter), Some(true));
        assert_eq!(craft(json!({"plane": {}})), Some(true));
        assert_eq!(craft(json!({"boat": {}})), Some(false));
        assert_eq!(craft(json!({"car": {}})), None);
        let seat = |seat: u8| {
            let mut c = SerializedComponents::new();
            c.insert("Seated".to_owned(), json!({ "vehicle": 7, "seat": seat }));
            drives(&c)
        };
        assert_eq!(seat(0), Some(7));
        assert_eq!(seat(1), None);
    }
}
