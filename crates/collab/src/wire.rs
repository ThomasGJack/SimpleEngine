//! Messages échangés (une ligne JSON par message).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;

use se_command::{Command, EntityId};
use se_ecs::SerializedComponents;
use serde::{Deserialize, Serialize};

/// Version du protocole de collaboration.
/// 2 = phase 110 (composant `Parent`).
pub const PROTOCOL_VERSION: u32 = 2;

/// Qui est derrière un éditeur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerKind {
    /// Une personne.
    Human,
    /// Une IA (client MCP qui édite par un éditeur).
    Ai,
}

/// Un éditeur de la session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerInfo {
    /// Numéro dans la session (0 = hôte).
    pub id: u32,
    /// Nom affiché.
    pub name: String,
    /// Humain ou IA.
    pub kind: PeerKind,
    /// Entité sélectionnée.
    pub selected: Option<EntityId>,
    /// Commandes envoyées depuis l'arrivée.
    pub edits: u64,
}

/// Photographie de la scène : entités et composants, par ID.
pub type Snapshot = Vec<(EntityId, SerializedComponents)>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Msg {
    Hello {
        protocol: u32,
        token: String,
        name: String,
        kind: PeerKind,
    },
    Welcome {
        peer: u32,
        snapshot: Snapshot,
        peers: Vec<PeerInfo>,
    },
    Refused {
        reason: String,
    },
    /// Éditeur → hôte : commandes déjà appliquées localement.
    Commands {
        commands: Vec<Command>,
    },
    /// Hôte → éditeurs : commande acceptée, dans l'ordre qui fait foi.
    Apply {
        origin: u32,
        command: Command,
    },
    /// Hôte → éditeur : sa commande a été refusée ; voici la scène de référence.
    Resync {
        reason: String,
        snapshot: Snapshot,
    },
    Presence {
        selected: Option<EntityId>,
    },
    Roster {
        peers: Vec<PeerInfo>,
    },
}

pub(crate) fn send(stream: &mut TcpStream, msg: &Msg) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(msg).map_err(std::io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line)
}

/// Lit les messages d'un flux jusqu'à sa fermeture ; `on_msg` renvoie `false` pour arrêter.
pub(crate) fn read_loop(stream: TcpStream, mut on_msg: impl FnMut(Result<Msg, String>) -> bool) {
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg =
            serde_json::from_str::<Msg>(&line).map_err(|e| format!("message illisible : {e}"));
        if !on_msg(msg) {
            break;
        }
    }
}
