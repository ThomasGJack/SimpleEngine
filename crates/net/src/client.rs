//! Client réseau : handshake, prédiction du joueur local, interpolation des autres.
//!
//! Le client **ne décide rien** : il envoie ses entrées (numérotées) et affiche.
//! - Joueur local : [`apply_input`] est appliqué tout de suite (prédiction) ; à chaque
//!   instantané, la position du serveur remplace la prédiction et les entrées pas encore
//!   traitées par le serveur sont rejouées (réconciliation). L'écart éventuel est résorbé
//!   en douceur à l'affichage.
//! - Autres entités : affichées dans le passé récent, interpolées entre deux instantanés ; le
//!   retard suit la connexion et le mouvement est prolongé en cas de perte (phase 140).
//! - 3D (phase 18) : même logique dans le plan au sol (X, −Z), plus la hauteur ; le miroir
//!   reçoit un `Transform3d`. Le temps des `Animator` est calculé ici (champ local).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use glam::{Vec2, Vec3};
use renet2::RenetClient;
use renet2_netcode::{ClientAuthentication, NetcodeClientTransport, generate_random_bytes};
use se_core::SceneOrder;
use se_ecs::change_detection::Tick;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    Animator, ComponentRegistry, EntityId, LocalTransform, PARENT, Parent, SerializedComponents,
    Transform, Transform3d,
};
use serde::Deserialize as _;

use crate::NetError;
use crate::attach::{self, Follow, parent_link};
use crate::compress::PacketCodec;
use crate::interpolation::{InterpolationBuffer, NetPose, ServerClock, SmoothingSettings};
use crate::lag::{LagSettings, LaggySocket, LinkSwitch};
use crate::monitor::{ConnectionMonitor, NetHealth, NetSample};
use crate::movement::{DEFAULT_PLAYER_SPEED, MoveInput, NetId, apply_input, walk_freely};
use crate::protocol::{
    CHANNEL_RELIABLE, CHANNEL_UNRELIABLE, ClientMessage, CombatEvent, ControlState, FIELDS_ALL,
    FLAG_AVATAR, FLAG_MOVING, InputFrame, NETCODE_PROTOCOL_ID, NoticeKind, PROTOCOL_VERSION,
    SNAPSHOT_DIMENSION_3D, ServerMessage, Snapshot, SnapshotEntity, check_welcome,
    connection_config, decode_json, encode_json,
};
use crate::replication::{MOVE_LOCK, SEATED, TRANSFORM};
use crate::replication::{ReplicationRegistry, TRANSFORM3D};
use crate::tilt::{self, Tilt, TiltBuffer};
use crate::walk::{ClientWalker, Ride, RideView, WalkState};

/// Vitesse de résorption d'un écart de prédiction (fraction par seconde, exponentielle).
const CORRECTION_RATE: f32 = 12.0;
/// Entrées non confirmées gardées au maximum (≈ 3 s à 20 Hz).
const MAX_PENDING_INPUTS: usize = 64;
/// Messages de module d'une même sorte en attente de lecture, au maximum.
const MAX_WAITING_EXTENSIONS: usize = 1024;
/// Sortes différentes de messages de module en attente, au maximum.
const MAX_WAITING_KINDS: usize = 64;
/// Trames de module en attente de lecture, au maximum.
const MAX_WAITING_FRAMES: usize = 4096;
/// Délai après lequel une connexion `netcode` toujours en cours est relancée de zéro.
///
/// Si le tout premier paquet de confirmation du serveur est perdu, `renetcode2` peut rester
/// bloqué en « connexion » (le serveur, lui, croit le client connecté) : on rouvre une
/// socket avec un nouvel identifiant.
pub const CONNECT_RETRY: Duration = Duration::from_secs(2);
/// Nombre de tentatives avant d'abandonner.
pub const CONNECT_ATTEMPTS: u32 = 5;
/// Durée pendant laquelle le client tente de se reconnecter seul après une coupure
/// (phase 10), avec son jeton de session.
pub const RECONNECT_WINDOW: Duration = Duration::from_secs(120);
/// Attente entre deux tentatives de reconnexion.
pub const RECONNECT_DELAY: Duration = Duration::from_secs(1);
/// Silence du serveur (aucun instantané) au-delà duquel la connexion est jugée perdue,
/// sans attendre le délai de `netcode` (15 s) : serveur tué, câble débranché…
pub const SERVER_SILENCE: Duration = Duration::from_secs(3);
/// Ce qu'une seule image peut ajouter au silence mesuré.
const SILENCE_PER_FRAME: Duration = Duration::from_millis(250);
/// Phase 34 : après un transfert de shard, les entités de l'ancien serveur que le nouveau
/// n'a pas annoncées dans ce délai sont retirées (hors de sa zone d'intérêt).
pub const TRANSFER_STALE_AFTER: Duration = Duration::from_secs(1);

/// Paramètres de connexion.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    /// Adresse UDP du serveur.
    pub server: SocketAddr,
    /// Nom du joueur.
    pub name: String,
    /// Jeton d'une session précédente, pour la reprendre.
    pub session_token: Option<String>,
    /// Version de protocole annoncée (toujours [`PROTOCOL_VERSION`], sauf tests).
    pub protocol_version: u32,
    /// Latence / pertes simulées.
    pub lag: LagSettings,
    /// Interrupteur de la liaison (phase 142 : coupures provoquées).
    pub link: Option<LinkSwitch>,
    /// Fluidité des entités distantes (phase 140) ; `None` : réglages du serveur.
    pub smoothing: Option<SmoothingSettings>,
    /// Reconnexion automatique après une coupure : durée maximale des essais
    /// ([`RECONNECT_WINDOW`] par défaut ; zéro = désactivée).
    pub reconnect_for: Duration,
    /// Jeton de connexion du mode sécurisé (phase 41), émis par
    /// `NetServer::issue_connect_token` ; `None` = serveur non sécurisé.
    pub connect_token: Option<Vec<u8>>,
    /// Phase 37 : preuve de compte (Steam, Discord, dev) jointe au `hello`.
    pub account: Option<se_lobby::AccountProof>,
    /// Phase 37 : mot de passe du serveur.
    pub password: Option<String>,
    /// Phase 88 : mods chargés, annoncés au serveur dans `hello`.
    pub mods: Vec<crate::protocol::HelloMod>,
}

impl ClientOptions {
    /// Options par défaut pour `server`.
    #[must_use]
    pub fn new(server: SocketAddr, name: impl Into<String>) -> Self {
        Self {
            server,
            name: name.into(),
            session_token: None,
            protocol_version: PROTOCOL_VERSION,
            lag: LagSettings::default(),
            link: None,
            smoothing: None,
            reconnect_for: RECONNECT_WINDOW,
            connect_token: None,
            account: None,
            password: None,
            mods: Vec::new(),
        }
    }
}

/// Phase 37 : place dans la file d'attente du serveur (serveur plein).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueStatus {
    /// Position (1 = prochain à entrer).
    pub position: u32,
    /// Personnes en file.
    pub total: u32,
    /// Places de jeu du serveur.
    pub slots: u32,
}

/// État de la connexion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientState {
    /// Connexion ou handshake en cours.
    Connecting,
    /// En jeu.
    Connected,
    /// Refusé par le serveur : message à afficher au joueur.
    Rejected(String),
    /// Connexion perdue : reconnexion automatique en cours avec le jeton de session
    /// (raison de la coupure).
    Reconnecting(String),
    /// Connexion perdue ou fermée.
    Disconnected(String),
}

/// Mise à jour du cœur annoncée par le serveur (phase 13), pour l'écran de mise à jour.
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateNotice {
    /// Message du serveur.
    pub message: String,
    /// Instant prévu du redémarrage.
    pub deadline: Instant,
    /// `true` : le serveur redémarre maintenant (sauvegarde, puis reconnexion).
    pub restarting: bool,
}

impl UpdateNotice {
    /// Secondes restantes avant le redémarrage (0 pendant le redémarrage).
    #[must_use]
    pub fn seconds_left(&self) -> f32 {
        if self.restarting {
            return 0.0;
        }
        self.deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f32()
    }

    /// Texte à afficher (« Mise à jour du serveur dans 12 s : … »).
    #[must_use]
    pub fn text(&self) -> String {
        if self.restarting {
            format!(
                "Mise à jour en cours : {}. Reconnexion automatique…",
                self.message
            )
        } else {
            format!(
                "Mise à jour du serveur dans {} s : {}",
                self.seconds_left().ceil(),
                self.message
            )
        }
    }
}

/// Message du serveur à afficher (phase 39) : annonce, kick, ban, mute, réponse admin.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerNotice {
    /// Type.
    pub kind: NoticeKind,
    /// Texte.
    pub message: String,
    /// Réception.
    pub received: Instant,
}

/// Entité répliquée vue par le client.
#[derive(Debug, Clone)]
pub struct RemoteEntity {
    /// Composants répliqués (JSON des scènes), `Transform` compris.
    pub components: SerializedComponents,
    buffer: InterpolationBuffer,
    /// Drapeaux 3D du dernier instantané (avatar, en mouvement).
    pub flags: u8,
    /// Pose exacte du dernier composant `Transform`/`Transform3d` reçu : apparition, puis
    /// chaque arrêt d'un obstacle ([`NetPose::settled`]).
    rest: Option<NetPose>,
    /// `Transform3d` de `components`, déjà lu : l'affichage le demande à chaque image.
    base: Option<Transform3d>,
    /// Phase 100 : dernier état reçu champ par champ (les instantanés n'envoient que les
    /// champs qui changent).
    last: Option<SnapshotEntity>,
    /// Phase 110 : placement affiché dans le repère du parent.
    follow: Option<Follow>,
    /// Objet qui penche ou change de taille ([`crate::tilt`]).
    tilt: TiltBuffer,
    /// Composants reçus depuis la dernière recopie dans le monde miroir.
    fresh: bool,
    /// Parent et placement dans son repère, déjà lus dans `components`.
    parent: Option<(u32, LocalTransform)>,
}

impl RemoteEntity {
    /// Relit la pose exacte après un changement de `Transform`/`Transform3d` dans `components`.
    fn read_pose(&mut self) {
        self.base = transform3d_of(&self.components);
        self.rest = pose_of(&self.components);
    }

    /// De nouveaux composants sont arrivés : relit le parent, et tout sera comparé au miroir.
    fn received(&mut self) {
        self.fresh = true;
        self.parent = parent_link(&self.components);
    }

    /// Voir [`attach::follow_far_pose`].
    fn follow_far_pose(&mut self, since: f64, latest: f64, shown: Option<f64>) -> bool {
        self.rest.is_none_or(|pose| {
            attach::follow_far_pose(&mut self.buffer, pose, since, latest, shown)
        })
    }
}

/// Images entre deux comparaisons complètes d'une entité avec son miroir.
const COMPARE_FRAMES: u32 = 16;

#[derive(Debug, Clone)]
struct Welcome {
    client_id: u64,
    player: u32,
    session_token: String,
    tick_rate: f64,
    player_speed: f32,
    /// Animations des avatars 3D (marche, repos).
    avatar_clips: Option<(String, String)>,
    /// Réglages du personnage (phase 115).
    character: Option<serde_json::Value>,
    /// Fluidité demandée par le serveur (phase 140).
    smoothing: SmoothingSettings,
}

/// Dernier état reçu de l'entité pilotée par ce client (phase 30 : véhicule, monture).
///
/// Le module de gameplay (ex. `se_vehicle`) le relit, rejoue
/// [`NetClient::pending_inputs`] avec la même règle que le serveur et affiche le résultat :
/// c'est la prédiction du conducteur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlUpdate {
    /// Tick serveur de l'instantané.
    pub tick: u32,
    /// Dernière entrée appliquée par le serveur dans cet état.
    pub ack_input: u32,
    /// Entité et état encodé.
    pub state: ControlState,
}

/// Dernier mouvement connu d'une entité 3D ([`NetClient::motion_of`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RemoteMotion {
    /// Pose au dernier instantané reçu.
    pub pose: Transform3d,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Vitesse de lacet (rad/s).
    pub yaw_rate: f32,
}

/// Statistiques de prédiction (tests, titre de la fenêtre).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PredictionStats {
    /// Instantanés reçus.
    pub snapshots: u64,
    /// Réconciliations avec un écart > 1 mm.
    pub corrections: u64,
    /// Plus grand écart corrigé (m).
    pub max_correction: f32,
    /// Entrées pas encore confirmées par le serveur.
    pub pending_inputs: usize,
}

/// Client réseau.
pub struct NetClient {
    client: RenetClient,
    transport: NetcodeClientTransport,
    options: ClientOptions,
    state: ClientState,
    hello_sent: bool,
    welcome: Option<Welcome>,
    entities: BTreeMap<u32, RemoteEntity>,
    clock: ServerClock,
    monitor: ConnectionMonitor,
    last_snapshot_tick: u32,
    accumulator: Duration,
    input_seq: u32,
    pending: VecDeque<(u32, MoveInput)>,
    predicted: Option<NetPose>,
    previous_predicted: Option<NetPose>,
    /// Le joueur local est affiché à la position du serveur (voir `follow_lock`).
    shows_server: bool,
    /// Écart entre l'affichage et la prédiction, résorbé en quelques images (plan, hauteur).
    correction: Vec3,
    /// Phase 115 : état de marche au tick prédit, plateforme porteuse, règle du serveur.
    walk: WalkState,
    ride: Option<Ride>,
    ride_view: RideView,
    walker: Option<Box<dyn ClientWalker>>,
    /// Le serveur envoie des instantanés 3D (prédiction orientée vers la marche).
    three_d: bool,
    stats: PredictionStats,
    mirror: HashMap<u32, Entity>,
    connecting_for: Duration,
    attempts: u32,
    /// Paquets de ressources reçus, pas encore lus par l'application.
    resources: Vec<serde_json::Value>,
    /// Mise à jour annoncée (effacée à la prochaine connexion réussie).
    update: Option<UpdateNotice>,
    /// Partie en pause, voir [`NetClient::hold`].
    held: bool,
    /// Reconnexion en cours : début des essais.
    reconnect_since: Option<Instant>,
    /// Attente avant la prochaine tentative de reconnexion.
    reconnect_wait: Duration,
    /// Reconnexions réussies.
    reconnects: u32,
    /// Temps écoulé depuis le dernier message du serveur.
    silence: Duration,
    /// Le monde miroir doit être vidé (nouvelle session après une reconnexion).
    mirror_reset: bool,
    /// Poses exactes reçues alors que les instantanés parlaient encore de l'entité, avec leur
    /// tick : si elle vient de sortir de leur portée, aucune autre ne viendra.
    far_poses: Vec<(u32, f64)>,
    /// Recopies faites dans le monde miroir (voir `COMPARE_FRAMES`).
    syncs: u32,
    /// Fin des dernières recopies, en ticks de changement du monde miroir : ce qui a été écrit
    /// depuis par un script ou un effet du client est comparé, le reste est encore juste.
    compared: [Option<Tick>; COMPARE_FRAMES as usize],
    /// Phase 34 : transfert vers un autre shard en cours (début).
    transferring: Option<Instant>,
    /// Phase 34 : transferts réussis.
    transfers: u32,
    /// Phase 34 : décalage ajouté aux ticks du serveur (ticks continus d'un shard à l'autre).
    tick_offset: i64,
    /// Phase 34 : le prochain instantané fixe `tick_offset`.
    rebase_ticks: bool,
    /// Phase 34 : instant du dernier instantané reçu.
    last_snapshot_at: Option<Instant>,
    /// Phase 34 : entités de l'ancien shard pas encore confirmées par le nouveau.
    stale: Option<(Instant, HashSet<u32>)>,
    /// Entité pilotée (véhicule) au dernier instantané : l'avatar n'est alors pas prédit
    /// (il est assis), c'est le gameplay qui prédit l'entité pilotée.
    control: Option<ControlUpdate>,
    /// Phase 35 : décompression zstd, tirs, résultats de combat reçus.
    codec: PacketCodec,
    fire_seq: u32,
    combat: Vec<CombatEvent>,
    /// Phase 37 : position en file d'attente (effacée à l'entrée en jeu).
    queue: Option<QueueStatus>,
    /// Messages du serveur reçus (les 20 derniers).
    notices: VecDeque<ServerNotice>,
    chat: VecDeque<(String, String)>,
    /// Environnement reçu du serveur, pas encore appliqué au monde (phase 22).
    environment: Option<se_ecs::Environment>,
    /// Ciel vivant reçu avec l'environnement (phase 159).
    living_sky: Option<Box<se_ecs::LivingSky>>,
    /// Tick de `environment`, recalé comme ceux des instantanés.
    environment_tick: i64,
    /// `environment` est arrivé avant le recalage des ticks d'un nouveau shard.
    environment_early: bool,
    environment_pending: bool,
    /// Phase 36 : messages de chat riches et trames de voix reçus, pas encore lus.
    social: SocialInbox,
    /// Phase 65 : messages de module du serveur, pas encore lus (sorte, contenu).
    extensions: Vec<(String, serde_json::Value)>,
    /// Trames binaires de module (phase 119).
    frames: Vec<(u8, Vec<u8>)>,
}

/// Range un message de module. Chaque sorte a sa place : une sorte que personne ne lit, ou une
/// rafale pendant un chargement, ne fait perdre que ses propres messages, les plus anciens
/// d'abord. Le dernier inventaire ou le dernier état de course arrive donc toujours.
fn keep_extension(
    waiting: &mut Vec<(String, serde_json::Value)>,
    kind: String,
    payload: serde_json::Value,
) {
    let same = waiting.iter().filter(|(k, _)| *k == kind).count();
    if same == 0 {
        let kinds: std::collections::BTreeSet<&str> =
            waiting.iter().map(|(k, _)| k.as_str()).collect();
        if kinds.len() >= MAX_WAITING_KINDS {
            return;
        }
    } else if same >= MAX_WAITING_EXTENSIONS
        && let Some(oldest) = waiting.iter().position(|(k, _)| *k == kind)
    {
        waiting.remove(oldest);
    }
    waiting.push((kind, payload));
}

/// Phase 36 : chat et voix reçus par le client.
#[derive(Debug, Default)]
struct SocialInbox {
    chat: Vec<serde_json::Value>,
    voice: Vec<Vec<u8>>,
}

fn now_since_epoch() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

impl NetClient {
    /// Mise à jour du cœur annoncée par le serveur, s'il y en a une en cours.
    #[must_use]
    pub fn update_notice(&self) -> Option<&UpdateNotice> {
        self.update.as_ref()
    }

    /// Messages du serveur reçus (annonces, sanctions, réponses du panneau d'admin), du plus
    /// ancien au plus récent.
    #[must_use]
    pub fn notices(&self) -> &VecDeque<ServerNotice> {
        &self.notices
    }

    /// Envoie une commande du panneau d'admin (`/kick nom raison`…) avec le jeton
    /// d'administrateur. La réponse arrive dans [`Self::notices`]. Renvoie `false` hors jeu.
    pub fn send_admin(&mut self, token: &str, command: &str) -> bool {
        if self.state != ClientState::Connected {
            return false;
        }
        let message = ClientMessage::Admin {
            token: token.to_owned(),
            command: command.to_owned(),
        };
        self.client
            .send_message(CHANNEL_RELIABLE, encode_json(&message));
        true
    }

    /// Envoie un message du chat (phase 41) ; le serveur le modère, puis `se_chat` l'analyse
    /// (commandes `/me`, `/w`…) et le route (phase 36). Renvoie `false` hors jeu.
    pub fn send_chat(&mut self, text: &str) -> bool {
        self.send_reliable_message(&ClientMessage::Chat {
            text: text.to_owned(),
        })
    }

    /// Signale un joueur (phase 41). Renvoie `false` hors jeu.
    pub fn send_report(&mut self, target: &str, reason: &str) -> bool {
        self.send_reliable_message(&ClientMessage::Report {
            target: target.to_owned(),
            reason: reason.to_owned(),
        })
    }

    /// Messages du chat reçus (auteur, texte), les 50 derniers.
    #[must_use]
    pub fn chat(&self) -> &VecDeque<(String, String)> {
        &self.chat
    }

    /// Envoie des octets bruts, sans vérification : sert uniquement aux tests de
    /// l'anti-triche (simuler un client modifié qui inonde ou falsifie ses paquets).
    #[doc(hidden)]
    pub fn send_raw(&mut self, reliable: bool, bytes: Vec<u8>) {
        let channel = if reliable {
            CHANNEL_RELIABLE
        } else {
            CHANNEL_UNRELIABLE
        };
        self.client.send_message(channel, bytes);
    }

    fn send_reliable_message(&mut self, message: &ClientMessage) -> bool {
        if self.state != ClientState::Connected {
            return false;
        }
        self.client
            .send_message(CHANNEL_RELIABLE, encode_json(message));
        true
    }

    /// Paquets de ressources reçus depuis le dernier appel (JSON d'un
    /// `se_resources::ResourceBundle`), dans l'ordre d'envoi.
    pub fn drain_resources(&mut self) -> Vec<serde_json::Value> {
        std::mem::take(&mut self.resources)
    }

    /// Phase 36 : envoie une trame de voix (charge utile `se_voice`, sans l'octet de type).
    pub fn send_voice(&mut self, payload: &[u8]) {
        if self.state == ClientState::Connected {
            let mut bytes = Vec::with_capacity(payload.len() + 1);
            bytes.push(crate::protocol::KIND_VOICE_UP);
            bytes.extend_from_slice(payload);
            self.client.send_message(CHANNEL_UNRELIABLE, bytes);
        }
    }

    /// Phase 36 : messages de chat reçus depuis le dernier appel (JSON `se_chat`).
    pub fn drain_chat(&mut self) -> Vec<serde_json::Value> {
        std::mem::take(&mut self.social.chat)
    }

    /// Phase 36 : trames de voix reçues depuis le dernier appel (sans l'octet de type).
    pub fn drain_voice(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.social.voice)
    }

    /// Ouvre une socket UDP locale et lance la connexion.
    ///
    /// # Errors
    /// [`NetError::Transport`] si la socket ne peut pas être créée.
    pub fn connect(options: ClientOptions) -> Result<Self, NetError> {
        let transport = open_transport(&options)?;
        Ok(Self {
            client: RenetClient::new(connection_config(), false),
            transport,
            options,
            state: ClientState::Connecting,
            hello_sent: false,
            welcome: None,
            entities: BTreeMap::new(),
            clock: ServerClock::default(),
            monitor: ConnectionMonitor::default(),
            last_snapshot_tick: 0,
            accumulator: Duration::ZERO,
            input_seq: 0,
            pending: VecDeque::new(),
            control: None,
            predicted: None,
            previous_predicted: None,
            shows_server: false,
            correction: Vec3::ZERO,
            walk: WalkState::STANDING,
            ride: None,
            ride_view: RideView::default(),
            walker: None,
            three_d: false,
            stats: PredictionStats::default(),
            mirror: HashMap::new(),
            connecting_for: Duration::ZERO,
            attempts: 1,
            resources: Vec::new(),
            social: SocialInbox::default(),
            environment: None,
            living_sky: None,
            environment_tick: 0,
            environment_early: false,
            environment_pending: false,
            update: None,
            held: false,
            reconnect_since: None,
            reconnect_wait: Duration::ZERO,
            reconnects: 0,
            silence: Duration::ZERO,
            mirror_reset: false,
            far_poses: Vec::new(),
            syncs: 0,
            compared: [None; COMPARE_FRAMES as usize],
            transferring: None,
            transfers: 0,
            tick_offset: 0,
            rebase_ticks: false,
            last_snapshot_at: None,
            stale: None,
            codec: PacketCodec::new(),
            fire_seq: 0,
            combat: Vec::new(),
            queue: None,
            extensions: Vec::new(),
            frames: Vec::new(),
            notices: VecDeque::new(),
            chat: VecDeque::new(),
        })
    }

    /// Phase 37 : position dans la file d'attente, tant que le serveur est plein.
    #[must_use]
    pub fn queue_status(&self) -> Option<QueueStatus> {
        self.queue
    }

    /// Reconnexions automatiques réussies depuis le début.
    #[must_use]
    pub fn reconnects(&self) -> u32 {
        self.reconnects
    }

    /// Phase 34 : transferts de shard réussis (frontière de zone, instance).
    #[must_use]
    pub fn transfers(&self) -> u32 {
        self.transfers
    }

    /// Phase 34 : `true` pendant un transfert de shard (l'état reste `Connected`).
    #[must_use]
    pub fn is_transferring(&self) -> bool {
        self.transferring.is_some()
    }

    /// Adresse du serveur actuel (change après un transfert de shard).
    #[must_use]
    pub fn server_addr(&self) -> SocketAddr {
        self.options.server
    }

    /// Phase 34 : passe sur un autre shard sans quitter la partie : nouvelle connexion avec
    /// le jeton, monde miroir, prédiction et entrées en attente conservés.
    fn start_transfer(&mut self, addr: SocketAddr, token: String) {
        self.transport.disconnect();
        let _ = self.transport.send_packets(&mut self.client);
        self.options.server = addr;
        self.options.session_token = Some(token);
        match open_transport(&self.options) {
            Ok(transport) => {
                self.transport = transport;
                self.client = RenetClient::new(connection_config(), false);
                self.hello_sent = false;
                self.connecting_for = Duration::ZERO;
                self.silence = Duration::ZERO;
                self.transferring = Some(Instant::now());
            }
            Err(err) => self.start_reconnect(err.to_string()),
        }
    }

    /// Transfert : connexion `netcode` bloquée, on rouvre une socket ; entités périmées.
    fn transfer_upkeep(&mut self, dt: Duration) {
        if self.transferring.is_some() && !self.client.is_connected() {
            self.connecting_for += dt;
            if self.connecting_for >= CONNECT_RETRY
                && let Some(token) = self.options.session_token.clone()
            {
                let addr = self.options.server;
                self.start_transfer(addr, token);
            }
        }
        if let Some((deadline, _)) = &self.stale
            && Instant::now() >= *deadline
            && let Some((_, stale)) = self.stale.take()
        {
            let player = self.player();
            for net_id in stale {
                if Some(net_id) != player {
                    self.entities.remove(&net_id);
                }
            }
        }
    }

    /// Passe en reconnexion automatique (si elle est permise), sinon en « déconnecté ».
    fn start_reconnect(&mut self, reason: String) {
        // Un joueur pas encore entré (file d'attente, sauvegarde en cours de lecture) garde aussi
        // sa place : seul un serveur jamais joint fait échouer tout de suite.
        let reached = self.hello_sent || matches!(self.state, ClientState::Reconnecting(_));
        let token = match &self.welcome {
            Some(welcome) => Some(welcome.session_token.clone()),
            None => self.options.session_token.clone(),
        };
        if self.options.reconnect_for.is_zero() || (self.welcome.is_none() && !reached) {
            self.state = ClientState::Disconnected(reason);
            return;
        }
        let since = *self.reconnect_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= self.options.reconnect_for {
            self.state = ClientState::Disconnected(format!(
                "{reason} ; reconnexion abandonnée après {} s",
                self.options.reconnect_for.as_secs()
            ));
            return;
        }
        self.transport.disconnect();
        let _ = self.transport.send_packets(&mut self.client);
        self.options.session_token = token;
        self.reconnect_wait = RECONNECT_DELAY;
        self.state = ClientState::Reconnecting(reason);
    }

    /// Met la partie en pause : l'hôte est parti, un autre va la reprendre (phase 215). Rien
    /// n'est tenté et aucun délai ne court jusqu'à [`Self::resume_at`]. Le monde reste affiché.
    pub fn hold(&mut self, reason: impl Into<String>) {
        if let Some(welcome) = &self.welcome {
            self.options.session_token = Some(welcome.session_token.clone());
        }
        self.held = true;
        self.reconnect_since = None;
        self.state = ClientState::Reconnecting(reason.into());
    }

    /// Reprend la partie, au serveur `address`, avec le même personnage.
    pub fn resume_at(&mut self, address: SocketAddr) {
        self.held = false;
        self.transport.disconnect();
        let _ = self.transport.send_packets(&mut self.client);
        self.options.server = address;
        self.reconnect_wait = Duration::ZERO;
        self.reconnect_since = None;
        if !matches!(self.state, ClientState::Reconnecting(_)) {
            self.state = ClientState::Reconnecting("reprise de la partie".to_owned());
        }
        self.reconnect_attempt();
    }

    /// `true` entre [`Self::hold`] et [`Self::resume_at`].
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.held
    }

    /// Nouvelle tentative de reconnexion (socket neuve, même jeton).
    fn reconnect_attempt(&mut self) {
        match open_transport(&self.options) {
            Ok(transport) => {
                self.transport = transport;
                self.client = RenetClient::new(connection_config(), false);
                self.hello_sent = false;
                self.connecting_for = Duration::ZERO;
                self.silence = Duration::ZERO;
            }
            Err(err) => self.start_reconnect(err.to_string()),
        }
    }

    /// Relance la connexion `netcode` bloquée (voir [`CONNECT_RETRY`]).
    fn retry_connect(&mut self) {
        if self.attempts >= CONNECT_ATTEMPTS {
            self.state = ClientState::Disconnected(format!(
                "serveur {} injoignable après {} tentatives ; vérifie l'adresse, le port et que le serveur tourne",
                self.options.server, self.attempts
            ));
            return;
        }
        match open_transport(&self.options) {
            Ok(transport) => {
                self.transport = transport;
                self.client = RenetClient::new(connection_config(), false);
                self.hello_sent = false;
                self.attempts += 1;
                self.connecting_for = Duration::ZERO;
            }
            Err(err) => self.state = ClientState::Disconnected(err.to_string()),
        }
    }

    /// Nombre de tentatives de connexion (1 = première).
    #[must_use]
    pub fn connect_attempts(&self) -> u32 {
        self.attempts
    }
}

/// Ouvre une socket UDP locale (enveloppée par [`LaggySocket`]) et la couche `netcode`.
fn open_transport(options: &ClientOptions) -> Result<NetcodeClientTransport, NetError> {
    {
        let bind: SocketAddr = if options.server.is_ipv6() {
            SocketAddr::from(([0u16; 8], 0))
        } else {
            SocketAddr::from(([0, 0, 0, 0], 0))
        };
        let socket = UdpSocket::bind(bind).map_err(|e| NetError::Bind {
            addr: bind,
            reason: e.to_string(),
        })?;
        let socket = LaggySocket::new(
            socket,
            options.lag,
            options.link.clone().unwrap_or_default(),
        )
        .map_err(NetError::transport)?;
        let authentication =
            if let Some(bytes) = &options.connect_token {
                let connect_token = renet2_netcode::ConnectToken::read(&mut bytes.as_slice())
                    .map_err(|e| NetError::Decode {
                        what: "jeton de connexion",
                        reason: format!("{e:?}"),
                    })?;
                ClientAuthentication::Secure { connect_token }
            } else {
                ClientAuthentication::Unsecure {
                    socket_id: 0,
                    server_addr: options.server,
                    client_id: u64::from_le_bytes(generate_random_bytes::<8>()),
                    user_data: None,
                    protocol_id: NETCODE_PROTOCOL_ID,
                }
            };
        NetcodeClientTransport::new(now_since_epoch(), authentication, socket)
            .map_err(NetError::transport)
    }
}

impl NetClient {
    /// État de la connexion.
    #[must_use]
    pub fn state(&self) -> &ClientState {
        &self.state
    }

    /// Entité contrôlée par ce client (après le handshake).
    #[must_use]
    pub fn player(&self) -> Option<u32> {
        self.welcome.as_ref().map(|w| w.player)
    }

    /// Réglages du personnage envoyés par le serveur (`se_walk::WalkConfig` en JSON).
    #[must_use]
    pub fn character(&self) -> Option<&serde_json::Value> {
        self.welcome.as_ref()?.character.as_ref()
    }

    /// Identifiant de connexion attribué au handshake.
    #[must_use]
    pub fn client_id(&self) -> Option<u64> {
        self.welcome.as_ref().map(|w| w.client_id)
    }

    /// Jeton de session à garder pour reprendre la partie.
    #[must_use]
    pub fn session_token(&self) -> Option<&str> {
        self.welcome.as_ref().map(|w| w.session_token.as_str())
    }

    /// Entités répliquées connues.
    #[must_use]
    pub fn entities(&self) -> &BTreeMap<u32, RemoteEntity> {
        &self.entities
    }

    /// Statistiques de prédiction.
    #[must_use]
    pub fn stats(&self) -> PredictionStats {
        PredictionStats {
            pending_inputs: self.pending.len(),
            ..self.stats
        }
    }

    /// Temps d'aller-retour mesuré par `renet2` (s).
    #[must_use]
    pub fn rtt(&self) -> f64 {
        self.client.rtt()
    }

    /// Mesures de la connexion des 12 dernières secondes (phase 140).
    #[must_use]
    pub fn monitor(&self) -> &ConnectionMonitor {
        &self.monitor
    }

    /// Bilan de la connexion, `None` avant la première mesure.
    #[must_use]
    pub fn health(&self) -> Option<NetHealth> {
        self.monitor.health()
    }

    /// Réglages de fluidité en vigueur.
    #[must_use]
    pub fn smoothing(&self) -> SmoothingSettings {
        let server = self.welcome.as_ref().map(|w| w.smoothing);
        self.options.smoothing.or(server).unwrap_or_default()
    }

    /// Applique les réglages de fluidité à l'horloge et aux entités connues.
    fn apply_smoothing(&mut self) {
        let settings = self.smoothing();
        let rate = self.tick_rate();
        self.clock.configure(&settings, rate);
        for entity in self.entities.values_mut() {
            entity.buffer.set_reach(settings.reach_ticks(rate));
        }
    }

    fn new_buffer(&self) -> InterpolationBuffer {
        InterpolationBuffer::with_reach(self.smoothing().reach_ticks(self.tick_rate()))
    }

    /// Pose d'une entité au tick serveur `tick`, d'après les instantanés reçus : la vérité à
    /// laquelle [`crate::probe`] compare l'affichage d'un autre client.
    #[must_use]
    pub fn received_pose(&self, net_id: u32, tick: f64) -> Option<NetPose> {
        self.entities.get(&net_id)?.buffer.sample_pose(tick)
    }

    /// Vitesse de marche annoncée par le serveur (m/s).
    #[must_use]
    pub fn player_speed(&self) -> f32 {
        self.welcome
            .as_ref()
            .map_or(DEFAULT_PLAYER_SPEED, |w| w.player_speed)
    }

    fn measure(&mut self, dt: Duration) {
        if self.state != ClientState::Connected || !self.monitor.advance(dt.as_secs_f64()) {
            return;
        }
        let tick_ms = 1000.0 / self.tick_rate();
        let extended = self.clock.render().map_or(0, |tick| {
            let me = self.player();
            self.entities
                .iter()
                .filter(|(id, e)| Some(**id) != me && e.buffer.is_extended(tick))
                .count()
        });
        self.monitor.push(NetSample {
            rtt_ms: (self.client.rtt() * 1000.0) as f32,
            delay_ms: (self.clock.delay() * tick_ms) as f32,
            jitter_ms: (self.clock.jitter() * tick_ms) as f32,
            extended: extended as u32,
            received: self.client.bytes_received_per_sec() as f32,
            sent: self.client.bytes_sent_per_sec() as f32,
            ..NetSample::default()
        });
    }

    /// Ticks par seconde du serveur.
    #[must_use]
    pub fn tick_rate(&self) -> f64 {
        self.welcome
            .as_ref()
            .map_or(se_core::DEFAULT_TICK_RATE, |w| w.tick_rate)
    }

    fn step(&self) -> Duration {
        Duration::from_secs_f64(1.0 / self.tick_rate())
    }

    /// Entité pilotée et son dernier état serveur (phase 30), `None` si le joueur marche.
    #[must_use]
    pub fn control(&self) -> Option<&ControlUpdate> {
        self.control.as_ref()
    }

    /// Entrées envoyées et pas encore confirmées par le serveur (numéro, entrée), dans l'ordre.
    pub fn pending_inputs(&self) -> impl Iterator<Item = (u32, MoveInput)> + '_ {
        self.pending.iter().copied()
    }

    /// Numéro de la dernière entrée envoyée (0 = aucune).
    #[must_use]
    pub fn last_input_seq(&self) -> u32 {
        self.input_seq
    }

    /// Durée d'un tick logique (s), celle du serveur.
    #[must_use]
    pub fn step_seconds(&self) -> f32 {
        self.step().as_secs_f32()
    }

    /// Fraction du tick client en cours, dans `[0, 1]` (interpolation de la prédiction).
    #[must_use]
    pub fn tick_alpha(&self) -> f32 {
        ((self.accumulator.as_secs_f64() * self.tick_rate()) as f32).clamp(0.0, 1.0)
    }

    /// Entité du monde miroir qui représente `net_id` (après [`Self::sync_world`]).
    #[must_use]
    pub fn mirror_entity(&self, net_id: u32) -> Option<Entity> {
        self.mirror.get(&net_id).copied()
    }

    /// Avance le client de `dt` : réseau, entrées à pas fixe (`input` = touches tenues),
    /// envoi des paquets.
    pub fn update(&mut self, dt: Duration, input: MoveInput) {
        if self.held {
            return;
        }
        if let ClientState::Reconnecting(reason) = &self.state {
            if self.reconnect_wait > Duration::ZERO {
                self.reconnect_wait = self.reconnect_wait.saturating_sub(dt);
                if self.reconnect_wait.is_zero() {
                    self.reconnect_attempt();
                }
                return;
            }
            if !self.client.is_connected() {
                self.connecting_for += dt;
                if self.connecting_for >= CONNECT_RETRY {
                    let reason = reason.clone();
                    self.start_reconnect(reason);
                    return;
                }
            }
        }
        self.client.update(dt);
        if let Err(err) = self.transport.update(dt, &mut self.client) {
            self.disconnected(format!("{err:?}"));
        }
        self.transfer_upkeep(dt);
        if !self.client.is_connected() && self.state == ClientState::Connecting {
            self.connecting_for += dt;
            if self.connecting_for >= CONNECT_RETRY {
                self.retry_connect();
                return;
            }
        }
        if self.client.is_connected() && !self.hello_sent {
            let hello = ClientMessage::Hello {
                protocol_version: self.options.protocol_version,
                name: self.options.name.clone(),
                session_token: self.options.session_token.clone(),
                account: self.options.account.clone(),
                password: self.options.password.clone(),
                mods: self.options.mods.clone(),
            };
            self.client
                .send_message(CHANNEL_RELIABLE, encode_json(&hello));
            self.hello_sent = true;
        }
        while let Some(bytes) = self.client.receive_message(CHANNEL_RELIABLE) {
            if self.take_frame(&bytes) {
                continue;
            }
            // Phase 35 : un message peut être un lot (compressé ou non) de messages JSON.
            match self.codec.unpack_reliable(&bytes) {
                Ok(messages) => {
                    for message in messages {
                        self.on_reliable(&message);
                    }
                }
                Err(err) => eprintln!("réseau : {err}"),
            }
        }
        while let Some(bytes) = self.client.receive_message(CHANNEL_UNRELIABLE) {
            if self.take_frame(&bytes) {
                continue;
            }
            let bytes = self.codec.unpack_unreliable(&bytes).unwrap_or_default();
            if let Some((&crate::protocol::KIND_VOICE_DOWN, payload)) = bytes.split_first() {
                self.social.voice.push(payload.to_vec());
            } else if let Ok(snapshot) = Snapshot::decode(&bytes) {
                self.silence = Duration::ZERO;
                self.on_snapshot(&snapshot);
            }
        }
        if self.state == ClientState::Connected {
            // Une image figée chez le joueur (chargement, fenêtre bloquée) n'est pas un silence
            // du serveur : les messages arrivés pendant ce temps viennent d'être lus.
            self.silence += dt.min(SILENCE_PER_FRAME);
            if self.silence >= SERVER_SILENCE {
                self.disconnected(format!(
                    "aucune nouvelle du serveur depuis {} s",
                    SERVER_SILENCE.as_secs()
                ));
                return;
            }
        }
        self.clock.advance(dt.as_secs_f64() * self.tick_rate());
        self.measure(dt);
        self.accumulator += dt;
        let step = self.step();
        let mut ticks = 0;
        while self.accumulator >= step {
            self.accumulator -= step;
            ticks += 1;
            // Rattrapage plafonné, comme la boucle du moteur.
            if ticks <= 5 {
                self.fixed_tick(input);
            }
        }
        let decay = (-CORRECTION_RATE * dt.as_secs_f32()).exp();
        self.correction *= decay;
        self.follow_ride(dt.as_secs_f32());
        if self.transport.is_disconnected() {
            let reason = self
                .transport
                .disconnect_reason()
                .map_or_else(|| "connexion fermée".to_owned(), |r| format!("{r:?}"));
            self.disconnected(reason);
        }
        if let Err(err) = self.transport.send_packets(&mut self.client) {
            self.disconnected(format!("{err:?}"));
        }
    }

    fn disconnected(&mut self, reason: String) {
        match &self.state {
            ClientState::Rejected(_) | ClientState::Disconnected(_) => {}
            ClientState::Reconnecting(first) => {
                // Tentative ratée (serveur pas encore relancé) : on réessaie.
                let first = first.clone();
                self.start_reconnect(first);
            }
            ClientState::Connected | ClientState::Connecting => {
                let reason = format!("connexion perdue avec {} : {reason}", self.options.server);
                self.start_reconnect(reason);
            }
        }
    }

    fn fixed_tick(&mut self, input: MoveInput) {
        if self.state != ClientState::Connected {
            return;
        }
        let (Some(predicted), Some(welcome)) = (self.predicted, &self.welcome) else {
            return;
        };
        let speed = welcome.player_speed;
        // Serveur trop en retard : oublier la plus ancienne entrée la ferait perdre pour de bon, et
        // le joueur sauterait d'autant à la réponse suivante. Il attend, puis repart d'où il est.
        if self.pending.len() >= MAX_PENDING_INPUTS {
            self.previous_predicted = Some(predicted);
            self.send_inputs();
            return;
        }
        self.input_seq = self.input_seq.wrapping_add(1);
        self.pending.push_back((self.input_seq, input));
        let dt = self.step().as_secs_f32();
        self.previous_predicted = Some(predicted);
        // Au volant, l'entrée conduit le véhicule (prédit par le gameplay) : l'avatar, assis,
        // ne marche pas.
        if self.walks() {
            self.predicted = Some(self.step_input(predicted, input, dt, speed));
        } else {
            self.ride = None;
        }
        self.send_inputs();
    }

    /// Envoie toutes les entrées non confirmées : une rafale de paquets perdus (serveur en retard,
    /// tampon réseau plein, changement de shard) ne coûte aucun pas au joueur, donc aucune
    /// correction. Trois octets par entrée en attente.
    fn send_inputs(&mut self) {
        let first = self.pending.front().map(|(seq, _)| *seq);
        if let Some(first_seq) = first {
            let frame = InputFrame {
                first_seq,
                inputs: self.pending.iter().map(|(_, input)| *input).collect(),
            };
            self.client.send_message(CHANNEL_UNRELIABLE, frame.encode());
        }
    }

    /// Rejoue une entrée avec la règle du serveur et avance d'autant l'état de marche et la
    /// plateforme porteuse.
    fn step_input(&mut self, mut pose: NetPose, input: MoveInput, dt: f32, speed: f32) -> NetPose {
        if let Some(walker) = &mut self.walker {
            walker.walk(
                &mut pose,
                &mut self.walk,
                input,
                dt,
                speed,
                self.ride.as_ref(),
            );
            if let Some(ride) = &mut self.ride {
                ride.advance(dt);
            }
        } else if self.three_d {
            pose = walk_freely(pose, input, dt, speed);
        } else {
            pose.transform = apply_input(pose.transform, input, dt, speed);
        }
        pose
    }

    /// Branche la marche solide (phase 115). Ce doit être la règle du serveur
    /// ([`crate::NetServer::set_walker`]), sinon la prédiction est corrigée à chaque
    /// instantané près d'un obstacle. Les réglages du personnage suivent à la connexion.
    pub fn set_walker(&mut self, mut walker: Box<dyn ClientWalker>) {
        if let Some(config) = self.welcome.as_ref().and_then(|w| w.character.as_ref()) {
            walker.configure(config);
        }
        self.walker = Some(walker);
    }

    /// État de marche prédit du joueur local (au sol, accroupi, vitesse de chute).
    #[must_use]
    pub fn walk_state(&self) -> WalkState {
        self.walk
    }

    /// La plateforme qui porte le joueur est affichée là où il est prédit, pas avec le retard
    /// des autres entités ; passage de l'un à l'autre en douceur.
    fn follow_ride(&mut self, dt: f32) {
        let alpha = (self.accumulator.as_secs_f64() * self.tick_rate()) as f32;
        let back = self.step().as_secs_f32() * (1.0 - alpha.clamp(0.0, 1.0));
        let shown = self.ride_view.net_id(self.ride.as_ref());
        let late = shown.and_then(|id| self.remote_pose(id));
        self.ride_view
            .follow(self.ride.as_ref(), late, back, self.correction, dt);
    }

    fn remote_pose(&self, net_id: u32) -> Option<NetPose> {
        let entity = self.entities.get(&net_id)?;
        match self.render_tick() {
            Some(tick) => {
                let pose = entity.buffer.sample_pose(tick)?;
                Some(pose.settled(entity.rest.as_ref()))
            }
            None => entity.rest,
        }
    }

    /// Messages de module du serveur de la sorte `kind`, dans l'ordre d'arrivée (les autres
    /// restent en attente).
    pub fn drain_extensions_of(&mut self, kind: &str) -> Vec<serde_json::Value> {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.extensions)
            .into_iter()
            .partition(|(k, _)| k == kind);
        self.extensions = rest;
        mine.into_iter().map(|(_, payload)| payload).collect()
    }

    /// Trames binaires de module de la sorte `kind` (phase 119), dans l'ordre d'arrivée.
    pub fn drain_frames_of(&mut self, kind: u8) -> Vec<Vec<u8>> {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.frames)
            .into_iter()
            .partition(|(k, _)| *k == kind);
        self.frames = rest;
        mine.into_iter().map(|(_, payload)| payload).collect()
    }

    /// Range une trame de module ; `false` si `bytes` est autre chose.
    fn take_frame(&mut self, bytes: &[u8]) -> bool {
        let [crate::protocol::KIND_MODULE_DOWN, kind, payload @ ..] = bytes else {
            return false;
        };
        if *kind == tilt::TILT_FRAME {
            self.read_tilts(payload);
            return true;
        }
        // Un programme qui ne lit pas cette sorte ne doit pas remplir la mémoire.
        if self.frames.len() < MAX_WAITING_FRAMES {
            self.frames.push((*kind, payload.to_vec()));
        }
        true
    }

    /// Orientations complètes d'objets qui penchent.
    fn read_tilts(&mut self, payload: &[u8]) {
        let (tick, tilts) = match tilt::decode(payload) {
            Ok(read) => read,
            Err(e) => {
                eprintln!("réseau : {e}");
                return;
            }
        };
        let tick = f64::from(tick) + self.tick_offset as f64;
        for (net_id, tilt) in tilts {
            // Objet pas encore apparu : sa pose exacte viendra avec lui.
            let Some(entity) = self.entities.get_mut(&net_id) else {
                continue;
            };
            let before = entity.base.map(|t| Tilt::of(&t));
            entity.tilt.push(tick, tilt, before);
        }
    }

    fn on_reliable(&mut self, bytes: &[u8]) {
        let message: ServerMessage = match decode_json(bytes, "message serveur") {
            Ok(m) => m,
            Err(err) => {
                eprintln!("réseau : {err}");
                return;
            }
        };
        match message {
            ServerMessage::Welcome {
                client_id,
                player,
                session_token,
                tick_rate,
                player_speed,
                walk_clip,
                idle_clip,
                character,
                smoothing,
                ..
            } => {
                if let Err(message) = check_welcome(tick_rate, player_speed) {
                    self.state = ClientState::Rejected(message);
                    self.client.disconnect();
                    return;
                }
                if self.transferring.take().is_some() {
                    // Phase 34 : nouveau shard, même partie. Rien n'est oublié : les ticks
                    // du nouveau serveur sont recalés, les entités qu'il n'annonce pas sont
                    // retirées après `TRANSFER_STALE_AFTER`.
                    self.transfers += 1;
                    self.rebase_ticks = true;
                    self.stale = Some((
                        Instant::now() + TRANSFER_STALE_AFTER,
                        self.entities.keys().copied().collect(),
                    ));
                } else if self.reconnect_since.take().is_some() {
                    // Nouvelle session (peut-être un nouveau serveur) : tout ce qui vient de
                    // l'ancienne est oublié ; les apparitions suivent ce message.
                    self.reconnects += 1;
                    self.entities.clear();
                    self.far_poses.clear();
                    self.mirror_reset = true;
                    self.clock = ServerClock::default();
                    self.last_snapshot_tick = 0;
                    self.tick_offset = 0;
                    self.environment = None;
                    self.environment_pending = false;
                    self.pending.clear();
                    self.input_seq = 0;
                    self.predicted = None;
                    self.previous_predicted = None;
                    self.correction = Vec3::ZERO;
                    self.walk = WalkState::STANDING;
                    self.ride = None;
                    self.control = None;
                }
                if let (Some(walker), Some(config)) = (&mut self.walker, &character) {
                    walker.configure(config);
                }
                self.welcome = Some(Welcome {
                    character,
                    client_id,
                    player,
                    session_token,
                    tick_rate,
                    player_speed,
                    avatar_clips: walk_clip.zip(idle_clip),
                    smoothing: smoothing.unwrap_or_default(),
                });
                self.apply_smoothing();
                self.state = ClientState::Connected;
                self.silence = Duration::ZERO;
                self.update = None;
                self.queue = None;
            }
            ServerMessage::Reject { message, .. } => {
                self.state = ClientState::Rejected(message);
                self.client.disconnect();
            }
            ServerMessage::Spawn { net_id, components } => {
                if let Some((_, stale)) = &mut self.stale {
                    stale.remove(&net_id);
                }
                if let Some(entity) = self.entities.get_mut(&net_id) {
                    // Déjà connue (transfert de shard) : l'interpolation continue.
                    entity.components = components;
                    entity.received();
                    entity.read_pose();
                    return;
                }
                let mut buffer = self.new_buffer();
                let rest = pose_of(&components);
                if let Some(pose) = rest {
                    buffer.push_pose(f64::from(self.last_snapshot_tick), pose);
                }
                self.entities.insert(
                    net_id,
                    RemoteEntity {
                        base: transform3d_of(&components),
                        parent: parent_link(&components),
                        components,
                        buffer,
                        flags: 0,
                        rest,
                        last: None,
                        follow: None,
                        tilt: TiltBuffer::default(),
                        fresh: true,
                    },
                );
            }
            ServerMessage::Update { net_id, components } => {
                let (latest, shown) = (f64::from(self.last_snapshot_tick), self.render_tick());
                let empty = self.new_buffer();
                if let Some(entity) = self.entities.get_mut(&net_id) {
                    let mut moved = has_transform(&components);
                    entity.components.extend(components);
                    entity.received();
                    if moved {
                        entity.read_pose();
                    }
                    if entity.parent.is_none()
                        && let Some(follow) = entity.follow.take()
                    {
                        // Détachée : repart de l'endroit où elle est affichée, pas de sa
                        // position d'avant l'attache.
                        entity.buffer = empty;
                        // Au loin, sa place exacte a pu arriver pendant l'attache.
                        moved = true;
                        if let Some(pose) = follow.shown {
                            entity
                                .buffer
                                .push_pose(f64::from(self.last_snapshot_tick), pose);
                        }
                    }
                    if moved && !entity.follow_far_pose(latest, latest, shown) {
                        self.far_poses.push((net_id, latest));
                    }
                }
            }
            ServerMessage::Patch { net_id, components } => {
                // Phase 100 : delta par champ (JSON Merge Patch) sur le composant connu.
                let (latest, shown) = (f64::from(self.last_snapshot_tick), self.render_tick());
                if let Some(entity) = self.entities.get_mut(&net_id) {
                    let moved = has_transform(&components);
                    for (name, patch) in components {
                        let target = entity
                            .components
                            .entry(name)
                            .or_insert(serde_json::Value::Null);
                        crate::patch::apply_merge_patch(target, &patch);
                    }
                    entity.received();
                    if moved {
                        entity.read_pose();
                        if !entity.follow_far_pose(latest, latest, shown) {
                            self.far_poses.push((net_id, latest));
                        }
                    }
                }
            }
            ServerMessage::Despawn { net_id } => {
                self.entities.remove(&net_id);
            }
            ServerMessage::Resource { bundle } => self.resources.push(bundle),
            ServerMessage::Extension { kind, payload } => {
                keep_extension(&mut self.extensions, kind, payload);
            }
            ServerMessage::Environment {
                environment,
                tick,
                sky,
            } => {
                self.environment = Some(environment);
                self.environment_tick = i64::from(tick) + self.tick_offset;
                self.environment_early = self.rebase_ticks;
                self.living_sky = sky;
                self.environment_pending = true;
            }
            ServerMessage::ChatMessage { message } => {
                // Vue simple (auteur, texte) de la phase 41, en plus du message complet.
                let field = |k: &str| message.get(k).and_then(|v| v.as_str()).map(str::to_owned);
                if let (Some(from), Some(text)) = (field("from_name"), field("text")) {
                    self.chat.push_back((from, text));
                    while self.chat.len() > 50 {
                        self.chat.pop_front();
                    }
                }
                self.social.chat.push(message);
            }
            ServerMessage::UpdateAnnounce {
                seconds_left,
                message,
            } => {
                self.update = Some(UpdateNotice {
                    message,
                    deadline: Instant::now()
                        + Duration::from_secs_f32(seconds_left.clamp(0.0, 86_400.0)),
                    restarting: false,
                });
            }
            ServerMessage::Notice { kind, message } => {
                if matches!(kind, NoticeKind::Kick | NoticeKind::Ban) {
                    // Expulsé : pas de reconnexion automatique avec le jeton.
                    self.state = ClientState::Rejected(message.clone());
                    self.client.disconnect();
                }
                self.notices.push_back(ServerNotice {
                    kind,
                    message,
                    received: Instant::now(),
                });
                while self.notices.len() > 20 {
                    self.notices.pop_front();
                }
            }
            ServerMessage::Chat { from, text } => {
                self.chat.push_back((from, text));
                while self.chat.len() > 50 {
                    self.chat.pop_front();
                }
            }
            ServerMessage::Restarting { message } => {
                self.update = Some(UpdateNotice {
                    message,
                    deadline: Instant::now(),
                    restarting: true,
                });
                // Le serveur s'arrête : inutile d'attendre la fin du délai de `netcode`.
                self.start_reconnect("le serveur redémarre".to_owned());
            }
            ServerMessage::Transfer {
                addr,
                session_token,
            } => self.start_transfer(addr, session_token),
            ServerMessage::Smoothing(settings) => {
                if let Some(welcome) = &mut self.welcome {
                    welcome.smoothing = settings;
                }
                self.apply_smoothing();
            }
            ServerMessage::Character(config) => {
                if let Some(walker) = &mut self.walker {
                    walker.configure(&config);
                }
                if let Some(welcome) = &mut self.welcome {
                    welcome.character = Some(config);
                }
            }
            ServerMessage::Combat(event) => {
                // Un jeu sans tir ne les lit jamais.
                if self.combat.len() < 256 {
                    self.combat.push(event);
                }
            }
            ServerMessage::Queued {
                position,
                total,
                slots,
            } => {
                self.queue = Some(QueueStatus {
                    position,
                    total,
                    slots,
                });
            }
        }
    }

    /// Phase 35 : tire vers `aim` (m). Le serveur rembobine les cibles au tick affiché
    /// maintenant par ce client ([`Self::render_tick`]) et décide seul du résultat
    /// (lu avec [`Self::drain_combat_events`]). Renvoie le numéro du tir, `None` si le
    /// client n'est pas en jeu.
    pub fn fire(&mut self, aim: Vec2) -> Option<u32> {
        self.fire_at_tick(aim, self.render_tick()?)
    }

    /// Envoie un message de module (phase 84) sur le canal fiable : `kind` (ex. `xr_rig`)
    /// et un contenu JSON de [`crate::protocol::MAX_EXTENSION_BYTES`] octets au plus.
    /// Renvoie `false` si le client n'est pas connecté ou si le contenu est trop gros.
    pub fn send_extension(&mut self, kind: &str, payload: serde_json::Value) -> bool {
        if self.state != ClientState::Connected
            || payload.to_string().len() > crate::protocol::MAX_EXTENSION_BYTES
        {
            return false;
        }
        let message = ClientMessage::Extension {
            kind: kind.to_owned(),
            payload,
        };
        self.client
            .send_message(CHANNEL_RELIABLE, encode_json(&message));
        true
    }

    /// Phase 114 : tire vers un point du monde 3D (m, Y vers le haut).
    pub fn fire_3d(&mut self, aim: Vec3) -> Option<u32> {
        let tick = self.render_tick()?;
        self.send_fire(Vec2::new(aim.x, -aim.z), Some(aim.y), tick)
    }

    /// Comme [`Self::fire`] avec un tick affiché imposé (tests de triche).
    pub fn fire_at_tick(&mut self, aim: Vec2, render_tick: f64) -> Option<u32> {
        self.send_fire(aim, None, render_tick)
    }

    fn send_fire(&mut self, aim: Vec2, aim_height: Option<f32>, render_tick: f64) -> Option<u32> {
        if self.state != ClientState::Connected {
            return None;
        }
        self.fire_seq = self.fire_seq.wrapping_add(1);
        let message = ClientMessage::Fire {
            seq: self.fire_seq,
            aim: aim.to_array(),
            aim_height,
            render_tick,
        };
        self.client
            .send_message(CHANNEL_RELIABLE, encode_json(&message));
        Some(self.fire_seq)
    }

    /// Résultats de combat reçus depuis le dernier appel (tirs de ce joueur, touches sur
    /// les entités visibles).
    pub fn drain_combat_events(&mut self) -> Vec<CombatEvent> {
        std::mem::take(&mut self.combat)
    }

    fn on_snapshot(&mut self, snapshot: &Snapshot) {
        if self.transferring.is_some() {
            return; // reste de l'ancien shard
        }
        if std::mem::take(&mut self.rebase_ticks) {
            // Premier instantané d'un nouveau shard : ses ticks prolongent ceux de l'ancien.
            let elapsed = self
                .last_snapshot_at
                .map_or(1.0, |at| at.elapsed().as_secs_f64() * self.tick_rate());
            let expected = i64::from(self.last_snapshot_tick) + (elapsed.round() as i64).max(1);
            let offset = expected - i64::from(snapshot.tick);
            if std::mem::take(&mut self.environment_early) {
                self.environment_tick += offset - self.tick_offset;
            }
            self.tick_offset = offset;
        }
        let mapped = (i64::from(snapshot.tick) + self.tick_offset).clamp(0, i64::from(u32::MAX));
        let snapshot_tick = mapped as u32;
        if snapshot_tick <= self.last_snapshot_tick {
            self.monitor.received_late();
            return; // en retard ou dupliqué
        }
        self.last_snapshot_at = Some(Instant::now());
        let previous = (self.last_snapshot_tick > 0).then(|| f64::from(self.last_snapshot_tick));
        if self.last_snapshot_tick > 0 {
            self.monitor
                .received(snapshot_tick - self.last_snapshot_tick);
        }
        self.last_snapshot_tick = snapshot_tick;
        self.stats.snapshots += 1;
        let tick = f64::from(snapshot_tick);
        // Instant affiché à l'écran juste avant cet instantané (voir `push_after`).
        let shown = self.render_tick();
        self.clock.observe(tick);
        self.three_d = snapshot.dimension == SNAPSHOT_DIMENSION_3D;
        let player = self.player();
        // L'état joint est celui du joueur à pied (son propre identifiant) ou du véhicule
        // qu'il conduit.
        let (walking, driving): (Option<ControlState>, Option<ControlState>) =
            match snapshot.control.clone() {
                Some(state) if Some(state.net_id) == player => (Some(state), None),
                other => (None, other),
            };
        self.control = driving.map(|state| ControlUpdate {
            tick: snapshot.tick,
            ack_input: snapshot.ack_input,
            state,
        });
        let walk = walking
            .and_then(|s| WalkState::decode(&s.data))
            .unwrap_or(WalkState::STANDING);
        let mut own = None;
        for e in snapshot.own.iter().chain(&snapshot.entities) {
            let Some(entity) = self.entities.get_mut(&e.net_id) else {
                continue; // apparition pas encore reçue (canal fiable)
            };
            let mut pose = entity.rest.unwrap_or_default();
            // Phase 100 : les champs absents gardent leur dernière valeur (ou celle de
            // l'apparition).
            let base = entity.last.unwrap_or(SnapshotEntity {
                net_id: e.net_id,
                position: pose.transform.translation,
                rotation: pose.transform.rotation,
                height: pose.height,
                flags: entity.flags,
                fields: FIELDS_ALL,
            });
            let e = &e.complete(&base);
            entity.last = Some(*e);
            pose.transform.translation = e.position;
            pose.transform.rotation = e.rotation;
            pose.height = e.height;
            // Seule la position du joueur local voyage au complet ; les autres sont arrondies
            // au pas du réseau.
            pose.fine = if Some(e.net_id) == player {
                snapshot.own_fine
            } else {
                Vec3::ZERO
            };
            entity.buffer.push_pose_after(tick, pose, previous, shown);
            entity.flags = e.flags;
            if Some(e.net_id) == player {
                own = Some(pose);
            }
        }
        let entities = &mut self.entities;
        self.far_poses.retain(|(net_id, since)| {
            entities
                .get_mut(net_id)
                .is_some_and(|e| !e.follow_far_pose(*since, tick, shown))
        });
        if let Some(pose) = own {
            let before = self.predicted.zip(self.ride);
            // Plateforme porteuse : à sa place dans cet instantané, avancée ensuite d'un pas
            // par entrée rejouée.
            self.ride = walk.ride.and_then(|(net_id, velocity)| {
                let e = self.entities.get(&net_id)?;
                let pose = match e.last {
                    Some(last) => NetPose {
                        transform: Transform {
                            translation: last.position,
                            rotation: last.rotation,
                            ..Transform::IDENTITY
                        },
                        height: last.height,
                        fine: Vec3::ZERO,
                    },
                    None => e.rest?,
                };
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

    /// `true` si le joueur local marche avec ses touches : ni au volant, ni conduit par une
    /// animation ou un script ([`se_ecs::MoveLock`], phase 125).
    fn walks(&self) -> bool {
        self.control.is_none() && !self.locked()
    }

    /// `true` si le serveur conduit le joueur local : animation, script, ou véhicule dont il
    /// n'est que passager.
    fn locked(&self) -> bool {
        let Some(own) = self.player().and_then(|id| self.entities.get(&id)) else {
            return false;
        };
        let has = |name| own.components.get(name).is_some_and(|v| !v.is_null());
        has(MOVE_LOCK) || (self.control.is_none() && has(SEATED))
    }

    /// Passage entre la prédiction et la position du serveur (début ou fin d'un
    /// déplacement porté par une animation) : l'affichage glisse au lieu de sauter.
    fn follow_lock(&mut self) {
        let locked = self.locked();
        if locked == self.shows_server {
            return;
        }
        let Some(id) = self.player() else {
            return;
        };
        let before = self.display_pose(id);
        self.shows_server = locked;
        if let (Some(a), Some(b)) = (before, self.display_pose(id)) {
            self.correction += a.since(&b);
        }
    }

    fn reconcile(&mut self, server: NetPose, ack: u32) {
        let speed = self
            .welcome
            .as_ref()
            .map_or(DEFAULT_PLAYER_SPEED, |w| w.player_speed);
        while self.pending.front().is_some_and(|(seq, _)| *seq <= ack) {
            self.pending.pop_front();
        }
        let dt = self.step().as_secs_f32();
        let mut replayed = server;
        if self.walks() {
            for i in 0..self.pending.len() {
                let input = self.pending[i].1;
                replayed = self.step_input(replayed, input, dt, speed);
            }
        }
        match self.predicted {
            None => {
                self.predicted = Some(replayed);
                self.previous_predicted = Some(replayed);
            }
            Some(old) => {
                let delta = replayed.since(&old);
                let error = delta.length();
                // Porté par le serveur ou par son véhicule, il ne prédit rien : le voir avancer
                // n'est pas une correction.
                if error > 1e-3 && self.walks() {
                    self.stats.corrections += 1;
                    self.stats.max_correction = self.stats.max_correction.max(error);
                }
                self.predicted = Some(replayed);
                if let Some(previous) = &mut self.previous_predicted {
                    previous.shift(delta);
                }
                // L'affichage ne saute pas : l'écart est résorbé en quelques images.
                if !self.shows_server {
                    self.correction -= delta;
                }
            }
        }
    }

    /// `Transform` à afficher pour `net_id` maintenant.
    ///
    /// Joueur local : prédiction (interpolée entre les deux derniers ticks client) ;
    /// autres : état du serveur dans le passé récent ([`Self::render_tick`]).
    #[must_use]
    pub fn display_transform(&self, net_id: u32) -> Option<Transform> {
        self.display_pose(net_id).map(|p| p.transform)
    }

    /// Comme [`NetClient::display_transform`], avec la hauteur (3D).
    #[must_use]
    pub fn display_pose(&self, net_id: u32) -> Option<NetPose> {
        let own = Some(net_id) == self.player();
        if own
            && !self.shows_server
            && let (Some(previous), Some(current)) = (self.previous_predicted, self.predicted)
        {
            let alpha = (self.accumulator.as_secs_f64() * self.tick_rate()) as f32;
            let mut shown = previous.lerp(&current, alpha.clamp(0.0, 1.0));
            shown.shift(self.correction);
            if let Some(rest) = self.entities.get(&net_id).and_then(|e| e.rest) {
                shown.transform.scale = rest.transform.scale;
            }
            return Some(shown);
        }
        let mut pose = self.remote_pose(net_id)?;
        self.ride_view.apply(net_id, &mut pose);
        // Le joueur local conduit par le serveur : comme les autres, l'écart se résorbe.
        if own {
            pose.shift(self.correction);
        }
        Some(pose)
    }

    /// Où est `net_id` et comment il avance, d'après les derniers instantanés, sans le retard
    /// de l'affichage : de quoi prédire un choc avec lui.
    #[must_use]
    pub fn motion_of(&self, net_id: u32) -> Option<RemoteMotion> {
        let entity = self.entities.get(&net_id)?;
        let base = entity.base.unwrap_or_default();
        let Some((tick, pose, velocity)) = entity.buffer.latest_motion() else {
            return entity.rest.map(|pose| RemoteMotion {
                pose: pose.on_3d(&base),
                velocity: Vec3::ZERO,
                yaw_rate: 0.0,
            });
        };
        let mut pose = pose.settled(entity.rest.as_ref());
        let Some((speed, spin)) = velocity else {
            return Some(RemoteMotion {
                pose: pose.on_3d(&base),
                velocity: Vec3::ZERO,
                yaw_rate: 0.0,
            });
        };
        // Instantané sans lui : il a continué sur sa lancée, un court instant.
        let late = (f64::from(self.last_snapshot_tick) - tick).clamp(0.0, 5.0) as f32;
        pose.shift(speed * late);
        pose.transform.rotation += spin * late;
        let rate = self.tick_rate() as f32;
        Some(RemoteMotion {
            pose: pose.on_3d(&base),
            velocity: Vec3::new(speed.x, speed.z, -speed.y) * rate,
            yaw_rate: spin * rate,
        })
    }

    /// Entités du monde miroir, par identifiant réseau.
    pub fn mirror_entities(&self) -> impl Iterator<Item = (u32, Entity)> + '_ {
        self.mirror.iter().map(|(id, e)| (*id, *e))
    }

    /// Tick serveur (fractionnaire) affiché pour les entités interpolées : horloge serveur
    /// estimée moins le délai d'interpolation. Phase 31 : horloge commune des animations
    /// synchronisées (interactions à deux).
    #[must_use]
    pub fn display_tick(&self) -> Option<f64> {
        self.render_tick()
    }

    /// Tick serveur estimé maintenant (fractionnaire), sans délai d'interpolation : horloge
    /// de la prédiction du joueur local (phase 79 : Allure prédit).
    #[must_use]
    pub fn predicted_tick(&self) -> Option<f64> {
        self.clock.now()
    }

    /// Âge (s) d'un message parti au tick `tick` du serveur : un paquet retenu en route
    /// raconte un instant déjà passé.
    #[must_use]
    pub fn age_of(&self, tick: u32) -> f64 {
        // Après un changement de shard, les ticks du nouveau serveur sont recalés.
        let tick = f64::from(tick) + self.tick_offset as f64;
        self.clock.age_of(tick) / self.tick_rate()
    }

    /// Tick (fractionnaire) affiché pour les entités interpolées : horloge serveur estimée
    /// moins le délai d'interpolation (envoyé avec les tirs, phase 35).
    #[must_use]
    pub fn render_tick(&self) -> Option<f64> {
        self.clock.render()
    }

    /// Dernier environnement (heure, météo…) reçu du serveur.
    #[must_use]
    pub fn environment(&self) -> Option<se_ecs::Environment> {
        self.environment
    }

    /// Recopie l'environnement reçu dans le monde (une entité `Environment`, créée au
    /// besoin) ; ensuite le moteur l'avance seul à chaque tick.
    fn apply_environment(&mut self, world: &mut World) {
        // Ticks d'un nouveau shard pas encore recalés : l'instant du message est inconnu.
        if self.environment_early {
            return;
        }
        let Some(env) = self.environment else {
            return;
        };
        // Rafales et ciel : placés par le tick affiché, donc au même endroit chez tous les
        // joueurs et d'accord avec les objets qu'ils poussent (phases 158 et 159).
        let age = self
            .display_tick()
            .map(|tick| (tick - self.environment_tick as f64) / self.tick_rate());
        let drift = age.map(|age| env.drift_after(age));
        let sky_now = |sky: &se_ecs::LivingSky| {
            let mut sky = sky.clone();
            sky.advance(age.unwrap_or(0.0) as f32, &env);
            sky
        };
        if std::mem::take(&mut self.environment_pending) {
            let env = se_ecs::Environment {
                wind_drift: drift.unwrap_or(env.wind_drift),
                ..env
            };
            let sky = self.living_sky.as_deref().map(|sky| Box::new(sky_now(sky)));
            crate::write_environment(world, (env, sky));
            return;
        }
        let (Some(drift), Some(age)) = (drift, age) else {
            return;
        };
        let mut query = world.query::<(&mut se_ecs::Environment, Option<&mut se_ecs::LivingSky>)>();
        let Some((mut current, shown)) = query.iter_mut(world).next() else {
            return;
        };
        current.wind_drift = drift;
        // Un jeu figé un moment (fenêtre déplacée, machine chargée) reprend l'heure du ciel.
        if let (Some(sky), Some(mut shown)) = (self.living_sky.as_deref(), shown)
            && (sky.clock + age * f64::from(sky.speed) - shown.clock).abs()
                > 0.25 * f64::from(sky.speed.max(1.0))
        {
            *shown = sky_now(sky);
        }
    }

    /// Recopie les entités répliquées dans `world` (monde miroir pour le rendu) : apparitions,
    /// disparitions, composants, et `Transform` affiché.
    /// Phase 22 : applique aussi l'environnement reçu du serveur.
    pub fn sync_world(&mut self, world: &mut World, registry: &ComponentRegistry) {
        self.apply_environment(world);
        self.follow_lock();
        if std::mem::take(&mut self.mirror_reset) {
            for (_, entity) in self.mirror.drain() {
                world.despawn(entity);
            }
        }
        // Supprimer un parent supprime ses enfants : ceux que le serveur garde sont détachés
        // avant, y compris ceux qui viennent de changer de parent.
        for (net_id, entity) in &self.mirror {
            let Some(link) = world.get::<Parent>(*entity).map(|p| p.id) else {
                continue;
            };
            let kept = self
                .entities
                .get(net_id)
                .and_then(|remote| remote.parent)
                .filter(|(parent, _)| self.entities.contains_key(parent))
                .and_then(|(parent, _)| self.mirror.get(&parent))
                .and_then(|parent| world.get::<EntityId>(*parent))
                .is_some_and(|id| *id == link);
            if !kept && let Ok(mut entity) = world.get_entity_mut(*entity) {
                entity.remove::<Parent>();
            }
        }
        self.mirror.retain(|net_id, entity| {
            let kept = self.entities.contains_key(net_id);
            if !kept && let Ok(entity) = world.get_entity_mut(*entity) {
                entity.despawn();
            }
            kept
        });
        // Supprimée par un script client ou avec son parent : recréée ci-dessous. Après toutes
        // les suppressions, qui peuvent en emporter d'autres.
        self.mirror
            .retain(|_, entity| world.get_entity(*entity).is_ok());
        let ids: Vec<u32> = self.entities.keys().copied().collect();
        let tick = self.render_tick();
        self.syncs = self.syncs.wrapping_add(1);
        let slot = (self.syncs % COMPARE_FRAMES) as usize;
        let since = self.compared[slot];
        let now = world.change_tick();
        for net_id in ids {
            let display = self.display_pose(net_id);
            let Some(fresh) = self.entities.get_mut(&net_id).map(|e| &mut e.fresh) else {
                continue;
            };
            // Comparer chaque composant coûte cher : seulement quand il en arrive, puis de temps
            // en temps ceux qu'un script ou un effet du client a pu changer.
            let mut compare = std::mem::take(fresh);
            let check = self.syncs.wrapping_add(net_id) % COMPARE_FRAMES == 0;
            let Some(remote) = self.entities.get(&net_id) else {
                continue;
            };
            let entity = *self.mirror.entry(net_id).or_insert_with(|| {
                compare = true;
                world
                    .spawn((SceneOrder(u64::from(net_id)), NetId(net_id)))
                    .id()
            });
            let Ok(mut entity_mut) = world.get_entity_mut(entity) else {
                continue;
            };
            for (name, value) in remote.components.iter().filter(|_| compare || check) {
                if name == TRANSFORM || name == TRANSFORM3D || name == PARENT {
                    continue;
                }
                if !compare
                    && let Some(since) = since
                    && !value.is_null()
                    && registry.watch(name).is_some_and(|watch| {
                        let entity = entity_mut.as_readonly();
                        watch.has(&entity) && !watch.changed(&entity, since, now)
                    })
                {
                    continue;
                }
                // `null` : composant retiré par le serveur (phase 31).
                if value.is_null() {
                    let _ = registry.remove(&mut entity_mut, name);
                    continue;
                }
                // Réécrit seulement si la valeur a changé (évite des allocations inutiles) ;
                // les champs locaux (temps d'animation) ne comptent pas et sont gardés.
                let same = registry
                    .get(entity_mut.world(), entity, name)
                    .ok()
                    .flatten()
                    .is_some_and(|mut v| {
                        ReplicationRegistry::strip_local(name, &mut v);
                        &v == value
                    });
                if !same {
                    let _ = registry.insert(&mut entity_mut, name, value.clone());
                }
            }
            // Avatar 3D : marche ou repos selon le drapeau de l'instantané.
            if remote.flags & FLAG_AVATAR != 0
                && let Some((walk, idle)) =
                    self.welcome.as_ref().and_then(|w| w.avatar_clips.as_ref())
            {
                let clip = if remote.flags & FLAG_MOVING != 0 {
                    walk
                } else {
                    idle
                };
                if entity_mut.get::<Animator>().is_none_or(|a| a.clip != *clip) {
                    entity_mut.insert(Animator::new(clip.clone()));
                }
            }
            // Attachée à une entité connue : placée plus bas, d'après son parent.
            let follows = remote
                .parent
                .is_some_and(|(parent, _)| self.entities.contains_key(&parent));
            if !follows && entity_mut.contains::<Parent>() {
                entity_mut.remove::<Parent>();
            }
            if let Some(pose) = display.filter(|_| !follows) {
                match remote.base {
                    Some(base) => {
                        let mut shown = pose.on_3d(&base);
                        if let Some(tilt) = tick
                            .filter(|tick| !remote.tilt.is_over(*tick))
                            .and_then(|tick| remote.tilt.sample(tick))
                        {
                            tilt.apply(&mut shown);
                        }
                        // Immobile : rien d'écrit, sinon tout le décor compte comme déplacé et le
                        // rendu recalcule chaque modèle à chaque image.
                        if entity_mut.get::<Transform3d>() != Some(&shown) {
                            entity_mut.insert(shown);
                        }
                    }
                    None => {
                        if entity_mut.get::<Transform>() != Some(&pose.transform) {
                            entity_mut.insert(pose.transform);
                        }
                    }
                }
            }
        }
        self.sync_attached(world);
        // Ce qui est écrit après cet instant porte un tick plus récent.
        self.compared[slot] = Some(world.increment_change_tick());
    }

    /// Phase 110 : relie les entités attachées à leur parent du monde miroir et les place.
    fn sync_attached(&mut self, world: &mut World) {
        let tick = self.render_tick().unwrap_or_default();
        let links: Vec<(u32, u32, LocalTransform)> = self
            .entities
            .iter()
            .filter_map(|(id, remote)| {
                let (parent, local) = remote.parent?;
                self.mirror
                    .contains_key(&parent)
                    .then_some((*id, parent, local))
            })
            .collect();
        if links.is_empty() {
            return;
        }
        for (net_id, parent, local) in &links {
            let (Some(entity), Some(parent), Some(remote)) = (
                self.mirror.get(net_id),
                self.mirror.get(parent),
                self.entities.get_mut(net_id),
            ) else {
                continue;
            };
            let follow = remote.follow.get_or_insert(Follow::new(*local, tick));
            follow.aim(*local, tick);
            let shown = follow.at(tick);
            let Some(id) = se_ecs::ensure_id(world, *parent) else {
                continue;
            };
            let link = Parent {
                id,
                local: Some(shown),
            };
            if world.get::<Parent>(*entity) != Some(&link)
                && let Ok(mut child) = world.get_entity_mut(*entity)
            {
                child.insert(link);
            }
        }
        se_ecs::propagate_attachments(world);
        for (net_id, ..) in &links {
            if let Some(entity) = self.mirror.get(net_id)
                && let Some(follow) = self
                    .entities
                    .get_mut(net_id)
                    .and_then(|r| r.follow.as_mut())
            {
                follow.shown = se_ecs::world_transform(world, *entity).map(|t| match t {
                    LocalTransform::D3(t) => NetPose::from_3d(&t),
                    LocalTransform::D2(transform) => NetPose::flat(transform),
                });
            }
        }
    }

    /// Ferme la connexion proprement.
    pub fn disconnect(&mut self) {
        self.transport.disconnect();
        self.reconnect_since = None;
        self.state = ClientState::Disconnected("déconnecté par le joueur".into());
    }
}

/// Fermer le jeu prévient le serveur : la place et l'avatar sont libérés tout de suite, sans
/// attendre l'expiration de la connexion.
impl Drop for NetClient {
    fn drop(&mut self) {
        self.transport.disconnect();
    }
}

fn transform_of(components: &SerializedComponents) -> Option<Transform> {
    components
        .get(TRANSFORM)
        .and_then(|v| Transform::deserialize(v).ok())
}

fn transform3d_of(components: &SerializedComponents) -> Option<Transform3d> {
    components
        .get(TRANSFORM3D)
        .and_then(|v| Transform3d::deserialize(v).ok())
}

fn has_transform(components: &SerializedComponents) -> bool {
    components.contains_key("Transform3d") || components.contains_key("Transform")
}

/// Pose réseau d'une entité d'après ses composants (3D projetée au sol, sinon 2D).
fn pose_of(components: &SerializedComponents) -> Option<NetPose> {
    if let Some(t3) = transform3d_of(components) {
        return Some(NetPose::from_3d(&t3));
    }
    transform_of(components).map(NetPose::flat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Des messages que personne ne lit ne bloquent pas ceux des autres modules, et une rafale
    /// garde les messages les plus récents.
    #[test]
    fn a_kind_nobody_reads_does_not_block_the_others() {
        let mut waiting = Vec::new();
        for i in 0..MAX_WAITING_EXTENSIONS + 500 {
            keep_extension(&mut waiting, "inconnu".into(), json!(i));
        }
        keep_extension(&mut waiting, "inventory".into(), json!("dernier"));
        assert_eq!(waiting.len(), MAX_WAITING_EXTENSIONS + 1);
        assert_eq!(waiting[0].1, json!(500));
        assert_eq!(
            waiting.last(),
            Some(&("inventory".to_owned(), json!("dernier")))
        );
        for i in 0..MAX_WAITING_KINDS * 2 {
            keep_extension(&mut waiting, format!("sorte {i}"), json!(null));
        }
        let kinds: std::collections::BTreeSet<_> = waiting.iter().map(|(k, _)| k).collect();
        assert_eq!(kinds.len(), MAX_WAITING_KINDS);
    }
}
