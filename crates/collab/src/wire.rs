//! Messages échangés (une ligne JSON par message).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::Duration;

use se_command::{Command, EntityId};
use se_ecs::SerializedComponents;
use serde::{Deserialize, Serialize};

/// Version du protocole de collaboration.
/// 2 = phase 110 (composant `Parent`) ; 3 = commande `restore_placement`.
pub const PROTOCOL_VERSION: u32 = 3;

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

/// Temps laissé à un nouveau venu pour envoyer son bonjour, et à un éditeur pour lire ce
/// qu'on lui envoie (au-delà, il est déconnecté au lieu de figer l'hôte).
pub(crate) const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// Taille du bonjour, envoyé avant que le jeton soit vérifié.
pub(crate) const MAX_HELLO: u64 = 64 << 10;
/// Taille des messages d'un invité admis (un lot de commandes).
pub(crate) const MAX_COMMANDS: u64 = 64 << 20;
/// Taille des messages de l'hôte (scène entière comprise).
pub(crate) const MAX_SCENE: u64 = 1 << 30;

/// Lit les messages d'un flux jusqu'à sa fermeture ; `on_msg` renvoie `false` pour arrêter.
/// Un message plus long que la limite (`first` pour le premier, puis `next`) coupe la
/// connexion : sans cela, une ligne sans fin remplirait la mémoire.
pub(crate) fn read_loop(
    stream: TcpStream,
    first: u64,
    next: u64,
    mut on_msg: impl FnMut(Result<Msg, String>) -> bool,
) {
    let mut reader = BufReader::new(stream);
    let mut limit = first;
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.by_ref().take(limit).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.last() != Some(&b'\n') {
            if line.len() as u64 >= limit {
                on_msg(Err(format!(
                    "message de plus de {limit} octets : connexion coupée"
                )));
            }
            break;
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if limit == first {
            let _ = reader.get_ref().set_read_timeout(None);
        }
        limit = next;
        let msg =
            serde_json::from_slice::<Msg>(&line).map_err(|e| format!("message illisible : {e}"));
        if !on_msg(msg) {
            break;
        }
    }
    let _ = reader.get_ref().shutdown(Shutdown::Both);
}
