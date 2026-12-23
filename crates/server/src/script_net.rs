//! Phase 136 : messages `net.*` entre les scripts du serveur et ceux des joueurs.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_command::{EntityId, entity_by_id};
use se_net::{NetServer, Player, clean_line};
use se_script::{LogLevel, ScriptHost};
use se_script_api::NetOutbox;
use se_script_api::net::{MAX_MESSAGES_PER_TICK, SCRIPT_ERROR_KIND, SCRIPT_MESSAGE_KIND};
use serde::Deserialize;

/// Remet aux scripts (`net.on`) les messages des joueurs. L'expéditeur est celui de la
/// connexion ; au-delà de [`MAX_MESSAGES_PER_TICK`] par joueur, les messages sont ignorés.
pub fn receive(net: &mut NetServer, world: &mut World) {
    let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
    for message in net.drain_extensions_of(SCRIPT_MESSAGE_KIND) {
        let count = counts.entry(message.client_id).or_default();
        *count += 1;
        if *count > MAX_MESSAGES_PER_TICK {
            if *count == MAX_MESSAGES_PER_TICK + 1 {
                eprintln!(
                    "joueur {} : plus de {MAX_MESSAGES_PER_TICK} messages de script en un \
                     tick, la suite est ignorée",
                    message.net_id
                );
            }
            continue;
        }
        let from = net
            .entity_of(message.net_id)
            .and_then(|e| world.get::<EntityId>(e).copied());
        // Joueur déjà parti : personne à qui attribuer la demande.
        if from.is_none() {
            continue;
        }
        if let Err(e) = se_script_api::receive(world, &message.payload, from) {
            eprintln!("joueur {} : {e}", message.net_id);
        }
    }
}

/// La même erreur, chez un ou plusieurs joueurs, n'est redite qu'après ce délai.
const SAME_ERROR_EVERY: Duration = Duration::from_secs(60);
/// Erreurs différentes montrées pendant ce délai : un joueur ne noie pas le journal.
const MAX_ERRORS: usize = 50;
/// Longueur gardée d'un message et d'un nom de fichier (caractères).
const MAX_ERROR_TEXT: usize = 400;
const MAX_ERROR_FILE: usize = 120;

#[derive(Deserialize)]
struct ClientError {
    file: String,
    #[serde(default)]
    line: Option<u32>,
    message: String,
}

/// Erreurs des scripts `client/`, dites par les joueurs : elles rejoignent le journal du serveur
/// (console, `get_logs`), sinon le créateur ne sait pas pourquoi son script ne fait rien.
#[derive(Default)]
pub struct ClientErrors {
    shown: VecDeque<(Instant, String)>,
}

impl ClientErrors {
    /// Relève les erreurs reçues.
    pub fn receive(&mut self, net: &mut NetServer, world: &mut World) {
        let messages = net.drain_extensions_of(SCRIPT_ERROR_KIND);
        if messages.is_empty() {
            return;
        }
        let now = Instant::now();
        while self
            .shown
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > SAME_ERROR_EVERY)
        {
            self.shown.pop_front();
        }
        for message in messages {
            let Ok(error) = serde_json::from_value::<ClientError>(message.payload) else {
                continue;
            };
            let file = clean_line(&error.file, MAX_ERROR_FILE);
            let text = clean_line(&error.message, MAX_ERROR_TEXT);
            let key = format!("{file}:{:?}:{text}", error.line);
            if self.shown.len() >= MAX_ERRORS || self.shown.iter().any(|(_, k)| *k == key) {
                continue;
            }
            self.shown.push_back((now, key));
            let who = net
                .entity_of(message.net_id)
                .and_then(|e| world.get::<Player>(e))
                .map_or_else(|| "un joueur".to_owned(), |p| p.name.clone());
            let text = format!("chez {who} : {text}");
            eprintln!("[erreur] {file} : {text}");
            if let Some(mut host) = world.get_non_send_mut::<ScriptHost>() {
                host.logs.push(LogLevel::Error, &file, error.line, text);
            }
        }
    }
}

/// Envoie les messages déposés par les scripts pendant le tick.
pub fn send(net: &mut NetServer, world: &mut World) {
    let messages = match world.get_resource_mut::<NetOutbox>() {
        Some(mut outbox) if !outbox.0.is_empty() => std::mem::take(&mut outbox.0),
        _ => return,
    };
    let mut query = world.query::<&Player>();
    let everyone: Vec<u64> = query.iter(world).map(|p| p.client_id).collect();
    for message in messages {
        match message.to {
            Some(id) => {
                let client = entity_by_id(world, id)
                    .ok()
                    .and_then(|e| world.get::<Player>(e))
                    .map(|p| p.client_id);
                if let Some(client) = client {
                    net.send_extension(client, SCRIPT_MESSAGE_KIND, message.payload);
                }
            }
            None => {
                for client in &everyone {
                    net.send_extension(*client, SCRIPT_MESSAGE_KIND, message.payload.clone());
                }
            }
        }
    }
}
