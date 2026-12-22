//! Prédiction du client : la règle du serveur, rejouée dans le monde miroir.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Quat, Vec3};
use se_ecs::{
    ComponentRegistry, Environment, SerializedComponents, Transform, Transform3d, WindBlocker,
    WindSource,
};
use se_net::{ClientWalker, MoveInput, NetPose, Ride, WalkState, from_plane};
use se_physics::{
    CharacterConfig, Collider, Collider3d, ColliderShape3d, Physics, Physics3d, QueryFilter3d,
};
use se_wind::{WindConfig, WindField};

use crate::{WalkConfig, air_at, face, feet_of, from_state, intent, set_feet, to_state};

/// Mondes physiques prêtés à la prédiction le temps d'une mise à jour du réseau.
#[derive(Default)]
struct Shared {
    three: Option<Physics3d>,
    two: Option<Physics>,
    /// Vent recalculé par le client.
    wind: Option<WindField>,
    /// Entités miroir par identifiant réseau (plateformes).
    ids: HashMap<u32, Entity>,
}

/// Obstacles connus d'un client. Chaque image : [`Self::lend`] avant la mise à jour du
/// réseau, [`Self::take_back`] après.
#[derive(Clone, Default)]
pub struct ClientCharacters {
    shared: Arc<Mutex<Shared>>,
}

impl ClientCharacters {
    /// Sans monde physique prêté, le joueur marche sans obstacle.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Règle à brancher avec `NetClient::set_walker`. Plusieurs clients d'un même monde
    /// (bots de test) peuvent se partager les obstacles.
    #[must_use]
    pub fn walker(&self) -> Box<dyn ClientWalker> {
        Box::new(Predictor {
            shared: Arc::clone(&self.shared),
            config: None,
            unseen_ground: None,
        })
    }

    /// Prête les mondes physiques de `world` à la prédiction. `ids` : entités miroir par
    /// identifiant réseau.
    pub fn lend(&self, world: &mut World, ids: impl IntoIterator<Item = (u32, Entity)>) {
        let mut shared = self.shared();
        shared.three = world.remove_resource::<Physics3d>();
        shared.two = world.remove_resource::<Physics>();
        // Abris encore inconnus (carte en calcul, ou navigateur qui ne la calcule pas) : le
        // serveur corrige, plutôt que de prédire un vent que des murs arrêtent peut-être.
        shared.wind = world
            .get_resource::<WindField>()
            .filter(|wind| !wind.is_guessed())
            .cloned();
        shared.ids.clear();
        shared.ids.extend(ids);
    }

    /// Rend à `world` ses mondes physiques.
    pub fn take_back(&self, world: &mut World) {
        let mut shared = self.shared();
        if let Some(physics) = shared.three.take() {
            world.insert_resource(physics);
        }
        if let Some(physics) = shared.two.take() {
            world.insert_resource(physics);
        }
    }

    /// Recopie les colliders de `world` dans ses mondes physiques (créés au besoin), après la
    /// recopie des entités reçues.
    pub fn mirror(world: &mut World) {
        let mut three = world.remove_resource::<Physics3d>().unwrap_or_default();
        three.mirror(world);
        world.insert_resource(three);
        let mut two = world.remove_resource::<Physics>().unwrap_or_default();
        two.mirror(world);
        world.insert_resource(two);
    }
}

struct Predictor {
    shared: Arc<Mutex<Shared>>,
    config: Option<WalkConfig>,
    /// Hauteur d'un sol que le serveur connaît et pas ce client (terrain que le navigateur ne
    /// charge pas) : elle en tient lieu, pour ne pas prédire une chute qui n'aura pas lieu.
    unseen_ground: Option<f32>,
}

/// Les pieds posés en `feet` ont-ils un sol dans ce monde ?
fn stands(physics: &Physics3d, config: &CharacterConfig, feet: Vec3) -> bool {
    let shape = ColliderShape3d::Sphere {
        radius: config.radius,
    };
    let from = feet + Vec3::Y * (config.radius + config.step_height);
    let down = Vec3::NEG_Y * 2.0 * config.step_height;
    physics
        .sweep(
            &shape,
            from,
            Quat::IDENTITY,
            down,
            &QueryFilter3d::solid_ground(),
        )
        .is_some()
}

impl ClientWalker for Predictor {
    fn configure(&mut self, config: &serde_json::Value) {
        match serde_json::from_value(config.clone()) {
            Ok(config) => self.config = Some(config),
            Err(e) => eprintln!("marche : réglages du serveur illisibles : {e}"),
        }
    }

    fn walk(
        &mut self,
        pose: &mut NetPose,
        state: &mut WalkState,
        input: MoveInput,
        dt: f32,
        speed: f32,
        ride: Option<&Ride>,
    ) {
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        let shared = &mut *shared;
        let three_d = self.config.is_none_or(|c| c.three_d);
        let mut intent = intent(input, speed, three_d);
        let Some(config) = self.config.map(|c| c.character) else {
            set_feet(pose, feet_of(pose) + intent.wish * dt);
            face(pose, input);
            return;
        };
        let carrier = ride.and_then(|r| shared.ids.get(&r.net_id).copied());
        let mut before = to_state(state);
        let floor = before.floor;
        if before.grounded {
            let missing = three_d
                && shared
                    .three
                    .as_ref()
                    .is_some_and(|physics| !stands(physics, &config, feet_of(pose)));
            self.unseen_ground = missing.then_some(pose.height);
        }
        before.floor = floor.or(self.unseen_ground);
        let mut step = if three_d {
            face(pose, input);
            let Some(physics) = &mut shared.three else {
                set_feet(pose, feet_of(pose) + intent.wish * dt);
                return;
            };
            if let (Some(ride), Some(entity)) = (ride, carrier) {
                physics.place(entity, feet_of(&ride.pose));
            }
            let feet = feet_of(pose);
            intent.air = air_at(shared.wind.as_ref(), &config, feet, before.crouched);
            let step = physics.move_character(&config, feet, &before, &intent, dt, None);
            set_feet(pose, step.position);
            step
        } else {
            let center = pose.transform.translation;
            let Some(physics) = &mut shared.two else {
                pose.transform.translation = center + intent.wish.truncate() * dt;
                return;
            };
            if let (Some(ride), Some(entity)) = (ride, carrier) {
                physics.place(entity, ride.pose.transform.translation);
            }
            let step = physics.move_character(&config, center, &before, &intent, dt, None);
            pose.transform.translation = step.position.truncate();
            step
        };
        if before.floor != floor {
            step.state.floor = floor;
        }
        // Le miroir ne connaît pas la vitesse des plateformes : celle de l'instantané vaut
        // tant que le joueur reste dessus.
        let still_on = ride
            .filter(|_| carrier.is_some() && step.state.ground == carrier)
            .map(|r| (r.net_id, r.velocity));
        *state = from_state(&step.state, still_on);
    }
}

/// Composants reçus du serveur dont dépend la marche.
const RECEIVED: [&str; 4] = ["Collider3d", "Collider", "WindSource", "WindBlocker"];

/// Obstacles d'un client sans moteur (navigateur) : tient un petit monde avec les colliders et
/// le vent reçus du serveur.
pub struct Colliders {
    world: World,
    registry: ComponentRegistry,
    ids: HashMap<u32, Entity>,
    /// Entité qui porte l'environnement reçu.
    sky: Option<Entity>,
    characters: ClientCharacters,
}

impl Default for Colliders {
    fn default() -> Self {
        Self::new()
    }
}

impl Colliders {
    /// Monde vide.
    #[must_use]
    pub fn new() -> Self {
        let mut registry = ComponentRegistry::default();
        // Registre neuf : aucun nom ne peut être déjà pris.
        let _ = registry.register::<Collider3d>("Collider3d");
        let _ = registry.register::<Collider>("Collider");
        let _ = registry.register::<WindSource>("WindSource");
        let _ = registry.register::<WindBlocker>("WindBlocker");
        let mut world = World::new();
        world.insert_resource(WindConfig {
            trust_marks: true,
            ..WindConfig::default()
        });
        Self {
            world,
            registry,
            ids: HashMap::new(),
            sky: None,
            characters: ClientCharacters::new(),
        }
    }

    /// Règle à utiliser pour la prédiction.
    #[must_use]
    pub fn walker(&self) -> Box<dyn ClientWalker> {
        self.characters.walker()
    }

    /// Monde des obstacles (décor généré par le client).
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Entité apparue ou modifiée ; `null` retire un composant. Seuls les obstacles et le vent
    /// sont gardés.
    pub fn receive(&mut self, net_id: u32, components: &SerializedComponents) {
        for name in RECEIVED {
            let Some(value) = components.get(name) else {
                continue;
            };
            let entity = *self
                .ids
                .entry(net_id)
                .or_insert_with(|| self.world.spawn_empty().id());
            let Ok(mut entity) = self.world.get_entity_mut(entity) else {
                continue;
            };
            let result = if value.is_null() {
                self.registry.remove(&mut entity, name).map(|_| ())
            } else {
                self.registry.insert(&mut entity, name, value.clone())
            };
            if let Err(e) = result {
                eprintln!("marche : {e}");
            }
        }
    }

    /// Temps qu'il fait chez le serveur : le vent freine et pousse le marcheur.
    pub fn set_environment(&mut self, environment: Environment) {
        match self.sky.and_then(|e| self.world.get_entity_mut(e).ok()) {
            Some(mut entity) => {
                entity.insert(environment);
            }
            None => self.sky = Some(self.world.spawn(environment).id()),
        }
    }

    /// Entité disparue.
    pub fn remove(&mut self, net_id: u32) {
        if let Some(entity) = self.ids.remove(&net_id) {
            self.world.despawn(entity);
        }
    }

    /// Entités suivies.
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.ids.keys().copied()
    }

    /// Place l'obstacle `net_id` à la pose affichée. `base` : composants reçus (échelle,
    /// inclinaison).
    pub fn set_pose(&mut self, net_id: u32, pose: &NetPose, base: &SerializedComponents) {
        let Some(mut entity) = self
            .ids
            .get(&net_id)
            .and_then(|e| self.world.get_entity_mut(*e).ok())
        else {
            return;
        };
        let read = |name: &str| base.get(name).cloned();
        if let Some(value) = read("Transform3d") {
            let base = serde_json::from_value::<Transform3d>(value).unwrap_or_default();
            let next = from_plane(&base, &pose.transform, pose.height);
            if entity.get::<Transform3d>() != Some(&next) {
                entity.insert(next);
            }
        } else {
            let scale = read("Transform")
                .and_then(|v| serde_json::from_value::<Transform>(v).ok())
                .map_or(glam::Vec2::ONE, |t| t.scale);
            let next = Transform {
                scale,
                ..pose.transform
            };
            if entity.get::<Transform>() != Some(&next) {
                entity.insert(next);
            }
        }
    }

    /// Met les obstacles à jour puis les prête à la prédiction, jusqu'à [`Self::take_back`].
    pub fn lend(&mut self) {
        ClientCharacters::mirror(&mut self.world);
        se_wind::refresh_field(&mut self.world);
        let ids: Vec<(u32, Entity)> = self.ids.iter().map(|(id, e)| (*id, *e)).collect();
        self.characters.lend(&mut self.world, ids);
    }

    /// Reprend les obstacles après la mise à jour du réseau.
    pub fn take_back(&mut self) {
        self.characters.take_back(&mut self.world);
    }

    /// Hauteur du sol sous `at` (outils, tests).
    #[must_use]
    pub fn ground(&self, at: Vec3) -> Option<f32> {
        self.world
            .get_resource::<Physics3d>()?
            .ground_below(at, 1000.0, &QueryFilter3d::solid_ground())
            .map(|hit| hit.point.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_walks_in_the_wind_of_the_server() {
        let mut colliders = Colliders::new();
        colliders.lend();
        colliders.take_back();
        assert!(colliders.world.get_resource::<WindField>().is_none());

        let sky = |wind: f32| Environment {
            wind: [wind, 0.0],
            ..Environment::default()
        };
        colliders.set_environment(sky(12.0));
        // Le décor est lu à la deuxième image ; avant, on ne sait pas s'il abrite.
        colliders.lend();
        colliders.take_back();
        colliders.lend();
        let wind = colliders.characters.shared().wind.clone().unwrap();
        assert!(wind.mean_at(Vec3::Y).x > 1.0);
        colliders.take_back();

        colliders.set_environment(sky(0.0));
        colliders.lend();
        assert!(
            colliders
                .characters
                .shared()
                .wind
                .as_ref()
                .unwrap()
                .is_calm()
        );
    }
}
