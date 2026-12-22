//! Phase 136 : messages `net.*` entre les scripts du serveur et ceux des joueurs.

use std::collections::BTreeMap;

use bevy_ecs::world::World;
use se_command::{EntityId, entity_by_id};
use se_net::{NetServer, Player};
use se_script_api::NetOutbox;
use se_script_api::net::{MAX_MESSAGES_PER_TICK, SCRIPT_MESSAGE_KIND};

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
