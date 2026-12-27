//! Identifiants d'entité gardés d'une vie du serveur à l'autre.
//!
//! Une maison, une offre aux enchères ou le souvenir d'un habitant désignent un joueur par son
//! `EntityId`. Un joueur qui revient doit donc reprendre le sien, même après un redémarrage, et
//! jamais celui d'un autre : un serveur qui plante oublie les identifiants donnés depuis sa
//! dernière sauvegarde du monde, et les redonne. Chaque identifiant est donc noté avec la vie du
//! serveur qui l'a donné ; [`WorldIds`] sait jusqu'où ceux de chaque vie passée comptent.

use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{EntityId, IdAllocator, find_entity};
use serde::{Deserialize, Serialize};

/// Vies passées retenues : au-delà, les plus anciennes sont oubliées.
const MAX_LIVES: usize = 1000;
/// Identifiants retenus par joueur, un par monde où il a joué (shards d'un même cluster).
const MAX_WORLDS: usize = 8;

/// Une vie du serveur, de son démarrage à son arrêt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Life {
    /// Nom tiré au hasard au démarrage.
    name: String,
    /// Premier identifiant que le monde sauvegardé n'avait pas encore donné.
    end: u64,
}

/// Vies du monde de ce serveur. Ressource posée au premier besoin.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct WorldIds {
    current: String,
    past: Vec<Life>,
}

impl Default for WorldIds {
    fn default() -> Self {
        Self {
            current: crate::server::new_token(),
            past: Vec::new(),
        }
    }
}

/// Fichier `world.ids`.
#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    next: u64,
    lives: Vec<Life>,
}

/// Un identifiant donné à un joueur : la vie du serveur, et le numéro.
type Given = (String, u64);

impl WorldIds {
    /// Texte à sauvegarder avec le monde (fichier `world.ids`).
    pub fn save(world: &mut World) -> String {
        let end = world
            .get_resource::<IdAllocator>()
            .map_or(1, IdAllocator::peek);
        let ids = world.get_resource_or_insert_with(Self::default);
        let mut lives = ids.past.clone();
        lives.push(Life {
            name: ids.current.clone(),
            end,
        });
        lives.drain(..lives.len().saturating_sub(MAX_LIVES));
        let saved = Saved {
            version: 1,
            next: end,
            lives,
        };
        serde_json::to_string(&saved).unwrap_or_default()
    }

    /// Commence une nouvelle vie du monde sauvegardé avec `text`. Renvoie le prochain identifiant
    /// à donner ; `None` si le texte est illisible, et rien ne change.
    pub(crate) fn resume(world: &mut World, text: &str) -> Option<u64> {
        let saved: Saved = serde_json::from_str(text).ok()?;
        if saved.version != 1 {
            return None;
        }
        world.insert_resource(Self {
            past: saved.lives,
            ..Self::default()
        });
        Some(saved.next)
    }

    /// Ce numéro désigne-t-il encore le même joueur ?
    fn holds(&self, (life, id): &Given) -> bool {
        *life == self.current || self.past.iter().any(|l| l.name == *life && *id < l.end)
    }
}

/// À ranger dans la sauvegarde du joueur, pour [`give_back_id`] : l'identifiant de `avatar`, puis
/// ceux d'autres mondes déjà présents dans `before`. `None` si l'avatar n'en a pas encore.
#[must_use]
pub fn remember_id(
    world: &World,
    avatar: Entity,
    before: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    let id = world.get::<EntityId>(avatar)?.0;
    let ids = world.get_resource::<WorldIds>()?;
    let mut given: Vec<Given> = vec![(ids.current.clone(), id)];
    given.extend(read(before).into_iter().filter(|g| !ids.holds(g)));
    given.truncate(MAX_WORLDS);
    serde_json::to_value(given).ok()
}

/// Rend à `avatar`, qui vient d'apparaître, l'identifiant qu'il portait dans ce monde. Sans effet
/// s'il en a déjà un, ou si une autre entité porte le sien.
pub fn give_back_id(world: &mut World, avatar: Entity, saved: &serde_json::Value) {
    let ids = world.get_resource_or_insert_with(WorldIds::default);
    let Some(id) = read(Some(saved))
        .into_iter()
        .find(|g| ids.holds(g))
        .map(|(_, id)| EntityId(id))
    else {
        return;
    };
    if world.get::<EntityId>(avatar).is_some() || find_entity(world, id).is_some() {
        return;
    }
    world
        .get_resource_or_insert_with(IdAllocator::default)
        .reserve(id);
    world.entity_mut(avatar).insert(id);
}

fn read(saved: Option<&serde_json::Value>) -> Vec<Given> {
    saved
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrive(world: &mut World, saved: Option<&serde_json::Value>) -> (Entity, u64) {
        let avatar = world.spawn_empty().id();
        if let Some(saved) = saved {
            give_back_id(world, avatar, saved);
        }
        if world.get::<EntityId>(avatar).is_none() {
            let id = world
                .get_resource_or_insert_with(IdAllocator::default)
                .allocate();
            world.entity_mut(avatar).insert(id);
        }
        (avatar, world.get::<EntityId>(avatar).unwrap().0)
    }

    #[test]
    fn a_player_finds_his_number_and_never_the_one_of_another() {
        let mut world = World::new();
        world.init_resource::<WorldIds>();
        let (ana, ana_id) = arrive(&mut world, None);
        let ana_saved = remember_id(&world, ana, None).unwrap();
        world.despawn(ana);
        // Parti puis revenu : le même numéro, que personne n'a reçu entre-temps.
        assert_ne!(arrive(&mut world, None).1, ana_id);
        let (ana, again) = arrive(&mut world, Some(&ana_saved));
        assert_eq!(again, ana_id);
        // Encore là : un second avatar n'est pas confondu avec elle.
        assert_ne!(arrive(&mut world, Some(&ana_saved)).1, ana_id);
        world.despawn(ana);

        let text = WorldIds::save(&mut world);
        // Bob arrive après la sauvegarde du monde, puis le serveur plante.
        let (bob, bob_id) = arrive(&mut world, None);
        let bob_saved = remember_id(&world, bob, None).unwrap();

        let mut world = World::new();
        let next = WorldIds::resume(&mut world, &text).unwrap();
        world.insert_resource(IdAllocator::starting_at(next));
        assert_eq!(arrive(&mut world, Some(&ana_saved)).1, ana_id);
        // Le numéro de Bob est redonné à Chloé : Bob, à son retour, en reçoit un autre.
        let (chloe, chloe_id) = arrive(&mut world, None);
        assert_eq!(chloe_id, bob_id);
        world.despawn(chloe);
        assert_ne!(arrive(&mut world, Some(&bob_saved)).1, bob_id);
    }

    #[test]
    fn each_world_keeps_its_own_number() {
        let (mut north, mut south) = (World::new(), World::new());
        north.init_resource::<WorldIds>();
        south.init_resource::<WorldIds>();
        south.insert_resource(IdAllocator::starting_at(50));
        let (avatar, in_north) = arrive(&mut north, None);
        let saved = remember_id(&north, avatar, None).unwrap();
        north.despawn(avatar);
        let (avatar, in_south) = arrive(&mut south, Some(&saved));
        assert_eq!(in_south, 50);
        let saved = remember_id(&south, avatar, Some(&saved)).unwrap();
        assert_eq!(arrive(&mut north, Some(&saved)).1, in_north);
        // Une sauvegarde abîmée ne donne rien et ne casse rien.
        let broken = serde_json::json!({ "x": 1 });
        assert_ne!(arrive(&mut north, Some(&broken)).1, in_north);
        assert_eq!(WorldIds::resume(&mut north, "{"), None);
    }
}
