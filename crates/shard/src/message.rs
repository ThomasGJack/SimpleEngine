//! Messages échangés entre shards (JSON sur le lien : lisibles, versionnables).

use std::net::SocketAddr;

use glam::Vec2;
use se_ecs::SerializedComponents;
use se_net::ExportedViewer;
use serde::{Deserialize, Serialize};

use crate::weather::ZoneWeather;

/// Zone du monde ou instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShardKind {
    /// Rectangle de la carte `.secluster`.
    Zone,
    /// Serveur d'instance (donjon…), créé à la demande.
    Instance,
}

/// État d'un fantôme : entité possédée par un shard voisin, proche de la frontière.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhostState {
    /// Identifiant réseau (unique dans le cluster).
    pub net_id: u32,
    /// Position (m).
    pub position: Vec2,
    /// Rotation (rad).
    pub rotation: f32,
    /// Couche.
    #[serde(default)]
    pub layer: u32,
    /// Composants (sprite, nom…), seulement quand le fantôme apparaît.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<SerializedComponents>,
}

/// État publié régulièrement par chaque shard (outil MCP `list_shards`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShardStatus {
    /// Nom du shard.
    pub name: String,
    /// Zone ou instance.
    pub kind: ShardKind,
    /// Adresse UDP où les clients se connectent.
    pub addr: Option<SocketAddr>,
    /// Vrais joueurs (y compris ceux en cours d'arrivée).
    pub players: usize,
    /// Bots.
    pub bots: usize,
    /// Fantômes reçus des voisins.
    pub ghosts: usize,
    /// Ticks exécutés.
    pub tick: u64,
    /// Durée moyenne d'un tick sur la dernière seconde (ms).
    pub tick_ms_avg: f64,
    /// Durée maximale d'un tick sur la dernière seconde (ms).
    pub tick_ms_max: f64,
    /// Transferts reçus depuis le démarrage.
    pub transfers_in: u64,
    /// Transferts envoyés depuis le démarrage.
    pub transfers_out: u64,
}

/// Message d'un shard à un autre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShardMessage {
    /// Une entité change de propriétaire : le destinataire la possède dès réception.
    Handoff {
        /// État du joueur / bot.
        viewer: ExportedViewer,
        /// Ses composants (sprite, nom…), `Transform` exclu.
        components: SerializedComponents,
    },
    /// Fantômes de l'expéditeur visibles depuis le destinataire (liste complète : une
    /// entité absente plusieurs fois de suite disparaît).
    Ghosts {
        /// Tick de l'expéditeur.
        tick: u64,
        /// Fantômes.
        ghosts: Vec<GhostState>,
    },
    /// État de l'expéditeur.
    Status(ShardStatus),
    /// Environnement de la zone de l'expéditeur, à reprendre s'il est plus récent.
    Weather(Box<ZoneWeather>),
    /// Demande de fermeture d'une instance ; ses occupants partent vers `return_to`.
    Close {
        /// Zone où renvoyer les joueurs et bots encore présents.
        return_to: Option<String>,
    },
}
