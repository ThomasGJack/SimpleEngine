//! Phase 135 : arrivées et départs des joueurs pour les scripts (`on_player_join`,
//! `on_player_leave`) et étiquette `Player` lue par les zones et les scripts.
//!
//! Les joueurs sont lus dans l'ECS plutôt que dans les événements réseau : connexion,
//! reprise de session et transfert entre shards passent ainsi par le même chemin.

use std::collections::BTreeMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_command::{EntityId, Signal, Signals, assign_ids};
use se_ecs::ComponentRegistry;

/// Joueurs déjà annoncés aux scripts.
#[derive(Debug, Default)]
pub struct ScriptPlayers {
    known: BTreeMap<EntityId, String>,
}

impl ScriptPlayers {
    /// À appeler avant chaque tick de logique.
    pub fn update(&mut self, world: &mut World, registry: &ComponentRegistry) {
        let mut query = world.query::<(Entity, &se_net::Player, Option<&se_script::Player>)>();
        // Personne n'est arrivé ni parti : rien à écrire, rien à allouer.
        let mut settled = 0;
        let changed = query.iter(world).any(|(e, p, tag)| {
            settled += 1;
            let known = world
                .get::<EntityId>(e)
                .is_some_and(|id| self.known.contains_key(id));
            !known || tag.is_none_or(|t| t.name != p.name)
        });
        if !changed && settled == self.known.len() {
            return;
        }
        let players: Vec<(Entity, String, bool)> = query
            .iter(world)
            .map(|(e, p, tag)| (e, p.name.clone(), tag.is_some_and(|t| t.name == p.name)))
            .collect();
        if players.is_empty() && self.known.is_empty() {
            return;
        }
        let mut untagged = false;
        for (entity, name, tagged) in &players {
            if !tagged {
                untagged = true;
                world
                    .entity_mut(*entity)
                    .insert(se_script::Player { name: name.clone() });
            }
        }
        if untagged {
            assign_ids(world, registry);
        }
        let present: BTreeMap<EntityId, String> = players
            .into_iter()
            .filter_map(|(e, name, _)| Some((*world.get::<EntityId>(e)?, name)))
            .collect();
        let mut signals = Vec::new();
        for (player, name) in &self.known {
            if !present.contains_key(player) {
                signals.push((*player, name.clone(), false));
            }
        }
        for (player, name) in &present {
            if !self.known.contains_key(player) {
                signals.push((*player, name.clone(), true));
            }
        }
        self.known = present;
        if signals.is_empty() {
            return;
        }
        let mut queue = world.get_resource_or_insert_with(Signals::default);
        for (player, name, joined) in signals {
            queue.push(Signal::Player {
                player,
                name,
                joined,
            });
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn players_are_tagged_and_announced_once() {
        let mut registry = ComponentRegistry::with_base_components();
        se_script::register_script_component(&mut registry).unwrap();
        let mut world = World::new();
        let mut players = ScriptPlayers::default();
        let ana = world
            .spawn((
                se_net::Player {
                    client_id: 1,
                    name: "Ana".into(),
                },
                se_ecs::Transform::default(),
            ))
            .id();
        players.update(&mut world, &registry);
        players.update(&mut world, &registry);
        let id = *world.get::<EntityId>(ana).unwrap();
        assert_eq!(world.get::<se_script::Player>(ana).unwrap().name, "Ana");
        world.despawn(ana);
        players.update(&mut world, &registry);
        let signal = |joined| Signal::Player {
            player: id,
            name: "Ana".into(),
            joined,
        };
        let queue = world.resource::<Signals>();
        assert_eq!(
            queue.since(0).0.cloned().collect::<Vec<_>>(),
            vec![signal(true), signal(false)]
        );
    }
}
