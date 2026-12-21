//! Physique 3D (phase 18) : `rapier3d` synchronisé avec l'ECS, à chaque tick logique.
//!
//! Même principe que la 2D ([`crate::world`]) : l'état vit dans l'ECS (`Transform3d`,
//! [`RigidBody3d`], [`Collider3d`]) et le monde `rapier3d` n'est qu'un cache. Les entités sont
//! traitées dans l'ordre des [`EntityId`] et `rapier3d` est compilé avec
//! `enhanced-determinism` : mêmes entrées ⇒ même état.
//!
//! Les rotations de `Transform3d` sont en degrés (Euler Y, X, Z) ; la physique travaille en
//! quaternions et réécrit des degrés.

use std::collections::HashMap;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, QueryState, With};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::{Mut, World, WorldId};
use glam::{EulerRot, Quat, Vec3};
use rapier3d::prelude as rp;
use se_command::EntityId;
use se_core::{Engine, FixedStep};
use se_ecs::{ComponentRegistry, EcsError, Transform3d};
use serde::{Deserialize, Serialize};

use crate::{BodyKind, PhysicsError};

/// Gravité 3D par défaut (m/s²), Y vers le haut.
pub const DEFAULT_GRAVITY_3D: Vec3 = Vec3::new(0.0, -9.81, 0.0);

/// Corps rigide 3D simulé côté serveur. À combiner avec [`Collider3d`] et `Transform3d`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigidBody3d {
    /// `dynamic` (soumis aux forces), `fixed` (immobile), `kinematic` (piloté par son Transform3d).
    #[serde(default)]
    pub kind: BodyKind,
    /// Vitesse linéaire en m/s.
    #[serde(default)]
    pub velocity: Vec3,
    /// Vitesse angulaire en rad/s (axe × vitesse).
    #[serde(default)]
    pub angular_velocity: Vec3,
    /// Multiplicateur de gravité.
    #[serde(default = "RigidBody3d::default_gravity_scale")]
    pub gravity_scale: f32,
    /// Amortissement linéaire.
    #[serde(default)]
    pub linear_damping: f32,
    /// Amortissement angulaire.
    #[serde(default)]
    pub angular_damping: f32,
    /// Empêche toute rotation (personnages debout).
    #[serde(default)]
    pub lock_rotation: bool,
}

impl RigidBody3d {
    fn default_gravity_scale() -> f32 {
        1.0
    }

    /// Corps du type donné, immobile.
    #[must_use]
    pub fn new(kind: BodyKind) -> Self {
        Self {
            kind,
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            lock_rotation: false,
        }
    }

    fn same_settings(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.gravity_scale == other.gravity_scale
            && self.linear_damping == other.linear_damping
            && self.angular_damping == other.angular_damping
            && self.lock_rotation == other.lock_rotation
    }
}

/// Forme d'un collider 3D, en mètres, avant l'échelle du `Transform3d`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum ColliderShape3d {
    /// Boîte : `{"box": {"half_extents": [x, y, z]}}`.
    Box {
        /// Demi-tailles.
        half_extents: Vec3,
    },
    /// Sphère : `{"sphere": {"radius": r}}`.
    Sphere {
        /// Rayon.
        radius: f32,
    },
    /// Capsule verticale (personnages) : `{"capsule": {"half_height": h, "radius": r}}`.
    Capsule {
        /// Demi-hauteur du cylindre central (hauteur totale = 2 × (half_height + radius)).
        half_height: f32,
        /// Rayon.
        radius: f32,
    },
}

/// Forme de collision 3D et matériau.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collider3d {
    /// Forme.
    pub shape: ColliderShape3d,
    /// Frottement (0 = glace).
    #[serde(default = "Collider3d::default_friction")]
    pub friction: f32,
    /// Rebond (0 = aucun, 1 = parfait).
    #[serde(default)]
    pub restitution: f32,
    /// Densité (masse = densité × volume).
    #[serde(default = "Collider3d::default_density")]
    pub density: f32,
    /// Capteur : détecte sans bloquer.
    #[serde(default)]
    pub sensor: bool,
}

impl Collider3d {
    fn default_friction() -> f32 {
        0.5
    }
    fn default_density() -> f32 {
        1.0
    }

    /// Collider d'une forme, matériau par défaut.
    #[must_use]
    pub fn new(shape: ColliderShape3d) -> Self {
        Self {
            shape,
            friction: Self::default_friction(),
            restitution: 0.0,
            density: Self::default_density(),
            sensor: false,
        }
    }

    fn validate(&self) -> Result<(), String> {
        let positive = |name: &str, v: f32| {
            if v.is_finite() && v > 0.0 {
                Ok(())
            } else {
                Err(format!("{name} = {v} (doit être > 0)"))
            }
        };
        match self.shape {
            ColliderShape3d::Box { half_extents } => {
                positive("half_extents.x", half_extents.x)?;
                positive("half_extents.y", half_extents.y)?;
                positive("half_extents.z", half_extents.z)?;
            }
            ColliderShape3d::Sphere { radius } => positive("radius", radius)?,
            ColliderShape3d::Capsule {
                half_height,
                radius,
            } => {
                positive("radius", radius)?;
                if !(half_height.is_finite() && half_height >= 0.0) {
                    return Err(format!("half_height = {half_height} (doit être ≥ 0)"));
                }
            }
        }
        if !(self.friction.is_finite() && self.friction >= 0.0) {
            return Err(format!("friction = {} (doit être ≥ 0)", self.friction));
        }
        positive("density", self.density)
    }
}

/// Réglages globaux de la physique 3D (ressource ECS).
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Physics3dConfig {
    /// Gravité en m/s².
    pub gravity: Vec3,
}

impl Default for Physics3dConfig {
    fn default() -> Self {
        Self {
            gravity: DEFAULT_GRAVITY_3D,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Link {
    body: Option<rp::RigidBodyHandle>,
    collider: rp::ColliderHandle,
    body_settings: Option<RigidBody3d>,
    collider_settings: Collider3d,
    scale: Vec3,
    translation: Vec3,
    rotation: Vec3,
    velocity: Vec3,
    angular_velocity: Vec3,
}

struct Entry {
    entity: Entity,
    /// `EntityId` s'il y en a un (le libellé d'erreur n'est construit qu'en cas d'erreur).
    id: Option<u64>,
    transform: Transform3d,
    body: Option<RigidBody3d>,
    collider: Option<Collider3d>,
}

/// État de la simulation 3D (ressource ECS, reconstruite depuis l'ECS).
#[derive(Resource, Default)]
pub struct Physics3d {
    world: rp::PhysicsWorld,
    links: HashMap<Entity, Link>,
    warnings: Vec<PhysicsError>,
    /// Tampons et requête gardés d'un tick à l'autre (phase 101 : aucune allocation par
    /// tick une fois chaud).
    scratch: Scratch3d,
}

type EntryQuery = QueryState<
    (
        Entity,
        &'static Transform3d,
        Option<&'static RigidBody3d>,
        Option<&'static Collider3d>,
        Option<&'static EntityId>,
    ),
    Or<(With<RigidBody3d>, With<Collider3d>)>,
>;

/// Tampons réutilisés par [`Physics3d::step`].
#[derive(Default)]
struct Scratch3d {
    query: Option<(WorldId, EntryQuery)>,
    keyed: Vec<((u8, u64), Entry)>,
    entries: Vec<Entry>,
    present: std::collections::HashSet<Entity>,
    gone: Vec<Entity>,
    simulated: Vec<Entity>,
}

fn v(x: Vec3) -> rp::Vector {
    rp::Vector::new(x.x, x.y, x.z)
}

fn from_v(x: rp::Vector) -> Vec3 {
    Vec3::new(x.x, x.y, x.z)
}

fn pose(t: &Transform3d) -> rp::Pose {
    let q = t.quat();
    rp::Pose::from_parts(
        v(t.translation),
        rp::Rotation::from_xyzw(q.x, q.y, q.z, q.w),
    )
}

/// Quaternion → degrés (Euler Y, X, Z), convention de `Transform3d`.
fn degrees(q: Quat) -> Vec3 {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

impl Physics3d {
    /// Nombre de corps rigides simulés.
    #[must_use]
    pub fn body_count(&self) -> usize {
        self.world.bodies.len()
    }

    /// Entités ignorées au dernier tick, avec la raison.
    #[must_use]
    pub fn warnings(&self) -> &[PhysicsError] {
        &self.warnings
    }

    /// Monde `rapier3d` (requêtes avancées : rayons, formes…).
    #[must_use]
    pub fn rapier(&self) -> &rp::PhysicsWorld {
        &self.world
    }

    /// Calcule un tick : ECS → `rapier3d`, un pas de `dt` secondes, `rapier3d` → ECS.
    pub fn step(&mut self, world: &mut World, dt: f32, config: Physics3dConfig) {
        self.warnings.clear();
        let mut scratch = std::mem::take(&mut self.scratch);
        collect_entries(world, &mut scratch);
        scratch.present.clear();
        scratch
            .present
            .extend(scratch.entries.iter().map(|e| e.entity));
        scratch.gone.clear();
        scratch.gone.extend(
            self.links
                .keys()
                .filter(|e| !scratch.present.contains(e))
                .copied(),
        );
        scratch.gone.sort();
        for &entity in &scratch.gone {
            self.unlink(entity);
        }
        scratch.simulated.clear();
        let simulated = &mut scratch.simulated;
        for entry in &scratch.entries {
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
        self.world.gravity = v(config.gravity);
        self.world.integration_parameters.dt = dt;
        self.world.step();
        for &entity in &scratch.simulated {
            self.write_back(world, entity);
        }
        self.scratch = scratch;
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
            return Err(
                "RigidBody3d sans Collider3d (ajouter un composant « Collider3d »)".to_owned(),
            );
        };
        collider.validate().map_err(|e| {
            format!(
                "Collider3d invalide : {e} ; formes : {{\"box\": {{\"half_extents\": [x, y, z]}}}}, \
                 {{\"sphere\": {{\"radius\": r}}}}, {{\"capsule\": {{\"half_height\": h, \"radius\": r}}}}"
            )
        })?;
        let t = &entry.transform;
        if !(t.translation.is_finite() && t.rotation.is_finite() && t.scale.is_finite()) {
            return Err("Transform3d contient une valeur non finie (NaN ou infini)".to_owned());
        }
        let scale = t.scale.abs();
        if scale.min_element() <= 0.0 {
            return Err(format!("échelle du Transform3d nulle ({})", t.scale));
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
        let moved = link.translation != t.translation || link.rotation != t.rotation;
        match (link.body, entry.body) {
            (Some(handle), Some(body)) => {
                let Some(rb) = self.world.bodies.get_mut(handle) else {
                    return Ok(());
                };
                if body.kind == BodyKind::Kinematic {
                    if moved {
                        rb.set_next_kinematic_position(pose(t));
                    }
                } else if moved {
                    rb.set_position(pose(t), true);
                }
                if body.kind == BodyKind::Dynamic {
                    if link.velocity != body.velocity {
                        rb.set_linvel(v(body.velocity), true);
                    }
                    if link.angular_velocity != body.angular_velocity {
                        rb.set_angvel(v(body.angular_velocity), true);
                    }
                }
            }
            _ => {
                if moved && let Some(c) = self.world.colliders.get_mut(link.collider) {
                    c.set_position(pose(t));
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

    fn create(&mut self, entry: &Entry, collider: Collider3d, scale: Vec3) {
        let t = &entry.transform;
        let shape = match collider.shape {
            ColliderShape3d::Box { half_extents } => {
                let h = half_extents * scale;
                rp::ColliderBuilder::cuboid(h.x, h.y, h.z)
            }
            ColliderShape3d::Sphere { radius } => {
                rp::ColliderBuilder::ball(radius * scale.max_element())
            }
            ColliderShape3d::Capsule {
                half_height,
                radius,
            } => {
                rp::ColliderBuilder::capsule_y(half_height * scale.y, radius * scale.x.max(scale.z))
            }
        }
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
                    .pose(pose(t))
                    .linvel(v(body.velocity))
                    .angvel(v(body.angular_velocity))
                    .gravity_scale(body.gravity_scale)
                    .linear_damping(body.linear_damping)
                    .angular_damping(body.angular_damping);
                if body.lock_rotation {
                    builder = builder.lock_rotations();
                }
                let (b, c) = self.world.insert(builder, shape);
                (Some(b), c)
            }
            None => (
                None,
                self.world.insert_collider(shape.position(pose(t)), None),
            ),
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
                velocity: entry.body.map_or(Vec3::ZERO, |b| b.velocity),
                angular_velocity: entry.body.map_or(Vec3::ZERO, |b| b.angular_velocity),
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
        if rb.is_fixed() || rb.is_kinematic() {
            // Piloté par son Transform3d : rien à réécrire.
            return;
        }
        let p = rb.position();
        let translation = from_v(p.translation);
        let r = p.rotation;
        let rotation = degrees(Quat::from_xyzw(r.x, r.y, r.z, r.w));
        let velocity = from_v(rb.linvel());
        let angular_velocity = from_v(rb.angvel());
        let Ok(mut e) = world.get_entity_mut(entity) else {
            return;
        };
        if let Some(mut t) = e.get_mut::<Transform3d>()
            && (t.translation != translation || t.rotation != rotation)
        {
            t.translation = translation;
            t.rotation = rotation;
        }
        if let Some(mut b) = e.get_mut::<RigidBody3d>()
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

fn collect_entries(world: &mut World, scratch: &mut Scratch3d) {
    let world_id = world.id();
    if scratch.query.as_ref().is_none_or(|(id, _)| *id != world_id) {
        scratch.query = Some((world_id, world.query_filtered()));
    }
    scratch.keyed.clear();
    scratch.entries.clear();
    let Some((_, query)) = scratch.query.as_mut() else {
        return;
    };
    scratch.keyed.extend(
        query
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
            }),
    );
    // Tri sans tampon ; l'entité départage deux `EntityId` en double (ordre déterministe).
    scratch
        .keyed
        .sort_unstable_by_key(|(key, e)| (*key, e.entity.to_bits()));
    scratch
        .entries
        .extend(scratch.keyed.drain(..).map(|(_, e)| e));
}

/// Système exclusif : un pas de physique 3D par tick.
pub fn physics3d_step(world: &mut World) {
    let dt = world
        .get_resource::<FixedStep>()
        .map_or(1.0 / se_core::DEFAULT_TICK_RATE as f32, |s| s.0);
    let config = *world.get_resource_or_insert_with(Physics3dConfig::default);
    world.get_resource_or_insert_with(Physics3d::default);
    world.resource_scope(|world, mut physics: Mut<Physics3d>| {
        physics.step(world, dt, config);
    });
}

/// Enregistre « RigidBody3d » et « Collider3d ».
///
/// # Errors
/// [`EcsError::DuplicateName`] si l'un d'eux est déjà enregistré.
pub fn register_physics3d_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<RigidBody3d>("RigidBody3d")?;
    registry.register::<Collider3d>("Collider3d")
}

/// Installe la physique 3D : composants + système à pas fixe (après les scripts).
///
/// # Errors
/// Voir [`register_physics3d_components`].
pub fn install_physics3d(engine: &mut Engine, config: Physics3dConfig) -> Result<(), EcsError> {
    register_physics3d_components(&mut engine.registry)?;
    add_physics3d_systems(engine, config);
    Ok(())
}

/// Ajoute les ressources et le système [`physics3d_step`] (après les scripts).
pub fn add_physics3d_systems(engine: &mut Engine, config: Physics3dConfig) {
    engine.world.insert_resource(config);
    engine.world.insert_resource(Physics3d::default());
    engine.add_fixed_systems(physics3d_step);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Engine {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
        engine
    }

    fn ground(engine: &mut Engine) {
        engine.world.spawn((
            EntityId(1),
            Transform3d::from_xyz(0.0, -0.5, 0.0),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(50.0, 0.5, 50.0),
            }),
        ));
    }

    #[test]
    fn ball_falls_and_rests_on_ground() {
        let mut engine = engine();
        ground(&mut engine);
        let ball = engine
            .world
            .spawn((
                EntityId(2),
                Transform3d::from_xyz(0.0, 5.0, 0.0),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 }),
            ))
            .id();
        engine.run_ticks(100);
        let y = engine.world.get::<Transform3d>(ball).unwrap().translation.y;
        assert!((y - 0.5).abs() < 0.05, "y = {y}");
    }

    #[test]
    fn same_inputs_give_same_state() {
        let run = || {
            let mut engine = engine();
            ground(&mut engine);
            for i in 0..30u64 {
                engine.world.spawn((
                    EntityId(10 + i),
                    Transform3d {
                        translation: Vec3::new(
                            (i % 5) as f32 * 0.3,
                            2.0 + i as f32 * 0.6,
                            (i / 5) as f32 * 0.3,
                        ),
                        rotation: Vec3::new(i as f32 * 7.0, i as f32 * 13.0, 0.0),
                        scale: Vec3::ONE,
                    },
                    RigidBody3d::new(BodyKind::Dynamic),
                    Collider3d::new(ColliderShape3d::Box {
                        half_extents: Vec3::splat(0.25),
                    }),
                ));
            }
            engine.run_ticks(120);
            let mut q = engine.world.query::<(&EntityId, &Transform3d)>();
            let mut out: Vec<(u64, [u32; 6])> = q
                .iter(&engine.world)
                .map(|(id, t)| {
                    let a = t.translation.to_array();
                    let b = t.rotation.to_array();
                    (id.0, [a[0], a[1], a[2], b[0], b[1], b[2]].map(f32::to_bits))
                })
                .collect();
            out.sort_unstable();
            out
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn kinematic_capsule_follows_transform_and_bad_collider_is_reported() {
        let mut engine = engine();
        let bot = engine
            .world
            .spawn((
                EntityId(1),
                Transform3d::from_xyz(0.0, 0.9, 0.0),
                RigidBody3d::new(BodyKind::Kinematic),
                Collider3d::new(ColliderShape3d::Capsule {
                    half_height: 0.5,
                    radius: 0.3,
                }),
            ))
            .id();
        engine.world.spawn((
            EntityId(2),
            Transform3d::IDENTITY,
            Collider3d::new(ColliderShape3d::Sphere { radius: -1.0 }),
        ));
        engine.run_ticks(1);
        engine
            .world
            .get_mut::<Transform3d>(bot)
            .unwrap()
            .translation
            .x = 3.0;
        engine.run_ticks(1);
        let physics = engine.world.resource::<Physics3d>();
        assert_eq!(physics.body_count(), 1);
        let warning = physics.warnings()[0].to_string();
        assert!(
            warning.contains("radius = -1") && warning.contains("capsule"),
            "{warning}"
        );
        let rb = physics.rapier().bodies.iter().next().unwrap().1;
        assert!((rb.translation().x - 3.0).abs() < 1e-5);
    }

    #[test]
    fn euler_round_trip() {
        let t = Transform3d {
            rotation: Vec3::new(20.0, 45.0, -10.0),
            ..Transform3d::IDENTITY
        };
        let back = degrees(t.quat());
        assert!((back - t.rotation).length() < 1e-3, "{back}");
    }
}
