//! Temps du monde modifiable : horloge à pas fixe, croissance des plantes, repousse des
//! arbres. Tout dépend uniquement de [`BuildClock`] (persistée) : deux serveurs qui
//! jouent les mêmes ticks obtiennent les mêmes stades, et un redémarrage reprend au même
//! point.

use bevy_ecs::world::World;

use crate::catalog;
use crate::components::{BuildClock, Plant, PlantStage, Tree, TreeState};

/// Stade d'une plante de l'espèce `species` semée à `planted_at`, au tick `now`.
#[must_use]
pub fn stage_at(species: &str, planted_at: u64, now: u64) -> PlantStage {
    let Some(spec) = catalog::plant(species) else {
        return PlantStage::Seed;
    };
    let age = now.saturating_sub(planted_at);
    if age >= spec.mature_ticks {
        PlantStage::Mature
    } else if age >= spec.sprout_ticks {
        PlantStage::Sprout
    } else {
        PlantStage::Seed
    }
}

/// Avance l'horloge d'un tick puis fait pousser les plantes et repousser les arbres.
/// Les composants ne sont modifiés qu'au changement de stade (peu d'écritures en base).
/// Renvoie le nombre d'objets qui ont changé.
pub fn advance_growth(world: &mut World) -> usize {
    let now = {
        let mut clock = world.get_resource_or_insert_with(BuildClock::default);
        clock.tick += 1;
        clock.tick
    };
    let mut changed = 0;
    let mut plants = world.query::<&mut Plant>();
    for mut plant in plants.iter_mut(world) {
        let stage = stage_at(&plant.species, plant.planted_at, now);
        if stage != plant.stage {
            plant.stage = stage;
            changed += 1;
        }
    }
    let mut trees = world.query::<&mut Tree>();
    for mut tree in trees.iter_mut(world) {
        if tree.state != TreeState::Stump {
            continue;
        }
        let regrow = catalog::tree(&tree.species).map_or(6_000, |s| s.regrow_ticks);
        if now >= tree.felled_at.unwrap_or(0) + regrow {
            tree.state = TreeState::Standing;
            tree.hp = tree.max_hp;
            tree.felled_at = None;
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_follow_the_clock() {
        assert_eq!(stage_at("radis", 10, 10), PlantStage::Seed);
        assert_eq!(stage_at("radis", 10, 110), PlantStage::Sprout);
        assert_eq!(stage_at("radis", 10, 250), PlantStage::Mature);
        assert_eq!(stage_at("inconnue", 0, 99_999), PlantStage::Seed);
    }
}
