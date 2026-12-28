//! Protocole réseau : version, canaux et messages.
//!
//! - Canal [`CHANNEL_RELIABLE`] (fiable, ordonné) : handshake et réplication des composants,
//!   en **JSON** lisible (`{"welcome": {…}}`), comme les scènes et le MCP. Les énumérations
//!   sont « externally tagged » : `serde_json` (option `arbitrary_precision` du workspace)
//!   ne sait pas relire des nombres dans une énumération à étiquette interne.
//! - Canal [`CHANNEL_UNRELIABLE`] : instantanés de positions et entrées, en **binaire**
//!   compact, envoyés à chaque tick (une perte est compensée par le suivant).
//!
//! La couche `netcode` utilise un identifiant fixe ([`NETCODE_PROTOCOL_ID`]) pour que tout
//! client, même ancien, atteigne le handshake : c'est le message `hello` qui porte
//! [`PROTOCOL_VERSION`] et permet de répondre un refus clair (« Installe la dernière version »).

use std::time::Duration;

use glam::{Vec2, Vec3};
use renet2::{ChannelConfig, ConnectionConfig, SendType};
use se_ecs::SerializedComponents;
use serde::{Deserialize, Serialize};

use crate::NetError;
use crate::codec::{ByteReader, ByteWriter};
use crate::movement::MoveInput;

/// Preuve de compte jointe au `hello` (phase 37).
#[cfg(feature = "native")]
pub use se_lobby::AccountProof;

/// Preuve de compte jointe au `hello` (phase 37) : copie sans dépendance de
/// `se_lobby::AccountProof` pour le client navigateur, même format sur le réseau.
#[cfg(not(feature = "native"))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountProof {
    /// Fournisseur : `steam`, `discord`, `dev`.
    pub provider: String,
    /// Ticket, jeton ou secret selon le fournisseur.
    pub credential: String,
    /// Nom ou identifiant annoncé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
}

/// Version du protocole de jeu. À incrémenter à chaque changement incompatible des messages.
/// Historique : 1 = phase 8 ; 2 = phase 11 (message `resource`) ; 3 = phase 13
/// (`update_announce`, `restarting`) ; 4 = phase 9 (instantanés AOI, delta et quantifiés) ;
/// 5 = phase 39 (`notice`, `admin`, refus `banned`) ; 6 = phase 37 (`hello.account`,
/// `hello.password`, message `queued`, refus serveur plein / liste blanche / compte / mot de
/// passe) ; 7 = phase 41 (`chat`, `report`) ; 8 = phase 35 (instantanés compacts, lots zstd,
/// `fire` / `combat`) ; 9 = phase 30 (boutons dans les entrées, état de l'entité pilotée
/// dans l'instantané) ; 10 = phase 34 (`transfer` : changement de shard invisible) ; 11 =
/// phase 22 (`environment` : heure et météo du serveur) ; 12 = phase 36 (`chat_message` riche
/// venu de `se_chat`, trames de voix binaires) ; 13 = phase 84 (`extension`) ; 14 = phase 100
/// (instantanés à delta par champ type 8, message `patch`, dictionnaire zstd entraîné) ;
/// 15 = phase 88 (`hello.mods` : mods du client, refus `mods`) ; 16 = phase 65 (`extension`
/// du serveur vers le client : décor de la ville vivante) ; 17 = phase 110 (composant
/// `Parent` : un objet attaché suit son parent chez le client, sans instantané à lui) ;
/// 18 = phase 115 (réglages du personnage dans `welcome`, état de marche exact du joueur dans
/// son instantané, pose exacte des obstacles à l'arrêt) ;
/// 19 = phase 141 (partie du corps et point d'arrivée dans un résultat de tir, portes, objets et
/// armes répliqués, gestes confirmés par le serveur) ;
/// 20 = phase 119 (objets brisés et corps mous, trames de module binaires) ;
/// 21 = phase 130 (voix en Opus, chocs et frottements du monde envoyés aux joueurs proches) ;
/// 22 = phase 158 (élan donné par le vent dans l'état de marche) ;
/// 23 = phase 159 (`environment.sky` : ciel vivant du serveur, mêmes nuages, averses et éclairs
/// pour tous) et phase 162 (date dans `environment`, plantations et étendues d'eau connues à toute
/// distance, glace) ;
/// 24 = lot 8 : phase 113 (reste exact de la position du joueur, loin du centre du monde), trame de
/// rotation complète et de taille des objets ([`crate::tilt`]), phase 160 (découpe selon la matière
/// et armatures des objets brisés), phase 161 (étendues d'eau calculées par le serveur, gouttes et
/// terrain creusé), phase 167 (état du véhicule conduit jusqu'à 512 octets : trains, remorques,
/// bras ; composants `VehicleRigging` et `RailTrack` répliqués), phase 168 (eau, trous et air
/// comprimé d'une coque), phase 170 (vaisseaux spatiaux, `SpaceTrack`), course à pied (élan et
/// endurance dans l'état de marche, message `character`) et voitures déformables (composants
/// `VehicleDamage`, `VehicleDebris` et `VehicleHull`, voitures sans roue), regard du
/// joueur dans ses entrées de marche ;
/// 25 = lot 9 : cordons souples (`Cable.strands` et `Cable.broken`) et erreurs des scripts client
/// envoyées au serveur (message `script_error`) ;
/// 26 = équipement des voitures (composant `VehicleEquipment` : ouvertures, boîte manuelle, boutons)
/// et demande à la boîte dans l'état de la voiture conduite (un octet) ;
/// 27 = casse comme en laboratoire (phase 204) : verre trempé en dés, sens du fil du bois,
/// composants `Fissures` et `TestBench` ;
/// 28 = phase 194 : pluie et séchage des dernières heures dans le ciel (`LivingSky.falls`), essuie-
/// glaces automatiques ; 29 = phase 205 : forme des cordes, câbles et ponts suspendus (composant
/// `RopeLine`) ;
/// 30 = phase 187 : boîte noire des voitures (composant `BlackBox`) ;
/// 31 = phase 183 : mécanique visible (composants `VehicleMechanics` et
/// `VehicleGears`), air dans l'admission et pannes dans l'état de la voiture conduite (huit
/// octets), éléments changés d'une liste dans les correctifs (`"#"`, voir [`crate::patch`]) ;
/// 32 = phase 189 : tenue d'un personnage (composant `Clothes`), étoffe d'un drapeau ;
/// 33 = phase 176 : sols meubles (composant `LooseGround`, trames 176) ;
/// 34 = phase 193 : origines du visage, film gras et sueur dans `Figure` ;
/// 35 = phase 219 : blocs moteur (composant `EngineHeat`, échappement en pièces, angle du V, ordre
/// d'allumage, compresseur et usure dans `EngineSound`) ;
/// 36 = phase 207 : pneus mesurés dans l'état de la voiture conduite (chaleur, air, usure,
/// méplats, hernies ; 104 octets, seulement pour une voiture qui en a) ;
/// 37 = phase 209 : machines (composants `MachinePart`, `MachineTurn`, `MachineMotion`) ;
/// 38 = phase 206 : usure des objets (composants `Wear` et `WearSettings`) ;
/// 39 = phase 200 : visages (composants `Expression` et `LipSync`) ;
/// 40 = phase 196 : mer levée par le vent (composants `Sea` et `SeaState`) ;
/// 41 = phase 177 : pose des créatures qui marchent (composant `CreaturePose`) ;
/// 42 = phase 199 : allures des animaux et nuées (composants `BeastGait` et `Flock`) ;
/// 43 = phase 201 : mains qui saisissent (composant `Grasp`, prises dans `Reach`) ;
/// 44 = phase 202 : grimper, nager, porter (composants `Gesture` et `Climbable` ; charge, élan et
/// paroi tenue dans l'état de marche) ;
/// 45 = phases 197 et 198 : crues (composant `LiquidSurge`) et grains dans l'eau envoyée ;
/// 46 = phase 227 : avertisseurs (composant `Horn`, champ `horn` de l'équipement et bit des entrées).
pub const PROTOCOL_VERSION: u32 = 46;

/// Phase 88 : un mod chargé par le client, annoncé dans `hello` et vérifié par le serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloMod {
    /// Identifiant `auteur.nom`.
    pub id: String,
    /// Version (semver).
    pub version: String,
    /// Empreinte des fichiers (`sha256:<hex>`).
    pub hash: String,
    /// Phase 90 : mod natif (DLL), refusé par les serveurs avec anti-triche.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native: bool,
}

/// Identifiant `netcode`, **fixe** pour toujours (voir la doc du module).
pub const NETCODE_PROTOCOL_ID: u64 = 0x5345_4E45_5400_0001;

/// Canal non fiable : instantanés et entrées.
pub const CHANNEL_UNRELIABLE: u8 = 0;
/// Canal fiable et ordonné : handshake, apparition / mise à jour / disparition d'entités.
pub const CHANNEL_RELIABLE: u8 = 1;

const KIND_INPUT: u8 = 1;
const KIND_SNAPSHOT: u8 = 3;
/// Phase 36 : premier octet d'une trame de voix client → serveur (canal non fiable). Le
/// reste est opaque pour le réseau (format défini par `se_voice`).
pub const KIND_VOICE_UP: u8 = 6;
/// Phase 36 : premier octet d'une trame de voix serveur → client (canal non fiable).
pub const KIND_VOICE_DOWN: u8 = 7;
/// Phase 119 : premier octet d'une trame binaire de module serveur → client, sur les deux
/// canaux. Suivent la sorte (un octet) et un contenu opaque pour le réseau.
pub const KIND_MODULE_DOWN: u8 = 9;

/// Configuration des canaux `renet2`, identique côté serveur et client.
#[must_use]
pub fn connection_config() -> ConnectionConfig {
    let channels = vec![
        ChannelConfig {
            channel_id: CHANNEL_UNRELIABLE,
            max_memory_usage_bytes: 5 * 1024 * 1024,
            send_type: SendType::Unreliable {
                ordered_reliable_substrate: false,
            },
        },
        ChannelConfig {
            channel_id: CHANNEL_RELIABLE,
            max_memory_usage_bytes: 10 * 1024 * 1024,
            send_type: SendType::ReliableOrdered {
                resend_time: Duration::from_millis(200),
            },
        },
    ];
    ConnectionConfig::from_shared_channels(channels)
}

/// Messages fiables du client vers le serveur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientMessage {
    /// Premier message après la connexion `netcode`.
    Hello {
        /// [`PROTOCOL_VERSION`] du client.
        protocol_version: u32,
        /// Nom affiché du joueur.
        name: String,
        /// Jeton de session reçu lors d'une connexion précédente (reprise), sinon `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_token: Option<String>,
        /// Phase 37 : preuve de compte (Steam, Discord, dev), vérifiée par le serveur.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountProof>,
        /// Phase 37 : mot de passe du serveur, s'il en demande un.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        password: Option<String>,
        /// Phase 88 : mods chargés par le client (empreintes vérifiées par le serveur).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mods: Vec<HelloMod>,
    },
    /// Phase 35 : le joueur tire vers `aim` (point visé, en m) en voyant le monde au tick
    /// `render_tick` (tick fractionnaire affiché par l'interpolation). Le serveur rembobine
    /// les cibles à ce tick (compensation de lag) et valide tout lui-même.
    Fire {
        /// Numéro du tir chez le client (renvoyé dans le résultat).
        seq: u32,
        /// Point visé (m).
        aim: [f32; 2],
        /// Hauteur du point visé (m) dans un monde 3D (phase 114).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aim_height: Option<f32>,
        /// Tick serveur affiché par le client au moment du tir.
        render_tick: f64,
    },
    /// Commande du panneau d'admin en jeu (phase 39), ex. `/ban bot_0003 2h triche`.
    /// Le serveur vérifie le jeton d'administrateur (`admin.toml`) et le rôle.
    Admin {
        /// Jeton d'administrateur (jamais stocké côté serveur, seulement son empreinte).
        token: String,
        /// Ligne de commande.
        command: String,
    },
    /// Message du chat (phase 41) : filtré et limité par le serveur avant diffusion.
    Chat {
        /// Texte.
        text: String,
    },
    /// Signalement d'un joueur (phase 41), examiné par l'IA ou un modérateur.
    Report {
        /// Nom du joueur signalé.
        target: String,
        /// Raison donnée par le joueur.
        reason: String,
    },
    /// Phase 84 : message d'un module de gameplay (ex. `xr_rig` : pose du casque et des
    /// mains, `grab` : prendre / donner), opaque pour le réseau. Le serveur le confie au
    /// module, qui le valide (autorité) avant d'agir.
    Extension {
        /// Sorte du message (ex. `xr_rig`).
        kind: String,
        /// Contenu JSON propre au module.
        payload: serde_json::Value,
    },
}

/// Sorte des messages de module qui portent les messages des scripts (`net.*`).
pub const SCRIPT_MESSAGE_KIND: &str = "script";

/// Taille maximale du contenu d'un message [`ClientMessage::Extension`] (octets JSON).
pub const MAX_EXTENSION_BYTES: usize = 4096;

/// Résultat d'un tir, décidé par le serveur (phase 35) : envoyé au tireur et aux joueurs
/// qui voient la cible.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatEvent {
    /// Entité du tireur.
    pub shooter: u32,
    /// Numéro du tir chez le tireur.
    pub seq: u32,
    /// Entité touchée.
    #[serde(default)]
    pub target: Option<u32>,
    /// `true` si une cible a été touchée.
    pub hit: bool,
    /// Dégâts infligés.
    #[serde(default)]
    pub damage: f32,
    /// Santé restante de la cible.
    #[serde(default)]
    pub health_left: Option<f32>,
    /// La cible est morte.
    #[serde(default)]
    pub killed: bool,
    /// Rembobinage appliqué (ms).
    #[serde(default)]
    pub rewind_ms: f32,
    /// Raison d'un échec ou d'un refus (lisible).
    #[serde(default)]
    pub reason: Option<String>,
    /// Partie du corps touchée, dans un monde 3D (phase 141).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<BodyPart>,
    /// Point d'arrivée de la balle (m) dans un monde 3D.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<[f32; 3]>,
}

/// Partie du corps touchée par un tir (phase 141).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyPart {
    /// Tête.
    Head,
    /// Torse.
    Torso,
    /// Bras.
    Arms,
    /// Jambes.
    Legs,
}

impl BodyPart {
    /// Toutes les parties.
    pub const ALL: [Self; 4] = [Self::Head, Self::Torso, Self::Arms, Self::Legs];

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Head => "tête",
            Self::Torso => "torse",
            Self::Arms => "bras",
            Self::Legs => "jambes",
        }
    }
}

/// Type d'un message [`ServerMessage::Notice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// Annonce d'un administrateur à tous les joueurs.
    Announce,
    /// Le joueur est expulsé (la connexion va être coupée).
    Kick,
    /// Le joueur est banni (la connexion va être coupée).
    Ban,
    /// Le joueur est rendu muet / retrouve la parole.
    Mute,
    /// Réponse à une commande du panneau d'admin.
    Admin,
    /// Information du serveur (rollback appliqué…).
    Info,
}

/// Raison d'un refus de connexion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    /// Le client est plus ancien que le serveur.
    ProtocolTooOld {
        /// Version du client.
        client: u32,
        /// Version du serveur.
        server: u32,
    },
    /// Le client est plus récent que le serveur.
    ProtocolTooNew {
        /// Version du client.
        client: u32,
        /// Version du serveur.
        server: u32,
    },
    /// Premier message absent ou illisible.
    InvalidHello {
        /// Détail.
        detail: String,
    },
    /// Joueur banni (phase 39).
    Banned {
        /// Texte de la sanction (durée restante, raison).
        message: String,
    },
    /// Phase 37 : toutes les places et toute la file d'attente sont prises.
    ServerFull {
        /// Places de jeu.
        slots: u32,
        /// Places en file d'attente.
        queue: u32,
    },
    /// Phase 37 : liste blanche active et compte absent (ou aucun compte présenté).
    NotWhitelisted {
        /// Compte présenté.
        account: Option<String>,
    },
    /// Phase 37 : preuve de compte refusée par le fournisseur.
    AuthFailed {
        /// Détail.
        detail: String,
    },
    /// Phase 37 : mot de passe absent ou faux.
    WrongPassword,
    /// Phase 88 : mods du client différents de ceux du serveur (le détail nomme le mod).
    Mods {
        /// Détail.
        detail: String,
    },
}

impl RejectReason {
    /// Message à afficher au joueur.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::ProtocolTooOld { client, server } => format!(
                "Ton jeu n'est plus à jour (protocole {client}, serveur {server}). Installe la dernière version."
            ),
            Self::ProtocolTooNew { client, server } => format!(
                "Le serveur n'est pas encore à jour (protocole {server}, ton jeu {client}). Réessaie dans quelques minutes."
            ),
            Self::InvalidHello { detail } => {
                format!("Connexion refusée par le serveur : premier message invalide ({detail}).")
            }
            Self::Banned { message } => message.clone(),
            Self::ServerFull { slots, queue } => format!(
                "Serveur complet : {slots} places et {queue} places de file d'attente occupées. Réessaie plus tard ou choisis un autre serveur."
            ),
            Self::NotWhitelisted { account: None } => "Ce serveur est sur liste blanche : connecte-toi avec un compte (Steam, Discord) puis demande ton ajout à un administrateur.".to_owned(),
            Self::NotWhitelisted { account: Some(a) } => format!(
                "Ton compte {a} n'est pas sur la liste blanche de ce serveur. Demande ton ajout à un administrateur."
            ),
            Self::AuthFailed { detail } => format!("Connexion à ton compte impossible : {detail}"),
            Self::WrongPassword => "Mot de passe du serveur absent ou incorrect.".to_owned(),
            Self::Mods { detail } => format!("Mods refusés par le serveur : {detail}"),
        }
    }
}

/// Messages fiables du serveur vers un client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerMessage {
    /// Handshake accepté.
    Welcome {
        /// [`PROTOCOL_VERSION`] du serveur.
        protocol_version: u32,
        /// Identifiant de la connexion.
        client_id: u64,
        /// Entité contrôlée par ce client.
        player: u32,
        /// Jeton de session à renvoyer pour reprendre la partie après une coupure.
        session_token: String,
        /// Fréquence logique du serveur (Hz).
        tick_rate: f64,
        /// Vitesse du joueur (m/s), pour une prédiction identique au serveur.
        player_speed: f32,
        /// `true` si une session existante a été reprise.
        resumed: bool,
        /// Monde 3D (phase 18) : animation des avatars en marche (ex. « marche »).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        walk_clip: Option<String>,
        /// Monde 3D : animation des avatars immobiles (ex. « repos »).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        idle_clip: Option<String>,
        /// Réglages du personnage (phase 115), pour une prédiction identique au serveur.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        character: Option<serde_json::Value>,
        /// Réglages de fluidité du serveur (phase 140) ; absents : ceux par défaut.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        smoothing: Option<crate::interpolation::SmoothingSettings>,
    },
    /// Réglages de fluidité changés en cours de partie (phase 140).
    Smoothing(crate::interpolation::SmoothingSettings),
    /// Réglages du personnage changés en cours de partie (lot 8), au format de
    /// `Welcome::character`.
    Character(serde_json::Value),
    /// Handshake refusé ; le serveur coupe la connexion juste après.
    Reject {
        /// Raison structurée.
        reason: RejectReason,
        /// Message lisible (déjà traduit).
        message: String,
    },
    /// Une entité répliquée entre dans la vue du client.
    Spawn {
        /// Identifiant réseau.
        net_id: u32,
        /// Composants répliqués (même JSON que les scènes).
        components: SerializedComponents,
    },
    /// Composants répliqués modifiés (hors `Transform`, envoyé par instantanés).
    Update {
        /// Identifiant réseau.
        net_id: u32,
        /// Composants modifiés ; `null` = composant retiré (phase 31).
        components: SerializedComponents,
    },
    /// L'entité a disparu (ou sort de la vue).
    Despawn {
        /// Identifiant réseau.
        net_id: u32,
    },
    /// Scripts client + partagés d'une ressource (phase 11), à appliquer à chaud sans
    /// déconnexion. Contenu : un `se_resources::ResourceBundle` en JSON (gardé opaque ici
    /// pour que le réseau ne dépende pas des scripts).
    Resource {
        /// Paquet de la ressource.
        bundle: serde_json::Value,
    },
    /// Mise à jour du cœur annoncée (phase 13) : le serveur redémarrera dans
    /// `seconds_left` secondes. Renvoyé régulièrement pendant le compte à rebours.
    UpdateAnnounce {
        /// Secondes avant le redémarrage.
        seconds_left: f32,
        /// Message affiché aux joueurs.
        message: String,
    },
    /// Heure, météo, vent, saison et neige du serveur (phase 22) : envoyé à l'arrivée, à
    /// chaque changement et toutes les 5 s pour recaler l'heure. Le client l'avance seul
    /// entre deux messages : tous les joueurs voient la même météo à la même heure.
    Environment {
        /// État complet.
        environment: se_ecs::Environment,
        /// Tick serveur de cet état : place les rafales au même endroit chez tous (phase 158).
        #[serde(default)]
        tick: u32,
        /// Ciel vivant (phase 159), s'il y en a un.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sky: Option<Box<se_ecs::LivingSky>>,
    },
    /// Phase 65 : message d'un module de gameplay du serveur (ex. `living_city` : réglages de
    /// la ville, dont le client génère le décor), opaque pour le réseau.
    Extension {
        /// Sorte du message.
        kind: String,
        /// Contenu JSON propre au module.
        payload: serde_json::Value,
    },
    /// Le serveur sauvegarde le monde et redémarre maintenant : le client garde son jeton,
    /// affiche l'écran de mise à jour et se reconnecte seul.
    Restarting {
        /// Message affiché aux joueurs.
        message: String,
    },
    /// Phase 35 : résultat d'un tir validé (ou refusé) par le serveur.
    Combat(CombatEvent),
    /// Message du serveur affiché au joueur (phase 39) : annonce, expulsion, ban, mute,
    /// réponse du panneau d'admin.
    Notice {
        /// Type.
        kind: NoticeKind,
        /// Texte.
        message: String,
    },
    /// Message du chat accepté par la modération (phase 41).
    Chat {
        /// Auteur.
        from: String,
        /// Texte.
        text: String,
    },
    /// Phase 37 : le serveur est plein, le client attend dans la file. Renvoyé à chaque
    /// changement de position ; `welcome` suit quand une place se libère.
    Queued {
        /// Position (1 = prochain à entrer).
        position: u32,
        /// Personnes en file.
        total: u32,
        /// Places de jeu du serveur.
        slots: u32,
    },
    /// Phase 34 : le joueur passe sur un autre serveur (frontière de zone, instance). Le
    /// client se connecte à `addr` avec `session_token` en gardant son monde miroir et sa
    /// prédiction : aucun écran de chargement, aucun saut.
    Transfer {
        /// Adresse UDP du nouveau serveur.
        addr: std::net::SocketAddr,
        /// Jeton à présenter au nouveau serveur (il l'attend déjà).
        session_token: String,
    },
    /// Phase 36 : message de chat routé par `se_chat` (canal, portée, langue…), un
    /// `se_chat::ChatMessage` en JSON gardé opaque ici pour que le réseau ne dépende pas du
    /// chat. Les lignes passent d'abord par la modération de la phase 41.
    ChatMessage {
        /// Message.
        message: serde_json::Value,
    },
    /// Phase 100 : delta **par champ** des composants modifiés. Chaque valeur est un
    /// *JSON Merge Patch* (RFC 7386) à appliquer au composant déjà connu : seuls les champs
    /// qui ont changé voyagent (voir [`crate::patch`]).
    Patch {
        /// Identifiant réseau.
        net_id: u32,
        /// Composant → correctif.
        components: SerializedComponents,
    },
}

/// Vérifie les nombres du `Welcome` : le client en tire la durée de ses ticks, une fréquence
/// nulle ou démesurée l'arrêterait ou le bloquerait.
///
/// # Errors
/// Message à afficher au joueur.
pub fn check_welcome(tick_rate: f64, player_speed: f32) -> Result<(), String> {
    if !(1.0..=1000.0).contains(&tick_rate) {
        return Err(format!(
            "serveur invalide : fréquence de {tick_rate} Hz annoncée (1 à 1000 attendu)"
        ));
    }
    if !(player_speed.is_finite() && player_speed >= 0.0) {
        return Err(format!(
            "serveur invalide : vitesse de joueur de {player_speed} m/s annoncée"
        ));
    }
    Ok(())
}

/// Encode un message fiable en JSON.
#[must_use]
pub fn encode_json<T: Serialize>(message: &T) -> Vec<u8> {
    // Les messages du protocole ne contiennent que des types sérialisables (pas de clés non
    // textuelles) : l'échec est impossible, on renvoie un message vide par sécurité.
    serde_json::to_vec(message).unwrap_or_default()
}

/// Décode un message fiable JSON.
///
/// # Errors
/// [`NetError::Decode`] si le JSON ne correspond pas.
pub fn decode_json<T: for<'de> Deserialize<'de>>(
    bytes: &[u8],
    what: &'static str,
) -> Result<T, NetError> {
    serde_json::from_slice(bytes).map_err(|e| NetError::Decode {
        what,
        reason: e.to_string(),
    })
}

/// Entrées récentes du client : `inputs[i]` porte le numéro `first_seq + i`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputFrame {
    /// Numéro de la première entrée.
    pub first_seq: u32,
    /// Entrées consécutives (au plus 255).
    pub inputs: Vec<MoveInput>,
}

impl InputFrame {
    /// Encode en binaire : `1, first_seq u32, n u8, n × (axes u8, regard i8, boutons
    /// u8)`, avec `axes` = (x + 1) + 3 × (y + 1), plus 9 si l'avertisseur est tenu.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let count = self.inputs.len().min(255);
        let mut w = ByteWriter::with_capacity(6 + 3 * count);
        w.u8(KIND_INPUT);
        w.u32(self.first_seq);
        w.u8(count as u8);
        for input in &self.inputs[..count] {
            let axes = (input.x.signum() + 1) + 3 * (input.y.signum() + 1);
            w.i8(axes + 9 * i8::from(input.horn));
            w.i8(input.turn);
            w.u8(input.buttons);
        }
        w.finish()
    }

    /// Décode un paquet d'entrées.
    ///
    /// # Errors
    /// [`NetError::Decode`] si le paquet est tronqué ou d'un autre type.
    pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
        let mut r = ByteReader::new(bytes, "entrées");
        let kind = r.u8()?;
        if kind != KIND_INPUT {
            return Err(NetError::Decode {
                what: "entrées",
                reason: format!("type {kind} reçu, {KIND_INPUT} attendu"),
            });
        }
        let first_seq = r.u32()?;
        let count = r.u8()?;
        let mut inputs = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let axes = r.i8()?;
            if !(0..18).contains(&axes) {
                return Err(NetError::Decode {
                    what: "entrées",
                    reason: format!("axes {axes} reçus, 0 à 17 attendus"),
                });
            }
            let turn = r.i8()?;
            let buttons = r.u8()?;
            let (horn, axes) = (axes >= 9, axes % 9);
            let input = MoveInput::new(axes % 3 - 1, axes / 3 - 1);
            inputs.push(MoveInput {
                turn,
                ..input.with_buttons(buttons).with_horn(horn)
            });
        }
        Ok(Self { first_seq, inputs })
    }
}

/// Pas de quantification des positions : 1/128 m (≈ 8 mm), sur ± 256 m autour de l'origine.
pub const POSITION_STEP: f32 = 1.0 / 128.0;

/// Quantifie une coordonnée relative à l'origine de l'instantané (16 bits, bornée).
#[must_use]
pub fn quantize_coord(value: f32, origin: f32) -> i16 {
    ((value - origin) / POSITION_STEP)
        .round()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

/// Coordonnée réelle d'une valeur quantifiée.
#[must_use]
pub fn dequantize_coord(q: i16, origin: f32) -> f32 {
    origin + f32::from(q) * POSITION_STEP
}

/// Quantifie un angle (radians) sur 8 bits (≈ 1,4°).
#[must_use]
pub fn quantize_angle(radians: f32) -> u8 {
    let turns = radians.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
    ((turns * 256.0).round() as u32 % 256) as u8
}

/// Angle (radians, dans [0, 2π)) d'une valeur quantifiée.
#[must_use]
pub fn dequantize_angle(q: u8) -> f32 {
    f32::from(q) / 256.0 * std::f32::consts::TAU
}

/// État quantifié d'une entité, tel qu'il voyage (comparé pour le delta).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QuantizedState {
    /// X relatif à l'origine, pas [`POSITION_STEP`].
    pub x: i16,
    /// Y relatif à l'origine.
    pub y: i16,
    /// Rotation sur 8 bits.
    pub rotation: u8,
}

/// Position d'une entité dans un instantané (déjà dé-quantifiée à la lecture).
///
/// En 3D (phase 18), `position` est la projection au sol (X, −Z) — le plan de l'AOI et de
/// la prédiction — et `height` la coordonnée Y.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapshotEntity {
    /// Identifiant réseau.
    pub net_id: u32,
    /// Position (m).
    pub position: Vec2,
    /// Rotation (rad). En 3D : lacet autour de l'axe Y.
    pub rotation: f32,
    /// Hauteur (m, axe Y du monde 3D) ; toujours 0 en 2D.
    pub height: f32,
    /// Drapeaux 3D ([`FLAG_AVATAR`], [`FLAG_MOVING`]) ; toujours 0 en 2D.
    pub flags: u8,
    /// Phase 100 : champs présents dans le paquet ([`FIELD_POSITION`], [`FIELD_ROTATION`],
    /// [`FIELD_HEIGHT`], [`FIELD_FLAGS`]). Un champ absent n'a pas changé : le client garde
    /// la dernière valeur reçue. Les anciens formats portent toujours [`FIELDS_ALL`].
    pub fields: u8,
}

impl SnapshotEntity {
    /// Complète les champs que l'instantané ne porte pas avec ceux de `base`, dernière valeur
    /// connue (phase 100).
    #[must_use]
    pub fn complete(&self, base: &Self) -> Self {
        let pick = |field: u8| if self.fields & field != 0 { self } else { base };
        Self {
            net_id: self.net_id,
            position: pick(FIELD_POSITION).position,
            rotation: pick(FIELD_ROTATION).rotation,
            height: pick(FIELD_HEIGHT).height,
            flags: pick(FIELD_FLAGS).flags,
            fields: FIELDS_ALL,
        }
    }
}

/// Champ d'instantané : position dans le plan.
pub const FIELD_POSITION: u8 = 1;
/// Champ d'instantané : rotation (lacet en 3D).
pub const FIELD_ROTATION: u8 = 2;
/// Champ d'instantané : hauteur (3D).
pub const FIELD_HEIGHT: u8 = 4;
/// Champ d'instantané : drapeaux (3D).
pub const FIELD_FLAGS: u8 = 8;
/// Tous les champs.
pub const FIELDS_ALL: u8 = FIELD_POSITION | FIELD_ROTATION | FIELD_HEIGHT | FIELD_FLAGS;

/// Drapeau 3D : avatar (joueur ou bot) dont le client choisit l'animation marche / repos.
pub const FLAG_AVATAR: u8 = 1;
/// Drapeau 3D : l'entité s'est déplacée à ce tick.
///
/// Voyager dans l'instantané (1 octet, seulement quand il change) coûte bien moins que de
/// renvoyer le composant `Animator` en JSON à chaque arrêt / départ de 200 avatars.
pub const FLAG_MOVING: u8 = 2;

/// État complet de l'entité que pilote le client en plus de son avatar (phase 30 : son
/// véhicule ou sa monture), joint à **son** instantané pour la prédiction. Le contenu est
/// opaque pour le réseau : c'est le module de gameplay (ex. `se_vehicle`) qui l'encode et
/// le relit, en pleine précision, pour rejouer les entrées pas encore confirmées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlState {
    /// Identifiant réseau de l'entité pilotée. Celui du joueur lui-même quand il est à pied :
    /// `data` est alors son [`crate::WalkState`] (phase 115).
    pub net_id: u32,
    /// État encodé (au plus [`CONTROL_STATE_MAX`] octets).
    pub data: Vec<u8>,
}

/// Taille maximale de [`ControlState::data`].
pub const CONTROL_STATE_MAX: usize = 512;

/// Instantané envoyé à un client à chaque tick : seulement les entités de sa zone
/// d'intérêt **qui ont changé** (delta), positions quantifiées sur 16 bits autour de
/// `origin` ; le joueur local voyage en pleine précision (prédiction exacte).
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Format des entrées : [`SNAPSHOT_DIMENSION_2D`] ou [`SNAPSHOT_DIMENSION_3D`].
    pub dimension: u8,
    /// Tick du serveur.
    pub tick: u32,
    /// Dernière entrée de ce client appliquée par le serveur (0 = aucune).
    pub ack_input: u32,
    /// Origine de la quantification (centre de la cellule du joueur).
    pub origin: Vec2,
    /// État exact du joueur local (`None` pour un client sans entité).
    pub own: Option<SnapshotEntity>,
    /// Reste exact de la position de `own` (plan, puis hauteur) loin du centre du monde
    /// ([`crate::NetPose::fine`]) ; nul en 2D et près du centre.
    pub own_fine: Vec3,
    /// Autres entités (quantifiées).
    pub entities: Vec<SnapshotEntity>,
    /// Entité pilotée par ce client (véhicule…), en pleine précision (phase 30).
    pub control: Option<ControlState>,
}

fn write_varint(w: &mut ByteWriter, mut v: u32) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            w.u8(byte);
            return;
        }
        w.u8(byte | 0x80);
    }
}

fn read_varint(r: &mut ByteReader<'_>) -> Result<u32, NetError> {
    let mut value = 0u32;
    for shift in [0, 7, 14, 21, 28] {
        let byte = r.u8()?;
        value |= u32::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(NetError::Decode {
        what: "instantané",
        reason: "entier variable trop long".into(),
    })
}

/// Taille encodée d'une entrée d'entité en 2D (pour le budget d'octets).
#[must_use]
pub fn entry_size(net_id: u32) -> usize {
    entry_size_for(net_id, SNAPSHOT_DIMENSION_2D)
}

/// Taille encodée d'une entrée d'entité pour `dimension` (3D : hauteur et drapeaux en plus).
#[must_use]
pub fn entry_size_for(net_id: u32, dimension: u8) -> usize {
    let extra = if dimension == SNAPSHOT_DIMENSION_3D {
        3
    } else {
        0
    };
    let id_bytes = match net_id {
        0..=0x7F => 1,
        0x80..=0x3FFF => 2,
        0x4000..=0x1F_FFFF => 3,
        _ => 4,
    };
    id_bytes + 5 + extra
}

/// Octets fixes d'un instantané sans entité (en-tête + joueur local).
pub const SNAPSHOT_HEADER_BYTES: usize = 1 + 1 + 4 + 4 + 8 + 1 + 4 + 12 + 2 + 1;

/// Octets en plus en 3D sans entité (hauteur f32 et drapeaux du joueur local).
pub const SNAPSHOT_HEADER_BYTES_3D: usize = SNAPSHOT_HEADER_BYTES + 5;

/// Format des entrées d'instantané : 2 = plan X/Y (2D).
pub const SNAPSHOT_DIMENSION_2D: u8 = 2;
/// Format 3D (phase 18) : mêmes entrées, plus la hauteur (Y) — f32 pour le joueur local,
/// i16 quantifié (pas [`POSITION_STEP`], ± 256 m) pour les autres — et un octet de drapeaux.
/// Le plan (X, −Z) sert à l'AOI et la rotation est le lacet.
pub const SNAPSHOT_DIMENSION_3D: u8 = 3;

/// Valeur de « a_joueur » quand le reste de sa position suit ([`Snapshot::own_fine`]).
const OWN_FINE: u8 = 2;

impl Snapshot {
    /// Encode : `3, dimension u8, tick u32, ack u32, origine 2×f32, a_joueur u8, [id u32, x f32, y f32,
    /// rot f32, (3D) hauteur f32 + drapeaux u8], n u16, n × (id varint, x i16, y i16, rot u8,
    /// (3D) hauteur i16 + drapeaux u8), a_contrôle u8, [id u32, taille u8, données]`.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let count = self.entities.len().min(usize::from(u16::MAX));
        let mut w = ByteWriter::with_capacity(SNAPSHOT_HEADER_BYTES + 7 * count);
        w.u8(KIND_SNAPSHOT);
        let three_d = self.dimension == SNAPSHOT_DIMENSION_3D;
        w.u8(if three_d {
            SNAPSHOT_DIMENSION_3D
        } else {
            SNAPSHOT_DIMENSION_2D
        });
        w.u32(self.tick);
        w.u32(self.ack_input);
        w.f32(self.origin.x);
        w.f32(self.origin.y);
        match &self.own {
            Some(own) => {
                let fine = self.own_fine != Vec3::ZERO;
                w.u8(if fine { OWN_FINE } else { 1 });
                w.u32(own.net_id);
                w.f32(own.position.x);
                w.f32(own.position.y);
                w.f32(own.rotation);
                if three_d {
                    w.f32(own.height);
                    w.u8(own.flags);
                }
                if fine {
                    for rest in self.own_fine.to_array() {
                        w.f32(rest);
                    }
                }
            }
            None => w.u8(0),
        }
        w.u16(count as u16);
        for e in &self.entities[..count] {
            write_varint(&mut w, e.net_id);
            w.i16(quantize_coord(e.position.x, self.origin.x));
            w.i16(quantize_coord(e.position.y, self.origin.y));
            w.u8(quantize_angle(e.rotation));
            if three_d {
                w.i16(quantize_coord(e.height, 0.0));
                w.u8(e.flags);
            }
        }
        match &self.control {
            Some(control) => {
                let len = control.data.len().min(CONTROL_STATE_MAX);
                w.u8(1);
                w.u32(control.net_id);
                w.u16(len as u16);
                for byte in &control.data[..len] {
                    w.u8(*byte);
                }
            }
            None => w.u8(0),
        }
        w.finish()
    }

    /// Décode un instantané (positions dé-quantifiées).
    ///
    /// # Errors
    /// [`NetError::Decode`] si le paquet est tronqué ou d'un autre type.
    pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
        // Phase 35 : instantané compact (bit à bit).
        if bytes.first() == Some(&crate::packed::KIND_SNAPSHOT_PACKED) {
            return crate::packed::decode_packed(bytes);
        }
        // Phase 100 : delta par champ (2D et 3D).
        if bytes.first() == Some(&crate::delta::KIND_SNAPSHOT_DELTA) {
            return crate::delta::decode_delta(bytes);
        }
        let mut r = ByteReader::new(bytes, "instantané");
        let kind = r.u8()?;
        if kind != KIND_SNAPSHOT {
            return Err(NetError::Decode {
                what: "instantané",
                reason: format!("type {kind} reçu, {KIND_SNAPSHOT} attendu"),
            });
        }
        let dimension = r.u8()?;
        if dimension != SNAPSHOT_DIMENSION_2D && dimension != SNAPSHOT_DIMENSION_3D {
            return Err(NetError::Decode {
                what: "instantané",
                reason: format!(
                    "dimension {dimension} non gérée par ce client (attendu {SNAPSHOT_DIMENSION_2D} ou {SNAPSHOT_DIMENSION_3D})"
                ),
            });
        }
        let three_d = dimension == SNAPSHOT_DIMENSION_3D;
        let tick = r.u32()?;
        let ack_input = r.u32()?;
        let origin = Vec2::new(r.f32()?, r.f32()?);
        let mut own_fine = Vec3::ZERO;
        let own_kind = r.u8()?;
        let own = if own_kind != 0 {
            let net_id = r.u32()?;
            let position = Vec2::new(r.f32()?, r.f32()?);
            let rotation = r.f32()?;
            let (height, flags) = if three_d {
                (r.f32()?, r.u8()?)
            } else {
                (0.0, 0)
            };
            if own_kind == OWN_FINE {
                own_fine = Vec3::new(r.f32()?, r.f32()?, r.f32()?);
            }
            Some(SnapshotEntity {
                fields: crate::protocol::FIELDS_ALL,
                net_id,
                position,
                rotation,
                height,
                flags,
            })
        } else {
            None
        };
        let count = r.u16()?;
        let mut entities = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let net_id = read_varint(&mut r)?;
            let x = dequantize_coord(r.i16()?, origin.x);
            let y = dequantize_coord(r.i16()?, origin.y);
            let rotation = dequantize_angle(r.u8()?);
            let (height, flags) = if three_d {
                (dequantize_coord(r.i16()?, 0.0), r.u8()?)
            } else {
                (0.0, 0)
            };
            entities.push(SnapshotEntity {
                fields: crate::protocol::FIELDS_ALL,
                net_id,
                position: Vec2::new(x, y),
                rotation,
                height,
                flags,
            });
        }
        let control = if r.u8()? == 1 {
            let net_id = r.u32()?;
            let len = r.u16()?;
            let mut data = Vec::with_capacity(usize::from(len).min(CONTROL_STATE_MAX));
            for _ in 0..len {
                data.push(r.u8()?);
            }
            Some(ControlState { net_id, data })
        } else {
            None
        };
        Ok(Self {
            dimension,
            tick,
            ack_input,
            origin,
            own,
            own_fine,
            entities,
            control,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_is_readable_json() {
        let hello = ClientMessage::Hello {
            protocol_version: 1,
            name: "Alice".into(),
            session_token: None,
            account: None,
            password: None,
            mods: Vec::new(),
        };
        let text = String::from_utf8(encode_json(&hello)).unwrap();
        assert_eq!(text, r#"{"hello":{"protocol_version":1,"name":"Alice"}}"#);
        let back: ClientMessage = decode_json(text.as_bytes(), "hello").unwrap();
        assert_eq!(back, hello);
    }

    #[test]
    fn reject_message_says_update_via_steam() {
        let reason = RejectReason::ProtocolTooOld {
            client: 0,
            server: PROTOCOL_VERSION,
        };
        assert!(reason.message().contains("Installe la dernière version"));
    }

    #[test]
    fn quantization_is_bounded() {
        assert_eq!(quantize_coord(1e9, 0.0), i16::MAX);
        assert!((dequantize_coord(quantize_coord(75.3, 10.0), 10.0) - 75.3).abs() <= POSITION_STEP);
        assert_eq!(quantize_angle(std::f32::consts::TAU), 0);
        assert_eq!(quantize_angle(-std::f32::consts::FRAC_PI_2), 192);
    }

    #[test]
    fn binary_round_trips() {
        let frame = InputFrame {
            first_seq: 41,
            inputs: vec![
                MoveInput::new(1, 0),
                MoveInput::new(-1, 1).with_buttons(0b101),
            ],
        };
        assert_eq!(InputFrame::decode(&frame.encode()).unwrap(), frame);
        let own = SnapshotEntity {
            fields: crate::protocol::FIELDS_ALL,
            net_id: 1,
            position: Vec2::new(1000.123, -2.5),
            rotation: 0.1,
            height: 0.0,
            flags: 0,
        };
        let snap = Snapshot {
            dimension: SNAPSHOT_DIMENSION_2D,
            tick: 9,
            ack_input: 42,
            origin: Vec2::new(1000.0, 0.0),
            own: Some(own),
            own_fine: Vec3::ZERO,
            entities: vec![
                SnapshotEntity {
                    fields: crate::protocol::FIELDS_ALL,
                    net_id: 3,
                    position: Vec2::new(1001.5, -2.0),
                    rotation: 0.25,
                    height: 0.0,
                    flags: 0,
                },
                SnapshotEntity {
                    fields: crate::protocol::FIELDS_ALL,
                    net_id: 300,
                    position: Vec2::new(950.0, 60.0),
                    rotation: 0.0,
                    height: 0.0,
                    flags: 0,
                },
            ],
            control: None,
        };
        let bytes = snap.encode();
        assert_eq!(
            bytes.len(),
            SNAPSHOT_HEADER_BYTES + entry_size(3) + entry_size(300)
        );
        let back = Snapshot::decode(&bytes).unwrap();
        assert_eq!(back.own, Some(own), "joueur local en pleine précision");
        for (a, b) in back.entities.iter().zip(&snap.entities) {
            assert_eq!(a.net_id, b.net_id);
            assert!((a.position - b.position).length() < POSITION_STEP);
            assert!((a.rotation - b.rotation).abs() < 0.03);
        }
        assert!(Snapshot::decode(&frame.encode()).is_err());

        // 3D : la hauteur voyage (f32 pour le joueur local, i16 pour les autres).
        let mut snap3 = snap.clone();
        snap3.dimension = SNAPSHOT_DIMENSION_3D;
        if let Some(own) = &mut snap3.own {
            own.height = 1.234_567;
        }
        snap3.entities[0].height = 12.3;
        snap3.entities[1].height = -4.0;
        snap3.entities[1].flags = FLAG_AVATAR | FLAG_MOVING;
        let bytes = snap3.encode();
        assert_eq!(
            bytes.len(),
            SNAPSHOT_HEADER_BYTES_3D
                + entry_size_for(3, SNAPSHOT_DIMENSION_3D)
                + entry_size_for(300, SNAPSHOT_DIMENSION_3D)
        );
        let back = Snapshot::decode(&bytes).unwrap();
        assert_eq!(back.dimension, SNAPSHOT_DIMENSION_3D);
        assert_eq!(back.own, snap3.own);
        assert!((back.entities[0].height - 12.3).abs() < POSITION_STEP);
        assert!((back.entities[1].height + 4.0).abs() < POSITION_STEP);
        assert_eq!(back.entities[1].flags, FLAG_AVATAR | FLAG_MOVING);

        // Phase 30 : état de l'entité pilotée, recopié à l'octet près.
        snap3.control = Some(ControlState {
            net_id: 77,
            data: (0..90).collect(),
        });
        let back = Snapshot::decode(&snap3.encode()).unwrap();
        assert_eq!(back.control, snap3.control);
    }
}
