//! Coup au corps à corps porté par une animation (phase 125).
//!
//! Un clip pose l'événement [`HIT_EVENT`] à l'image de l'impact, avec les données
//! [`MeleeHit`] ; le serveur blesse, au tick où le clip l'atteint, tous les personnages
//! ([`Health`]) devant l'attaquant et à portée. La place de l'attaquant est celle de
//! l'instant exact du clip, déplacement porté par l'animation compris.
//!
//! Aucun script n'est nécessaire ; un jeu qui veut sa propre règle donne un autre nom à
//! l'événement et le lit en Luau.

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_anim::{AnimEvent, AnimEvents};
use se_command::{Signal, Signals};
use se_core::Engine;
use se_ecs::{EcsError, EntityId, Transform3d};
use se_physics::{Collider3d, ColliderShape3d};
use serde::{Deserialize, Serialize};

use crate::{Health, register_components};

/// Nom de l'événement d'animation qui blesse.
pub const HIT_EVENT: &str = "hit";
/// Rayon d'un personnage sans collider (m).
const BODY_RADIUS: f32 = 0.3;
/// Hauteur de la poitrine, d'où part et où arrive le coup (m).
const CHEST: f32 = 1.1;

fn damage() -> f32 {
    25.0
}
fn reach() -> f32 {
    1.6
}
fn arc() -> f32 {
    100.0
}
fn height() -> f32 {
    1.5
}

/// Données d'un événement [`HIT_EVENT`] ; chaque champ a une valeur par défaut.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeleeHit {
    /// Points de vie retirés.
    #[serde(default = "damage")]
    pub damage: f32,
    /// Portée depuis le centre de l'attaquant jusqu'au bord de la cible (m).
    #[serde(default = "reach")]
    pub reach: f32,
    /// Ouverture du coup devant l'attaquant (degrés, 360 = tout autour).
    #[serde(default = "arc")]
    pub arc: f32,
    /// Écart de hauteur toléré entre les pieds des deux personnages (m).
    #[serde(default = "height")]
    pub height: f32,
}

impl Default for MeleeHit {
    fn default() -> Self {
        Self {
            damage: damage(),
            reach: reach(),
            arc: arc(),
            height: height(),
        }
    }
}

/// Coup qui a touché.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeleeRecord {
    /// Tick de l'impact.
    pub tick: u64,
    /// Attaquant.
    pub attacker: EntityId,
    /// Personnage touché.
    pub target: EntityId,
    /// Points de vie retirés.
    pub damage: f32,
    /// Points de vie restants.
    pub health_left: f32,
}

/// Suivi des coups (ressource ECS) : curseur de lecture et derniers coups portés.
#[derive(Resource, Debug, Default)]
pub struct MeleeHits {
    cursor: u64,
    /// Coups portés, le plus récent en dernier (64 gardés).
    pub recent: Vec<MeleeRecord>,
}

/// Installe les coups portés par les animations : composants `Health` et `Weapon` s'ils
/// manquent, système à pas fixe [`melee_step`] (à appeler après `se_anim::install_anim`).
///
/// # Errors
/// Composant déjà enregistré par un autre type.
pub fn install_melee(engine: &mut Engine) -> Result<(), EcsError> {
    if !engine.registry.contains("Health") {
        register_components(&mut engine.registry)?;
    }
    engine.world.insert_resource(MeleeHits::default());
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("melee", |world, _| {
            let cursor = world
                .get_resource::<AnimEvents>()
                .map_or(0, AnimEvents::last_seq);
            world.insert_resource(MeleeHits {
                cursor,
                recent: Vec::new(),
            });
        });
    engine.add_fixed_systems(melee_step);
    Ok(())
}

/// Un personnage qu'un coup peut toucher.
struct Target {
    id: EntityId,
    entity: Entity,
    feet: Vec3,
    radius: f32,
}

fn radius_of(collider: Option<&Collider3d>) -> f32 {
    match collider.map(|c| &c.shape) {
        Some(ColliderShape3d::Capsule { radius, .. } | ColliderShape3d::Sphere { radius }) => {
            *radius
        }
        Some(ColliderShape3d::Box { half_extents }) => half_extents.x.min(half_extents.z),
        _ => BODY_RADIUS,
    }
}

/// `true` si `target` est dans la zone du coup.
fn in_reach(hit: &MeleeHit, event: &AnimEvent, target: &Target) -> bool {
    let from = Vec3::from(event.position);
    let to = target.feet - from;
    if to.y.abs() > hit.height {
        return false;
    }
    let flat = Vec2::new(to.x, to.z);
    let distance = flat.length();
    if distance > hit.reach + target.radius {
        return false;
    }
    // Avant du modèle : −Z tourné du lacet. Le bord de la cible suffit pour être touché.
    let yaw = event.yaw.to_radians();
    let forward = Vec2::new(-yaw.sin(), -yaw.cos());
    if distance <= target.radius {
        return true;
    }
    let angle = forward.angle_to(flat).abs();
    let edge = (target.radius / distance).asin();
    angle - edge <= hit.arc.to_radians() * 0.5
}

/// Système à pas fixe : applique les événements [`HIT_EVENT`] du tick (autorité).
pub fn melee_step(world: &mut World) {
    let cursor = world.get_resource::<MeleeHits>().map_or(0, |m| m.cursor);
    let Some(events) = world.get_resource::<AnimEvents>() else {
        return;
    };
    let last = events.last_seq();
    if last == cursor {
        return;
    }
    let hits: Vec<AnimEvent> = events
        .since(cursor)
        .filter(|e| e.event == HIT_EVENT)
        .cloned()
        .collect();
    let mut records = Vec::new();
    if !hits.is_empty() {
        let mut query = world.query::<(
            Entity,
            &EntityId,
            &Health,
            &Transform3d,
            Option<&Collider3d>,
        )>();
        let mut targets: Vec<Target> = query
            .iter(world)
            .filter(|(_, _, health, ..)| health.alive())
            .map(|(entity, id, _, t, collider)| Target {
                id: *id,
                entity,
                feet: t.translation,
                radius: radius_of(collider),
            })
            .collect();
        targets.sort_by_key(|t| t.id.0);
        for event in &hits {
            strike(world, event, &targets, &mut records);
        }
    }
    let mut state = world.get_resource_or_insert_with(MeleeHits::default);
    state.cursor = last;
    state.recent.extend(records);
    let extra = state.recent.len().saturating_sub(64);
    state.recent.drain(..extra);
}

fn strike(
    world: &mut World,
    event: &AnimEvent,
    targets: &[Target],
    records: &mut Vec<MeleeRecord>,
) {
    let hit = if event.data.is_null() {
        MeleeHit::default()
    } else {
        match MeleeHit::deserialize(&event.data) {
            Ok(hit) => hit,
            Err(e) => {
                eprintln!(
                    "coup « {} » à {} s ignoré : {e} (champs : damage, reach, arc, height)",
                    event.clip, event.time
                );
                return;
            }
        }
    };
    // Un attaquant mort dans le même tick ne frappe plus.
    let attacker = se_ecs::find_entity(world, event.entity);
    if attacker
        .and_then(|e| world.get::<Health>(e))
        .is_some_and(|h| !h.alive())
    {
        return;
    }
    let chest = Vec3::from(event.position) + Vec3::Y * CHEST;
    for target in targets {
        if target.id == event.entity
            || !in_reach(&hit, event, target)
            || !se_physics::clear_between(world, chest, target.feet + Vec3::Y * CHEST)
        {
            continue;
        }
        let Some(mut health) = world.get_mut::<Health>(target.entity) else {
            continue;
        };
        if !health.alive() {
            continue;
        }
        health.current = (health.current - hit.damage).max(0.0);
        let health_left = health.current;
        if let Some(mut signals) = world.get_resource_mut::<Signals>() {
            signals.push(Signal::Hurt {
                target: target.id,
                damage: hit.damage,
                by: Some(event.entity),
            });
        }
        records.push(MeleeRecord {
            tick: event.tick,
            attacker: event.entity,
            target: target.id,
            damage: hit.damage,
            health_left,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn event(yaw: f32, data: Value) -> AnimEvent {
        AnimEvent {
            tick: 1,
            entity: EntityId(1),
            event: HIT_EVENT.into(),
            clip: "coup".into(),
            time: 0.4,
            position: [0.0; 3],
            yaw,
            data,
        }
    }

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(AnimEvents::default());
        for (id, x, z) in [(1, 0.0, 0.0), (2, 0.0, -1.5), (3, 0.0, 1.5), (4, 0.0, -4.0)] {
            world.spawn((
                EntityId(id),
                Health::full(100.0),
                Transform3d::from_xyz(x, 0.0, z),
            ));
        }
        world
    }

    fn healths(world: &mut World) -> Vec<f32> {
        let mut v: Vec<(u64, f32)> = world
            .query::<(&EntityId, &Health)>()
            .iter(world)
            .map(|(id, h)| (id.0, h.current))
            .collect();
        v.sort_by_key(|(id, _)| *id);
        v.into_iter().map(|(_, h)| h).collect()
    }

    #[test]
    fn wounds_only_whoever_is_in_front_and_once() {
        let mut w = world();
        w.resource_mut::<AnimEvents>()
            .push(event(0.0, json!({"damage": 40})));
        melee_step(&mut w);
        melee_step(&mut w);
        assert_eq!(healths(&mut w), [100.0, 60.0, 100.0, 100.0]);
        // Demi-tour : c'est celui de derrière.
        w.resource_mut::<AnimEvents>()
            .push(event(180.0, Value::Null));
        melee_step(&mut w);
        assert_eq!(healths(&mut w), [100.0, 60.0, 75.0, 100.0]);
        // Tout autour, longue portée ; jamais l'attaquant.
        w.resource_mut::<AnimEvents>()
            .push(event(90.0, json!({"damage": 500, "arc": 360, "reach": 5})));
        melee_step(&mut w);
        assert_eq!(healths(&mut w), [100.0, 0.0, 0.0, 0.0]);
        assert_eq!(w.resource::<MeleeHits>().recent.len(), 5);
    }

    #[test]
    fn unknown_field_does_not_hurt() {
        let mut w = world();
        w.resource_mut::<AnimEvents>()
            .push(event(0.0, json!({"degats": 40})));
        melee_step(&mut w);
        assert_eq!(healths(&mut w), [100.0; 4]);
    }
}
