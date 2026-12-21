//! Simulation `rapier2d` synchronisée avec l'ECS, à chaque tick logique.
//!
//! Le monde `rapier2d` est un cache : à chaque tick, les composants `Transform`,
//! [`RigidBody`] et [`Collider`] sont lus, les changements faits ailleurs (scripts,
//! commandes, MCP) sont poussés vers `rapier2d`, un pas est calculé, puis positions et
//! vitesses sont réécrites dans l'ECS. Recharger un script ou une scène ne perd donc rien.
//!
//! Déterminisme : les corps sont créés, modifiés et supprimés dans l'ordre des
//! [`EntityId`] (puis de l'index ECS pour les entités sans ID), et `rapier2d` est compilé
//! avec `enhanced-determinism`. Mêmes entrées ⇒ même état, bit pour bit.

use std::collections::HashMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, With};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::{Mut, World};
use glam::Vec2;
use rapier2d::prelude as rp;
use se_command::EntityId;
use se_core::{Engine, FixedStep};
use se_ecs::{ComponentRegistry, EcsError, Transform};

use crate::{BodyKind, Collider, ColliderShape, PhysicsError, RigidBody};

/// Gravité par défaut (m/s²), Y vers le haut.
pub const DEFAULT_GRAVITY: Vec2 = Vec2::new(0.0, -9.81);

/// Réglages globaux de la physique (ressource ECS).
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct PhysicsConfig {
    /// Gravité en m/s². `Vec2::ZERO` pour une vue de dessus.
    pub gravity: Vec2,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            gravity: DEFAULT_GRAVITY,
        }
    }
}

/// Ce que la physique sait d'une entité depuis le dernier tick.
#[derive(Debug, Clone, Copy)]
struct Link {
    body: Option<rp::RigidBodyHandle>,
    collider: rp::ColliderHandle,
    body_settings: Option<RigidBody>,
    collider_settings: Collider,
    scale: Vec2,
    translation: Vec2,
    rotation: f32,
    velocity: Vec2,
    angular_velocity: f32,
}

/// Une entité physique lue dans l'ECS pour ce tick.
struct Entry {
    entity: Entity,
    /// `EntityId` s'il y en a un (le libellé d'erreur n'est construit qu'en cas d'erreur).
    id: Option<u64>,
    transform: Transform,
    body: Option<RigidBody>,
    collider: Option<Collider>,
}

/// État de la simulation (ressource ECS, non sauvegardée : reconstruite depuis l'ECS).
#[derive(Resource, Default)]
pub struct Physics {
    world: rp::PhysicsWorld,
    links: HashMap<Entity, Link>,
    warnings: Vec<PhysicsError>,
}

impl Physics {
    /// Simulation vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Nombre de corps rigides simulés.
    #[must_use]
    pub fn body_count(&self) -> usize {
        self.world.bodies.len()
    }

    /// Nombre de colliders (attachés à un corps ou obstacles seuls).
    #[must_use]
    pub fn collider_count(&self) -> usize {
        self.world.colliders.len()
    }

    /// Entités ignorées au dernier tick, avec la raison (collider invalide, corps sans collider…).
    #[must_use]
    pub fn warnings(&self) -> &[PhysicsError] {
        &self.warnings
    }

    /// Accès en lecture au monde `rapier2d` (requêtes avancées, débogage).
    #[must_use]
    pub fn rapier(&self) -> &rp::PhysicsWorld {
        &self.world
    }

    /// Entités dont un collider contient `point`, triées par index ECS.
    #[must_use]
    pub fn entities_at_point(&self, point: Vec2) -> Vec<Entity> {
        let p = rp::Vector::new(point.x, point.y);
        let mut found: Vec<Entity> = self
            .links
            .iter()
            .filter(|(_, link)| {
                self.world
                    .colliders
                    .get(link.collider)
                    .is_some_and(|c| c.shape().contains_point(c.position(), p))
            })
            .map(|(entity, _)| *entity)
            .collect();
        found.sort();
        found
    }

    /// Calcule un tick : ECS → `rapier2d`, un pas de `dt` secondes, `rapier2d` → ECS.
    pub fn step(&mut self, world: &mut World, dt: f32, config: PhysicsConfig) {
        self.warnings.clear();
        let entries = collect_entries(world);

        // 1. Entités disparues ou sans composant physique : suppression, dans un ordre stable.
        let present: HashMap<Entity, ()> = entries.iter().map(|e| (e.entity, ())).collect();
        let mut gone: Vec<Entity> = self
            .links
            .keys()
            .filter(|e| !present.contains_key(e))
            .copied()
            .collect();
        gone.sort();
        for entity in gone {
            self.unlink(entity);
        }

        // 2. Création, reconstruction ou mise à jour, dans l'ordre des IDs.
        let mut simulated = Vec::with_capacity(entries.len());
        for entry in &entries {
            match self.sync_entry(entry) {
                Ok(()) => simulated.push(entry.entity),
                Err(reason) => {
                    self.unlink(entry.entity);
                    self.warnings.push(PhysicsError::EntitySkipped {
                        entity: match entry.id {
                            Some(id) => id.to_string(),
                            None => format!("{} (sans ID)", entry.entity),
                        },
                        reason,
                    });
                }
            }
        }

        // 3. Un pas de simulation.
        self.world.gravity = rp::Vector::new(config.gravity.x, config.gravity.y);
        self.world.integration_parameters.dt = dt;
        self.world.step();

        // 4. Réécriture des corps mobiles dans l'ECS.
        for entity in simulated {
            self.write_back(world, entity);
        }
    }

    fn unlink(&mut self, entity: Entity) {
        let Some(link) = self.links.remove(&entity) else {
            return;
        };
        match link.body {
            Some(body) => {
                self.world.remove_body(body);
            }
            None => {
                self.world.remove_collider(link.collider);
            }
        }
    }

    fn sync_entry(&mut self, entry: &Entry) -> Result<(), String> {
        let Some(collider) = entry.collider else {
            return Err("RigidBody sans Collider (ajouter un composant « Collider »)".to_owned());
        };
        collider.validate().map_err(|e| e.to_string())?;
        let t = &entry.transform;
        if !(t.translation.is_finite() && t.rotation.is_finite() && t.scale.is_finite()) {
            return Err("Transform contient une valeur non finie (NaN ou infini)".to_owned());
        }
        let scale = t.scale.abs();
        if scale.x <= 0.0 || scale.y <= 0.0 {
            return Err(format!(
                "échelle du Transform nulle ([{}, {}])",
                t.scale.x, t.scale.y
            ));
        }

        let rebuild = match self.links.get(&entry.entity) {
            None => true,
            Some(link) => {
                link.collider_settings != collider
                    || link.scale != scale
                    || match (link.body_settings, entry.body) {
                        (Some(old), Some(new)) => !old.same_settings(&new),
                        (None, None) => false,
                        _ => true,
                    }
            }
        };
        if rebuild {
            self.unlink(entry.entity);
            self.create(entry, collider, scale);
            return Ok(());
        }

        let Some(link) = self.links.get_mut(&entry.entity) else {
            return Ok(());
        };
        let pose = rp::Pose::new(
            rp::Vector::new(t.translation.x, t.translation.y),
            t.rotation,
        );
        let moved = link.translation != t.translation || link.rotation != t.rotation;
        match (link.body, entry.body) {
            (Some(handle), Some(body)) => {
                let Some(rb) = self.world.bodies.get_mut(handle) else {
                    return Ok(());
                };
                if body.kind == BodyKind::Kinematic {
                    if moved {
                        rb.set_next_kinematic_position(pose);
                    }
                } else if moved {
                    rb.set_position(pose, true);
                }
                if body.kind == BodyKind::Dynamic {
                    if link.velocity != body.velocity {
                        rb.set_linvel(rp::Vector::new(body.velocity.x, body.velocity.y), true);
                    }
                    if link.angular_velocity != body.angular_velocity {
                        rb.set_angvel(body.angular_velocity, true);
                    }
                }
            }
            _ => {
                if moved && let Some(c) = self.world.colliders.get_mut(link.collider) {
                    c.set_position(pose);
                }
            }
        }
        link.translation = t.translation;
        link.rotation = t.rotation;
        if let Some(body) = entry.body {
            link.velocity = body.velocity;
            link.angular_velocity = body.angular_velocity;
        }
        Ok(())
    }

    fn create(&mut self, entry: &Entry, collider: Collider, scale: Vec2) {
        let t = &entry.transform;
        let translation = rp::Vector::new(t.translation.x, t.translation.y);
        let shape = match collider.shape {
            ColliderShape::Box { half_extents } => {
                rp::ColliderBuilder::cuboid(half_extents.x * scale.x, half_extents.y * scale.y)
            }
            ColliderShape::Circle { radius } => {
                rp::ColliderBuilder::ball(radius * scale.x.max(scale.y))
            }
        };
        let shape = shape
            .friction(collider.friction)
            .restitution(collider.restitution)
            .density(collider.density)
            .sensor(collider.sensor);

        let (body_handle, collider_handle) = match entry.body {
            Some(body) => {
                let builder = match body.kind {
                    BodyKind::Dynamic => rp::RigidBodyBuilder::dynamic(),
                    BodyKind::Fixed => rp::RigidBodyBuilder::fixed(),
                    BodyKind::Kinematic => rp::RigidBodyBuilder::kinematic_position_based(),
                };
                let mut builder = builder
                    .translation(translation)
                    .rotation(t.rotation)
                    .linvel(rp::Vector::new(body.velocity.x, body.velocity.y))
                    .angvel(body.angular_velocity)
                    .gravity_scale(body.gravity_scale)
                    .linear_damping(body.linear_damping)
                    .angular_damping(body.angular_damping)
                    .ccd_enabled(body.ccd);
                if body.lock_rotation {
                    builder = builder.lock_rotations();
                }
                let (b, c) = self.world.insert(builder, shape);
                (Some(b), c)
            }
            None => {
                let c = self
                    .world
                    .insert_collider(shape.translation(translation).rotation(t.rotation), None);
                (None, c)
            }
        };
        self.links.insert(
            entry.entity,
            Link {
                body: body_handle,
                collider: collider_handle,
                body_settings: entry.body,
                collider_settings: collider,
                scale,
                translation: t.translation,
                rotation: t.rotation,
                velocity: entry.body.map_or(Vec2::ZERO, |b| b.velocity),
                angular_velocity: entry.body.map_or(0.0, |b| b.angular_velocity),
            },
        );
    }

    fn write_back(&mut self, world: &mut World, entity: Entity) {
        let Some(link) = self.links.get_mut(&entity) else {
            return;
        };
        let Some(handle) = link.body else {
            return;
        };
        let Some(rb) = self.world.bodies.get(handle) else {
            return;
        };
        if rb.is_fixed() {
            return;
        }
        let pos = rb.position();
        let translation = Vec2::new(pos.translation.x, pos.translation.y);
        let rotation = pos.rotation.angle();
        let linvel = rb.linvel();
        let velocity = Vec2::new(linvel.x, linvel.y);
        let angular_velocity = rb.angvel();

        let Ok(mut e) = world.get_entity_mut(entity) else {
            return;
        };
        if let Some(mut t) = e.get_mut::<Transform>()
            && (t.translation != translation || t.rotation != rotation)
        {
            t.translation = translation;
            t.rotation = rotation;
        }
        if let Some(mut b) = e.get_mut::<RigidBody>()
            && (b.velocity != velocity || b.angular_velocity != angular_velocity)
        {
            b.velocity = velocity;
            b.angular_velocity = angular_velocity;
        }
        link.translation = translation;
        link.rotation = rotation;
        link.velocity = velocity;
        link.angular_velocity = angular_velocity;
    }
}

fn collect_entries(world: &mut World) -> Vec<Entry> {
    let mut query = world.query_filtered::<(
        Entity,
        &Transform,
        Option<&RigidBody>,
        Option<&Collider>,
        Option<&EntityId>,
    ), Or<(With<RigidBody>, With<Collider>)>>();
    let mut entries: Vec<((u8, u64), Entry)> = query
        .iter(world)
        .map(|(entity, transform, body, collider, id)| {
            let key = match id {
                Some(id) => (0, id.0),
                None => (1, entity.to_bits()),
            };
            (
                key,
                Entry {
                    entity,
                    id: id.map(|id| id.0),
                    transform: *transform,
                    body: body.copied(),
                    collider: collider.copied(),
                },
            )
        })
        .collect();
    entries.sort_by_key(|(key, _)| *key);
    entries.into_iter().map(|(_, e)| e).collect()
}

/// Système exclusif : un pas de physique par tick (durée = ressource [`FixedStep`]).
///
/// Ajoute [`Physics`] et [`PhysicsConfig`] s'ils manquent.
pub fn physics_step(world: &mut World) {
    let dt = world
        .get_resource::<FixedStep>()
        .map_or(1.0 / se_core::DEFAULT_TICK_RATE as f32, |s| s.0);
    let config = *world.get_resource_or_insert_with(PhysicsConfig::default);
    world.get_resource_or_insert_with(Physics::default);
    world.resource_scope(|world, mut physics: Mut<Physics>| {
        physics.step(world, dt, config);
    });
}

/// Enregistre les composants « RigidBody » et « Collider » dans le registre.
///
/// # Errors
/// [`EcsError::DuplicateName`] si l'un d'eux est déjà enregistré.
pub fn register_physics_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<RigidBody>("RigidBody")?;
    registry.register::<Collider>("Collider")
}

/// Ajoute les ressources et le système [`physics_step`] à la logique à pas fixe.
///
/// À appeler après les systèmes qui déplacent les entités (scripts) pour que la
/// physique voie leurs changements dans le même tick.
pub fn add_physics_systems(engine: &mut Engine, config: PhysicsConfig) {
    engine.world.insert_resource(config);
    engine.world.insert_resource(Physics::default());
    engine.add_fixed_systems(physics_step);
}

/// Installe la physique : composants enregistrés + système ajouté (serveur, tests).
///
/// # Errors
/// Voir [`register_physics_components`].
pub fn install_physics(engine: &mut Engine, config: PhysicsConfig) -> Result<(), EcsError> {
    register_physics_components(&mut engine.registry)?;
    add_physics_systems(engine, config);
    Ok(())
}
