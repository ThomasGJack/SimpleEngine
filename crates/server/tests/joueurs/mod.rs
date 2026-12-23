//! Comparaison de ce que voit un joueur avec le monde du serveur, commune aux longues parties.

use bevy_ecs::prelude::*;
use glam::{Quat, Vec3};
use se_ecs::{Parent, Transform3d};
use se_net::{NetClient, NetId, Player, Replicated, ReplicationRegistry};
use server::GameServer;

/// Pose de chaque objet répliqué du serveur.
pub type Poses = std::collections::BTreeMap<u32, (Vec3, Quat)>;

/// Poses actuelles au serveur.
pub fn poses(world: &mut World) -> Poses {
    world
        .query_filtered::<(&NetId, &Transform3d), With<Replicated>>()
        .iter(world)
        .map(|(id, t)| (id.0, (t.translation, t.quat())))
        .collect()
}

/// Écarts entre ce que voit un joueur et le monde du serveur.
///
/// Les objets encore en mouvement sont ignorés : le client les montre
/// volontairement avec un peu de retard.
pub fn differences(
    game: &mut GameServer,
    (net, shown_world): (&NetClient, &World),
    before: &Poses,
) -> Vec<String> {
    let Some(me) = net.player() else {
        return vec!["pas d'avatar".into()];
    };
    let registry = game.engine.registry.clone();
    let world = &mut game.engine.world;
    // Un avatar affiché n'a ni capsule ni le même clip : le client l'anime lui-même.
    let avatars: Vec<u32> = world
        .query_filtered::<&NetId, With<Player>>()
        .iter(world)
        .map(|id| id.0)
        .collect();
    let truth: Vec<(u32, Entity)> = world
        .query_filtered::<(Entity, &NetId), With<Replicated>>()
        .iter(world)
        .map(|(e, id)| (id.0, e))
        .collect();
    let mirror: std::collections::BTreeMap<u32, Entity> = net.mirror_entities().collect();
    let mut out = Vec::new();
    for id in mirror.keys() {
        if !truth.iter().any(|(t, _)| t == id) {
            out.push(format!("{id} : fantôme, supprimé au serveur"));
        }
    }
    for (id, entity) in truth {
        if !game.net.knows(me, id) || avatars.contains(&id) {
            continue;
        }
        let Some(shown) = mirror.get(&id) else {
            out.push(format!("{id} : jamais apparu"));
            continue;
        };
        for name in registry.names() {
            if !game.net.replicates(name) || ["Transform", "Transform3d", "Parent"].contains(&name)
            {
                continue;
            }
            let read = |world: &World, e| {
                let mut v = registry.get(world, e, name).ok().flatten();
                if let Some(v) = &mut v {
                    ReplicationRegistry::strip_local(name, v);
                }
                v
            };
            let (mut right, seen) = (read(world, entity), read(shown_world, *shown));
            // Le réseau cite les objets par leur identifiant réseau.
            if let (Some(right), true, Some(links)) = (
                &mut right,
                ReplicationRegistry::cites_net_ids(name),
                registry.entity_links(name),
            ) {
                links(right, &mut |id| {
                    let target = se_ecs::peek_entity(world, se_ecs::EntityId(id))?;
                    world.get::<NetId>(target).map(|id| u64::from(id.0))
                });
            }
            if right != seen {
                out.push(format!(
                    "{id} {name} : {right:?} au serveur, {seen:?} affiché"
                ));
            }
        }
        let (Some(right), Some(seen)) = (
            world.get::<Transform3d>(entity),
            shown_world.get::<Transform3d>(*shown),
        ) else {
            continue;
        };
        if before.get(&id).is_none_or(|(at, turn)| {
            at.distance(right.translation) > 0.002
                || turn.angle_between(right.quat()).to_degrees() > 0.1
        }) {
            continue;
        }
        let gap = right.translation.distance(seen.translation);
        let turn = right.quat().angle_between(seen.quat()).to_degrees();
        let parent = world.get::<Parent>(entity).is_some();
        if gap > 0.03 || turn > 1.5 || right.scale.distance(seen.scale) > 0.01 {
            out.push(format!(
                "{id} (attaché : {parent}) : écart {gap:.3} m, {turn:.1}°, {right:?} / {seen:?}"
            ));
        }
    }
    out
}
