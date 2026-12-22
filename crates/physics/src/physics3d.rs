//! Physique 3D (phase 18) : `rapier3d` synchronisé avec l'ECS, à chaque tick logique.
//!
//! Même principe que la 2D ([`crate::world`]) : l'état vit dans l'ECS (`Transform3d`,
//! [`RigidBody3d`], [`Collider3d`]) et le monde `rapier3d` n'est qu'un cache. Les entités sont
//! traitées dans l'ordre des [`EntityId`] et `rapier3d` est compilé avec
//! `enhanced-determinism` : mêmes entrées ⇒ même état.
//!
//! Les rotations de `Transform3d` sont en degrés (Euler Y, X, Z) ; la physique travaille en
//! quaternions et réécrit des degrés.

use std::collections::{HashMap, HashSet};

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::lifecycle::RemovedComponents;
use bevy_ecs::query::{Changed, Or, QueryState, With};
use bevy_ecs::resource::Resource;
use bevy_ecs::system::SystemState;
use bevy_ecs::world::{Mut, World, WorldId};
use glam::{EulerRot, Quat, Vec3};
use rapier3d::prelude as rp;
use se_command::EntityId;
use se_core::{Engine, FixedStep};
use se_ecs::{AttachedTo, ComponentRegistry, EcsError, Transform3d};
use serde::{Deserialize, Serialize};

use crate::contacts::ContactRecorder3d;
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
///
/// Phase 99 : sommeil et îlots réglables, synchronisation incrémentale.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Physics3dConfig {
    /// Gravité en m/s².
    pub gravity: Vec3,
    /// Synchronisation ECS → `rapier3d` limitée aux entités modifiées depuis le tick
    /// précédent (détection de changement). `false` : tout relire à chaque tick (référence
    /// des tests ; même résultat, au bit près).
    pub incremental_sync: bool,
    /// Les corps immobiles s'endorment (îlots de `rapier3d`) : ni simulés ni relus tant que
    /// rien ne les touche.
    pub sleep: bool,
    /// Seuil de vitesse linéaire (normalisé, m/s pour une unité de 1 m) sous lequel un corps
    /// peut s'endormir.
    pub sleep_linear_threshold: f32,
    /// Seuil de vitesse angulaire (rad/s) sous lequel un corps peut s'endormir.
    pub sleep_angular_threshold: f32,
    /// Temps (s) passé sous les seuils avant de s'endormir.
    pub time_until_sleep: f32,
    /// Itérations du solveur par pas (précision des piles contre coût).
    pub solver_iterations: usize,
}

impl Default for Physics3dConfig {
    fn default() -> Self {
        Self {
            gravity: DEFAULT_GRAVITY_3D,
            incremental_sync: true,
            sleep: true,
            sleep_linear_threshold: rp::RigidBodyActivation::default_normalized_linear_threshold(),
            sleep_angular_threshold: rp::RigidBodyActivation::default_angular_threshold(),
            time_until_sleep: rp::RigidBodyActivation::default_time_until_sleep(),
            solver_iterations: 4,
        }
    }
}

impl Physics3dConfig {
    fn same_activation(&self, other: &Self) -> bool {
        self.sleep == other.sleep
            && self.sleep_linear_threshold == other.sleep_linear_threshold
            && self.sleep_angular_threshold == other.sleep_angular_threshold
            && self.time_until_sleep == other.time_until_sleep
    }

    fn apply_activation(&self, rb: &mut rp::RigidBody) {
        let a = rb.activation_mut();
        if self.sleep {
            a.normalized_linear_threshold = self.sleep_linear_threshold;
            a.angular_threshold = self.sleep_angular_threshold;
            a.time_until_sleep = self.time_until_sleep;
        } else {
            a.normalized_linear_threshold = -1.0;
            a.angular_threshold = -1.0;
        }
    }
}

/// Compteurs du dernier pas (ressource lisible par les bancs et `get_tick_profile`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Physics3dStats {
    /// Corps rigides.
    pub bodies: usize,
    /// Corps éveillés après le pas.
    pub active_bodies: usize,
    /// Entités relues (modifiées) ce tick.
    pub synced: usize,
    /// Corps réécrits dans l'ECS.
    pub written_back: usize,
    /// Corps retirés ce tick (entité détruite ou composant retiré).
    pub removed: usize,
    /// Temps de la synchronisation ECS → `rapier3d` (ms).
    pub sync_ms: f32,
    /// Temps du pas `rapier3d` (ms).
    pub step_ms: f32,
    /// Temps de la réécriture `rapier3d` → ECS (ms).
    pub write_back_ms: f32,
}

/// Rayon pour [`Physics3d::cast_rays`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayQuery3d {
    /// Origine.
    pub origin: Vec3,
    /// Direction (normalisée par le moteur).
    pub dir: Vec3,
    /// Distance maximale (m).
    pub max_distance: f32,
}

/// Impact d'un rayon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit3d {
    /// Entité touchée.
    pub entity: Entity,
    /// Distance depuis l'origine (m).
    pub distance: f32,
    /// Point d'impact.
    pub point: Vec3,
    /// Normale de la surface au point d'impact.
    pub normal: Vec3,
}

#[derive(Debug, Clone, Copy)]
struct Link {
    /// `EntityId` au dernier passage (contacts signalés aux scripts).
    id: Option<u64>,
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

type SortKey = (u8, u64);

type RemovedReaders = (
    RemovedComponents<'static, 'static, Transform3d>,
    RemovedComponents<'static, 'static, RigidBody3d>,
    RemovedComponents<'static, 'static, Collider3d>,
    RemovedComponents<'static, 'static, AttachedTo>,
);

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
    /// Contacts du pas en cours (phase 135).
    contacts: ContactRecorder3d,
    /// Colliders retirés depuis le dernier pas : leur fin de contact arrive après eux.
    removed_colliders: Vec<(rp::ColliderHandle, Option<u64>)>,
    /// Entités vues (liées ou ignorées) : sert à repérer les disparitions sans tout relire.
    known: HashSet<Entity>,
    /// Entités ignorées, avec la raison (gardées tant qu'elles ne changent pas).
    skipped: HashMap<Entity, (SortKey, PhysicsError)>,
    warnings: Vec<PhysicsError>,
    warnings_dirty: bool,
    /// Tick ECS de la dernière synchronisation (détection de changement).
    since: Option<bevy_ecs::change_detection::Tick>,
    /// Réglages appliqués aux corps existants.
    applied: Option<Physics3dConfig>,
    /// Lecteurs des composants retirés (créés au premier pas).
    removed: Option<SystemState<RemovedReaders>>,
    /// Corps poussés par une force extérieure (créé au premier pas).
    forces: Option<QueryState<(Entity, &'static mut ExternalForce3d)>>,
    stats: Physics3dStats,
    // Tampons réutilisés d'un tick à l'autre (aucune allocation une fois chaud).
    entries: Vec<(SortKey, Entry)>,
    handles: Vec<rp::RigidBodyHandle>,
    gone: Vec<Entity>,
    /// Corps poussés par un [`ExternalForce3d`] pendant ce pas.
    pushed: Vec<rp::RigidBodyHandle>,
    /// Requêtes gardées d'un tick à l'autre (recréées si le monde ECS est remplacé).
    queries: Option<Queries3d>,
}

/// Requêtes ECS de la synchronisation, mises en cache (phase 101 : pas d'allocation par
/// tick une fois chaud).
struct Queries3d {
    world: WorldId,
    full: QueryState<BodyQuery, BodyFilter>,
    changed: QueryState<BodyQuery, ChangedFilter>,
}

impl Queries3d {
    fn get(slot: &mut Option<Self>, world: &mut World) -> Self {
        let id = world.id();
        match slot.take() {
            Some(q) if q.world == id => q,
            _ => Self {
                world: id,
                full: world.query_filtered(),
                changed: world.query_filtered(),
            },
        }
    }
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

fn sort_key(entity: Entity, id: Option<&EntityId>) -> SortKey {
    match id {
        Some(id) => (0, id.0),
        None => (1, entity.to_bits()),
    }
}

/// Phase 110 : un corps dynamique attaché à une autre entité suit son parent, il ne tombe pas
/// tout seul. Détaché, il redevient dynamique.
fn follow_parent(world: &World, entry: &mut Entry) {
    if let Some(body) = &mut entry.body
        && body.kind == BodyKind::Dynamic
        && world.get::<AttachedTo>(entry.entity).is_some()
    {
        body.kind = BodyKind::Kinematic;
    }
}

type BodyQuery = (
    Entity,
    &'static Transform3d,
    Option<&'static RigidBody3d>,
    Option<&'static Collider3d>,
    Option<&'static EntityId>,
);
type BodyFilter = Or<(With<RigidBody3d>, With<Collider3d>)>;
type ChangedFilter = (
    BodyFilter,
    Or<(
        Changed<Transform3d>,
        Changed<RigidBody3d>,
        Changed<Collider3d>,
        Changed<EntityId>,
        Changed<AttachedTo>,
    )>,
);

impl Physics3d {
    /// Nombre de corps rigides simulés.
    #[must_use]
    pub fn body_count(&self) -> usize {
        self.world.bodies.len()
    }

    /// Nombre de corps éveillés (les autres dorment : ni simulés ni relus).
    #[must_use]
    pub fn active_body_count(&self) -> usize {
        self.world.islands.active_bodies().count()
    }

    /// Entités ignorées (corps sans collider, valeurs invalides…), avec la raison.
    #[must_use]
    pub fn warnings(&self) -> &[PhysicsError] {
        &self.warnings
    }

    /// Compteurs et temps du dernier pas.
    #[must_use]
    pub fn stats(&self) -> Physics3dStats {
        self.stats
    }

    /// Monde `rapier3d` (requêtes avancées : rayons, formes…).
    #[must_use]
    pub fn rapier(&self) -> &rp::PhysicsWorld {
        &self.world
    }

    /// Entité d'un collider `rapier3d` (résultat d'une requête avancée).
    #[must_use]
    pub fn entity_of_collider(&self, handle: rp::ColliderHandle) -> Option<Entity> {
        self.world
            .colliders
            .get(handle)
            .map(|c| Entity::from_bits(c.user_data as u64))
    }

    /// Masse d'un corps en kg (`None` : entité pas encore simulée, ou corps immobile).
    #[must_use]
    pub fn mass_of(&self, entity: Entity) -> Option<f32> {
        let body = self.links.get(&entity)?.body?;
        let mass = self.world.bodies.get(body)?.mass();
        (mass > 0.0).then_some(mass)
    }

    /// Requêtes spatiales groupées : lance tous les rayons d'un coup, en parallèle sur les
    /// cœurs (le monde physique est en lecture seule). Résultats dans l'ordre des rayons ;
    /// les capteurs sont ignorés.
    #[must_use]
    pub fn cast_rays(&self, rays: &[RayQuery3d]) -> Vec<Option<RayHit3d>> {
        let world = &self.world;
        se_core::par_map(rays, 64, |_, q| {
            let dir = q.dir.normalize_or_zero();
            if dir == Vec3::ZERO || q.max_distance.is_nan() || q.max_distance <= 0.0 {
                return None;
            }
            let ray = rp::Ray::new(v(q.origin), v(dir));
            let filter = rp::QueryFilter::default().exclude_sensors();
            let (handle, hit) =
                world.cast_ray_and_get_normal(&ray, q.max_distance, true, filter)?;
            let collider = world.colliders.get(handle)?;
            Some(RayHit3d {
                entity: Entity::from_bits(collider.user_data as u64),
                distance: hit.time_of_impact,
                point: q.origin + dir * hit.time_of_impact,
                normal: from_v(hit.normal),
            })
        })
    }

    /// Calcule un tick : ECS → `rapier3d` (entités modifiées seulement), un pas de `dt`
    /// secondes, `rapier3d` → ECS (corps éveillés seulement).
    pub fn step(&mut self, world: &mut World, dt: f32, config: Physics3dConfig) {
        let started = std::time::Instant::now();
        let since = if config.incremental_sync {
            self.since
        } else {
            None
        };
        self.collect_entries(world, since);
        // Composants retirés et entités détruites (la détection de changement ne les voit pas).
        let state = self.removed.get_or_insert_with(|| SystemState::new(world));
        self.gone.clear();
        if let Ok((mut transforms, mut bodies, mut colliders, mut attached)) = state.get_mut(world)
        {
            let known = &self.known;
            self.gone.extend(
                transforms
                    .read()
                    .chain(bodies.read())
                    .chain(colliders.read())
                    .chain(attached.read())
                    .filter(|e| known.contains(e)),
            );
        }
        let bodies_before = self.links.len();
        if since.is_some() {
            self.handle_removals(world);
        } else {
            // Relecture complète : le nombre d'entités présentes dit s'il en manque.
            let present = world
                .query_filtered::<BodyQuery, BodyFilter>()
                .iter(world)
                .len();
            if present != self.known.len() + self.unknown_entries() {
                self.remove_gone(world);
            }
        }
        let removed = bodies_before - self.links.len();
        if self.applied.is_none_or(|a| !a.same_activation(&config)) {
            let handles: Vec<rp::RigidBodyHandle> =
                self.world.bodies.iter().map(|(h, _)| h).collect();
            for h in handles {
                if let Some(rb) = self.world.bodies.get_mut(h)
                    && rb.is_dynamic()
                {
                    config.apply_activation(rb);
                }
            }
        }
        self.applied = Some(config);
        let mut entries = std::mem::take(&mut self.entries);
        for (_, entry) in &mut entries {
            follow_parent(world, entry);
        }
        for (key, entry) in &entries {
            self.known.insert(entry.entity);
            match self.sync_entry(entry, &config) {
                Ok(()) => {
                    if self.skipped.remove(&entry.entity).is_some() {
                        self.warnings_dirty = true;
                    }
                }
                Err(reason) => {
                    self.unlink(entry.entity);
                    let error = PhysicsError::EntitySkipped {
                        entity: match entry.id {
                            Some(id) => id.to_string(),
                            None => format!("{} (sans ID)", entry.entity),
                        },
                        reason,
                    };
                    self.skipped.insert(entry.entity, (*key, error));
                    self.warnings_dirty = true;
                }
            }
        }
        let synced = entries.len();
        self.entries = entries;
        self.entries.clear();
        if self.warnings_dirty {
            let mut list: Vec<&(SortKey, PhysicsError)> = self.skipped.values().collect();
            list.sort_by_key(|(k, _)| *k);
            self.warnings = list.into_iter().map(|(_, e)| e.clone()).collect();
            self.warnings_dirty = false;
        }
        let synced_at = std::time::Instant::now();
        // Corps éveillés avant le pas (ceux qui s'endorment pendant le pas sont relus une
        // dernière fois) puis après (ceux que le pas a réveillés).
        self.handles.clear();
        self.handles.extend(self.world.islands.active_bodies());
        self.world.gravity = v(config.gravity);
        self.world.integration_parameters.dt = dt;
        self.world.integration_parameters.num_solver_iterations = config.solver_iterations.max(1);
        self.push_external_forces(world);
        self.world.step_with_events(&(), &self.contacts);
        self.clear_external_forces();
        self.report_contacts(world);
        let stepped = std::time::Instant::now();
        self.handles.extend(self.world.islands.active_bodies());
        self.handles.sort_unstable_by_key(|h| h.into_raw_parts());
        self.handles.dedup();
        let handles = std::mem::take(&mut self.handles);
        let mut written = 0;
        for &h in &handles {
            written += usize::from(self.write_back(world, h));
        }
        self.handles = handles;
        // Les réécritures ci-dessus ne compteront pas comme des changements au prochain tick.
        self.since = Some(world.increment_change_tick());
        let done = std::time::Instant::now();
        self.stats = Physics3dStats {
            bodies: self.world.bodies.len(),
            active_bodies: self.world.islands.active_bodies().count(),
            synced,
            written_back: written,
            removed,
            sync_ms: (synced_at - started).as_secs_f32() * 1000.0,
            step_ms: (stepped - synced_at).as_secs_f32() * 1000.0,
            write_back_ms: (done - stepped).as_secs_f32() * 1000.0,
        };
    }

    /// Entités physiques modifiées depuis `since` (toutes si `None`), triées par
    /// `EntityId` : même ordre de création des corps que la relecture complète.
    fn collect_entries(
        &mut self,
        world: &mut World,
        since: Option<bevy_ecs::change_detection::Tick>,
    ) {
        let mut entries = std::mem::take(&mut self.entries);
        entries.clear();
        let push = |entries: &mut Vec<(SortKey, Entry)>,
                    (entity, transform, body, collider, id): (
            Entity,
            &Transform3d,
            Option<&RigidBody3d>,
            Option<&Collider3d>,
            Option<&EntityId>,
        )| {
            entries.push((
                sort_key(entity, id),
                Entry {
                    entity,
                    id: id.map(|id| id.0),
                    transform: *transform,
                    body: body.copied(),
                    collider: collider.copied(),
                },
            ));
        };
        let mut queries = Queries3d::get(&mut self.queries, world);
        match since {
            Some(tick) => world.last_change_tick_scope(tick, |world| {
                for item in queries.changed.iter(world) {
                    push(&mut entries, item);
                }
            }),
            None => {
                for item in queries.full.iter(world) {
                    push(&mut entries, item);
                }
            }
        }
        self.queries = Some(queries);
        entries.sort_unstable_by_key(|(key, e)| (*key, e.entity.to_bits()));
        self.entries = entries;
    }

    fn unknown_entries(&self) -> usize {
        self.entries
            .iter()
            .filter(|(_, e)| !self.known.contains(&e.entity))
            .count()
    }

    /// Synchronisation incrémentale : les entités de `self.gone` (composant retiré ou
    /// entité détruite) encore physiques sont relues, les autres perdent leur corps.
    fn handle_removals(&mut self, world: &mut World) {
        if self.gone.is_empty() {
            return;
        }
        self.gone.sort_unstable();
        self.gone.dedup();
        let mut gone = std::mem::take(&mut self.gone);
        let mut queries = Queries3d::get(&mut self.queries, world);
        let query = &mut queries.full;
        let mut added = false;
        gone.retain(|&entity| {
            let Ok((entity, transform, body, collider, id)) = query.get(world, entity) else {
                return true;
            };
            if !self.entries.iter().any(|(_, e)| e.entity == entity) {
                self.entries.push((
                    sort_key(entity, id),
                    Entry {
                        entity,
                        id: id.map(|id| id.0),
                        transform: *transform,
                        body: body.copied(),
                        collider: collider.copied(),
                    },
                ));
                added = true;
            }
            false
        });
        self.queries = Some(queries);
        if added {
            self.entries
                .sort_unstable_by_key(|(key, e)| (*key, e.entity.to_bits()));
        }
        for &entity in &gone {
            self.unlink(entity);
            self.known.remove(&entity);
            if self.skipped.remove(&entity).is_some() {
                self.warnings_dirty = true;
            }
        }
        gone.clear();
        self.gone = gone;
    }

    /// Retire, dans l'ordre des entités, les corps dont l'entité a disparu ou a perdu ses
    /// composants physiques.
    fn remove_gone(&mut self, world: &mut World) {
        let present: HashSet<Entity> = world
            .query_filtered::<BodyQuery, BodyFilter>()
            .iter(world)
            .map(|(e, ..)| e)
            .collect();
        self.gone.clear();
        self.gone
            .extend(self.known.iter().filter(|e| !present.contains(e)).copied());
        self.gone.sort_unstable();
        let gone = std::mem::take(&mut self.gone);
        for &entity in &gone {
            self.unlink(entity);
            self.known.remove(&entity);
            if self.skipped.remove(&entity).is_some() {
                self.warnings_dirty = true;
            }
        }
        self.gone = gone;
    }

    /// Dépose les débuts et fins de contact du pas dans [`se_command::Signals`], si quelqu'un
    /// les lit (hôte de scripts).
    fn report_contacts(&mut self, world: &mut World) {
        let (colliders, links, removed) =
            (&self.world.colliders, &self.links, &self.removed_colliders);
        let signals = self.contacts.drain(|handle| match colliders.get(handle) {
            Some(c) => links
                .get(&Entity::from_bits(c.user_data as u64))
                .and_then(|l| l.id),
            None => removed
                .iter()
                .find(|(h, _)| *h == handle)
                .and_then(|(_, id)| *id),
        });
        self.removed_colliders.clear();
        if let Some(mut queue) = world.get_resource_mut::<se_command::Signals>() {
            for signal in signals {
                queue.push(signal);
            }
        }
    }

    fn unlink(&mut self, entity: Entity) {
        let Some(link) = self.links.remove(&entity) else {
            return;
        };
        self.removed_colliders.push((link.collider, link.id));
        match link.body {
            Some(body) => {
                self.world.remove_body(body);
            }
            None => {
                self.world.remove_collider(link.collider);
            }
        }
    }

    fn sync_entry(&mut self, entry: &Entry, config: &Physics3dConfig) -> Result<(), String> {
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
            self.create(entry, collider, scale, config);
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
        link.id = entry.id;
        link.translation = t.translation;
        link.rotation = t.rotation;
        if let Some(body) = entry.body {
            link.velocity = body.velocity;
            link.angular_velocity = body.angular_velocity;
        }
        Ok(())
    }

    fn create(
        &mut self,
        entry: &Entry,
        collider: Collider3d,
        scale: Vec3,
        config: &Physics3dConfig,
    ) {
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
        .sensor(collider.sensor)
        .user_data(u128::from(entry.entity.to_bits()))
        .active_events(rp::ActiveEvents::COLLISION_EVENTS);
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
                    .angular_damping(body.angular_damping)
                    .user_data(u128::from(entry.entity.to_bits()));
                if body.lock_rotation {
                    builder = builder.lock_rotations();
                }
                let (b, c) = self.world.insert(builder, shape);
                if body.kind == BodyKind::Dynamic
                    && let Some(rb) = self.world.bodies.get_mut(b)
                {
                    config.apply_activation(rb);
                }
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
                id: entry.id,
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

    /// Réécrit un corps dynamique dans l'ECS ; `true` s'il a été relu.
    fn write_back(&mut self, world: &mut World, handle: rp::RigidBodyHandle) -> bool {
        let Some(rb) = self.world.bodies.get(handle) else {
            return false;
        };
        if rb.is_fixed() || rb.is_kinematic() {
            // Piloté par son Transform3d : rien à réécrire.
            return false;
        }
        let entity = Entity::from_bits(rb.user_data as u64);
        let Some(link) = self.links.get_mut(&entity) else {
            return false;
        };
        if link.body != Some(handle) {
            return false;
        }
        let p = rb.position();
        let translation = from_v(p.translation);
        let r = p.rotation;
        let rotation = degrees(Quat::from_xyzw(r.x, r.y, r.z, r.w));
        let velocity = from_v(rb.linvel());
        let angular_velocity = from_v(rb.angvel());
        let Ok(mut e) = world.get_entity_mut(entity) else {
            return false;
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
        true
    }
}

/// Force extérieure sur un corps dynamique (liquide, vent…), valable pour le prochain pas et
/// ajoutée au poids. À réécrire à chaque tick : ce n'est pas un composant de scène.
///
/// Un corps endormi le reste tant que la force ne change pas, puis se réveille. Les seuils de
/// sommeil de la physique sont larges (0,4 m/s) : `settling` garde éveillé un corps qui
/// dérive ou s'enfonce lentement.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct ExternalForce3d {
    /// Force au centre de masse (N).
    pub force: Vec3,
    /// Couple (N·m).
    pub torque: Vec3,
    /// Le corps n'a pas fini de bouger : il ne doit pas s'endormir.
    pub settling: bool,
    /// Dernière force appliquée au corps éveillé.
    applied: Vec3,
}

impl ExternalForce3d {
    /// Remplace la force et le couple du prochain pas.
    pub fn set(&mut self, force: Vec3, torque: Vec3) {
        self.force = force;
        self.torque = torque;
    }
}

impl Physics3d {
    fn push_external_forces(&mut self, world: &mut World) {
        /// Écart relatif de force qui réveille un corps.
        const WAKE: f32 = 0.01;
        self.pushed.clear();
        let query = self.forces.get_or_insert_with(|| world.query());
        for (entity, mut external) in query.iter_mut(world) {
            let Some(handle) = self.links.get(&entity).and_then(|l| l.body) else {
                continue;
            };
            let Some(rb) = self.world.bodies.get_mut(handle) else {
                continue;
            };
            let (force, torque) = (external.force, external.torque);
            if !rb.is_dynamic() || !force.is_finite() || !torque.is_finite() {
                continue;
            }
            let change = (force - external.applied).length();
            if rb.is_sleeping() && change <= WAKE * force.length() {
                continue;
            }
            external.applied = force;
            let wake = external.settling || rb.is_sleeping();
            rb.add_force(v(force), wake);
            rb.add_torque(v(torque), wake);
            self.pushed.push(handle);
        }
    }

    fn clear_external_forces(&mut self) {
        for handle in &self.pushed {
            if let Some(rb) = self.world.bodies.get_mut(*handle) {
                rb.reset_forces(false);
                rb.reset_torques(false);
            }
        }
    }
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
    // Partie rejouable (phase 111) : le monde rapier est refait depuis l'ECS au départ.
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("physics3d", |world, _| {
            world.insert_resource(Physics3d::default());
        });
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
    fn an_attached_body_follows_its_parent_then_falls_once_detached() {
        for incremental_sync in [true, false] {
            let mut engine = engine();
            engine.world.insert_resource(Physics3dConfig {
                incremental_sync,
                ..Physics3dConfig::default()
            });
            ground(&mut engine);
            let crane = engine
                .world
                .spawn(Transform3d::from_xyz(0.0, 8.0, 0.0))
                .id();
            let load = engine
                .world
                .spawn((
                    EntityId(2),
                    Transform3d::from_xyz(0.0, 5.0, 0.0),
                    RigidBody3d::new(BodyKind::Dynamic),
                    Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 }),
                ))
                .id();
            engine.run_ticks(2);
            se_ecs::attach(&mut engine.world, load, crane, None).unwrap();
            let held = engine.world.get::<Transform3d>(load).unwrap().translation.y;
            engine.run_ticks(20);
            let y = engine.world.get::<Transform3d>(load).unwrap().translation.y;
            assert!((y - held).abs() < 1e-3, "la charge tombe : {held} → {y}");
            engine
                .world
                .get_mut::<Transform3d>(crane)
                .unwrap()
                .translation
                .x = 3.0;
            engine.run_ticks(2);
            let x = engine.world.get::<Transform3d>(load).unwrap().translation.x;
            assert!((x - 3.0).abs() < 1e-3, "x = {x}");
            se_ecs::detach(&mut engine.world, load);
            engine.run_ticks(100);
            let y = engine.world.get::<Transform3d>(load).unwrap().translation.y;
            assert!((y - 0.5).abs() < 0.05, "y = {y}");
        }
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

    /// Scénario chargé : chute, poussées, disparitions, ajouts, changements de forme.
    fn scripted_run(config: Physics3dConfig) -> (Vec<(u64, [u32; 9])>, Vec<Physics3dStats>) {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics3d(&mut engine, config).unwrap();
        ground(&mut engine);
        let mut boxes = Vec::new();
        for i in 0..60u64 {
            let e = engine
                .world
                .spawn((
                    EntityId(10 + i),
                    Transform3d {
                        translation: Vec3::new(
                            (i % 6) as f32 * 1.1,
                            1.0 + (i / 6) as f32 * 1.2,
                            (i % 4) as f32 * 0.4,
                        ),
                        rotation: Vec3::new(0.0, i as f32 * 11.0, 0.0),
                        scale: Vec3::ONE,
                    },
                    RigidBody3d::new(BodyKind::Dynamic),
                    Collider3d::new(ColliderShape3d::Box {
                        half_extents: Vec3::splat(0.5),
                    }),
                ))
                .id();
            boxes.push(e);
        }
        let mut stats = Vec::new();
        for tick in 0..240u64 {
            match tick {
                60 => {
                    engine
                        .world
                        .get_mut::<RigidBody3d>(boxes[3])
                        .unwrap()
                        .velocity = Vec3::new(4.0, 2.0, 0.0);
                }
                80 => {
                    engine.world.despawn(boxes[7]);
                    engine.world.entity_mut(boxes[8]).remove::<Collider3d>();
                }
                100 => {
                    engine.world.spawn((
                        EntityId(500),
                        Transform3d::from_xyz(2.0, 6.0, 0.5),
                        RigidBody3d::new(BodyKind::Dynamic),
                        Collider3d::new(ColliderShape3d::Sphere { radius: 0.4 }),
                    ));
                    engine.world.get_mut::<Collider3d>(boxes[9]).unwrap().shape =
                        ColliderShape3d::Sphere { radius: 0.5 };
                }
                130 => {
                    engine
                        .world
                        .get_mut::<Transform3d>(boxes[12])
                        .unwrap()
                        .translation
                        .y = 8.0;
                }
                _ => {}
            }
            engine.tick();
            stats.push(engine.world.resource::<Physics3d>().stats());
        }
        let mut q = engine
            .world
            .query::<(&EntityId, &Transform3d, Option<&RigidBody3d>)>();
        let mut out: Vec<(u64, [u32; 9])> = q
            .iter(&engine.world)
            .map(|(id, t, b)| {
                let a = t.translation.to_array();
                let r = t.rotation.to_array();
                let vel = b.map_or([0.0; 3], |b| b.velocity.to_array());
                (
                    id.0,
                    [a[0], a[1], a[2], r[0], r[1], r[2], vel[0], vel[1], vel[2]].map(f32::to_bits),
                )
            })
            .collect();
        out.sort_unstable();
        (out, stats)
    }

    #[test]
    fn incremental_sync_matches_full_sync_bit_for_bit() {
        let (full, _) = scripted_run(Physics3dConfig {
            incremental_sync: false,
            ..Physics3dConfig::default()
        });
        let (incremental, stats) = scripted_run(Physics3dConfig::default());
        assert_eq!(full, incremental);
        // Une fois la pile endormie, plus rien n'est relu ni réécrit.
        let last = stats.last().unwrap();
        assert_eq!(last.active_bodies, 0, "{last:?}");
        assert_eq!((last.synced, last.written_back), (0, 0), "{last:?}");
        assert_eq!((stats[80].removed, stats[200].removed), (1, 0));
    }

    #[test]
    fn sleep_can_be_disabled_and_tuned() {
        let (_, stats) = scripted_run(Physics3dConfig {
            sleep: false,
            ..Physics3dConfig::default()
        });
        assert!(stats.last().unwrap().active_bodies > 50);
        // Réglage du délai : une caisse posée au sol (aucune pile chaotique, donc le même
        // résultat sur toutes les plateformes) s'endort au bout de 0,1 s, de 0,5 s par
        // défaut, de 5 s si on l'allonge, et jamais sans sommeil.
        let resting = |config: Physics3dConfig, ticks: u64| {
            let mut engine = Engine::new(20.0).unwrap();
            install_physics3d(&mut engine, config).unwrap();
            ground(&mut engine);
            engine.world.spawn((
                EntityId(2),
                Transform3d::from_xyz(0.0, 0.5, 0.0),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::splat(0.5),
                }),
            ));
            engine.run_ticks(ticks);
            engine.world.resource::<Physics3d>().stats().active_bodies
        };
        let quick = Physics3dConfig {
            time_until_sleep: 0.1,
            ..Physics3dConfig::default()
        };
        let slow = Physics3dConfig {
            time_until_sleep: 5.0,
            ..Physics3dConfig::default()
        };
        assert_eq!(resting(quick, 6), 0);
        assert_eq!(resting(Physics3dConfig::default(), 6), 1);
        assert_eq!(resting(Physics3dConfig::default(), 60), 0);
        assert_eq!(resting(slow, 60), 1);
        let awake = Physics3dConfig {
            sleep: false,
            ..Physics3dConfig::default()
        };
        assert_eq!(resting(awake, 120), 1);
    }

    #[test]
    fn grouped_rays_hit_in_order() {
        let mut engine = engine();
        ground(&mut engine);
        let ball = engine
            .world
            .spawn((
                EntityId(2),
                Transform3d::from_xyz(3.0, 1.0, 0.0),
                RigidBody3d::new(BodyKind::Fixed),
                Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 }),
            ))
            .id();
        engine.run_ticks(1);
        let rays: Vec<RayQuery3d> = (0..200)
            .map(|i| RayQuery3d {
                origin: Vec3::new(if i % 2 == 0 { 3.0 } else { -3.0 }, 10.0, 0.0),
                dir: Vec3::NEG_Y,
                max_distance: if i == 199 { 1.0 } else { 100.0 },
            })
            .collect();
        let physics = engine.world.resource::<Physics3d>();
        let hits = physics.cast_rays(&rays);
        let first = hits[0].unwrap();
        assert_eq!(first.entity, ball);
        assert!((first.distance - 8.5).abs() < 1e-3 && (first.normal.y - 1.0).abs() < 1e-3);
        let second = hits[1].unwrap();
        assert!((second.point.y).abs() < 1e-3, "{second:?}");
        assert!(hits[199].is_none());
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
