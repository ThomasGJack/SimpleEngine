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
//!
//! Réplication (phase 9), pour chaque « spectateur » (vrai client ou bot) :
//! - **AOI** : seules les entités des cellules voisines (grille ~50 m) sont connues ;
//! - **delta** : une entité n'est envoyée que si son état quantifié a changé (plus deux
//!   renvois pour couvrir une perte, et un rafraîchissement toutes les 2 s) ;
//! - **quantification** : positions sur 16 bits autour du centre de la cellule ;
//! - **priorité par distance** : budget d'octets par instantané, les plus proches d'abord ;
//! - **tick lointain réduit** : au-delà d'une cellule, 10 Hz au lieu de 20.
//!
//! 3D (phase 18) : une entité à `Transform3d` est vue par l'AOI et la prédiction dans son
//! plan au sol (X, −Z) ; sa hauteur et son lacet voyagent dans des instantanés de dimension
//! 3. Avec `player_model` dans la configuration, joueurs et bots sont des modèles animés.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use renet2::RenetServer;
use renet2_netcode::{
    BoxedSocket, NativeSocket, NetcodeServerTransport, ServerAuthentication, ServerSetupConfig,
    generate_random_bytes,
};
use se_ecs::{
    ComponentRegistry, Model3d, Name, SerializedComponents, Sprite, Transform, Transform3d,
};

use crate::aoi::{AoiGrid, Cell, ENTER_RADIUS, LEAVE_RADIUS};
use crate::bandwidth::{
    BandwidthBudget, BandwidthStats, BandwidthSummary, CongestionControl, DetailSummary,
    SpawnBudget, TickDetail,
};
use crate::bitpack::{bits_needed, gamma_len, zigzag};
use crate::bots::BotBrain;
use crate::compress::PacketCodec;
use crate::config::RespawnMode;
use crate::delta::{self, DELTA_HEADER_BYTES, OWN_FINE_BYTES};
use crate::idhash::IdMap;
use crate::interest::{InterestLayer, NetAudible, ViewPoint};
use crate::interpolation::NetPose;
use crate::layer::{DEFAULT_LAYER, Layer};
use crate::movement::{
    AlsoSees, Everywhere, MoveInput, NetId, Player, Replicated, apply_input, plane_of,
    player_color, walk_freely,
};
use crate::priority::{NetImportance, default_importance, priority_gain_sq};
use crate::protocol::{
    CHANNEL_RELIABLE, CHANNEL_UNRELIABLE, ClientMessage, CombatEvent, ControlState, FLAG_AVATAR,
    FLAG_MOVING, InputFrame, MAX_EXTENSION_BYTES, NETCODE_PROTOCOL_ID, NoticeKind, POSITION_STEP,
    PROTOCOL_VERSION, RejectReason, SNAPSHOT_DIMENSION_2D, SNAPSHOT_DIMENSION_3D,
    SNAPSHOT_HEADER_BYTES, SNAPSHOT_HEADER_BYTES_3D, ServerMessage, Snapshot, SnapshotEntity,
    connection_config, decode_json, encode_json, entry_size_for, quantize_angle, quantize_coord,
};
use crate::replication::ReplicationRegistry;
use crate::walk::{ServerWalker, WalkMove, WalkState};
use crate::{NetError, ServerConfig};

pub mod handoff;
mod lobby;
mod web;

pub use lobby::{Admission, JoinReport, LobbyEvent, QueueMember, QueueRow};
pub use web::{WebAccess, WebTransportKind};

/// Délai laissé à un client pour envoyer `hello` après la connexion.
/// Messages de module gardés par joueur en attendant que leur module les lise.
const MAX_PENDING_EXTENSIONS: usize = 256;

/// Nom affichable : sans caractère de contrôle (un retour à la ligne fabriquerait de fausses
/// lignes de journal) ni caractère invisible ou de sens d'écriture (deux noms identiques à
/// l'œil désigneraient deux joueurs), 32 caractères au plus.
fn clean_name(name: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let visible: String = name.chars().filter(|c| !hidden(*c)).collect();
    visible.trim().chars().take(32).collect()
}

/// Sessions gardées en mémoire (joueurs présents et partis).
const MAX_SESSIONS: usize = 50_000;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Délai entre un refus et la coupure (le message de refus doit arriver).
const REJECT_GRACE: Duration = Duration::from_millis(500);
/// Entrées en attente au-delà desquelles le serveur en applique deux par tick (rattrapage).
/// Assez haut pour absorber la gigue (≈ 400 ms) sans accélérer le joueur pour les autres.
const INPUT_BACKLOG: usize = 8;
/// Ticks sans entrée avant de finir la chute d'un joueur dont la connexion s'est tue (0,5 s).
const STARVED_TICKS: u32 = 10;
/// Silence au-delà duquel la chute finie sans le joueur est définitive (1,5 s à 20 Hz).
const FORGIVEN_TICKS: u32 = 30;
/// Entrées gardées au maximum par client.
const MAX_QUEUED_INPUTS: usize = 64;
/// Budget d'octets des entités d'un instantané (≈ 15 Ko/s à 20 Hz, en-têtes compris).
pub const SNAPSHOT_BUDGET: usize = 700;
/// Renvois d'une entité après son dernier changement (couvre la perte d'un instantané).
const REDUNDANT_SENDS: u8 = 2;
/// Période de rafraîchissement complet (ticks), étalée selon l'identifiant.
const REFRESH_TICKS: u32 = 40;
/// Les composants répliqués (hors `Transform`) d'une entité sont comparés un tick sur
/// `COMPONENT_CHECK_TICKS` (étalé selon l'identifiant) : une couleur changée arrive en
/// 200 ms au plus, sans sérialiser 1000 entités à chaque tick.
const COMPONENT_CHECK_TICKS: u32 = 4;
/// Ticks sans déplacement avant qu'un avatar 3D passe « immobile » (200 ms à 20 Hz).
pub const MOVING_HOLD_TICKS: u8 = 4;
/// Surcoût estimé par paquet (UDP + IP + `netcode` + `renet2`), pour les mesures de débit.
pub const PACKET_OVERHEAD: usize = 28 + 40;
/// Ticks sans essayer zstd sur les instantanés d'un client après un essai sans gain.
const ZSTD_BACKOFF_TICKS: u8 = 20;
/// Phase 100 : ticks au plus pendant lesquels une mise à jour de composant peu urgente
/// (entité audible ou périphérique) attend pour partir dans le même lot que d'autres.
const MAX_HOLD_TICKS: u32 = 4;
/// Phase 100 : écart (m) depuis le dernier envoi au-delà duquel une entité est « rapide »
/// et garde la pleine cadence quelle que soit sa couche (≈ 8 m/s à 20 Hz : véhicules).
const FAST_ERROR: f32 = 0.4;
/// Phase 100 : rafraîchissement complet d'une entité immobile depuis longtemps (décor),
/// toutes les 10 s au lieu de toutes les 2 s.
const DECOR_REFRESH_TICKS: u32 = 200;
/// Phase 100 : nombre maximal de messages fiables gardés pour l'entraînement du
/// dictionnaire zstd ([`NetServer::start_capture`]).
const MAX_CAPTURE: usize = 200_000;

/// Entité répliquée relevée à un tick : `(entité, NetId, Transform du plan, hauteur,
/// avatar 3D ?, (joueur ?, connue partout ?), importance imposée, couche, portée sonore)`.
type FoundEntity = (
    Entity,
    Option<NetId>,
    NetPose,
    bool,
    (bool, bool),
    Option<f32>,
    u32,
    Option<f32>,
);

/// Jeton de session (hex, 128 bits), renvoyé par le client pour reprendre sa partie.
pub type SessionToken = String;

/// Filtre d'entrée (phase 39) : reçoit le nom et le jeton présenté, renvoie un message de
/// refus (joueur banni) ou `None` pour laisser entrer.
pub type JoinFilter = Box<dyn FnMut(&str, Option<&str>) -> Option<String>>;

/// Phase 88 : vérification des mods annoncés par le client ; `Some(détail)` le refuse.
pub type ModCheck = Box<dyn FnMut(&[crate::protocol::HelloMod]) -> Option<String>>;

/// Ce que l'administration sait d'un joueur ou d'un bot en jeu.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewerInfo {
    /// Entité contrôlée.
    pub net_id: u32,
    /// Entité ECS.
    pub entity: Entity,
    /// Nom.
    pub name: String,
    /// `true` pour un bot.
    pub bot: bool,
    /// Connexion (vrais joueurs).
    pub client_id: Option<u64>,
    /// Jeton de session (vrais joueurs).
    pub token: Option<SessionToken>,
}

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
    /// Commande du panneau d'admin en jeu (phase 39), à vérifier puis exécuter.
    AdminCommand {
        /// Connexion.
        client_id: u64,
        /// Entité du joueur.
        net_id: u32,
        /// Nom du joueur.
        name: String,
        /// Jeton d'administrateur présenté.
        token: String,
        /// Ligne de commande.
        command: String,
    },
    /// Message du chat d'un joueur (phase 41) : **pas encore diffusé**, le serveur de jeu
    /// le modère puis le confie à `se_chat` ([`NetServer::queue_chat`], phase 36).
    Chat {
        /// Connexion.
        client_id: u64,
        /// Entité du joueur.
        net_id: u32,
        /// Nom du joueur.
        name: String,
        /// Texte.
        text: String,
    },
    /// Signalement d'un joueur par un autre (phase 41).
    Report {
        /// Entité de l'auteur.
        net_id: u32,
        /// Nom de l'auteur.
        name: String,
        /// Joueur signalé.
        target: String,
        /// Raison.
        reason: String,
    },
    /// Message illisible ou inattendu d'un joueur en jeu (anti-triche, phase 41).
    Suspicious {
        /// Entité du joueur.
        net_id: u32,
        /// Nom du joueur.
        name: String,
        /// Ce qui a été reçu.
        what: String,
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

/// Session d'un joueur telle qu'elle est persistée (phase 10) : ce qu'il faut pour le
/// faire réapparaître après une déconnexion ou un redémarrage du serveur.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerSession {
    /// Jeton de session (renvoyé par le client pour reprendre sa partie).
    pub token: SessionToken,
    /// Nom affiché.
    pub name: String,
    /// Dernière position connue (m).
    pub position: Vec2,
    /// Indice de couleur (stable d'une session à l'autre).
    pub color_index: u64,
}

/// Cherche une session inconnue en mémoire (base de données…) quand un client présente un
/// jeton. Appelé pendant le handshake : doit rester rapide.
pub type SessionLoader = Box<dyn FnMut(&str) -> Option<PlayerSession>>;

/// Contrôle d'une autre entité que l'avatar (phase 30 : véhicules, montures), branché par
/// le gameplay avec [`NetServer::set_control_hook`] sans que le réseau en dépende.
///
/// Le crochet voit **chaque** entrée d'un vrai joueur, dans l'ordre de leur numéro, avant
/// la marche de l'avatar : s'il la consomme (le joueur conduit), l'avatar ne marche pas.
/// L'entité pilotée doit avancer d'un pas exactement par entrée consommée : c'est ce que le
/// client rejoue pour sa prédiction, à partir de [`ControlHook::control_state`].
pub trait ControlHook: Send {
    /// Applique `input` (une entrée de `dt` secondes) du joueur dont l'avatar est `avatar`.
    /// Renvoie `true` si l'entrée est consommée (l'avatar ne marche pas).
    fn apply_input(&mut self, world: &mut World, avatar: Entity, input: MoveInput, dt: f32)
    -> bool;

    /// État complet de l'entité pilotée par `avatar` (joint à son instantané), ou `None`.
    fn control_state(&mut self, world: &World, avatar: Entity) -> Option<ControlState>;
}

/// Message de module reçu d'un joueur (phase 84, [`ClientMessage::Extension`]), à valider
/// par le module qui le lit (ex. `se_xr`).
#[derive(Debug, Clone, PartialEq)]
pub struct ExtensionMessage {
    /// Entité (avatar) de l'expéditeur.
    pub net_id: u32,
    /// Connexion de l'expéditeur.
    pub client_id: u64,
    /// Sorte du message.
    pub kind: String,
    /// Contenu.
    pub payload: serde_json::Value,
    /// Tick réseau du serveur à la réception.
    pub received_tick: u32,
}

/// Demande de tir reçue d'un joueur (phase 35), à valider par `se_combat`.
#[derive(Debug, Clone, PartialEq)]
pub struct FireRequest {
    /// Entité du tireur.
    pub shooter: u32,
    /// Connexion du tireur (0 pour un tir injecté par le serveur / l'IA).
    pub client_id: u64,
    /// Numéro du tir chez le client.
    pub seq: u32,
    /// Point visé (m).
    pub aim: Vec2,
    /// Hauteur du point visé (m), monde 3D seulement (phase 114). `None` : tir horizontal.
    pub aim_height: Option<f32>,
    /// Tick affiché par le client au moment du tir.
    pub render_tick: f64,
    /// Tick réseau du serveur à la réception.
    pub received_tick: u32,
}

/// Marque l'entité d'un bot (côté serveur).
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bot;

/// Statistiques d'un spectateur (outil MCP `list_players`).
#[derive(Debug, Clone, PartialEq)]
pub struct ViewerStats {
    /// Nom.
    pub name: String,
    /// Entité contrôlée.
    pub net_id: u32,
    /// `true` pour un bot.
    pub bot: bool,
    /// Connexion (`None` pour un bot).
    pub client_id: Option<u64>,
    /// Position (m).
    pub position: Vec2,
    /// Octets envoyés sur la dernière seconde (charge utile + surcoût estimé des paquets).
    pub bytes_per_sec: u32,
    /// Débit mesuré par `renet2` (vrais clients seulement).
    pub measured_bytes_per_sec: Option<f64>,
    /// Aller-retour (ms, vrais clients seulement).
    pub rtt_ms: Option<f64>,
    /// Entités connues (dans la zone d'intérêt).
    pub visible: usize,
    /// Budget d'envoi (octets/s, phase 35).
    pub budget_bytes_per_sec: u32,
    /// Apparitions en attente (budget atteint).
    pub pending_spawns: usize,
    /// Bande passante détaillée de la dernière seconde (phase 35).
    pub bandwidth: BandwidthSummary,
    /// Phase 100 : instantanés / messages fiables, mises à jour par couche d'intérêt,
    /// économies du delta par champ et des correctifs.
    pub detail: DetailSummary,
    /// Phase 100 : facteur du contrôle de congestion (1 = budget entier).
    pub congestion_factor: f32,
    /// Phase 100 : pertes de paquets mesurées (0 à 1, vrais clients seulement).
    pub packet_loss: Option<f64>,
}

#[derive(Debug)]
enum SlotState {
    /// Connecté au niveau `netcode`, `hello` pas encore reçu.
    AwaitingHello { since: Instant },
    /// Refusé : coupure à `at`.
    Rejected { at: Instant },
    /// En jeu : contrôle l'entité `net_id`.
    Playing { net_id: u32, token: SessionToken },
    /// Phase 34 : transféré vers un autre shard, coupure à `at` si le client ne part pas seul.
    Transferred { at: Instant },
    /// Phase 37 : preuve de compte en cours de vérification.
    Authenticating {
        since: Instant,
        name: String,
        token: Option<SessionToken>,
    },
    /// Phase 37 : serveur plein, en file d'attente (`sent` : dernière position envoyée).
    Queued {
        name: String,
        token: Option<SessionToken>,
        sent: u32,
    },
}

#[derive(Debug)]
struct ClientSlot {
    state: SlotState,
    /// Phase 37 : compte vérifié de la connexion.
    account: Option<se_lobby::AccountId>,
}

#[derive(Debug, Clone)]
struct Session {
    name: String,
    position: Vec2,
    color_index: u64,
    connected: bool,
    /// Tick du départ (0 tant que le joueur est là) : les plus anciennes sont oubliées.
    left_at: u32,
}

/// Oublie les plus anciennes sessions des joueurs partis dès qu'il y en a plus de `max` : des
/// entrées et sorties en boucle rempliraient sinon la mémoire. Un joueur oublié est retrouvé
/// par la base de données s'il y en a une, et repart du point d'arrivée sinon.
fn prune_sessions(sessions: &mut HashMap<SessionToken, Session>, max: usize) {
    if sessions.len() <= max {
        return;
    }
    let mut left: Vec<(u32, SessionToken)> = sessions
        .iter()
        .filter(|(_, s)| !s.connected)
        .map(|(token, s)| (s.left_at, token.clone()))
        .collect();
    left.sort_unstable();
    // Un dixième de plus, pour ne pas trier à chaque départ.
    for (_, token) in left.iter().take(sessions.len() - max + max / 10) {
        sessions.remove(token);
    }
}

#[derive(Debug)]
struct Tracked {
    entity: Entity,
    /// Composants répliqués tels qu'envoyés la dernière fois, sans `Transform` (il voyage
    /// dans les instantanés), sauf la dernière pose d'arrêt des obstacles.
    components: SerializedComponents,
    position: Vec2,
    rotation: f32,
    /// Hauteur (Y) d'une entité 3D, 0 en 2D.
    height: f32,
    /// Reste exact de la position ([`NetPose::fine`]).
    fine: Vec3,
    /// Drapeaux 3D (avatar, en mouvement).
    flags: u8,
    /// Ticks consécutifs sans déplacement.
    still_ticks: u8,
    /// A tourné pendant ce tick.
    turning: bool,
    /// État quantifié absolu (comparaison pour le delta).
    key: StateKey,
    /// Cellule de la grille AOI.
    cell: Cell,
    /// Couche (phase 34).
    layer: u32,
    /// Connue de tous, même au loin ([`Everywhere`], phase 167).
    everywhere: bool,
    /// Importance réseau (phase 35).
    importance: f32,
    /// Ticks depuis le dernier mouvement (priorité, phase 35).
    idle_ticks: u32,
    /// Portée sonore (`NetAudible`, phase 100).
    audible: Option<f32>,
    /// Position qui décide de la zone d'intérêt : celle de l'ancêtre le plus haut pour un
    /// objet attaché (phase 110), pour qu'une voiture et ses roues entrent et sortent ensemble.
    anchor: Vec2,
}

/// Phase 110 : liens entre entités répliquées, recalculés à chaque tick. Vide (et sans coût)
/// quand rien n'est attaché.
#[derive(Debug, Default)]
struct NetLinks {
    parent: IdMap<u32>,
    children: IdMap<Vec<u32>>,
    /// Enfants dont le lien est déjà parti vers les clients : ils n'ont plus besoin
    /// d'instantanés tant que le client connaît leur parent.
    announced: Vec<(u32, u32)>,
}

impl NetLinks {
    /// Complète des apparitions : chacune amène toute sa famille, parents d'abord.
    fn with_family(&self, picked: Vec<u32>, wanted: impl Fn(u32) -> bool) -> Vec<u32> {
        if self.parent.is_empty() {
            return picked;
        }
        let mut seen = HashSet::new();
        let mut out = Vec::with_capacity(picked.len());
        for id in picked {
            let mut top = id;
            while let Some(parent) = self.parent.get(&top).filter(|p| wanted(**p)) {
                top = *parent;
            }
            let mut stack = vec![top];
            while let Some(current) = stack.pop() {
                if (current == id || wanted(current)) && seen.insert(current) {
                    out.push(current);
                }
                if let Some(children) = self.children.get(&current) {
                    stack.extend(children.iter().rev());
                }
            }
        }
        out
    }
}

/// Ce qu'un spectateur sait d'une entité.
#[derive(Debug, Clone, Copy)]
struct Known {
    sent: Option<StateKey>,
    redundant: u8,
    /// Priorité accumulée depuis le dernier envoi (phase 35).
    priority: f32,
    /// Phase 100 : envois restants de chaque champ modifié (position, rotation, hauteur,
    /// drapeaux) : un champ qui change part dans 3 instantanés de suite.
    fields_left: [u8; 4],
}

/// Phase 100 : entité candidate à l'instantané d'un spectateur.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    priority: f32,
    net_id: u32,
    fields: u8,
    layer: InterestLayer,
}

/// Phase 100 : mises à jour de composants d'une entité retenues pour être regroupées.
#[derive(Debug, Default)]
struct HeldUpdate {
    /// Composants entiers (message `update`).
    full: SerializedComponents,
    /// Correctifs par champ (message `patch`).
    patch: SerializedComponents,
    /// Tick de la première mise à jour retenue.
    since: u32,
}

impl HeldUpdate {
    /// Ajoute une mise à jour plus récente (elle l'emporte champ par champ).
    fn merge(&mut self, change: &ComponentChange) {
        for (k, v) in &change.full {
            self.patch.remove(k);
            self.full.insert(k.clone(), v.clone());
        }
        for (k, p) in &change.patch {
            if let Some(full) = self.full.get_mut(k) {
                crate::patch::apply_merge_patch(full, p);
            } else {
                let merged = match self.patch.get(k) {
                    Some(previous) => crate::patch::compose(previous, p),
                    None => p.clone(),
                };
                self.patch.insert(k.clone(), merged);
            }
        }
    }

    fn messages(self, net_id: u32, out: &mut Vec<Vec<u8>>) {
        if !self.full.is_empty() {
            out.push(encode_json(&ServerMessage::Update {
                net_id,
                components: self.full,
            }));
        }
        if !self.patch.is_empty() {
            out.push(encode_json(&ServerMessage::Patch {
                net_id,
                components: self.patch,
            }));
        }
    }
}

/// Composants modifiés d'une entité à ce tick (phase 100 : entiers ou en correctifs).
#[derive(Debug, Default)]
struct ComponentChange {
    /// Nouvelles valeurs de tous les composants modifiés (`null` = retiré) : mode phase 9.
    all: SerializedComponents,
    /// Composants à envoyer entiers.
    full: SerializedComponents,
    /// Composants envoyés en correctif par champ.
    patch: SerializedComponents,
    /// Octets JSON économisés par les correctifs.
    saved: usize,
}

#[derive(Debug)]
enum ViewerKind {
    Remote { client_id: u64 },
    Bot { brain: BotBrain },
}

/// Un joueur dont la connexion se tait en plein saut retombe, pour les autres. S'il revient
/// vite, ses entrées reprennent là où il s'est arrêté : son client les a déjà prédites de là.
#[derive(Debug, Clone, Copy)]
struct UnaskedFall {
    pose: NetPose,
    state: WalkState,
    /// Où la chute l'a mené ; ailleurs, le jeu l'a déplacé et il y reste.
    reached: NetPose,
}

#[derive(Debug)]
struct Viewer {
    entity: Entity,
    name: String,
    kind: ViewerKind,
    inputs: BTreeMap<u32, MoveInput>,
    last_applied: u32,
    /// Ticks de suite sans entrée reçue.
    starved: u32,
    /// Trajet imposé par le monde depuis [`NetServer::take_carried`].
    carried: Vec3,
    /// Place de l'avatar au début de la logique du tick en cours.
    before_logic: Option<Vec3>,
    /// Chute finie à la place du joueur pendant que sa connexion se taisait.
    fall: Option<UnaskedFall>,
    known: IdMap<Known>,
    /// Cellule au tick précédent (`None` : zone d'intérêt à recalculer entièrement).
    cell: Option<Cell>,
    /// Cellule du second point de vue ([`AlsoSees`], phase 170).
    second: Option<Cell>,
    /// Octets par tick sur la dernière seconde (tampon circulaire).
    bytes: Vec<u32>,
    ticks_seen: u32,
    /// Couche vue au tick précédent (phase 34).
    layer: u32,
    /// Phase 35 : budget d'envoi, mesures, apparitions en attente, taux de compression
    /// observé des messages fiables.
    budget: BandwidthBudget,
    /// Compte des apparitions, à part de celui des positions.
    spawns: SpawnBudget,
    stats: BandwidthStats,
    pending: Vec<u32>,
    /// Ticks pendant lesquels on n'essaie plus de compresser les instantanés de ce client
    /// (zstd ne gagnait rien au dernier essai : économie de CPU).
    zstd_backoff: u8,
    /// Phase 100 : contrôle de congestion (pertes mesurées) et mises à jour retenues.
    congestion: CongestionControl,
    held: BTreeMap<u32, HeldUpdate>,
}

impl Viewer {
    fn new(entity: Entity, name: String, kind: ViewerKind, ring: usize, budget: u32) -> Self {
        Self {
            entity,
            name,
            kind,
            inputs: BTreeMap::new(),
            last_applied: 0,
            starved: 0,
            carried: Vec3::ZERO,
            before_logic: None,
            fall: None,
            known: IdMap::default(),
            cell: None,
            second: None,
            bytes: vec![0; ring.max(1)],
            ticks_seen: 0,
            layer: DEFAULT_LAYER,
            budget: BandwidthBudget::new(budget),
            spawns: SpawnBudget::default(),
            stats: BandwidthStats::new(ring),
            pending: Vec::new(),
            zstd_backoff: 0,
            congestion: CongestionControl::default(),
            held: BTreeMap::new(),
        }
    }

    fn bytes_per_sec(&self) -> u32 {
        self.bytes.iter().sum()
    }

    /// Oublie la chute si le jeu a déplacé le joueur depuis.
    fn check_fall(&mut self, now: Option<NetPose>) {
        if self.fall.is_some_and(|fall| Some(fall.reached) != now) {
            self.fall = None;
        }
    }

    /// Chute encore pardonnée : le joueur lui-même se voit toujours là où il s'est arrêté.
    fn forgiven(&self) -> Option<&UnaskedFall> {
        self.fall
            .as_ref()
            .filter(|_| self.starved <= FORGIVEN_TICKS)
    }
}

/// Serveur de jeu.
pub struct NetServer {
    server: RenetServer,
    transport: NetcodeServerTransport,
    config: ServerConfig,
    replication: ReplicationRegistry,
    clients: HashMap<u64, ClientSlot>,
    sessions: HashMap<SessionToken, Session>,
    tracked: IdMap<Tracked>,
    /// Phase 110 : objets attachés (parents et enfants répliqués).
    links: NetLinks,
    viewers: BTreeMap<u32, Viewer>,
    grid: AoiGrid,
    next_net_id: u32,
    next_color: u64,
    next_bot: u64,
    tick: u32,
    events: Vec<ServerEvent>,
    bytes_sent_last_tick: usize,
    /// Dimension des instantanés de ce tick (3 dès qu'une entité répliquée est en 3D).
    dimension: u8,
    session_loader: Option<SessionLoader>,
    departed: Vec<PlayerSession>,
    /// Phase 34 : joueurs transférés depuis un autre shard, attendus avec leur jeton.
    arrivals: HashMap<SessionToken, handoff::Arrival>,
    /// Contrôle des véhicules / montures (phase 30), s'il est branché.
    control_hook: Option<Box<dyn ControlHook>>,
    /// Phase 35 : compression zstd, mode phase 9 (comparaison), demandes de tir reçues.
    codec: PacketCodec,
    legacy: bool,
    compress_snapshots: bool,
    fire_requests: Vec<FireRequest>,
    extensions: Vec<ExtensionMessage>,
    /// Phase 115 : marche solide des joueurs et des bots, si elle est branchée.
    walker: Option<Box<dyn ServerWalker>>,
    /// Marches du tick (tampon réutilisé).
    moves: Vec<WalkMove>,
    /// Phase 37 : file d'attente, liste blanche, comptes.
    lobby: lobby::LobbyState,
    join_filter: Option<JoinFilter>,
    mod_check: Option<ModCheck>,
    /// Paquets d'entrées reçus par joueur (anti-triche, phase 41).
    input_counts: HashMap<u32, u32>,
    /// Clé du mode sécurisé (phase 41).
    secure_key: Option<[u8; NET_KEY_BYTES]>,
    /// Adresses annoncées dans les jetons de connexion.
    public_addresses: Vec<SocketAddr>,
    /// Phase 38 : sockets des joueurs navigateur (leur runtime vit avec le serveur).
    web: web::WebSockets,
    /// Dernier environnement envoyé et ticks depuis (phase 22).
    environment_sent: Option<(se_ecs::Environment, u32)>,
    /// Phase 36 : chat et voix reçus des joueurs, lus par `se_chat` / `se_voice`.
    social: SocialInbox,
    /// Phase 100 : messages fiables gardés pour entraîner le dictionnaire zstd.
    capture: Option<std::collections::BTreeSet<Vec<u8>>>,
}

/// Phase 36 : lignes de chat et trames de voix reçues, par entité du joueur.
#[derive(Debug, Default)]
struct SocialInbox {
    chat: Vec<(u32, String)>,
    voice: Vec<(u32, Vec<u8>)>,
}

/// Variable d'environnement de la clé du mode sécurisé (phase 41).
pub const NET_KEY_ENV: &str = "SE_NET_KEY";
/// Taille de la clé du mode sécurisé.
pub const NET_KEY_BYTES: usize = 32;
/// Durée de validité d'un jeton de connexion (s).
pub const CONNECT_TOKEN_SECONDS: u64 = 300;

/// Lit une clé de 32 octets écrite en hexadécimal (64 caractères).
///
/// # Errors
/// Longueur ou caractère invalide.
pub fn parse_net_key(hex: &str) -> Result<[u8; NET_KEY_BYTES], NetError> {
    let hex = hex.trim();
    let bad = |reason: String| NetError::Config {
        path: NET_KEY_ENV.to_owned(),
        reason,
    };
    if hex.len() != NET_KEY_BYTES * 2 {
        return Err(bad(format!(
            "{} caractères au lieu de {} (32 octets en hexadécimal)",
            hex.len(),
            NET_KEY_BYTES * 2
        )));
    }
    let mut key = [0u8; NET_KEY_BYTES];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| {
            bad(format!(
                "caractère non hexadécimal vers la position {}",
                i * 2
            ))
        })?;
    }
    Ok(key)
}

/// Nouvelle clé aléatoire, en hexadécimal (à mettre dans [`NET_KEY_ENV`]).
#[must_use]
pub fn new_net_key() -> String {
    renet2_netcode::generate_random_bytes::<NET_KEY_BYTES>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Identifiant `netcode` aléatoire pour un jeton de connexion (jamais 0).
#[must_use]
pub fn random_client_id() -> u64 {
    u64::from_le_bytes(renet2_netcode::generate_random_bytes::<8>()).max(1)
}

/// Envoi régulier de l'environnement pour recaler l'heure (en ticks).
pub const ENVIRONMENT_RESYNC_TICKS: u32 = 100;

fn now_since_epoch() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn new_token() -> SessionToken {
    generate_random_bytes::<16>()
        .iter()
        .fold(String::with_capacity(32), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// Point d'apparition du joueur n° `index`, avec un petit décalage pour que les joueurs
/// n'apparaissent pas les uns sur les autres.
fn spawn_point(spawn: Vec2, index: u64) -> Vec2 {
    spawn + Vec2::new((index % 5) as f32 * 1.5, (index / 5 % 5) as f32 * -1.5)
}

/// État quantifié absolu : X, Y du plan, hauteur, rotation, drapeaux.
type StateKey = (i32, i32, i32, u8, u8);

fn key_of(position: Vec2, height: f32, rotation: f32, flags: u8) -> StateKey {
    (
        (position.x / POSITION_STEP).round() as i32,
        (position.y / POSITION_STEP).round() as i32,
        (height / POSITION_STEP).round() as i32,
        quantize_angle(rotation),
        flags,
    )
}

/// Pose d'une entité dans le plan de jeu : (`Transform` du plan, hauteur). Une entité à
/// `Transform3d` est projetée au sol (voir [`plane_of`]) ; sinon son `Transform` 2D.
fn plane_pose(world: &World, entity: Entity) -> Option<(Transform, f32)> {
    if let Some(t3) = world.get::<Transform3d>(entity) {
        return Some(plane_of(t3));
    }
    world.get::<Transform>(entity).map(|t| (*t, 0.0))
}

/// État de marche à joindre à l'instantané d'un joueur à pied ; rien pour l'état ordinaire.
fn walking_state(world: &World, net_id: u32, viewer: &Viewer) -> Option<ControlState> {
    let state = match viewer.forgiven() {
        Some(fall) => fall.state,
        None => *world.get::<WalkState>(viewer.entity)?,
    };
    (state != WalkState::STANDING).then(|| ControlState {
        net_id,
        data: state.encode(),
    })
}

fn pose_in(world: &World, entity: Entity) -> Option<NetPose> {
    if let Some(t3) = world.get::<Transform3d>(entity) {
        return Some(NetPose::from_3d(t3));
    }
    world.get::<Transform>(entity).copied().map(NetPose::flat)
}

/// Position d'une entité dans la scène, 2D ou 3D.
fn place_in(world: &World, entity: Entity) -> Option<Vec3> {
    world
        .get::<Transform3d>(entity)
        .map(|t| t.translation)
        .or_else(|| {
            let at = world.get::<Transform>(entity)?.translation;
            Some(Vec3::new(at.x, at.y, 0.0))
        })
}

/// Écrit la pose dans l'entité (`Transform3d` si elle en a un, sinon `Transform`).
fn set_pose(world: &mut World, entity: Entity, pose: &NetPose) {
    if let Some(mut t3) = world.get_mut::<Transform3d>(entity) {
        *t3 = pose.on_3d(&t3);
    } else if let Some(mut t) = world.get_mut::<Transform>(entity) {
        *t = pose.transform;
    }
}

impl NetServer {
    /// Ouvre la socket UDP `config.bind:config.port` (port 0 = choisi par le système).
    ///
    /// # Errors
    /// [`NetError::Bind`] si le port est pris, [`NetError::Transport`] sinon.
    pub fn bind(config: &ServerConfig, replication: ReplicationRegistry) -> Result<Self, NetError> {
        Self::bind_with_sockets(config, replication, Vec::new())
    }

    /// Clé du mode sécurisé lue dans [`NET_KEY_ENV`] si `config.secure` (phase 41).
    fn env_key(config: &ServerConfig) -> Result<Option<[u8; NET_KEY_BYTES]>, NetError> {
        if !config.secure {
            return Ok(None);
        }
        let hex = std::env::var(NET_KEY_ENV).map_err(|_| NetError::Config {
            path: "secure = true".to_owned(),
            reason: format!(
                "la variable {NET_KEY_ENV} (clé de 32 octets en hexadécimal) est absente ; \
                 en créer une avec `server --new-net-key`"
            ),
        })?;
        Ok(Some(parse_net_key(&hex)?))
    }

    /// Comme [`Self::bind`], avec la clé du mode sécurisé donnée directement (`None` = mode
    /// non sécurisé, quel que soit `config.secure`).
    ///
    /// # Errors
    /// [`NetError::Bind`] si le port est pris, [`NetError::Transport`] sinon.
    pub fn bind_with_key(
        config: &ServerConfig,
        replication: ReplicationRegistry,
        key: Option<[u8; NET_KEY_BYTES]>,
    ) -> Result<Self, NetError> {
        Self::bind_full(config, replication, Vec::new(), key)
    }

    /// Comme [`Self::bind`], avec des sockets supplémentaires (phase 37 : transport Steam
    /// Datagram Relay, `se_lobby::relay::SdrServerSocket`), chacune avec ses adresses
    /// publiques. Sans socket UDP si `config.lobby.transport` vaut `steam_relay`.
    ///
    /// # Errors
    /// Comme [`Self::bind`] ; SDR demandé sans socket relais fournie.
    pub fn bind_with_sockets(
        config: &ServerConfig,
        replication: ReplicationRegistry,
        extra: Vec<(BoxedSocket, Vec<SocketAddr>)>,
    ) -> Result<Self, NetError> {
        let key = Self::env_key(config)?;
        Self::bind_full(config, replication, extra, key)
    }

    fn bind_full(
        config: &ServerConfig,
        replication: ReplicationRegistry,
        extra: Vec<(BoxedSocket, Vec<SocketAddr>)>,
        key: Option<[u8; NET_KEY_BYTES]>,
    ) -> Result<Self, NetError> {
        if config.lobby.transport.uses_relay() && extra.is_empty() {
            se_lobby::relay::require_steam("le transport Steam Datagram Relay")
                .map_err(|e| NetError::Transport(e.to_string()))?;
            return Err(NetError::Transport(
                "transport Steam Datagram Relay demandé mais aucune socket relais fournie : crée `se_lobby::relay::SdrServerSocket` avec le serveur Steam et passe-la à `NetServer::bind_with_sockets`".into(),
            ));
        }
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
        let mut sockets = Vec::new();
        let mut addresses = Vec::new();
        if config.lobby.transport.uses_udp() {
            let native = NativeSocket::new(socket).map_err(NetError::transport)?;
            sockets.push(BoxedSocket::new(native));
            addresses.push(public);
        }
        for (socket, public) in extra {
            sockets.push(socket);
            addresses.push(public);
        }
        // Phase 38 (Toile) : sockets WebSocket / WebTransport des joueurs navigateur (en
        // mode sécurisé, avec un jeton : `issue_web_connect_token`).
        let lan: Vec<std::net::IpAddr> = local_interface_addrs(0)
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.ip())
            .chain(config.public_addresses.iter().map(SocketAddr::ip))
            .collect();
        let (web, web_sockets) = web::WebSockets::open(config, sockets.len(), &lan)?;
        for (socket, public) in web_sockets {
            sockets.push(socket);
            addresses.push(public);
        }
        let token_addresses = addresses.first().cloned().unwrap_or_default();
        let setup = ServerSetupConfig {
            current_time: now_since_epoch(),
            max_token_lifetime: 30,
            // Phase 37 : les connexions en file d'attente occupent aussi une place `netcode`.
            max_clients: config.slots + config.lobby.queue_size,
            protocol_id: NETCODE_PROTOCOL_ID,
            socket_addresses: addresses,
            authentication: match key {
                Some(private_key) => ServerAuthentication::Secure { private_key },
                None => ServerAuthentication::Unsecure,
            },
        };
        let transport = NetcodeServerTransport::new_with_sockets(setup, sockets)
            .map_err(NetError::transport)?;
        let lobby = lobby::LobbyState::new(config).map_err(|e| NetError::Config {
            path: "[lobby]".into(),
            reason: e.to_string(),
        })?;
        Ok(Self {
            server: RenetServer::new(connection_config()),
            transport,
            config: config.clone(),
            replication,
            clients: HashMap::new(),
            sessions: HashMap::new(),
            tracked: IdMap::default(),
            links: NetLinks::default(),
            viewers: BTreeMap::new(),
            grid: AoiGrid::new(config.aoi_cell_size),
            next_net_id: 1,
            next_color: 0,
            next_bot: 0,
            tick: 0,
            events: Vec::new(),
            bytes_sent_last_tick: 0,
            dimension: if config.is_3d() {
                SNAPSHOT_DIMENSION_3D
            } else {
                SNAPSHOT_DIMENSION_2D
            },
            session_loader: None,
            departed: Vec::new(),
            arrivals: HashMap::new(),
            control_hook: None,
            codec: PacketCodec::new(),
            legacy: false,
            compress_snapshots: true,
            fire_requests: Vec::new(),
            extensions: Vec::new(),
            walker: None,
            moves: Vec::new(),
            social: SocialInbox::default(),
            capture: None,
            lobby,
            join_filter: None,
            mod_check: None,
            input_counts: HashMap::new(),
            secure_key: key,
            public_addresses: token_addresses,
            environment_sent: None,
            web,
        })
    }

    /// Configuration utilisée.
    #[must_use]
    pub fn config(&self) -> &ServerConfig {
        &self.config
    }

    /// Phase 38 : comment un navigateur rejoint ce serveur (vide sans `[web]`).
    #[must_use]
    pub fn web_access(&self) -> &WebAccess {
        &self.web.access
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

    /// Branche la recherche des sessions absentes de la mémoire (phase 10 : base de
    /// données). Sans elle, un jeton inconnu (serveur redémarré) donne une nouvelle session.
    pub fn set_session_loader(&mut self, loader: SessionLoader) {
        self.session_loader = Some(loader);
    }

    /// Branche le contrôle d'entités pilotées (phase 30 : véhicules), voir [`ControlHook`].
    pub fn set_control_hook(&mut self, hook: Box<dyn ControlHook>) {
        self.control_hook = Some(hook);
    }

    /// Branche la marche solide des joueurs et des bots (phase 115). Le client doit brancher
    /// la même règle ([`crate::NetClient::set_walker`]).
    pub fn set_walker(&mut self, walker: Option<Box<dyn ServerWalker>>) {
        self.walker = walker;
    }

    /// Où mène une ligne droite de `from` vers `to` : au but, ou contre le premier mur. Sert
    /// aux déplacements rapides décidés par le serveur (téléportation VR), qui ne traversent
    /// rien. Sans marche solide : au but.
    #[must_use]
    pub fn walk_towards(&self, world: &World, from: NetPose, to: NetPose) -> NetPose {
        match &self.walker {
            Some(walker) => walker.reach(world, from, to),
            None => to,
        }
    }

    /// Entité de l'avatar d'un joueur ou d'un bot en jeu.
    #[must_use]
    pub fn entity_of(&self, net_id: u32) -> Option<Entity> {
        self.viewers.get(&net_id).map(|v| v.entity)
    }

    /// Envoie un message de module (phase 65) à un joueur, sur le canal fiable ; lu avec
    /// [`crate::NetClient::drain_extensions_of`].
    pub fn send_extension(&mut self, client_id: u64, kind: &str, payload: serde_json::Value) {
        self.send_reliable(
            client_id,
            &ServerMessage::Extension {
                kind: kind.to_owned(),
                payload,
            },
        );
    }

    /// `true` si le client du joueur `viewer` connaît l'entité `net_id` : son apparition lui a
    /// été envoyée et elle est dans sa zone d'intérêt.
    #[must_use]
    pub fn knows(&self, viewer: u32, net_id: u32) -> bool {
        self.viewers
            .get(&viewer)
            .is_some_and(|v| v.known.contains_key(&net_id))
    }

    /// Phase 119 : envoie une trame binaire de module au joueur `viewer`, comptée dans son
    /// débit ; lue avec [`crate::NetClient::drain_frames_of`]. À suivre de
    /// [`NetServer::flush`]. Un bot la compte sans la recevoir.
    pub fn send_frame(&mut self, viewer: u32, reliable: bool, kind: u8, payload: &[u8]) {
        let ring = self.ring_len();
        let slot = self.tick as usize % ring;
        let Some(v) = self.viewers.get_mut(&viewer) else {
            return;
        };
        let size = payload.len() + 2 + PACKET_OVERHEAD;
        v.bytes[slot] += size as u32;
        self.bytes_sent_last_tick += size;
        if let ViewerKind::Remote { client_id } = v.kind {
            let mut bytes = Vec::with_capacity(payload.len() + 2);
            bytes.extend([crate::protocol::KIND_MODULE_DOWN, kind]);
            bytes.extend_from_slice(payload);
            let channel = if reliable {
                CHANNEL_RELIABLE
            } else {
                CHANNEL_UNRELIABLE
            };
            self.server.send_message(client_id, channel, bytes);
        }
    }

    /// Fait partir les trames de module déjà confiées, sans attendre le tick suivant.
    pub fn flush(&mut self) {
        self.transport.send_packets(&mut self.server);
    }

    /// Sessions des joueurs en jeu, avec leur position actuelle (sauvegarde par lots).
    #[must_use]
    pub fn connected_sessions(&self, world: &World) -> Vec<PlayerSession> {
        self.clients
            .values()
            .filter_map(|slot| match &slot.state {
                SlotState::Playing { net_id, token } => Some((net_id, token)),
                _ => None,
            })
            .filter_map(|(net_id, token)| {
                let session = self.sessions.get(token)?;
                let position = self
                    .viewers
                    .get(net_id)
                    .and_then(|v| plane_pose(world, v.entity))
                    .map_or(session.position, |(t, _)| t.translation);
                Some(PlayerSession {
                    token: token.clone(),
                    name: session.name.clone(),
                    position,
                    color_index: session.color_index,
                })
            })
            .collect()
    }

    /// Sessions des joueurs partis depuis le dernier appel (sauvegarde immédiate).
    pub fn drain_departed(&mut self) -> Vec<PlayerSession> {
        std::mem::take(&mut self.departed)
    }

    /// Joueurs humains en jeu.
    #[must_use]
    pub fn player_count(&self) -> usize {
        self.viewers
            .values()
            .filter(|v| matches!(v.kind, ViewerKind::Remote { .. }))
            .count()
    }

    /// Bots en jeu.
    #[must_use]
    pub fn bot_count(&self) -> usize {
        self.viewers.len() - self.player_count()
    }

    /// Entités répliquées suivies.
    #[must_use]
    pub fn entity_count(&self) -> usize {
        self.tracked.len()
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

    /// Reprend au tick d'un monde restauré, avant l'arrivée du premier joueur : les clients
    /// comparent le tick reçu à ceux notés dans les composants (animations, interactions).
    pub fn resume_at(&mut self, tick: u64) {
        self.tick = tick as u32;
    }

    /// Octets (charge utile) envoyés au dernier tick, tous spectateurs confondus.
    #[must_use]
    pub fn bytes_sent_last_tick(&self) -> usize {
        self.bytes_sent_last_tick
    }

    /// Statistiques de chaque joueur et bot, par identifiant d'entité.
    #[must_use]
    pub fn viewer_stats(&self, world: &World) -> Vec<ViewerStats> {
        self.viewers
            .iter()
            .map(|(net_id, v)| {
                let client_id = match v.kind {
                    ViewerKind::Remote { client_id } => Some(client_id),
                    ViewerKind::Bot { .. } => None,
                };
                ViewerStats {
                    name: v.name.clone(),
                    net_id: *net_id,
                    bot: client_id.is_none(),
                    client_id,
                    position: plane_pose(world, v.entity)
                        .map_or(Vec2::ZERO, |(t, _)| t.translation),
                    bytes_per_sec: v.bytes_per_sec(),
                    measured_bytes_per_sec: client_id.map(|id| self.server.bytes_sent_per_sec(id)),
                    rtt_ms: client_id.map(|id| self.server.rtt(id) * 1000.0),
                    visible: v.known.len(),
                    budget_bytes_per_sec: v.budget.bytes_per_sec,
                    pending_spawns: v.pending.len(),
                    bandwidth: v.stats.summary(),
                    detail: v.stats.detail_summary(),
                    congestion_factor: v.congestion.factor(),
                    packet_loss: client_id.map(|id| self.server.packet_loss(id)),
                }
            })
            .collect()
    }

    /// Débit (octets/s) moyen et maximal par spectateur ayant au moins une seconde d'historique.
    #[must_use]
    pub fn bandwidth_per_viewer(&self) -> (f64, u32) {
        let ring = self.ring_len() as u32;
        let rates: Vec<u32> = self
            .viewers
            .values()
            .filter(|v| v.ticks_seen >= ring)
            .map(Viewer::bytes_per_sec)
            .collect();
        if rates.is_empty() {
            return (0.0, 0);
        }
        let sum: u64 = rates.iter().map(|r| u64::from(*r)).sum();
        (
            sum as f64 / rates.len() as f64,
            rates.iter().copied().max().unwrap_or(0),
        )
    }

    fn ring_len(&self) -> usize {
        self.config.tick_rate.round().max(1.0) as usize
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
                            account: None,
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
                if bytes.first() == Some(&crate::protocol::KIND_VOICE_UP) {
                    if let Some(net_id) = self.playing_net_id(client_id) {
                        self.social.voice.push((net_id, bytes[1..].to_vec()));
                    }
                } else if let Ok(frame) = InputFrame::decode(&bytes) {
                    self.on_inputs(client_id, &frame);
                } else if let Some(SlotState::Playing { net_id, .. }) =
                    self.clients.get(&client_id).map(|s| &s.state)
                {
                    let net_id = *net_id;
                    let name = self
                        .viewers
                        .get(&net_id)
                        .map(|v| v.name.clone())
                        .unwrap_or_default();
                    self.events.push(ServerEvent::Suspicious {
                        net_id,
                        name,
                        what: format!("paquet d'entrées illisible ({} octets)", bytes.len()),
                    });
                }
            }
        }
        self.lobby_update(world);
        self.expire_slots();
        self.expire_arrivals(world);
    }

    fn expire_slots(&mut self) {
        let now = Instant::now();
        let mut kick = Vec::new();
        for (id, slot) in &self.clients {
            match slot.state {
                SlotState::AwaitingHello { since } if now - since > HELLO_TIMEOUT => {
                    kick.push(*id);
                }
                SlotState::Rejected { at } | SlotState::Transferred { at } if now >= at => {
                    kick.push(*id);
                }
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
        if matches!(slot.state, SlotState::Queued { .. }) {
            self.lobby.queue.remove(&QueueMember::Remote(client_id));
        }
        if let SlotState::Playing { net_id, token } = slot.state
            && let Some(viewer) = self.viewers.remove(&net_id)
        {
            if let Some(session) = self.sessions.get_mut(&token) {
                if let Some((t, _)) = plane_pose(world, viewer.entity) {
                    session.position = t.translation;
                }
                session.connected = false;
                session.left_at = self.tick;
                name = Some(session.name.clone());
                self.departed.push(PlayerSession {
                    token: token.clone(),
                    name: session.name.clone(),
                    position: session.position,
                    color_index: session.color_index,
                });
            }
            world.despawn(viewer.entity);
            prune_sessions(&mut self.sessions, MAX_SESSIONS);
        }
        self.events.push(ServerEvent::Disconnected {
            client_id,
            name,
            reason: reason.to_owned(),
        });
    }

    fn playing_net_id(&self, client_id: u64) -> Option<u32> {
        match self.clients.get(&client_id).map(|s| &s.state) {
            Some(SlotState::Playing { net_id, .. }) => Some(*net_id),
            _ => None,
        }
    }

    /// Phase 36 : lignes de chat reçues depuis le dernier appel (entité du joueur, texte).
    pub fn drain_chat(&mut self) -> Vec<(u32, String)> {
        std::mem::take(&mut self.social.chat)
    }

    /// Phase 36 : trames de voix reçues depuis le dernier appel (entité du joueur, charge
    /// utile `se_voice` sans l'octet de type).
    pub fn drain_voice(&mut self) -> Vec<(u32, Vec<u8>)> {
        std::mem::take(&mut self.social.voice)
    }

    /// Phase 36 : envoie un message de chat (JSON `se_chat`) à une connexion.
    pub fn send_chat(&mut self, client_id: u64, message: &serde_json::Value) {
        self.send_reliable(
            client_id,
            &ServerMessage::ChatMessage {
                message: message.clone(),
            },
        );
    }

    /// Phase 36 : confie à `se_chat` une ligne de chat acceptée par la modération (phase
    /// 41). Elle est lue au tick suivant par [`NetServer::drain_chat`].
    pub fn queue_chat(&mut self, net_id: u32, text: &str) {
        self.social.chat.push((net_id, text.to_owned()));
    }

    /// Phase 36 : envoie une trame de voix (canal non fiable) à une connexion.
    pub fn send_voice(&mut self, client_id: u64, payload: &[u8]) {
        let mut bytes = Vec::with_capacity(payload.len() + 1);
        bytes.push(crate::protocol::KIND_VOICE_DOWN);
        bytes.extend_from_slice(payload);
        self.server
            .send_message(client_id, CHANNEL_UNRELIABLE, bytes);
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

    /// Envoie l'`Environment` du monde (heure, météo…) à tous les joueurs quand il a changé
    /// (autre chose que l'heure et la neige qui avancent seules) ou toutes les
    /// [`ENVIRONMENT_RESYNC_TICKS`] ticks. À appeler après chaque tick (`step` = durée d'un
    /// tick en secondes). Renvoie `true` si un envoi a eu lieu.
    pub fn sync_environment(&mut self, world: &mut World, step: f32) -> bool {
        let Some(env) = world
            .query::<&se_ecs::Environment>()
            .iter(world)
            .next()
            .copied()
        else {
            self.environment_sent = None;
            return false;
        };
        let due = match &mut self.environment_sent {
            Some((last, ticks)) => {
                *ticks += 1;
                let changed = last.weather != env.weather
                    || last.season != env.season
                    || last.wind != env.wind
                    || last.gusts != env.gusts
                    || last.roughness != env.roughness
                    || last.day_length != env.day_length
                    || (last.snow - env.snow).abs() > 0.1
                    // Heure changée à la main (pas seulement avancée).
                    || {
                        let expected = *ticks as f32 * step * 24.0
                            / last.day_length.max(1e-3);
                        let delta = (env.time_of_day - last.time_of_day - expected).rem_euclid(24.0);
                        last.day_length > 0.0 && delta.min(24.0 - delta) > 0.05
                            || last.day_length <= 0.0 && last.time_of_day != env.time_of_day
                    };
                changed || *ticks >= ENVIRONMENT_RESYNC_TICKS
            }
            None => true,
        };
        if due {
            self.environment_sent = Some((env, 0));
            self.broadcast(&ServerMessage::Environment {
                environment: env,
                tick: self.tick(),
            });
        }
        due
    }

    /// Envoie l'`Environment` actuel du monde à un joueur qui vient d'arriver.
    pub fn send_environment(&mut self, client_id: u64, world: &mut World) {
        if let Some(env) = world
            .query::<&se_ecs::Environment>()
            .iter(world)
            .next()
            .copied()
        {
            let tick = self.tick();
            self.send_reliable(
                client_id,
                &ServerMessage::Environment {
                    environment: env,
                    tick,
                },
            );
        }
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

    /// Envoie des octets bruts à un client, sans vérification : sert uniquement aux tests du
    /// client (simuler un serveur modifié).
    #[doc(hidden)]
    pub fn send_raw(&mut self, client_id: u64, reliable: bool, bytes: Vec<u8>) {
        let channel = if reliable {
            CHANNEL_RELIABLE
        } else {
            CHANNEL_UNRELIABLE
        };
        self.server.send_message(client_id, channel, bytes);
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
        let playing = match self.clients.get(&client_id).map(|s| &s.state) {
            Some(SlotState::AwaitingHello { .. }) => None,
            Some(SlotState::Playing { net_id, .. }) => Some(*net_id),
            _ => return,
        };
        if let Some(net_id) = playing {
            // En jeu : tirs (phase 35), panneau d'admin, chat et signalements (phase 41).
            let name = self
                .viewers
                .get(&net_id)
                .map(|v| v.name.clone())
                .unwrap_or_default();
            let event = match decode_json::<ClientMessage>(bytes, "message") {
                Ok(ClientMessage::Fire {
                    seq,
                    aim,
                    aim_height,
                    render_tick,
                }) => {
                    self.fire_requests.push(FireRequest {
                        shooter: net_id,
                        client_id,
                        seq,
                        aim: Vec2::from(aim),
                        aim_height,
                        render_tick,
                        received_tick: self.tick,
                    });
                    return;
                }
                Ok(ClientMessage::Extension { kind, payload }) => {
                    let size = payload.to_string().len();
                    if kind.is_empty() || kind.len() > 32 || size > MAX_EXTENSION_BYTES {
                        ServerEvent::Suspicious {
                            net_id,
                            name,
                            what: format!(
                                "message de module « {} » refusé ({size} octets, {} au plus)",
                                kind.chars().take(32).collect::<String>(),
                                MAX_EXTENSION_BYTES
                            ),
                        }
                    } else if self
                        .extensions
                        .iter()
                        .filter(|m| m.net_id == net_id)
                        .count()
                        >= MAX_PENDING_EXTENSIONS
                    {
                        ServerEvent::Suspicious {
                            net_id,
                            name,
                            what: format!(
                                "plus de {MAX_PENDING_EXTENSIONS} messages de module en attente"
                            ),
                        }
                    } else {
                        self.extensions.push(ExtensionMessage {
                            net_id,
                            client_id,
                            kind,
                            payload,
                            received_tick: self.tick,
                        });
                        return;
                    }
                }
                Ok(ClientMessage::Admin { token, command }) => ServerEvent::AdminCommand {
                    client_id,
                    net_id,
                    name,
                    token,
                    command: command.chars().take(500).collect(),
                },
                Ok(ClientMessage::Chat { text }) => ServerEvent::Chat {
                    client_id,
                    net_id,
                    name,
                    text: text.chars().take(1000).collect(),
                },
                Ok(ClientMessage::Report { target, reason }) => ServerEvent::Report {
                    net_id,
                    name,
                    target: target.chars().take(64).collect(),
                    reason: reason.chars().take(300).collect(),
                },
                Ok(ClientMessage::Hello { .. }) => ServerEvent::Suspicious {
                    net_id,
                    name,
                    what: "second hello".to_owned(),
                },
                Err(err) => ServerEvent::Suspicious {
                    net_id,
                    name,
                    what: format!("message illisible ({} octets) : {err}", bytes.len()),
                },
            };
            self.events.push(event);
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
            account,
            password,
            mods,
        } = hello
        else {
            self.reject(
                client_id,
                RejectReason::InvalidHello {
                    detail: "premier message attendu : hello".into(),
                },
            );
            return;
        };
        if protocol_version != PROTOCOL_VERSION {
            self.reject(client_id, version_reason(protocol_version));
            return;
        }
        // Nom nettoyé avant tout : un caractère invisible ne contourne pas un bannissement.
        let name = clean_name(&name);
        if let Some(filter) = self.join_filter.as_mut()
            && let Some(message) = filter(&name, session_token.as_deref())
        {
            self.reject(client_id, RejectReason::Banned { message });
            return;
        }
        if let Some(check) = self.mod_check.as_mut()
            && let Some(detail) = check(&mods)
        {
            self.reject(client_id, RejectReason::Mods { detail });
            return;
        }
        self.on_hello(client_id, name, session_token, account, password, world);
    }

    fn alloc_net_id(&mut self) -> u32 {
        let id = self.next_net_id;
        self.next_net_id += 1;
        id
    }

    fn spawn_avatar(
        &mut self,
        world: &mut World,
        name: &str,
        position: Vec2,
        color: [f32; 4],
        client_id: u64,
    ) -> (u32, Entity) {
        let net_id = self.alloc_net_id();
        // Jamais d'arrivée dans un mur ni sous le sol (point décalé, monde qui a changé).
        let mut pose = NetPose::flat(Transform::from_xy(position.x, position.y));
        let mut state = None;
        if let Some(walker) = &mut self.walker {
            let (free, standing) = walker.place(world, pose, self.config.is_3d());
            pose = free;
            state = Some(standing);
        }
        let position = pose.transform.translation;
        let common = (
            Name::new(name),
            Player {
                client_id,
                name: name.to_owned(),
            },
            Replicated,
            NetId(net_id),
            // Les joueurs pilotent le LOD de simulation (phase 99).
            se_core::SimViewer::default(),
            // Voiture détruite : le joueur assis dedans reste en jeu (phase 110).
            se_ecs::KeepWhenParentRemoved,
        );
        let entity = match &self.config.player_model {
            // 3D : modèle posé au sol, teinté de la couleur du joueur. Son animation (marche /
            // repos) est choisie par chaque client d'après le drapeau `FLAG_MOVING`.
            Some(model) => {
                let mut model = Model3d::new(model.clone());
                model.tint = color;
                let plane = Transform::from_xy(position.x, position.y);
                let transform = NetPose {
                    transform: plane,
                    ..pose
                }
                .on_3d(&Transform3d::IDENTITY);
                world.spawn((transform, model, common)).id()
            }
            None => {
                let mut sprite = Sprite::new(self.config.player_sprite.clone());
                sprite.color = color;
                let transform = Transform::from_xy(position.x, position.y);
                world.spawn((transform, sprite, common)).id()
            }
        };
        if let Some(state) = state {
            world.entity_mut(entity).insert(state);
        }
        (net_id, entity)
    }

    /// Nom libre parmi les joueurs présents : « Ana » devient « Ana (2) » si une autre Ana
    /// joue déjà. L'anti-triche, les sanctions et les commandes d'admin désignent un joueur par
    /// son nom : deux joueurs homonymes y seraient confondus.
    fn unique_name(&self, name: String) -> String {
        let taken: std::collections::HashSet<String> = self
            .viewers
            .values()
            .map(|v| v.name.to_lowercase())
            .collect();
        if !taken.contains(&name.to_lowercase()) {
            return name;
        }
        let base: String = name.chars().take(24).collect();
        (2u32..)
            .map(|n| format!("{base} ({n})"))
            .find(|candidate| !taken.contains(&candidate.to_lowercase()))
            .unwrap_or(name)
    }

    fn accept(
        &mut self,
        client_id: u64,
        name: String,
        token: Option<SessionToken>,
        world: &mut World,
    ) {
        // Phase 37 : un compte vérifié retrouve toujours la même session (et sa sauvegarde) ;
        // une clé de compte présentée sans compte vérifié est ignorée.
        let account = self.clients.get(&client_id).and_then(|s| s.account.clone());
        let token = match &account {
            Some(a) => Some(a.session_key()),
            None => token.filter(|t| !t.starts_with("account:")),
        };
        let name = clean_name(&name);
        let name = if name.is_empty() {
            format!("Joueur {client_id}")
        } else {
            name
        };
        let name = self.unique_name(name);
        // Phase 34 : joueur transféré depuis un autre shard (son avatar existe déjà ici).
        if let Some(t) = &token
            && self.arrivals.contains_key(t)
        {
            self.accept_arrival(client_id, t.clone(), world);
            return;
        }
        // Jeton inconnu en mémoire (serveur redémarré) : la base de données le connaît peut-être.
        if let Some(t) = &token
            && !self.sessions.contains_key(t)
            && let Some(loader) = self.session_loader.as_mut()
            && let Some(stored) = loader(t)
        {
            self.next_color = self.next_color.max(stored.color_index.saturating_add(1));
            self.sessions.insert(
                t.clone(),
                Session {
                    name: stored.name,
                    position: stored.position,
                    color_index: stored.color_index,
                    connected: false,
                    left_at: 0,
                },
            );
        }
        let resumable = token
            .clone()
            .filter(|t| self.sessions.get(t).is_some_and(|s| !s.connected));
        let resumed = resumable.is_some();
        // Phase 37 : un compte vérifié garde sa clé de session même à la première connexion.
        let token = resumable
            .or_else(|| account.as_ref().and(token))
            .unwrap_or_else(new_token);
        let spawn = self.config.spawn;
        let next_color = &mut self.next_color;
        let session = self.sessions.entry(token.clone()).or_insert_with(|| {
            let index = *next_color;
            *next_color += 1;
            Session {
                name: name.clone(),
                position: spawn_point(spawn, index),
                color_index: index,
                connected: false,
                left_at: 0,
            }
        });
        session.connected = true;
        session.name = name.clone();
        if resumed && self.config.respawn_mode == RespawnMode::Spawn {
            session.position = spawn_point(spawn, session.color_index);
        }
        let (position, color) = (session.position, player_color(session.color_index));
        let (net_id, entity) = self.spawn_avatar(world, &name, position, color, client_id);
        let ring = self.ring_len();
        self.viewers.insert(
            net_id,
            Viewer::new(
                entity,
                name.clone(),
                ViewerKind::Remote { client_id },
                ring,
                self.config.client_budget_bytes_per_sec,
            ),
        );
        if let Some(slot) = self.clients.get_mut(&client_id) {
            slot.state = SlotState::Playing {
                net_id,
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
            walk_clip: self.config.is_3d().then(|| self.config.walk_clip.clone()),
            idle_clip: self.config.is_3d().then(|| self.config.idle_clip.clone()),
            character: self.walker.as_ref().map(|w| w.config()),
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
        let Some(SlotState::Playing { net_id, .. }) =
            self.clients.get(&client_id).map(|s| &s.state)
        else {
            return;
        };
        *self.input_counts.entry(*net_id).or_default() += 1;
        let Some(viewer) = self.viewers.get_mut(net_id) else {
            return;
        };
        for (i, input) in frame.inputs.iter().enumerate() {
            let seq = frame.first_seq.wrapping_add(i as u32);
            if seq > viewer.last_applied {
                viewer.inputs.entry(seq).or_insert(*input);
            }
        }
        while viewer.inputs.len() > MAX_QUEUED_INPUTS {
            viewer.inputs.pop_first();
        }
    }

    /// Donne tout de suite un `NetId` aux entités `Replicated` qui n'en ont pas (ex. la scène
    /// chargée au démarrage), pour qu'elles gardent un ordre d'affichage antérieur aux joueurs.
    pub fn assign_net_ids(&mut self, world: &mut World) {
        let mut query = world.query_filtered::<Entity, (
            bevy_ecs::query::With<Replicated>,
            bevy_ecs::query::Without<NetId>,
        )>();
        let mut entities: Vec<Entity> = query.iter(world).collect();
        entities.sort_unstable_by_key(|e| e.index_u32());
        for entity in entities {
            let id = self.alloc_net_id();
            world.entity_mut(entity).insert(NetId(id));
        }
    }

    /// Ajoute `count` bots répartis au hasard dans la zone `bot_area` autour du point
    /// d'apparition. Renvoie leurs identifiants d'entité.
    pub fn spawn_bots(&mut self, world: &mut World, count: usize) -> Vec<u32> {
        let center = self.config.spawn;
        let half = self.config.bot_area.abs();
        let ring = self.ring_len();
        let mut ids = Vec::with_capacity(count);
        for _ in 0..count {
            self.next_bot += 1;
            let index = self.next_bot;
            let mut brain = BotBrain::new(index, center - half, center + half);
            let position = brain.random_position();
            let name = format!("bot_{index:04}");
            let color = [0.75, 0.75, 0.8, 1.0];
            let (net_id, entity) = self.spawn_avatar(world, &name, position, color, 0);
            world.entity_mut(entity).insert(Bot);
            self.viewers.insert(
                net_id,
                Viewer::new(
                    entity,
                    name,
                    ViewerKind::Bot { brain },
                    ring,
                    self.config.client_budget_bytes_per_sec,
                ),
            );
            ids.push(net_id);
        }
        ids
    }

    /// Phase 43 : donne un but à un bot (piloté par une IA via MCP), ou le rend à la marche au
    /// hasard avec `None`. Renvoie le nom du bot.
    ///
    /// # Errors
    /// Message lisible si `net_id` n'est pas un bot, avec les bots existants.
    pub fn set_bot_goal(&mut self, net_id: u32, goal: Option<Vec2>) -> Result<String, String> {
        match self.viewers.get_mut(&net_id) {
            Some(Viewer {
                kind: ViewerKind::Bot { brain },
                name,
                ..
            }) => {
                brain.set_goal(goal);
                Ok(name.clone())
            }
            _ => {
                let mut bots: Vec<u32> = self
                    .viewers
                    .iter()
                    .filter(|(_, v)| matches!(v.kind, ViewerKind::Bot { .. }))
                    .map(|(id, _)| *id)
                    .collect();
                bots.sort_unstable();
                let shown: Vec<String> = bots.iter().take(20).map(u32::to_string).collect();
                Err(format!(
                    "bot {net_id} introuvable ; bots existants ({}) : {}{}",
                    bots.len(),
                    if shown.is_empty() {
                        "aucun (spawn_bots d'abord)".to_owned()
                    } else {
                        shown.join(", ")
                    },
                    if bots.len() > 20 { "…" } else { "" }
                ))
            }
        }
    }

    /// But actuel d'un bot (`None` : marche au hasard ou pas un bot).
    #[must_use]
    pub fn bot_goal(&self, net_id: u32) -> Option<Vec2> {
        match self.viewers.get(&net_id).map(|v| &v.kind) {
            Some(ViewerKind::Bot { brain }) => brain.goal(),
            _ => None,
        }
    }

    /// Branche le filtre d'entrée (bans, phase 39), appelé à chaque `hello` valide.
    pub fn set_join_filter(&mut self, filter: JoinFilter) {
        self.join_filter = Some(filter);
    }

    /// Phase 88 : vérifie les mods annoncés dans `hello` (mods imposés, liste blanche des
    /// mods client, partie classée) ; un refus envoie `Mods` avec le détail.
    pub fn set_mod_check(&mut self, check: ModCheck) {
        self.mod_check = Some(check);
    }

    /// Joueurs et bots en jeu (administration).
    #[must_use]
    pub fn viewers_info(&self) -> Vec<ViewerInfo> {
        self.viewers
            .keys()
            .filter_map(|id| self.viewer_info(*id))
            .collect()
    }

    /// Un joueur ou bot en jeu.
    #[must_use]
    pub fn viewer_info(&self, net_id: u32) -> Option<ViewerInfo> {
        let viewer = self.viewers.get(&net_id)?;
        let (bot, client_id) = match viewer.kind {
            ViewerKind::Remote { client_id } => (false, Some(client_id)),
            ViewerKind::Bot { .. } => (true, None),
        };
        let token = client_id.and_then(|id| match &self.clients.get(&id)?.state {
            SlotState::Playing { token, .. } => Some(token.clone()),
            _ => None,
        });
        Some(ViewerInfo {
            net_id,
            entity: viewer.entity,
            name: viewer.name.clone(),
            bot,
            client_id,
            token,
        })
    }

    /// Envoie un message à afficher à un joueur (sans effet pour un bot). Renvoie `true`
    /// si un vrai client l'a reçu.
    pub fn notify(&mut self, net_id: u32, kind: NoticeKind, message: &str) -> bool {
        let Some(ViewerKind::Remote { client_id }) = self.viewers.get(&net_id).map(|v| &v.kind)
        else {
            return false;
        };
        let client_id = *client_id;
        self.send_reliable(
            client_id,
            &ServerMessage::Notice {
                kind,
                message: message.to_owned(),
            },
        );
        true
    }

    /// `true` si le serveur tourne en mode sécurisé (chiffré, jetons obligatoires).
    #[must_use]
    pub fn is_secure(&self) -> bool {
        self.secure_key.is_some()
    }

    /// Émet un jeton de connexion pour un client (mode sécurisé) : à remettre au client par
    /// un canal sûr (service de connexion, Steam…), valable [`CONNECT_TOKEN_SECONDS`] s.
    /// Il contient les clés de chiffrement de la session, signées par la clé du serveur.
    ///
    /// # Errors
    /// Serveur non sécurisé, génération impossible.
    pub fn issue_connect_token(&self, client_id: u64) -> Result<Vec<u8>, NetError> {
        self.connect_token(client_id, 0, self.public_addresses.clone())
    }

    /// Jeton de connexion d'un joueur **navigateur** (phase 38, mode sécurisé) pour la socket
    /// web `kind`. `address` : l'adresse que joindra la page (ex. l'IP publique), placée en
    /// premier ; elle doit être une des adresses de la socket. `None` : la première.
    ///
    /// # Errors
    /// Serveur non sécurisé, socket web `kind` fermée (avec les transports ouverts),
    /// adresse inconnue (avec les adresses possibles).
    pub fn issue_web_connect_token(
        &self,
        client_id: u64,
        kind: WebTransportKind,
        address: Option<SocketAddr>,
    ) -> Result<Vec<u8>, NetError> {
        let Some((socket, addresses)) = self.web.socket(kind) else {
            let open: Vec<&str> = self.web.sockets.iter().map(|(k, _, _)| k.name()).collect();
            return Err(NetError::Config {
                path: "[web]".into(),
                reason: format!(
                    "pas de socket {} ouverte (ouvertes : {})",
                    kind.name(),
                    if open.is_empty() {
                        "aucune, ajouter la section [web] au .seserver".to_owned()
                    } else {
                        open.join(", ")
                    }
                ),
            });
        };
        let mut ordered = addresses.to_vec();
        if let Some(address) = address {
            let Some(i) = ordered.iter().position(|a| *a == address) else {
                let known: Vec<String> = ordered.iter().map(ToString::to_string).collect();
                return Err(NetError::Config {
                    path: "[web]".into(),
                    reason: format!(
                        "adresse {address} inconnue pour {} (possibles : {} ; en ajouter avec                          `public_addresses`)",
                        kind.name(),
                        known.join(", ")
                    ),
                });
            };
            let first = ordered.remove(i);
            ordered.insert(0, first);
        }
        self.connect_token(client_id, socket, ordered)
    }

    fn connect_token(
        &self,
        client_id: u64,
        socket_id: u8,
        addresses: Vec<SocketAddr>,
    ) -> Result<Vec<u8>, NetError> {
        let Some(key) = &self.secure_key else {
            return Err(NetError::Transport(
                "serveur non sécurisé : pas besoin de jeton (mettre `secure = true`)".to_owned(),
            ));
        };
        let token = renet2_netcode::ConnectToken::generate(
            now_since_epoch(),
            NETCODE_PROTOCOL_ID,
            CONNECT_TOKEN_SECONDS,
            client_id,
            15,
            socket_id,
            addresses,
            None,
            key,
        )
        .map_err(NetError::transport)?;
        let mut bytes = Vec::new();
        token.write(&mut bytes).map_err(NetError::transport)?;
        Ok(bytes)
    }

    /// Oublie la session d'un jeton (effacement RGPD, phase 41) : le joueur ne pourra plus
    /// la reprendre et elle ne sera pas sauvegardée à sa déconnexion. Renvoie `true` si
    /// elle existait.
    pub fn forget_session(&mut self, token: &str) -> bool {
        self.departed.retain(|s| s.token != token);
        self.sessions.remove(token).is_some()
    }

    /// Diffuse un message du chat accepté par la modération (phase 41). Renvoie le nombre
    /// de destinataires.
    pub fn broadcast_chat(&mut self, from: &str, text: &str) -> usize {
        self.broadcast(&ServerMessage::Chat {
            from: from.to_owned(),
            text: text.to_owned(),
        })
    }

    /// Paquets d'entrées reçus par joueur depuis le dernier appel (anti-triche : rafales).
    pub fn take_input_counts(&mut self) -> Vec<(u32, String, u32)> {
        let counts = std::mem::take(&mut self.input_counts);
        counts
            .into_iter()
            .filter_map(|(net_id, n)| Some((net_id, self.viewers.get(&net_id)?.name.clone(), n)))
            .collect()
    }

    /// Trajet que le monde a imposé à l'avatar depuis le dernier appel : porté par un train,
    /// bousculé par un véhicule, en chute. L'anti-triche ne le compte pas comme de la vitesse.
    pub fn take_carried(&mut self, net_id: u32) -> Vec3 {
        self.viewers
            .get_mut(&net_id)
            .map(|v| std::mem::take(&mut v.carried))
            .unwrap_or_default()
    }

    /// À appeler juste avant la logique du jeu, avec [`Self::end_logic`] juste après : ce que
    /// les scripts, la physique ou l'IA (MCP) déplacent entre les deux est décidé par le serveur, donc
    /// compté dans [`Self::take_carried`].
    pub fn begin_logic(&mut self, world: &World) {
        for viewer in self.viewers.values_mut() {
            viewer.before_logic = place_in(world, viewer.entity);
        }
    }

    /// Voir [`Self::begin_logic`].
    pub fn end_logic(&mut self, world: &World) {
        for viewer in self.viewers.values_mut() {
            if let Some(before) = viewer.before_logic.take()
                && let Some(after) = place_in(world, viewer.entity)
            {
                viewer.carried += after - before;
            }
        }
    }

    /// Annonce à tous les joueurs en jeu. Renvoie le nombre de destinataires.
    pub fn announce(&mut self, message: &str) -> usize {
        self.broadcast(&ServerMessage::Notice {
            kind: NoticeKind::Announce,
            message: message.to_owned(),
        })
    }

    /// Retire un joueur du jeu (kick, ban) : un bot disparaît tout de suite ; un vrai
    /// joueur reçoit `message` puis sa connexion est coupée ~0,5 s plus tard (sa session
    /// est sauvegardée comme pour une déconnexion normale). Renvoie le nom retiré.
    pub fn remove_viewer(
        &mut self,
        world: &mut World,
        net_id: u32,
        kind: NoticeKind,
        message: &str,
    ) -> Option<String> {
        let viewer = self.viewers.get(&net_id)?;
        let name = viewer.name.clone();
        match viewer.kind {
            ViewerKind::Bot { .. } => {
                if let Some(v) = self.viewers.remove(&net_id) {
                    world.despawn(v.entity);
                }
            }
            ViewerKind::Remote { client_id } => {
                self.notify(net_id, kind, message);
                self.transport.send_packets(&mut self.server);
                // `on_disconnect` (événement renet) fera le ménage habituel.
                self.server.disconnect(client_id);
            }
        }
        Some(name)
    }

    /// Retire `count` bots (les plus récents), ou tous si `None`. Renvoie le nombre retiré.
    pub fn kick_bots(&mut self, world: &mut World, count: Option<usize>) -> usize {
        let mut bots: Vec<u32> = self
            .viewers
            .iter()
            .filter(|(_, v)| matches!(v.kind, ViewerKind::Bot { .. }))
            .map(|(id, _)| *id)
            .collect();
        bots.reverse();
        let take = count.unwrap_or(bots.len()).min(bots.len());
        for net_id in &bots[..take] {
            if let Some(viewer) = self.viewers.remove(net_id) {
                world.despawn(viewer.entity);
            }
        }
        take
    }

    /// Applique les entrées en attente : une par joueur et par tick (deux en cas de retard),
    /// et fait marcher les bots.
    ///
    /// Les entrées sont appliquées dans l'ordre de leur numéro ; une entrée perdue (trou
    /// dans la suite) est sautée dès qu'une plus récente est disponible.
    pub fn apply_inputs(&mut self, world: &mut World, dt: f32) {
        let speed = self.config.player_speed;
        let three_d = self.config.is_3d();
        let mut moves = std::mem::take(&mut self.moves);
        moves.clear();
        for viewer in self.viewers.values_mut() {
            let Some(pose) = pose_in(world, viewer.entity) else {
                continue;
            };
            let state = world.get::<WalkState>(viewer.entity).copied();
            viewer.check_fall(Some(pose));
            let mut walk = WalkMove {
                avatar: viewer.entity,
                pose,
                state: state.unwrap_or_default(),
                inputs: [MoveInput::default(); 2],
                count: 0,
                carried: Vec3::ZERO,
            };
            // Conduit par une animation ou un script (phase 125) : ne marche pas.
            let locked = world.get::<se_ecs::MoveLock>(viewer.entity).is_some();
            match &mut viewer.kind {
                ViewerKind::Remote { .. } => {
                    let count = if viewer.inputs.len() > INPUT_BACKLOG {
                        2
                    } else {
                        1
                    };
                    for _ in 0..count {
                        let Some((seq, input)) = viewer.inputs.pop_first() else {
                            // Plus d'entrée depuis un moment : le personnage finit sa chute au
                            // lieu de rester en l'air.
                            viewer.starved = viewer.starved.saturating_add(1);
                            if viewer.starved > STARVED_TICKS
                                && walk.count == 0
                                && !locked
                                && !walk.state.grounded
                            {
                                walk.count = 1;
                                viewer.fall.get_or_insert(UnaskedFall {
                                    pose,
                                    state: walk.state,
                                    reached: pose,
                                });
                            }
                            break;
                        };
                        if let Some(fall) = viewer.forgiven() {
                            walk.pose = fall.pose;
                            walk.state = fall.state;
                        }
                        viewer.fall = None;
                        viewer.starved = 0;
                        viewer.last_applied = seq;
                        if let Some(hook) = self.control_hook.as_mut()
                            && hook.apply_input(world, viewer.entity, input, dt)
                        {
                            // Entrée consommée (conduite) : l'avatar a pu être déplacé par le
                            // crochet (descente du véhicule), on repart de sa pose réelle.
                            walk.count = 0;
                            walk.state = WalkState::default();
                            if let Some(now) = pose_in(world, viewer.entity) {
                                walk.pose = now;
                            }
                            if state != Some(walk.state) {
                                world.entity_mut(viewer.entity).insert(walk.state);
                            }
                            continue;
                        }
                        if locked {
                            continue;
                        }
                        walk.inputs[walk.count] = input;
                        walk.count += 1;
                    }
                }
                ViewerKind::Bot { .. } if locked => {}
                ViewerKind::Bot { brain } => {
                    walk.inputs[0] = brain.next_input(pose.transform.translation);
                    walk.count = 1;
                }
            }
            if walk.count > 0 {
                moves.push(walk);
            }
        }
        self.walk(world, &mut moves, dt, speed, three_d);
        // Les marches suivent l'ordre des spectateurs.
        let mut walks = moves.iter().peekable();
        for viewer in self.viewers.values_mut() {
            if let Some(walk) = walks.next_if(|w| w.avatar == viewer.entity) {
                viewer.carried += walk.carried;
            }
            if let Some(fall) = &mut viewer.fall
                && let Some(pose) = pose_in(world, viewer.entity)
            {
                fall.reached = pose;
            }
        }
        moves.clear();
        self.moves = moves;
    }

    /// Fait marcher les avatars et écrit leur nouvelle pose.
    fn walk(
        &mut self,
        world: &mut World,
        moves: &mut [WalkMove],
        dt: f32,
        speed: f32,
        three_d: bool,
    ) {
        if moves.is_empty() {
            return;
        }
        if let Some(walker) = &mut self.walker {
            walker.walk(world, moves, dt, speed);
        } else {
            for walk in &mut *moves {
                for input in &walk.inputs[..walk.count] {
                    if three_d {
                        walk.pose = walk_freely(walk.pose, *input, dt, speed);
                    } else {
                        walk.pose.transform = apply_input(walk.pose.transform, *input, dt, speed);
                    }
                }
            }
        }
        for walk in moves {
            if pose_in(world, walk.avatar) != Some(walk.pose) {
                set_pose(world, walk.avatar, &walk.pose);
            }
            if self.walker.is_some() && world.get::<WalkState>(walk.avatar) != Some(&walk.state) {
                match world.get_mut::<WalkState>(walk.avatar) {
                    Some(mut state) => *state = walk.state,
                    None => {
                        world.entity_mut(walk.avatar).insert(walk.state);
                    }
                }
            }
        }
    }

    /// Réplique l'état vers les clients (et les bots) puis envoie les paquets.
    pub fn send(&mut self, world: &mut World, registry: &ComponentRegistry) {
        self.tick = self.tick.wrapping_add(1);
        // Message dont aucun module ne veut (module absent, client modifié) : oublié, sinon il
        // resterait en mémoire pour toujours.
        let (now, keep) = (self.tick, self.ring_len() as u32);
        self.extensions
            .retain(|m| now.wrapping_sub(m.received_tick) <= keep);
        let changes = self.track_entities(world, registry);
        self.grid.clear();
        for (net_id, t) in &self.tracked {
            self.grid.insert(*net_id, t.anchor);
        }
        let mut spawn_cache: HashMap<u32, Vec<u8>> = HashMap::new();
        let mut total = 0;
        let ring = self.ring_len();
        let tick = self.tick;
        let viewer_ids: Vec<u32> = self.viewers.keys().copied().collect();
        for viewer_id in viewer_ids {
            let Some(mut viewer) = self.viewers.remove(&viewer_id) else {
                continue;
            };
            let bytes = self.replicate_to(
                viewer_id,
                &mut viewer,
                &changes,
                world,
                registry,
                &mut spawn_cache,
            );
            viewer.bytes[tick as usize % ring] = bytes as u32;
            viewer.ticks_seen = viewer.ticks_seen.saturating_add(1);
            total += bytes;
            self.viewers.insert(viewer_id, viewer);
        }
        self.bytes_sent_last_tick = total;
        self.transport.send_packets(&mut self.server);
    }

    /// Prépare (et envoie aux vrais clients) la réplication d'un spectateur. Renvoie les
    /// octets du tick, surcoût des paquets compris.
    fn replicate_to(
        &mut self,
        viewer_id: u32,
        viewer: &mut Viewer,
        changes: &Changes,
        world: &World,
        registry: &ComponentRegistry,
        spawn_cache: &mut HashMap<u32, Vec<u8>>,
    ) -> usize {
        let Some(me) = self.tracked.get(&viewer_id) else {
            return 0;
        };
        viewer.check_fall(pose_in(world, viewer.entity));
        let (my_position, my_rotation, my_layer) = (me.position, me.rotation, me.layer);
        if viewer.layer != my_layer {
            // Changement de couche : zone d'intérêt recalculée entièrement.
            viewer.layer = my_layer;
            viewer.cell = None;
        }
        // Entité pilotée (véhicule, phase 30) : état complet pour la prédiction, et pas de
        // doublon quantifié dans les entités de l'instantané.
        let control = match (&viewer.kind, self.control_hook.as_mut()) {
            (ViewerKind::Remote { .. }, Some(hook)) => hook
                .control_state(world, viewer.entity)
                .or_else(|| walking_state(world, viewer_id, viewer)),
            (ViewerKind::Remote { .. }, None) => walking_state(world, viewer_id, viewer),
            _ => None,
        };
        let cell = self.grid.cell_of(my_position);
        let second = world.get::<AlsoSees>(viewer.entity).map(|s| {
            let at = NetPose::from_3d(&Transform3d::at(s.0));
            self.grid.cell_of(at.transform.translation)
        });
        if viewer.second != second {
            viewer.second = second;
            viewer.cell = None;
        }
        // Du plus proche des deux points de vue.
        let away = |other: Cell| {
            let near = AoiGrid::cell_distance(other, cell);
            second.map_or(near, |s| near.min(AoiGrid::cell_distance(other, s)))
        };
        let origin = self.grid.cell_center(cell);
        let mut reliable: Vec<Vec<u8>> = Vec::new();
        let despawn = |net_id: u32| encode_json(&ServerMessage::Despawn { net_id });

        // Zone d'intérêt, incrémentale : rescan complet seulement si le spectateur change de
        // cellule ; sinon on ne regarde que les entités qui ont changé de cellule ce tick.
        for net_id in &changes.removed {
            if viewer.known.remove(net_id).is_some() {
                reliable.push(despawn(*net_id));
            }
            viewer.pending.retain(|id| id != net_id);
        }
        let mut entering: Vec<u32> = Vec::new();
        if viewer.cell == Some(cell) {
            for (net_id, entity_cell) in &changes.moved {
                let everywhere = self.tracked.get(net_id).is_some_and(|t| t.everywhere);
                let distance = if everywhere { 0 } else { away(*entity_cell) };
                let other_layer = self
                    .tracked
                    .get(net_id)
                    .is_some_and(|t| t.layer != my_layer);
                if viewer.known.contains_key(net_id) {
                    if (distance > LEAVE_RADIUS || other_layer) && *net_id != viewer_id {
                        viewer.known.remove(net_id);
                        reliable.push(despawn(*net_id));
                    }
                } else if (distance <= ENTER_RADIUS && !other_layer) || *net_id == viewer_id {
                    entering.push(*net_id);
                }
            }
        } else {
            let tracked = &self.tracked;
            viewer.known.retain(|net_id, _| {
                let keep = tracked.get(net_id).is_some_and(|t| {
                    *net_id == viewer_id
                        || ((t.everywhere || away(t.cell) <= LEAVE_RADIUS) && t.layer == my_layer)
                });
                if !keep {
                    reliable.push(despawn(*net_id));
                }
                keep
            });
            viewer.pending.retain(|net_id| {
                tracked
                    .get(net_id)
                    .is_some_and(|t| t.everywhere || away(t.cell) <= LEAVE_RADIUS)
            });
            entering.extend(
                tracked
                    .iter()
                    .filter(|(id, t)| {
                        t.everywhere && t.layer == my_layer && !viewer.known.contains_key(id)
                    })
                    .map(|(id, _)| *id),
            );
            entering.extend(
                std::iter::once(cell)
                    .chain(second)
                    .flat_map(|c| self.grid.around(c, ENTER_RADIUS))
                    .map(|(id, _)| id)
                    .filter(|id| !viewer.known.contains_key(id))
                    .filter(|id| tracked.get(id).is_some_and(|t| t.layer == my_layer)),
            );
            if !viewer.known.contains_key(&viewer_id) {
                entering.push(viewer_id);
            }
            viewer.cell = Some(cell);
        }
        entering.sort_unstable();
        entering.dedup();
        let optimized = !self.legacy;
        let per_tick = if optimized {
            // Phase 100 : contrôle de congestion d'après les pertes mesurées par renet2.
            let factor = match viewer.kind {
                ViewerKind::Remote { client_id } => {
                    let loss = self.server.packet_loss(client_id);
                    viewer
                        .congestion
                        .observe(loss, ring_ticks(self.config.tick_rate))
                }
                ViewerKind::Bot { .. } => 1.0,
            };
            viewer.budget.refill_scaled(self.config.tick_rate, factor);
            f64::from(viewer.budget.bytes_per_sec) * f64::from(factor) / self.config.tick_rate
        } else {
            f64::MAX
        };
        let control_len = control.as_ref().map_or(0, |c| {
            c.data.len().min(crate::protocol::CONTROL_STATE_MAX) + 7
        });
        let far = self
            .tracked
            .get(&viewer_id)
            .is_some_and(|t| t.fine != Vec3::ZERO);
        let header = DELTA_HEADER_BYTES + if far { OWN_FINE_BYTES } else { 0 };
        let fixed = PACKET_OVERHEAD + header + control_len;
        if optimized {
            // Phase 35 : les apparitions attendent leur tour (les plus proches d'abord) au
            // lieu d'arriver toutes d'un coup ; seul le joueur local apparaît tout de suite.
            for net_id in entering.drain(..) {
                if net_id == viewer_id {
                    viewer.pending.insert(0, net_id);
                } else if !viewer.pending.contains(&net_id) {
                    viewer.pending.push(net_id);
                }
            }
            // Beaucoup d'apparitions en retard (arrivée dans une foule) : elles passent avant
            // les mises à jour d'entités que le client ne connaît pas encore.
            let share = if viewer.pending.len() > 100 {
                0.75
            } else {
                0.25
            };
            viewer.spawns.refill(
                &mut viewer.budget,
                per_tick - fixed as f64,
                share,
                !viewer.pending.is_empty(),
            );
            entering = self.pick_spawns(viewer_id, viewer, my_position, cell);
        }
        // Phase 110 : une voiture apparaît avec ses roues et ses phares, dans le même lot.
        let entering = self.links.with_family(entering, |id| {
            !viewer.known.contains_key(&id)
                && self.tracked.get(&id).is_some_and(|t| t.layer == my_layer)
        });
        if !self.links.parent.is_empty() {
            viewer.pending.retain(|id| !entering.contains(id));
        }
        let (mut spawned, mut spawned_raw) = (0usize, 0usize);
        for net_id in entering {
            let Some(t) = self.tracked.get(&net_id) else {
                continue;
            };
            let message = spawn_cache.entry(net_id).or_insert_with(|| {
                encode_json(&ServerMessage::Spawn {
                    net_id,
                    components: self.replication.serialize(world, registry, t.entity, true),
                })
            });
            spawned += 1;
            spawned_raw += message.len();
            reliable.push(message.clone());
            // L'apparition porte l'état actuel : les mises à jour retenues sont caduques.
            viewer.held.remove(&net_id);
            viewer.known.insert(
                net_id,
                Known {
                    sent: None,
                    redundant: 0,
                    priority: 0.0,
                    fields_left: [0; 4],
                },
            );
        }
        let tick = self.tick;
        // Entités sorties de la vue : leurs mises à jour retenues ne partiront plus.
        viewer.held.retain(|id, _| viewer.known.contains_key(id));
        let mut detail = TickDetail::default();
        let three_d = self.dimension == SNAPSHOT_DIMENSION_3D;
        let view = if three_d {
            ViewPoint::facing_yaw(my_position, my_rotation)
        } else {
            ViewPoint::top_down(my_position)
        };
        for (net_id, change) in &changes.updated {
            if !viewer.known.contains_key(net_id) {
                continue;
            }
            if !optimized {
                reliable.push(encode_json(&ServerMessage::Update {
                    net_id: *net_id,
                    components: change.all.clone(),
                }));
                continue;
            }
            detail.patch_saved_bytes += change.saved as u32;
            // Phase 100 : une entité ni proche ni visible attend un peu pour que ses mises à
            // jour partent avec d'autres (un lot zstd au lieu de plusieurs petits messages).
            let urgent = self.tracked.get(net_id).is_none_or(|t| {
                matches!(
                    view.classify(t.position, t.audible),
                    InterestLayer::Near | InterestLayer::Visible
                )
            });
            let held = viewer.held.entry(*net_id).or_insert_with(|| HeldUpdate {
                since: tick,
                ..HeldUpdate::default()
            });
            held.merge(change);
            if !urgent {
                detail.held_updates += 1;
            } else if let Some(held) = viewer.held.remove(net_id) {
                held.messages(*net_id, &mut reliable);
            }
        }
        if optimized && !viewer.held.is_empty() {
            // Les retenues partent avec le lot du tick s'il y en a un, sinon au plus tard
            // après MAX_HOLD_TICKS.
            let flush_all = !reliable.is_empty();
            let due: Vec<u32> = viewer
                .held
                .iter()
                .filter(|(_, h)| flush_all || tick.wrapping_sub(h.since) >= MAX_HOLD_TICKS)
                .map(|(id, _)| *id)
                .collect();
            for id in due {
                if let Some(held) = viewer.held.remove(&id) {
                    held.messages(id, &mut reliable);
                }
            }
        }
        detail.reliable_messages = reliable.len() as u32;
        if let (Some(capture), ViewerKind::Remote { .. }) = (self.capture.as_mut(), &viewer.kind) {
            for m in &reliable {
                if capture.len() < MAX_CAPTURE {
                    capture.insert(m.clone());
                }
            }
        }

        // Messages fiables : un lot compressé (phase 35) ou un message par entité (phase 9).
        let mut reliable_out: Vec<Vec<u8>> = Vec::new();
        let (mut raw_bytes, mut wire_bytes) = (0usize, 0usize);
        if optimized && !reliable.is_empty() {
            let (batch, raw) = self.codec.pack_reliable(&reliable);
            raw_bytes += raw;
            wire_bytes += batch.len();
            reliable_out.push(batch);
        } else {
            let n: usize = reliable.iter().map(Vec::len).sum();
            raw_bytes += n;
            wire_bytes += n;
            reliable_out = reliable;
        }
        detail.reliable_bytes = wire_bytes as u32;
        // Part du lot due aux apparitions : payée par leur compte.
        let spawned_bytes = wire_bytes * spawned_raw / raw_bytes.max(1);
        if optimized {
            viewer.spawns.spend(spawned, spawned_bytes);
        }

        let (snapshot, snapshot_raw, entity_count, entity_bytes) = if optimized {
            let available = viewer
                .budget
                .available()
                .saturating_sub(wire_bytes - spawned_bytes + fixed)
                .max(viewer.budget.moves_floor(self.config.tick_rate));
            self.delta_snapshot(
                viewer_id,
                viewer,
                &view,
                origin,
                control,
                available,
                &mut detail,
            )
        } else {
            self.legacy_snapshot(viewer_id, viewer, my_position, my_rotation, origin, control)
        };
        raw_bytes += snapshot_raw + PACKET_OVERHEAD;
        wire_bytes += snapshot.len() + PACKET_OVERHEAD;
        detail.snapshot_bytes = (snapshot.len() + PACKET_OVERHEAD) as u32;
        if optimized {
            viewer.budget.spend(wire_bytes - spawned_bytes);
        }
        viewer
            .stats
            .record(self.tick, raw_bytes, wire_bytes, entity_count, entity_bytes);
        viewer.stats.record_detail(self.tick, detail);
        if let ViewerKind::Remote { client_id } = viewer.kind {
            for message in reliable_out {
                self.server
                    .send_message(client_id, CHANNEL_RELIABLE, message);
            }
            self.server
                .send_message(client_id, CHANNEL_UNRELIABLE, snapshot);
        }
        wire_bytes
    }

    /// Phase 35 : choisit les apparitions en attente qui tiennent dans le budget (les plus
    /// proches d'abord). Le reste attend les ticks suivants.
    fn pick_spawns(
        &self,
        viewer_id: u32,
        viewer: &mut Viewer,
        my_position: Vec2,
        cell: Cell,
    ) -> Vec<u32> {
        if viewer.pending.is_empty() {
            return Vec::new();
        }
        let tracked = &self.tracked;
        let known = &viewer.known;
        let second = viewer.second;
        viewer.pending.retain(|id| {
            !known.contains_key(id)
                && tracked.get(id).is_some_and(|t| {
                    *id == viewer_id
                        || t.everywhere
                        || AoiGrid::cell_distance(t.cell, cell) <= LEAVE_RADIUS
                        || second.is_some_and(|s| AoiGrid::cell_distance(t.cell, s) <= LEAVE_RADIUS)
                })
        });
        let mut by_distance: Vec<(f32, u32)> = viewer
            .pending
            .iter()
            .filter_map(|id| {
                let t = tracked.get(id)?;
                let d = if *id == viewer_id {
                    -1.0
                } else if t.everywhere {
                    -0.5
                } else {
                    t.position.distance(my_position)
                };
                Some((d, *id))
            })
            .collect();
        let order = |a: &(f32, u32), b: &(f32, u32)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        // Le joueur lui-même n'attend jamais.
        let myself = usize::from(by_distance.iter().any(|(_, id)| *id == viewer_id));
        let count = viewer.spawns.allowed().max(myself);
        if by_distance.len() > count {
            by_distance.select_nth_unstable_by(count, order);
            by_distance.truncate(count);
        }
        by_distance.sort_by(order);
        let chosen: Vec<u32> = by_distance.into_iter().map(|(_, id)| id).collect();
        viewer.pending.retain(|id| !chosen.contains(id));
        chosen
    }

    /// Phase 100 : instantané à delta par champ (2D et 3D), sous le budget du client.
    ///
    /// Pour chaque entité connue : champs modifiés depuis le dernier envoi (répétés 3 fois),
    /// couche d'intérêt (cadence et poids), priorité accumulée ; puis les plus prioritaires
    /// qui tiennent dans le budget. Renvoie `(paquet, octets avant compression, entités,
    /// octets des entités)`.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn delta_snapshot(
        &mut self,
        viewer_id: u32,
        viewer: &mut Viewer,
        view: &ViewPoint,
        origin: Vec2,
        control: Option<ControlState>,
        entity_budget: usize,
        detail: &mut TickDetail,
    ) -> (Vec<u8>, usize, usize, usize) {
        let tick = self.tick;
        let dimension = self.dimension;
        let three_d = dimension == SNAPSHOT_DIMENSION_3D;
        let allowed = delta::dimension_fields(dimension);
        let controlled = control.as_ref().map(|c| c.net_id);
        let (my_height, my_flags, my_rotation) = self
            .tracked
            .get(&viewer_id)
            .map_or((0.0, 0, 0.0), |t| (t.height, t.flags, t.rotation));
        let my_fine = self.tracked.get(&viewer_id).map_or(Vec3::ZERO, |t| t.fine);
        let my_position = view.position;
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut max_coord = 0u32;
        let mut height_bits = 1u32;
        // Phase 110 : le client place lui-même un objet attaché d'après son parent.
        let follows: HashSet<u32> = self
            .links
            .announced
            .iter()
            .filter(|(_, parent)| viewer.known.contains_key(parent))
            .map(|(child, _)| *child)
            .collect();
        for (net_id, known) in &mut viewer.known {
            if *net_id == viewer_id || Some(*net_id) == controlled {
                continue;
            }
            if !follows.is_empty() && follows.contains(net_id) {
                // Ses champs repartent en entier quand il sera détaché.
                known.sent = None;
                continue;
            }
            let Some(t) = self.tracked.get(net_id) else {
                continue;
            };
            let key = t.key;
            let mut pending = 0u8;
            match known.sent {
                None => pending = allowed,
                Some(sent) => {
                    let changed = [
                        (sent.0, sent.1) != (key.0, key.1),
                        sent.3 != key.3,
                        three_d && sent.2 != key.2,
                        three_d && sent.4 != key.4,
                    ];
                    for (i, c) in changed.iter().enumerate() {
                        if *c {
                            known.fields_left[i] = REDUNDANT_SENDS + 1;
                        }
                        if known.fields_left[i] > 0 {
                            pending |= 1 << i;
                        }
                    }
                }
            }
            // Diviseurs constants (pas de vraie division : appelé pour chaque entité de
            // chaque spectateur).
            let phase = tick.wrapping_add(*net_id);
            let refresh = if t.idle_ticks > crate::priority::DECOR_AFTER_TICKS {
                phase % DECOR_REFRESH_TICKS == 0
            } else {
                phase % REFRESH_TICKS == 0
            };
            if refresh {
                pending = allowed;
            }
            if pending == 0 {
                known.priority = 0.0;
                continue;
            }
            let offset = t.position - my_position;
            let distance_sq = offset.length_squared();
            let layer = view.classify_offset(offset, distance_sq, t.audible);
            let error = known.sent.map_or(4.0, |s| {
                let dx = (key.0 - s.0) as f32 * POSITION_STEP;
                let dy = (key.1 - s.1) as f32 * POSITION_STEP;
                let dh = (key.2 - s.2) as f32 * POSITION_STEP;
                (dx * dx + dy * dy + dh * dh).sqrt() + if pending & !1 != 0 { 0.25 } else { 0.0 }
            });
            // Cadence réduite pour les entités lentes seulement : un véhicule rapide envoyé à
            // 10 Hz laisserait l'interpolation (≈ 100 ms) à court d'échantillons.
            let interval = if error > FAST_ERROR {
                1
            } else {
                layer.interval_ticks_sq(distance_sq)
            };
            // `interval` vaut 1 ou 2 : un tick sur deux selon la parité.
            if known.sent.is_some() && interval > 1 && phase & 1 != 0 {
                continue; // pas son tour : la priorité est gardée
            }
            known.priority += priority_gain_sq(t.importance * layer.weight(), distance_sq, error);
            if pending & crate::protocol::FIELD_POSITION != 0 {
                let qx = zigzag(i32::from(quantize_coord(t.position.x, origin.x)));
                let qy = zigzag(i32::from(quantize_coord(t.position.y, origin.y)));
                max_coord = max_coord.max(qx).max(qy);
            }
            if three_d && pending & crate::protocol::FIELD_HEIGHT != 0 {
                let dh = ((t.height - my_height) / POSITION_STEP).round() as i32;
                height_bits = height_bits.max(bits_needed(zigzag(dh)));
            }
            candidates.push(Candidate {
                priority: known.priority,
                net_id: *net_id,
                fields: pending,
                layer,
            });
        }
        // Estimation du nombre d'entrées qui tiennent, puis ajustement exact après tri.
        let width = bits_needed(max_coord).max(1);
        let budget_bits = entity_budget * 8;
        let mut keep = 0;
        if !candidates.is_empty() && budget_bits > 0 {
            let n = candidates.len();
            let avg_fields: usize = candidates
                .iter()
                .map(|c| delta::entry_bits(c.fields, 1, dimension, width, height_bits))
                .sum::<usize>()
                / n;
            let span = candidates.iter().map(|c| c.net_id).max().unwrap_or(1);
            let mut guess = (budget_bits / avg_fields.max(1)).max(1);
            for _ in 0..2 {
                let id_bits = gamma_len(span / guess.max(1) as u32) as usize;
                guess = (budget_bits / (avg_fields + id_bits).max(1)).max(1);
            }
            keep = guess.min(n);
        }
        let order = |a: &Candidate, b: &Candidate| {
            b.priority
                .total_cmp(&a.priority)
                .then(a.net_id.cmp(&b.net_id))
        };
        if candidates.len() > keep {
            candidates.select_nth_unstable_by(keep, order);
            candidates.truncate(keep);
        }
        // Les moins prioritaires sortent jusqu'à tenir dans le budget.
        let mut bits;
        let mut entities: Vec<SnapshotEntity>;
        loop {
            let tracked = &self.tracked;
            entities = candidates
                .iter()
                .filter_map(|c| {
                    let t = tracked.get(&c.net_id)?;
                    Some(SnapshotEntity {
                        net_id: c.net_id,
                        position: t.position,
                        rotation: t.rotation,
                        height: t.height,
                        flags: t.flags,
                        fields: c.fields,
                    })
                })
                .collect();
            entities.sort_unstable_by_key(|e| e.net_id);
            let (b, full) =
                delta::entities_bits_vs_full(&entities, origin, my_height, dimension, allowed);
            bits = b;
            if bits <= budget_bits || candidates.is_empty() {
                detail.field_delta_saved_bits += full.saturating_sub(bits) as u32;
                break;
            }
            candidates.sort_by(order);
            let drop = (candidates.len() / 10).max(1);
            candidates.truncate(candidates.len() - drop);
        }
        for c in &candidates {
            let (Some(known), Some(t)) =
                (viewer.known.get_mut(&c.net_id), self.tracked.get(&c.net_id))
            else {
                continue;
            };
            detail.layer_entities[c.layer.index()] += 1;
            known.priority = 0.0;
            let (key, fields) = (t.key, c.fields);
            let mut sent = known.sent.unwrap_or(key);
            for (i, left) in known.fields_left.iter_mut().enumerate() {
                if fields & (1 << i) != 0 {
                    *left = left.saturating_sub(1);
                }
            }
            if fields & crate::protocol::FIELD_POSITION != 0 {
                (sent.0, sent.1) = (key.0, key.1);
            }
            if fields & crate::protocol::FIELD_ROTATION != 0 {
                sent.3 = key.3;
            }
            if fields & crate::protocol::FIELD_HEIGHT != 0 {
                sent.2 = key.2;
            }
            if fields & crate::protocol::FIELD_FLAGS != 0 {
                sent.4 = key.4;
            }
            known.sent = Some(sent);
        }
        let count = entities.len();
        let raw = delta::encode_delta(&Snapshot {
            dimension,
            tick,
            ack_input: viewer.last_applied,
            origin,
            own: Some(SnapshotEntity {
                net_id: viewer_id,
                position: my_position,
                rotation: my_rotation,
                height: viewer.forgiven().map_or(my_height, |fall| fall.pose.height),
                flags: my_flags,
                fields: allowed,
            }),
            own_fine: my_fine,
            entities,
            control,
        });
        let raw_len = raw.len();
        let wire = if self.compress_snapshots && viewer.zstd_backoff == 0 {
            let wire = self.codec.pack_unreliable(raw);
            if wire.len() == raw_len {
                viewer.zstd_backoff = ZSTD_BACKOFF_TICKS;
            }
            wire
        } else {
            viewer.zstd_backoff = viewer.zstd_backoff.saturating_sub(1);
            raw
        };
        (wire, raw_len, count, bits.div_ceil(8))
    }

    /// Instantané de la phase 9 (format type 3, budget fixe, priorité par distance) :
    /// gardé pour comparer avant / après (`set_legacy_replication`).
    fn legacy_snapshot(
        &mut self,
        viewer_id: u32,
        viewer: &mut Viewer,
        my_position: Vec2,
        my_rotation: f32,
        origin: Vec2,
        control: Option<ControlState>,
    ) -> (Vec<u8>, usize, usize, usize) {
        let controlled = control.as_ref().map(|c| c.net_id);
        let near = self.grid.cell_size();
        let tick = self.tick;
        let dimension = self.dimension;
        let (my_height, my_flags) = self
            .tracked
            .get(&viewer_id)
            .map_or((0.0, 0), |t| (t.height, t.flags));
        let my_fine = self.tracked.get(&viewer_id).map_or(Vec3::ZERO, |t| t.fine);
        let mut candidates: Vec<(f32, u32)> = Vec::new();
        for (net_id, known) in &viewer.known {
            if *net_id == viewer_id || Some(*net_id) == controlled {
                continue;
            }
            let Some(t) = self.tracked.get(net_id) else {
                continue;
            };
            let distance = t.position.distance(my_position);
            let changed = known.sent != Some(t.key);
            let refresh = (tick.wrapping_add(*net_id)) % REFRESH_TICKS == 0;
            if !(changed || known.redundant > 0 || refresh) {
                continue;
            }
            let far_skip = distance > near && (tick.wrapping_add(*net_id)) % 2 != 0;
            if far_skip && known.sent.is_some() {
                continue;
            }
            candidates.push((distance, *net_id));
        }
        // Seuls les plus proches tiennent dans le budget : sélection partielle (O(n)) puis tri
        // de ceux-là seulement, au lieu de trier toute la foule.
        let fits = SNAPSHOT_BUDGET / entry_size_for(1, dimension) + 1;
        let by_distance = |a: &(f32, u32), b: &(f32, u32)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        if candidates.len() > fits {
            candidates.select_nth_unstable_by(fits, by_distance);
            candidates.truncate(fits);
        }
        candidates.sort_by(by_distance);
        let mut budget = SNAPSHOT_BUDGET;
        let mut entities = Vec::with_capacity(candidates.len());
        for (_, net_id) in candidates {
            let size = entry_size_for(net_id, dimension);
            if size > budget {
                break; // les plus lointains attendent le tick suivant
            }
            budget -= size;
            let (Some(t), Some(known)) = (self.tracked.get(&net_id), viewer.known.get_mut(&net_id))
            else {
                continue;
            };
            if known.sent == Some(t.key) {
                known.redundant = known.redundant.saturating_sub(1);
            } else {
                known.redundant = REDUNDANT_SENDS;
                known.sent = Some(t.key);
            }
            entities.push(SnapshotEntity {
                fields: crate::protocol::FIELDS_ALL,
                net_id,
                position: t.position,
                rotation: t.rotation,
                height: t.height,
                flags: t.flags,
            });
        }
        let count = entities.len();
        let snapshot = Snapshot {
            dimension,
            tick,
            ack_input: viewer.last_applied,
            origin,
            own: Some(SnapshotEntity {
                fields: crate::protocol::FIELDS_ALL,
                net_id: viewer_id,
                position: my_position,
                rotation: my_rotation,
                height: viewer.forgiven().map_or(my_height, |fall| fall.pose.height),
                flags: my_flags,
            }),
            own_fine: my_fine,
            entities,
            control,
        }
        .encode();
        let header = if dimension == SNAPSHOT_DIMENSION_3D {
            SNAPSHOT_HEADER_BYTES_3D + OWN_FINE_BYTES
        } else {
            SNAPSHOT_HEADER_BYTES
        };
        debug_assert!(
            snapshot.len() <= header + SNAPSHOT_BUDGET + 6 + crate::protocol::CONTROL_STATE_MAX
        );
        let len = snapshot.len();
        (snapshot, len, count, len.saturating_sub(header))
    }

    /// Attribue les `NetId`, relève positions, cellules, disparitions et composants modifiés.
    fn track_entities(&mut self, world: &mut World, registry: &ComponentRegistry) -> Changes {
        // Les entrées des joueurs et le gameplay ont pu bouger des parents depuis le tick.
        se_ecs::propagate_attachments(world);
        self.links.parent.clear();
        self.links.children.clear();
        self.links.announced.clear();
        let mut query = world.query::<(
            Entity,
            &Replicated,
            Option<&NetId>,
            Option<&Transform>,
            Option<&Transform3d>,
            (
                bevy_ecs::query::Has<Player>,
                bevy_ecs::query::Has<Everywhere>,
            ),
            Option<&NetImportance>,
            Option<&Layer>,
            Option<&NetAudible>,
        )>();
        let mut any_3d = self.config.is_3d();
        let found: Vec<FoundEntity> = query
            .iter(world)
            .map(
                |(e, _, id, t, t3, (player, everywhere), importance, layer, audible)| {
                    let pose = match t3 {
                        Some(t3) => {
                            any_3d = true;
                            NetPose::from_3d(t3)
                        }
                        None => NetPose::flat(t.copied().unwrap_or_default()),
                    };
                    (
                        e,
                        id.copied(),
                        pose,
                        player && t3.is_some(),
                        (player, everywhere),
                        importance.map(|i| i.0),
                        layer.map_or(DEFAULT_LAYER, |l| l.0),
                        audible.map(|a| a.0),
                    )
                },
            )
            .collect();
        self.dimension = if any_3d {
            SNAPSHOT_DIMENSION_3D
        } else {
            SNAPSHOT_DIMENSION_2D
        };
        let mut alive = HashSet::with_capacity(found.len());
        let mut moved = Vec::new();
        let mut attached: Vec<(u32, Entity)> = Vec::new();
        for (entity, id, pose, avatar, kind, forced, layer, audible) in found {
            let (is_player, everywhere) = kind;
            let net_id = match id {
                Some(id) => id.0,
                None => {
                    let id = self.alloc_net_id();
                    world.entity_mut(entity).insert(NetId(id));
                    id
                }
            };
            alive.insert(net_id);
            let NetPose {
                transform,
                height,
                fine,
            } = pose;
            let mut anchor = transform.translation;
            let mut layer = layer;
            if se_ecs::parent_of(world, entity).is_some() {
                attached.push((net_id, entity));
                let root = se_ecs::root_of(world, entity);
                if let Some((pose, _)) = plane_pose(world, root) {
                    anchor = pose.translation;
                }
                // Un joueur garde sa couche : elle décide de ce qu'il voit.
                if !is_player {
                    layer = world.get::<Layer>(root).map_or(DEFAULT_LAYER, |l| l.0);
                }
            }
            let cell = self.grid.cell_of(anchor);
            let avatar_flag = if avatar { FLAG_AVATAR } else { 0 };
            match self.tracked.get_mut(&net_id) {
                Some(entry) => {
                    let moved_now = entry.position != transform.translation
                        || entry.height != height
                        || entry.fine != fine;
                    entry.still_ticks = if moved_now {
                        0
                    } else {
                        entry.still_ticks.saturating_add(1)
                    };
                    // Hystérésis : une entrée en retard d'un tick ne fait pas basculer
                    // l'animation sur « repos » le temps d'une image.
                    let moving = entry.still_ticks < MOVING_HOLD_TICKS;
                    let flags = avatar_flag | if moving { FLAG_MOVING } else { 0 };
                    let key = key_of(transform.translation, height, transform.rotation, flags);
                    // Un changement de couche est traité comme un changement de cellule.
                    if entry.cell != cell || entry.layer != layer || entry.everywhere != everywhere
                    {
                        moved.push((net_id, cell));
                    }
                    entry.layer = layer;
                    entry.everywhere = everywhere;
                    entry.anchor = anchor;
                    entry.audible = audible;
                    if (entry.key.0, entry.key.1) == (key.0, key.1) {
                        entry.idle_ticks = entry.idle_ticks.saturating_add(1);
                    } else {
                        entry.idle_ticks = 0;
                    }
                    entry.importance =
                        forced.unwrap_or_else(|| default_importance(is_player, entry.idle_ticks));
                    entry.entity = entity;
                    entry.turning = entry.rotation != transform.rotation;
                    entry.position = transform.translation;
                    entry.rotation = transform.rotation;
                    entry.height = height;
                    entry.fine = fine;
                    entry.flags = flags;
                    entry.key = key;
                    entry.cell = cell;
                }
                None => {
                    let key = key_of(
                        transform.translation,
                        height,
                        transform.rotation,
                        avatar_flag,
                    );
                    moved.push((net_id, cell));
                    self.tracked.insert(
                        net_id,
                        Tracked {
                            entity,
                            components: SerializedComponents::new(),
                            position: transform.translation,
                            rotation: transform.rotation,
                            height,
                            fine,
                            flags: avatar_flag,
                            still_ticks: MOVING_HOLD_TICKS,
                            turning: false,
                            key,
                            cell,
                            layer,
                            everywhere,
                            importance: forced.unwrap_or_else(|| default_importance(is_player, 0)),
                            idle_ticks: 0,
                            audible,
                            anchor,
                        },
                    );
                }
            }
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
        // Tous les identifiants réseau sont attribués : les liens peuvent les citer.
        attached.sort_unstable();
        for (net_id, entity) in attached {
            let parent = se_ecs::parent_of(world, entity).and_then(|p| world.get::<NetId>(p));
            if let Some(NetId(parent)) = parent.filter(|p| self.tracked.contains_key(&p.0)) {
                self.links.parent.insert(net_id, *parent);
                self.links.children.entry(*parent).or_default().push(net_id);
            }
        }
        let mut updated = HashMap::new();
        let tick = self.tick;
        for (net_id, tracked) in &mut self.tracked {
            let first = tracked.components.is_empty();
            if !first && (tick.wrapping_add(*net_id)) % COMPONENT_CHECK_TICKS != 0 {
                continue;
            }
            let mut current = self
                .replication
                .serialize(world, registry, tracked.entity, false);
            // Phase 115 : un obstacle arrêté envoie une fois sa pose exacte. Les instantanés
            // l'arrondissent à 8 mm, assez pour que le client, prédit contre lui, bute un pas
            // plus tôt ou plus tard que le serveur.
            if ["Collider3d", "Collider"]
                .iter()
                .any(|name| current.contains_key(*name))
            {
                let resting = tracked.still_ticks >= MOVING_HOLD_TICKS && !tracked.turning;
                for name in ["Transform3d", "Transform"] {
                    let pose = if resting || first {
                        registry.get(world, tracked.entity, name).ok().flatten()
                    } else {
                        tracked.components.get(name).cloned()
                    };
                    if let Some(pose) = pose {
                        current.insert(name.to_owned(), pose);
                    }
                }
            }
            if current != tracked.components {
                let mut change = ComponentChange::default();
                for (k, v) in &current {
                    let Some(old) = tracked.components.get(k) else {
                        change.full.insert(k.clone(), v.clone());
                        change.all.insert(k.clone(), v.clone());
                        continue;
                    };
                    if old == v {
                        continue;
                    }
                    change.all.insert(k.clone(), v.clone());
                    // Phase 100 : delta par champ quand il est sûr et plus court.
                    match crate::patch::merge_diff(old, v) {
                        Some(p) => {
                            let (full_len, patch_len) = (json_len(v), json_len(&p));
                            if patch_len < full_len {
                                change.saved += full_len - patch_len;
                                change.patch.insert(k.clone(), p);
                            } else {
                                change.full.insert(k.clone(), v.clone());
                            }
                        }
                        None => {
                            change.full.insert(k.clone(), v.clone());
                        }
                    }
                }
                // Phase 31 : composant retiré (fin d'interaction, d'émote…) → `null`.
                for k in tracked.components.keys() {
                    if !current.contains_key(k) {
                        change.full.insert(k.clone(), serde_json::Value::Null);
                        change.all.insert(k.clone(), serde_json::Value::Null);
                    }
                }
                tracked.components = current;
                if !first && !change.all.is_empty() {
                    updated.insert(*net_id, change);
                }
            }
        }
        for (child, parent) in &self.links.parent {
            let announced = self
                .tracked
                .get(child)
                .and_then(|t| se_core::parent_id(&t.components));
            if announced == Some(u64::from(*parent)) {
                self.links.announced.push((*child, *parent));
            }
        }
        moved.sort_unstable();
        Changes {
            updated,
            moved,
            removed,
        }
    }

    /// Phase 100 : commence à garder les messages fiables (JSON, avant lot et compression)
    /// envoyés aux vrais clients, sans doublon, pour entraîner le dictionnaire zstd
    /// (exemple `train_net_dictionary` du serveur). Au plus 200 000 messages.
    pub fn start_capture(&mut self) {
        self.capture = Some(std::collections::BTreeSet::new());
    }

    /// Phase 100 : arrête la capture et rend les messages gardés (ordre stable).
    pub fn take_capture(&mut self) -> Vec<Vec<u8>> {
        self.capture
            .take()
            .map(|c| c.into_iter().collect())
            .unwrap_or_default()
    }

    /// Messages de module reçus depuis le dernier appel (phase 84), dans l'ordre d'arrivée.
    pub fn drain_extensions(&mut self) -> Vec<ExtensionMessage> {
        std::mem::take(&mut self.extensions)
    }

    /// Messages de module de la sorte `kind` (les autres restent en attente).
    pub fn drain_extensions_of(&mut self, kind: &str) -> Vec<ExtensionMessage> {
        let (mine, rest) = std::mem::take(&mut self.extensions)
            .into_iter()
            .partition(|m| m.kind == kind);
        self.extensions = rest;
        mine
    }

    /// Demandes de tir reçues depuis le dernier appel (phase 35).
    pub fn drain_fire_requests(&mut self) -> Vec<FireRequest> {
        std::mem::take(&mut self.fire_requests)
    }

    /// Envoie le résultat d'un tir au tireur et à tous les joueurs qui voient la cible ou
    /// le tireur. Renvoie le nombre de destinataires.
    pub fn send_combat_event(&mut self, event: &CombatEvent) -> usize {
        let bytes = encode_json(&ServerMessage::Combat(event.clone()));
        let mut sent = 0;
        for (id, viewer) in &self.viewers {
            let ViewerKind::Remote { client_id } = viewer.kind else {
                continue;
            };
            let concerned = *id == event.shooter
                || viewer.known.contains_key(&event.shooter)
                || event.target.is_some_and(|t| viewer.known.contains_key(&t));
            if concerned {
                self.server
                    .send_message(client_id, CHANNEL_RELIABLE, bytes.clone());
                sent += 1;
            }
        }
        sent
    }

    /// Phase 35 : change le budget d'envoi (octets/s) d'un joueur / bot, ou de tous (et des
    /// suivants) si `net_id` est `None`. Renvoie le nombre de spectateurs touchés.
    ///
    /// # Errors
    /// Budget hors limites, ou joueur inconnu (avec la liste des joueurs).
    pub fn set_client_budget(
        &mut self,
        bytes_per_sec: u32,
        net_id: Option<u32>,
    ) -> Result<usize, NetError> {
        use crate::bandwidth::{MAX_CLIENT_BUDGET, MIN_CLIENT_BUDGET};
        if !(MIN_CLIENT_BUDGET..=MAX_CLIENT_BUDGET).contains(&bytes_per_sec) {
            return Err(NetError::InvalidValue {
                what: "budget d'envoi".into(),
                reason: format!(
                    "{bytes_per_sec} octets/s hors limites ({MIN_CLIENT_BUDGET} à {MAX_CLIENT_BUDGET})"
                ),
            });
        }
        match net_id {
            Some(id) => {
                let Some(viewer) = self.viewers.get_mut(&id) else {
                    let known: Vec<String> =
                        self.viewers.keys().take(50).map(u32::to_string).collect();
                    return Err(NetError::InvalidValue {
                        what: "joueur".into(),
                        reason: format!(
                            "entité {id} introuvable ; joueurs et bots existants : {}",
                            known.join(", ")
                        ),
                    });
                };
                viewer.budget.bytes_per_sec = bytes_per_sec;
                Ok(1)
            }
            None => {
                self.config.client_budget_bytes_per_sec = bytes_per_sec;
                for viewer in self.viewers.values_mut() {
                    viewer.budget.bytes_per_sec = bytes_per_sec;
                }
                Ok(self.viewers.len())
            }
        }
    }

    /// Phase 35 : revient à la réplication de la phase 9 (format type 3, budget fixe de
    /// 700 o par tick, sans compression) pour comparer avant / après.
    pub fn set_legacy_replication(&mut self, legacy: bool) {
        self.legacy = legacy;
    }

    /// `true` si la réplication de la phase 9 est active.
    #[must_use]
    pub fn legacy_replication(&self) -> bool {
        self.legacy
    }

    /// Active / coupe la tentative de compression zstd des instantanés (les lots fiables
    /// restent compressés).
    pub fn set_snapshot_compression(&mut self, enabled: bool) {
        self.compress_snapshots = enabled;
    }

    /// Coupe toutes les connexions (arrêt propre du serveur).
    pub fn shutdown(&mut self) {
        self.transport.disconnect_all(&mut self.server);
    }
}

struct Changes {
    updated: HashMap<u32, ComponentChange>,
    /// Entités nouvelles ou ayant changé de cellule, avec leur cellule.
    moved: Vec<(u32, Cell)>,
    removed: Vec<u32>,
}

/// Ticks par seconde (au moins 1).
fn ring_ticks(tick_rate: f64) -> u32 {
    tick_rate.round().max(1.0) as u32
}

/// Taille d'une valeur JSON encodée (octets).
fn json_len(value: &serde_json::Value) -> usize {
    serde_json::to_vec(value).map_or(0, |v| v.len())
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

#[cfg(test)]
mod tests {
    use super::{Session, clean_name, prune_sessions};
    use std::collections::HashMap;

    #[test]
    fn the_oldest_sessions_are_forgotten_first() {
        let session = |left_at: u32, connected| Session {
            name: String::new(),
            position: glam::Vec2::ZERO,
            color_index: 0,
            connected,
            left_at,
        };
        let mut sessions: HashMap<_, _> = (0..21)
            .map(|i| (format!("j{i}"), session(i, false)))
            .collect();
        sessions.insert("présent".into(), session(0, true));
        prune_sessions(&mut sessions, 22);
        assert_eq!(sessions.len(), 22, "sous la limite, rien ne change");
        prune_sessions(&mut sessions, 20);
        assert_eq!(sessions.len(), 18);
        assert!(sessions.contains_key("présent") && sessions.contains_key("j20"));
        assert!(!sessions.contains_key("j0") && !sessions.contains_key("j3"));
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  Ana\u{200b}\n"), "Ana");
        assert_eq!(clean_name("A\r\n[admin] banni"), "A[admin] banni");
        assert_eq!(clean_name("\u{202e}\u{feff}"), "");
        assert_eq!(clean_name("Zoé 🦊 名"), "Zoé 🦊 名");
        assert_eq!(clean_name(&"é".repeat(100)).chars().count(), 32);
    }
}
