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
//! [`PROTOCOL_VERSION`] et permet de répondre un refus clair (« Mets à jour via Steam »).

use std::time::Duration;

use glam::Vec2;
use renet2::{ChannelConfig, ConnectionConfig, SendType};
use se_ecs::SerializedComponents;
use serde::{Deserialize, Serialize};

use crate::NetError;
use crate::codec::{ByteReader, ByteWriter};
use crate::movement::MoveInput;

/// Version du protocole de jeu. À incrémenter à chaque changement incompatible des messages.
/// Historique : 1 = phase 8 ; 2 = phase 11 (message `resource`) ; 3 = phase 13
/// (`update_announce`, `restarting`).
pub const PROTOCOL_VERSION: u32 = 3;

/// Identifiant `netcode`, **fixe** pour toujours (voir la doc du module).
pub const NETCODE_PROTOCOL_ID: u64 = 0x5345_4E45_5400_0001;

/// Canal non fiable : instantanés et entrées.
pub const CHANNEL_UNRELIABLE: u8 = 0;
/// Canal fiable et ordonné : handshake, apparition / mise à jour / disparition d'entités.
pub const CHANNEL_RELIABLE: u8 = 1;

/// Nombre d'entrées renvoyées à chaque paquet (redondance contre les pertes).
pub const INPUT_REDUNDANCY: usize = 8;

const KIND_INPUT: u8 = 1;
const KIND_SNAPSHOT: u8 = 2;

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
    },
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
}

impl RejectReason {
    /// Message à afficher au joueur.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::ProtocolTooOld { client, server } => format!(
                "Ton jeu n'est plus à jour (protocole {client}, serveur {server}). Mets à jour via Steam."
            ),
            Self::ProtocolTooNew { client, server } => format!(
                "Le serveur n'est pas encore à jour (protocole {server}, ton jeu {client}). Réessaie dans quelques minutes."
            ),
            Self::InvalidHello { detail } => {
                format!("Connexion refusée par le serveur : premier message invalide ({detail}).")
            }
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
    },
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
        /// Composants modifiés.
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
    /// Le serveur sauvegarde le monde et redémarre maintenant : le client garde son jeton,
    /// affiche l'écran de mise à jour et se reconnecte seul.
    Restarting {
        /// Message affiché aux joueurs.
        message: String,
    },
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
    /// Encode en binaire : `1, first_seq u32, n u8, n × (x i8, y i8)`.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let count = self.inputs.len().min(255);
        let mut w = ByteWriter::with_capacity(6 + 2 * count);
        w.u8(KIND_INPUT);
        w.u32(self.first_seq);
        w.u8(count as u8);
        for input in &self.inputs[..count] {
            w.i8(input.x);
            w.i8(input.y);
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
            let x = r.i8()?;
            let y = r.i8()?;
            inputs.push(MoveInput::new(x, y));
        }
        Ok(Self { first_seq, inputs })
    }
}

/// Position d'une entité dans un instantané.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapshotEntity {
    /// Identifiant réseau.
    pub net_id: u32,
    /// Position (m).
    pub position: Vec2,
    /// Rotation (rad).
    pub rotation: f32,
}

/// Instantané envoyé à un client à chaque tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Tick du serveur.
    pub tick: u32,
    /// Dernière entrée de ce client appliquée par le serveur (0 = aucune).
    pub ack_input: u32,
    /// Entités visibles.
    pub entities: Vec<SnapshotEntity>,
}

impl Snapshot {
    /// Encode en binaire : `2, tick u32, ack u32, n u16, n × (id u32, x f32, y f32, rot f32)`.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let count = self.entities.len().min(usize::from(u16::MAX));
        let mut w = ByteWriter::with_capacity(11 + 16 * count);
        w.u8(KIND_SNAPSHOT);
        w.u32(self.tick);
        w.u32(self.ack_input);
        w.u16(count as u16);
        for e in &self.entities[..count] {
            w.u32(e.net_id);
            w.f32(e.position.x);
            w.f32(e.position.y);
            w.f32(e.rotation);
        }
        w.finish()
    }

    /// Décode un instantané.
    ///
    /// # Errors
    /// [`NetError::Decode`] si le paquet est tronqué ou d'un autre type.
    pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
        let mut r = ByteReader::new(bytes, "instantané");
        let kind = r.u8()?;
        if kind != KIND_SNAPSHOT {
            return Err(NetError::Decode {
                what: "instantané",
                reason: format!("type {kind} reçu, {KIND_SNAPSHOT} attendu"),
            });
        }
        let tick = r.u32()?;
        let ack_input = r.u32()?;
        let count = r.u16()?;
        let mut entities = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let net_id = r.u32()?;
            let x = r.f32()?;
            let y = r.f32()?;
            let rotation = r.f32()?;
            entities.push(SnapshotEntity {
                net_id,
                position: Vec2::new(x, y),
                rotation,
            });
        }
        Ok(Self {
            tick,
            ack_input,
            entities,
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
        assert!(reason.message().contains("Mets à jour via Steam"));
    }

    #[test]
    fn binary_round_trips() {
        let frame = InputFrame {
            first_seq: 41,
            inputs: vec![MoveInput::new(1, 0), MoveInput::new(-1, 1)],
        };
        assert_eq!(InputFrame::decode(&frame.encode()).unwrap(), frame);
        let snap = Snapshot {
            tick: 9,
            ack_input: 42,
            entities: vec![SnapshotEntity {
                net_id: 3,
                position: Vec2::new(1.5, -2.0),
                rotation: 0.25,
            }],
        };
        assert_eq!(Snapshot::decode(&snap.encode()).unwrap(), snap);
        assert!(Snapshot::decode(&frame.encode()).is_err());
    }
}
