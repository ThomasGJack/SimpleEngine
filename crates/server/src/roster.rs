//! Joueurs présents : liste envoyée aux clients ([`se_net::roster`]), arrivées et départs écrits
//! dans le chat.

use std::collections::BTreeMap;

use bevy_ecs::world::World;
use se_net::roster::{ROSTER_KIND, RosterEntry, RosterMessage};
use se_net::{NetId, NetServer, ServerEvent};
use se_vehicle::Seated;

/// Au-delà de ce nombre de joueurs, arrivées et départs ne sont plus écrits dans le chat : ils
/// en chasseraient les messages.
const ANNOUNCE_UP_TO: usize = 40;

/// Joueurs connectés.
#[derive(Debug, Default)]
pub struct Presence {
    /// Connexion et joueur, par ordre d'arrivée : la liste affichée garde cet ordre.
    players: Vec<(u64, RosterEntry)>,
    /// Dernière place dite à chaque joueur.
    seats: BTreeMap<u64, (u32, u8)>,
}

impl Presence {
    /// Suit les arrivées et les départs. Rend les lignes à écrire dans le chat.
    pub fn on_events(&mut self, net: &mut NetServer, events: &[ServerEvent]) -> Vec<String> {
        let mut lines = Vec::new();
        for event in events {
            match event {
                ServerEvent::PlayerJoined {
                    client_id,
                    name,
                    net_id,
                    resumed,
                } => {
                    let entry = RosterEntry {
                        id: *net_id,
                        name: name.clone(),
                    };
                    // Revenu avant la fin de son ancienne connexion : il ne compte qu'une fois.
                    self.players
                        .retain(|(id, p)| id != client_id && p.id != *net_id);
                    self.tell(net, &RosterMessage::Join(entry.clone()));
                    self.players.push((*client_id, entry));
                    self.seats.remove(client_id);
                    let all =
                        RosterMessage::All(self.players.iter().map(|(_, p)| p.clone()).collect());
                    send(net, *client_id, &all);
                    lines.push(if *resumed {
                        format!("{name} est de retour")
                    } else {
                        format!("{name} a rejoint la partie")
                    });
                }
                ServerEvent::Disconnected { client_id, .. } => {
                    self.seats.remove(client_id);
                    // Absent de la liste : ce joueur est déjà revenu par une autre connexion.
                    let Some(at) = self.players.iter().position(|(id, _)| id == client_id) else {
                        continue;
                    };
                    let (_, gone) = self.players.remove(at);
                    self.tell(net, &RosterMessage::Leave(gone.id));
                    lines.push(format!("{} a quitté la partie", gone.name));
                }
                _ => {}
            }
        }
        if self.players.len() > ANNOUNCE_UP_TO {
            lines.clear();
        }
        lines
    }

    /// Dit à chaque joueur dans quel véhicule il est assis, quand cela change.
    pub fn send_seats(&mut self, net: &mut NetServer, world: &World) {
        for (client_id, player) in &self.players {
            let seat = net
                .entity_of(player.id)
                .and_then(|e| world.get::<Seated>(e))
                .and_then(|s| {
                    let vehicle = se_ecs::peek_entity(world, s.vehicle)?;
                    Some((world.get::<NetId>(vehicle)?.0, s.seat))
                });
            if self.seats.get(client_id) != seat.as_ref() {
                match seat {
                    Some(seat) => self.seats.insert(*client_id, seat),
                    None => self.seats.remove(client_id),
                };
                send(net, *client_id, &RosterMessage::Seat(seat));
            }
        }
    }

    fn tell(&self, net: &mut NetServer, message: &RosterMessage) {
        for (client_id, _) in &self.players {
            send(net, *client_id, message);
        }
    }
}

fn send(net: &mut NetServer, client_id: u64, message: &RosterMessage) {
    // Des nombres et des textes : la conversion ne peut pas échouer.
    if let Ok(payload) = serde_json::to_value(message) {
        net.send_extension(client_id, ROSTER_KIND, payload);
    }
}
