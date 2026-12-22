//! Instantané du monde du serveur pour un redémarrage planifié (phase 13).
//!
//! À l'arrêt, le serveur écrit le monde (sans les entités des joueurs, dont la position vit
//! dans les sessions) au format `.sescene` ; au redémarrage, il le relit à la place de la
//! scène de départ. Les positions des joueurs passent par la persistance des sessions.

use std::path::Path;

use bevy_ecs::world::World;
use se_core::{Tick, scene_entities, scene_of_entities_with_ids};
use se_ecs::{ComponentRegistry, EntityId, IdAllocator};

use crate::{NetError, Player, Replicated};

/// Nom du fichier de l'instantané dans le dossier de sauvegarde.
pub const WORLD_SAVE_FILE: &str = "world.sescene";
/// Tick du monde au moment de l'instantané (nombre seul). À part de la scène : un moteur plus
/// ancien relit la même sauvegarde, et une sauvegarde plus ancienne se relit sans lui.
const TICK_FILE: &str = "world.tick";
/// Prochain numéro d'entité (nombre seul). Présent, il dit aussi que les `id` de la scène sont
/// ceux du monde ; absent (sauvegarde plus ancienne), les entités sont renumérotées.
const IDS_FILE: &str = "world.ids";

fn io(path: &Path, e: &impl std::fmt::Display) -> NetError {
    NetError::Config {
        path: path.display().to_string(),
        reason: e.to_string(),
    }
}

/// Écrit le monde dans `dir/world.sescene` (JSON versionné, lisible), sans les entités des
/// joueurs. Renvoie le nombre d'entités écrites.
///
/// # Errors
/// [`NetError::Config`] si le dossier ou le fichier ne peut pas être écrit, ou si un
/// composant n'est pas sérialisable.
pub fn save_world_snapshot(
    world: &mut World,
    registry: &ComponentRegistry,
    dir: &Path,
) -> Result<usize, NetError> {
    std::fs::create_dir_all(dir).map_err(|e| io(dir, &e))?;
    let path = dir.join(WORLD_SAVE_FILE);
    let mut entities = scene_entities(world, registry);
    entities.retain(|e| world.get::<Player>(*e).is_none());
    let count = entities.len();
    let scene =
        scene_of_entities_with_ids(world, registry, &entities).map_err(|e| io(&path, &e))?;
    let text = serde_json::to_string_pretty(&scene).map_err(|e| io(&path, &e))?;
    // Des composants (animations, souvenirs) et des scripts notent un numéro de tick : le monde
    // relu doit reprendre au même.
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let tick_path = dir.join(TICK_FILE);
    se_core::write_atomic(&tick_path, format!("{tick}\n")).map_err(|e| io(&tick_path, &e))?;
    // Un numéro déjà donné, même à un objet disparu, ne resservira pas.
    let next = world.get_resource::<IdAllocator>().map(IdAllocator::peek);
    let largest = scene.entities.iter().filter_map(|e| e.id).max();
    let next = next.unwrap_or(1).max(largest.map_or(1, |id| id + 1));
    let ids_path = dir.join(IDS_FILE);
    se_core::write_atomic(&ids_path, format!("{next}\n")).map_err(|e| io(&ids_path, &e))?;
    // Écriture atomique : un arrêt brutal pendant la sauvegarde ne corrompt pas l'ancienne.
    let tmp = dir.join(format!("{WORLD_SAVE_FILE}.tmp"));
    std::fs::write(&tmp, text + "\n").map_err(|e| io(&tmp, &e))?;
    std::fs::rename(&tmp, &path).map_err(|e| io(&path, &e))?;
    Ok(count)
}

/// Recharge `dir/world.sescene` dans `world` et marque ses entités comme répliquées.
/// Chaque entité garde son numéro, et le tick du monde ([`Tick`]) reprend où il en était. Renvoie `Ok(None)` s'il n'y a pas
/// d'instantané.
///
/// # Errors
/// [`NetError::Config`] si le fichier est illisible ou invalide.
pub fn load_world_snapshot(
    world: &mut World,
    registry: &ComponentRegistry,
    dir: &Path,
) -> Result<Option<usize>, NetError> {
    let path = dir.join(WORLD_SAVE_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let before: std::collections::HashSet<_> =
        scene_entities(world, registry).into_iter().collect();
    let next = std::fs::read_to_string(dir.join(IDS_FILE)).ok();
    let next = next.and_then(|t| t.trim().parse::<u64>().ok());
    let count = if let Some(next) = next {
        let count = se_core::load_scene_with_ids(world, registry, &path);
        world
            .get_resource_or_insert_with(IdAllocator::default)
            .reserve(EntityId(next.saturating_sub(1)));
        count
    } else {
        se_core::load_scene(world, registry, &path)
    }
    .map_err(|e| io(&path, &e))?;
    for entity in scene_entities(world, registry) {
        if !before.contains(&entity) {
            world.entity_mut(entity).insert(Replicated);
        }
    }
    let saved = std::fs::read_to_string(dir.join(TICK_FILE)).ok();
    if let Some(saved) = saved.and_then(|t| t.trim().parse::<u64>().ok()) {
        let now = world.get_resource::<Tick>().map_or(0, |t| t.0);
        world.insert_resource(Tick(now.max(saved)));
    }
    Ok(Some(count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::{Name, Transform};

    #[test]
    fn a_restart_keeps_the_number_of_every_entity() {
        let dir = std::env::temp_dir().join(format!("se_net_snapshot_ids_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        for (id, name) in [(3, "porte"), (8, "coffre"), (12, "parti")] {
            world.spawn((Name::new(name), EntityId(id), Replicated));
        }
        world.insert_resource(IdAllocator::starting_at(40));
        save_world_snapshot(&mut world, &registry, &dir).unwrap();

        let ids = |world: &mut World| {
            let mut q = world.query::<(&EntityId, &Name)>();
            let mut all: Vec<_> = q.iter(world).map(|(i, n)| (i.0, n.0.clone())).collect();
            all.sort();
            all
        };
        let mut restored = World::new();
        // La scène de départ s'en va : ses numéros sont libres.
        restored.spawn((Name::new("départ"), EntityId(3)));
        load_world_snapshot(&mut restored, &registry, &dir).unwrap();
        assert_eq!(ids(&mut restored), ids(&mut world));
        assert_eq!(restored.resource::<IdAllocator>().peek(), 40);

        // Une sauvegarde d'avant se relit toujours.
        std::fs::remove_file(dir.join(IDS_FILE)).unwrap();
        let mut older = World::new();
        assert_eq!(
            load_world_snapshot(&mut older, &registry, &dir).unwrap(),
            Some(3)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_skips_players_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("se_net_snapshot_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        world.spawn((
            Name::new("caisse"),
            Transform::from_xy(3.0, 4.0),
            Replicated,
        ));
        world.spawn((
            Name::new("joueur"),
            Transform::from_xy(1.0, 1.0),
            Player {
                client_id: 7,
                name: "joueur".into(),
            },
        ));
        world.insert_resource(Tick(1234));
        assert_eq!(save_world_snapshot(&mut world, &registry, &dir).unwrap(), 1);

        let mut restored = World::new();
        assert_eq!(
            load_world_snapshot(&mut restored, &registry, &dir).unwrap(),
            Some(1)
        );
        assert_eq!(restored.resource::<Tick>().0, 1234);
        let mut q = restored.query::<(&Name, &Transform, &Replicated)>();
        let (name, t, _) = q.single(&restored).unwrap();
        assert_eq!(name.0, "caisse");
        assert_eq!(t.translation.x, 3.0);
        let empty = std::env::temp_dir().join("se_net_snapshot_absent");
        assert_eq!(
            load_world_snapshot(&mut restored, &registry, &empty).unwrap(),
            None
        );
    }
}
