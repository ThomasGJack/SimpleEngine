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
//!
//! Phase 99 : seules les entités modifiées depuis le tick précédent sont relues (détection
//! de changement de l'ECS, composants retirés) et seuls les corps éveillés sont réécrits ;
//! résultat identique, au bit près, à la relecture complète (`incremental_sync = false`).

use std::collections::{HashMap, HashSet};

use glam::Vec2;
use rapier2d::prelude as rp;
use se_command::EntityId;
use se_core::{Engine, FixedStep};
use se_ecs::entity::Entity;
use se_ecs::lifecycle::RemovedComponents;
use se_ecs::query::{Changed, Or, With};
use se_ecs::resource::Resource;
use se_ecs::system::SystemState;
use se_ecs::world::{Mut, World};
use se_ecs::{AttachedTo, ComponentRegistry, EcsError, RealMaterial, Transform};

use crate::character2d::owner;
use crate::contacts::ContactRecorder2d;
use crate::family::Families;
use crate::joints::JointSet2d;
use crate::pairs::{Pairs, library_changed};
use crate::{BodyKind, Collider, JointState, Joints2d, PhysicsError, RigidBody};

/// Gravité par défaut (m/s²), Y vers le haut.
pub const DEFAULT_GRAVITY: Vec2 = Vec2::new(0.0, -9.81);

/// Réglages globaux de la physique (ressource ECS).
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct PhysicsConfig {
    /// Gravité en m/s². `Vec2::ZERO` pour une vue de dessus.
    pub gravity: Vec2,
    /// Fréquence minimale des sous-pas (Hz), comme en 3D (phase 116) : articulations et piles
    /// tiennent, un tick de 50 ms à 60 Hz fait trois pas de physique.
    pub substep_rate: f32,
    /// Ne relire que les entités modifiées (phase 99). `false` : tout relire à chaque tick.
    pub incremental_sync: bool,
    /// Fils de calcul, comme en 3D : 0 choisit, le résultat est le même au bit près.
    pub threads: usize,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            gravity: DEFAULT_GRAVITY,
            substep_rate: 60.0,
            incremental_sync: true,
            threads: 0,
        }
    }
}

/// Vitesse (m/s) sous laquelle rien n'est jamais « rapide ».
const FAST: f32 = 1.0;

type SortKey = (u8, u64);
type RemovedReaders = (
    RemovedComponents<'static, 'static, Transform>,
    RemovedComponents<'static, 'static, RigidBody>,
    RemovedComponents<'static, 'static, Collider>,
    RemovedComponents<'static, 'static, AttachedTo>,
    RemovedComponents<'static, 'static, RealMaterial>,
);
type BodyQuery = (
    Entity,
    &'static Transform,
    Option<&'static RigidBody>,
    Option<&'static Collider>,
    Option<&'static EntityId>,
);
type BodyFilter = Or<(With<RigidBody>, With<Collider>)>;
type ChangedFilter = (
    BodyFilter,
    Or<(
        Changed<Transform>,
        Changed<RigidBody>,
        Changed<Collider>,
        Changed<EntityId>,
        Changed<AttachedTo>,
        Changed<RealMaterial>,
    )>,
);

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

fn entry_of(
    (entity, transform, body, collider, id): (
        Entity,
        &Transform,
        Option<&RigidBody>,
        Option<&Collider>,
        Option<&EntityId>,
    ),
) -> (SortKey, Entry) {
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
            collider: collider.cloned(),
        },
    )
}

/// Règles de contact 2D : un objet attaché ne touche ni son parent, ni les autres enfants
/// (phase 110) ; deux vrais matériaux se touchent avec les valeurs de leur couple (phase 116).
struct ContactRules {
    families: Families,
    pairs: Pairs,
}

impl rp::PhysicsHooks for ContactRules {
    fn modify_solver_contacts(&self, context: &mut rp::ContactModificationContext) {
        let (Some(a), Some(b)) = (
            context.colliders.get(context.collider1),
            context.colliders.get(context.collider2),
        ) else {
            return;
        };
        let Some(pair) = self.pairs.between(owner(a), owner(b)) else {
            return;
        };
        let bodies = context.bodies;
        let (one, two) = (
            context.rigid_body1.and_then(|h| bodies.get(h)),
            context.rigid_body2.and_then(|h| bodies.get(h)),
        );
        let Some(manifold) = context.rigid_mut() else {
            return;
        };
        if pair.use_restitution {
            *manifold.restitution = pair.restitution;
        }
        if let Some(contact) = manifold.solver_contacts.first()
            && pair.use_friction
        {
            let speed = |body: Option<&rp::RigidBody>, at| {
                body.map_or(rp::Vector::ZERO, |b| b.velocity_at_point(at))
            };
            let relative = speed(one, contact.anchor1) - speed(two, contact.anchor2);
            let normal = *manifold.normal;
            let slip = (relative - normal * relative.dot(normal)).length();
            *manifold.friction = pair.friction_at(slip);
        }
    }

    fn filter_contact_pair(&self, context: &rp::PairFilterContext) -> Option<rp::SolverFlags> {
        let one = context.colliders.get(context.collider1)?;
        let two = context.colliders.get(context.collider2)?;
        (!self.families.same(owner(one), owner(two)))
            .then_some(rp::SolverFlags::COMPUTE_RIGID_IMPULSES)
    }
}

/// Ce corps saute-t-il plus de la moitié de son épaisseur en un sous-pas de `h` secondes ?
fn too_fast(speed: f32, h: f32, thickness: f32) -> bool {
    speed > FAST && speed * h > 0.5 * thickness
}

/// Règles à demander pour un objet : seuls ceux qui en ont besoin les paient.
fn hooks_of(families: &Families, pairs: &Pairs, entity: Entity) -> rp::ActiveHooks {
    let mut hooks = rp::ActiveHooks::empty();
    hooks.set(
        rp::ActiveHooks::FILTER_CONTACT_PAIRS,
        families.contains(entity),
    );
    hooks.set(
        rp::ActiveHooks::MODIFY_SOLVER_CONTACTS,
        pairs.contains(entity),
    );
    hooks
}

/// Ce que la physique sait d'une entité depuis le dernier tick.
#[derive(Debug, Clone)]
struct Link {
    /// `EntityId` au dernier passage (contacts signalés aux scripts).
    id: Option<u64>,
    body: Option<rp::RigidBodyHandle>,
    collider: rp::ColliderHandle,
    body_settings: Option<RigidBody>,
    collider_settings: Collider,
    scale: Vec2,
    /// Plus petite épaisseur (m).
    thickness: f32,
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
    /// Contacts du pas en cours (phase 135).
    contacts: ContactRecorder2d,
    /// Colliders retirés depuis le dernier pas : leur fin de contact arrive après eux.
    removed_colliders: Vec<(rp::ColliderHandle, Option<(u64, bool)>)>,
    /// Entités vues (liées ou ignorées).
    known: HashSet<Entity>,
    /// Entités ignorées, avec la raison (gardées tant qu'elles ne changent pas).
    skipped: HashMap<Entity, (SortKey, PhysicsError)>,
    warnings: Vec<PhysicsError>,
    /// Tick ECS de la dernière synchronisation.
    since: Option<se_ecs::change_detection::Tick>,
    removed: Option<SystemState<RemovedReaders>>,
    /// [`se_ecs::RemovalsForgotten`] à la dernière lecture des retraits.
    removals_read: u64,
    // Tampons réutilisés d'un tick à l'autre.
    entries: Vec<(SortKey, Entry)>,
    handles: Vec<rp::RigidBodyHandle>,
    gone: Vec<Entity>,
    /// Corps créés depuis le dernier pas.
    new_bodies: bool,
    family_changes: Vec<Entity>,
    fast: Vec<rp::RigidBodyHandle>,
    /// Objets attachés les uns aux autres.
    families: Families,
    /// Vrais matériaux des objets (phase 116).
    pairs: Pairs,
    /// Articulations (phase 116).
    joints: JointSet2d,
    /// Fils de calcul (phase 117).
    workers: crate::workers::Workers,
    /// Trajets des corps cinématiques pendant le tick : départ, arrivée.
    kinematic_moves: Vec<(rp::RigidBodyHandle, rp::Pose, rp::Pose)>,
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
        self.world.bodies.len() - self.joints.extra_bodies()
    }

    /// Nombre de colliders (attachés à un corps ou obstacles seuls).
    #[must_use]
    pub fn collider_count(&self) -> usize {
        self.world.colliders.len()
    }

    /// Entités ignorées, avec la raison (collider invalide, corps sans collider…).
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

    /// Corps `rapier2d` de `entity`, s'il en a un.
    pub(crate) fn body_mut(&mut self, entity: Entity) -> Option<&mut rp::RigidBody> {
        let handle = self.links.get(&entity)?.body?;
        self.world.bodies.get_mut(handle)
    }

    pub(crate) fn velocity_of(&self, entity: Entity) -> Option<(Vec2, f32)> {
        let body = self.world.bodies.get(self.links.get(&entity)?.body?)?;
        let linear = body.linvel();
        Some((Vec2::new(linear.x, linear.y), body.angvel()))
    }

    pub(crate) fn teleport(&mut self, entity: Entity, at: Vec2) {
        let Some(link) = self.links.get(&entity) else {
            return;
        };
        let at = rp::Vector::new(at.x, at.y);
        if let Some(body) = link.body.and_then(|h| self.world.bodies.get_mut(h)) {
            let mut pose = *body.position();
            pose.translation = at;
            body.set_position(pose, false);
        } else if let Some(c) = self.world.colliders.get_mut(link.collider) {
            let mut pose = *c.position();
            pose.translation = at;
            c.set_position(pose);
        }
        self.apply_changes();
    }

    /// Recopie l'ECS sans avancer la simulation : les requêtes voient aussitôt les entités de
    /// `world` (monde miroir d'un client réseau, premier tick d'un serveur).
    pub fn mirror(&mut self, world: &mut World) {
        let config = world
            .get_resource::<PhysicsConfig>()
            .copied()
            .unwrap_or_default();
        if self.sync(world, config) {
            // Les corps cinématiques sont posés tout de suite, sans balayage.
            for (_, body) in self.world.bodies.iter_mut() {
                if body.is_kinematic() {
                    let next = *body.next_position();
                    body.set_position(next, false);
                }
            }
            self.apply_changes();
        }
        self.since = Some(world.increment_change_tick());
    }

    /// `rapier2d` prend en compte les changements sans rien déplacer (voir la version 3D).
    fn apply_changes(&mut self) {
        let rules = self.contact_rules();
        if std::mem::take(&mut self.new_bodies) {
            self.world.integration_parameters.dt = 0.0;
            self.world.step_with_events(&rules, &self.contacts);
        }
        self.world.detect_collisions(&rules, &self.contacts);
    }

    /// `true` avant la première synchronisation.
    #[must_use]
    pub fn is_fresh(&self) -> bool {
        self.since.is_none()
    }

    /// Masse d'un corps en kg (`None` : entité pas encore simulée, ou corps immobile).
    #[must_use]
    pub fn mass_of(&self, entity: Entity) -> Option<f32> {
        let body = self.links.get(&entity)?.body?;
        let mass = self.world.bodies.get(body)?.mass();
        (mass > 0.0).then_some(mass)
    }

    /// Calcule un tick : ECS → `rapier2d` (entités modifiées), un pas de `dt` secondes,
    /// `rapier2d` → ECS (corps éveillés).
    pub fn step(&mut self, world: &mut World, dt: f32, config: PhysicsConfig) {
        self.sync(world, config);
        let links = &self.links;
        let before = self.joints.errors.len();
        self.joints.set_calm(
            &mut self.world,
            [
                rp::RigidBodyActivation::default_normalized_linear_threshold(),
                rp::RigidBodyActivation::default_angular_threshold(),
            ],
        );
        self.joints.sync(
            world,
            &mut self.world,
            &|e| links.get(&e).and_then(|l| l.body),
            dt,
        );
        if before + self.joints.errors.len() > 0 {
            self.list_warnings();
        }
        self.advance(world, dt, config);
    }

    /// État des articulations portées par `entity`, dans l'ordre de `Joints2d`.
    #[must_use]
    pub fn joint_states(&self, entity: Entity) -> Vec<JointState> {
        self.joints.states(&self.world, entity)
    }

    fn list_warnings(&mut self) {
        let mut list: Vec<&(SortKey, PhysicsError)> =
            self.skipped.values().chain(&self.joints.errors).collect();
        list.sort_by_key(|(k, _)| *k);
        self.warnings.clear();
        self.warnings
            .extend(list.into_iter().map(|(_, e)| e.clone()));
    }

    fn contact_rules(&self) -> ContactRules {
        ContactRules {
            families: self.families.clone(),
            pairs: self.pairs.clone(),
        }
    }

    /// ECS → `rapier2d`. `true` si quelque chose a changé.
    fn sync(&mut self, world: &mut World, config: PhysicsConfig) -> bool {
        let mut since = if config.incremental_sync {
            self.since
        } else {
            None
        };
        if library_changed(world, self.since) {
            self.pairs.clear();
            since = None;
        }
        // Physique restée arrêtée (système désactivé) : des retraits ont pu lui échapper.
        if se_ecs::RemovalsForgotten::missed_since(world, self.removals_read) {
            since = None;
        }
        self.removals_read = se_ecs::RemovalsForgotten::count(world);
        // Entités modifiées (toutes en relecture complète), dans l'ordre des IDs.
        let mut entries = std::mem::take(&mut self.entries);
        entries.clear();
        match since {
            Some(tick) => world.last_change_tick_scope(tick, |world| {
                let mut query = world.query_filtered::<BodyQuery, ChangedFilter>();
                entries.extend(query.iter(world).map(entry_of));
            }),
            None => {
                let mut query = world.query_filtered::<BodyQuery, BodyFilter>();
                entries.extend(query.iter(world).map(entry_of));
            }
        }
        // 1. Composants retirés, entités détruites : relues si encore physiques, sinon
        //    supprimées dans un ordre stable.
        self.gone.clear();
        let state = self.removed.get_or_insert_with(|| SystemState::new(world));
        if let Ok((mut a, mut b, mut c, mut d, mut m)) = state.get_mut(world) {
            let known = &self.known;
            self.gone.extend(
                a.read()
                    .chain(b.read())
                    .chain(c.read())
                    .chain(d.read())
                    .chain(m.read())
                    .filter(|e| known.contains(e)),
            );
        }
        if since.is_none() {
            let present: HashSet<Entity> = entries.iter().map(|(_, e)| e.entity).collect();
            self.gone.clear();
            self.gone
                .extend(self.known.iter().filter(|e| !present.contains(e)).copied());
        }
        self.gone.sort_unstable();
        self.gone.dedup();
        let mut gone = std::mem::take(&mut self.gone);
        let mut query = world.query_filtered::<BodyQuery, BodyFilter>();
        gone.retain(|&entity| {
            let Ok(item) = query.get(world, entity) else {
                return true;
            };
            if !entries.iter().any(|(_, e)| e.entity == entity) {
                entries.push(entry_of(item));
            }
            false
        });
        entries.sort_unstable_by_key(|(key, _)| *key);
        for &entity in &gone {
            self.unlink(entity);
            self.known.remove(&entity);
            self.skipped.remove(&entity);
        }
        let changed = !gone.is_empty() || !entries.is_empty();
        gone.clear();
        self.gone = gone;

        // 2. Création, reconstruction ou mise à jour, dans l'ordre des IDs.
        for (_, entry) in &mut entries {
            follow_parent(world, entry);
            self.families
                .refresh(world, entry.entity, &mut self.family_changes);
            if let Some(c) = &entry.collider {
                let changed =
                    self.pairs
                        .refresh(world, entry.entity, c.friction, c.restitution, 1.0);
                if changed && self.links.contains_key(&entry.entity) {
                    self.family_changes.push(entry.entity);
                }
            }
        }
        for entity in self.family_changes.drain(..) {
            let Some(link) = self.links.get(&entity) else {
                continue;
            };
            if let Some(c) = self.world.colliders.get_mut(link.collider) {
                c.set_active_hooks(hooks_of(&self.families, &self.pairs, entity));
            }
            if let Some(body) = link.body {
                self.world
                    .islands
                    .wake_up(&mut self.world.bodies, body, true);
            }
        }
        for (key, entry) in &entries {
            self.known.insert(entry.entity);
            match self.sync_entry(entry) {
                Ok(()) => {
                    self.skipped.remove(&entry.entity);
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
                }
            }
        }
        entries.clear();
        self.entries = entries;
        self.list_warnings();
        changed
    }

    /// Un corps qui parcourt plus que son épaisseur en un sous-pas de `h` secondes surveille
    /// tout son trajet, objets mobiles compris (phase 116). Les autres n'y pensent pas : deux
    /// corps ainsi surveillés s'ignorent, seuls les plus rapides doivent l'être.
    fn watch_fast_bodies(&mut self, h: f32) {
        self.fast.clear();
        for handle in self.world.islands.active_bodies() {
            let Some(body) = self.world.bodies.get(handle) else {
                continue;
            };
            if !body.is_dynamic() {
                continue;
            }
            let speed = body.linvel().length();
            // `ccd` dans le composant : toujours surveillé.
            let fast = speed > FAST
                && self
                    .links
                    .get(&Entity::from_bits(body.user_data as u64))
                    .is_some_and(|l| {
                        l.body_settings.is_some_and(|b| b.ccd) || too_fast(speed, h, l.thickness)
                    });
            if fast != body.is_ccd_enabled() {
                self.fast.push(handle);
            }
        }
        for handle in self.fast.drain(..) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                body.enable_ccd(!body.is_ccd_enabled());
            }
        }
    }

    /// Un pas de simulation, puis `rapier2d` → ECS.
    fn advance(&mut self, world: &mut World, dt: f32, config: PhysicsConfig) {
        // 3. Un pas de simulation.
        self.handles.clear();
        self.handles.extend(self.world.islands.active_bodies());
        self.world.gravity = rp::Vector::new(config.gravity.x, config.gravity.y);
        let count = ((dt * config.substep_rate - 1e-3).ceil() as usize).clamp(1, 64);
        self.world.integration_parameters.dt = dt / count as f32;
        // Un corps cinématique fait son trajet à vitesse constante sur tout le tick.
        self.kinematic_moves.clear();
        self.kinematic_moves.extend(
            self.world
                .bodies
                .iter()
                .filter(|(_, b)| b.is_kinematic() && b.position() != b.next_position())
                .map(|(h, b)| (h, *b.position(), *b.next_position())),
        );
        let active = self.handles.len();
        let mut workers = std::mem::take(&mut self.workers);
        workers.run(config.threads, active, || self.substeps(dt, count));
        self.workers = workers;
        self.new_bodies = false;
        self.report_contacts(world);
        let broken = self.joints.report_broken(world);
        crate::contacts::report_broken(world, &broken);

        // 4. Réécriture des corps éveillés avant ou après le pas.
        self.handles.extend(self.world.islands.active_bodies());
        self.handles.sort_unstable_by_key(|h| h.into_raw_parts());
        self.handles.dedup();
        let handles = std::mem::take(&mut self.handles);
        for &h in &handles {
            self.write_back(world, h);
        }
        self.handles = handles;
        self.since = Some(world.increment_change_tick());
    }

    /// Avance de `dt` secondes en `count` sous-pas égaux.
    fn substeps(&mut self, dt: f32, count: usize) {
        self.joints.begin();
        self.watch_fast_bodies(dt / count as f32);
        let rules = self.contact_rules();
        for i in 1..=count {
            let t = i as f32 / count as f32;
            for (handle, from, to) in &self.kinematic_moves {
                if let Some(body) = self.world.bodies.get_mut(*handle) {
                    body.set_next_kinematic_position(if i == count {
                        *to
                    } else {
                        let turn = (from.rotation.inverse() * to.rotation).angle();
                        rp::Pose::new(
                            from.translation.lerp(to.translation, t),
                            from.rotation.angle() + turn * t,
                        )
                    });
                }
            }
            self.joints.drive(&mut self.world, count + 1 - i);
            self.world.step_with_events(&rules, &self.contacts);
            self.joints.measure(&mut self.world);
        }
    }

    /// Dépose les débuts et fins de contact du pas dans [`se_command::Signals`], si quelqu'un
    /// les lit (hôte de scripts).
    fn report_contacts(&mut self, world: &mut World) {
        let (colliders, links, removed) =
            (&self.world.colliders, &self.links, &self.removed_colliders);
        let signals = self.contacts.drain(|handle| match colliders.get(handle) {
            Some(c) => links
                .get(&Entity::from_bits(c.user_data as u64))
                .and_then(|l| Some((l.id?, l.collider_settings.sensor))),
            None => removed
                .iter()
                .find(|(h, _)| *h == handle)
                .and_then(|(_, seen)| *seen),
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
        self.families.forget(entity);
        self.pairs.forget(entity);
        self.removed_colliders.push((
            link.collider,
            link.id.map(|id| (id, link.collider_settings.sensor)),
        ));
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
        let Some(collider) = &entry.collider else {
            return Err("RigidBody sans Collider (ajouter un composant « Collider »)".to_owned());
        };
        collider.validate().map_err(|e| e.to_string())?;
        if collider.shape.is_surface()
            && !collider.sensor
            && entry.body.is_some_and(|b| b.kind == BodyKind::Dynamic)
        {
            return Err(
                "un corps « dynamic » ne peut pas avoir la forme « line » (elle n'a pas de \
                 masse) : prendre « convex » ou « compound », ou un corps « fixed »"
                    .to_owned(),
            );
        }
        let t = &entry.transform;
        if !(t.translation.is_finite() && t.rotation.is_finite() && t.scale.is_finite()) {
            return Err("Transform contient une valeur non finie (NaN ou infini)".to_owned());
        }
        crate::shape3d::within_world(&t.translation.to_array())?;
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
                link.collider_settings != *collider
                    || link.scale != scale
                    || match (link.body_settings, entry.body) {
                        (Some(old), Some(new)) => !old.same_settings(&new),
                        (None, None) => false,
                        _ => true,
                    }
            }
        };
        if rebuild {
            let shape = collider.shape.build(scale)?;
            let matter = self.pairs.clone();
            self.unlink(entry.entity);
            self.pairs = matter;
            self.create(entry, collider, shape, scale);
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
        link.id = entry.id;
        link.translation = t.translation;
        link.rotation = t.rotation;
        if let Some(body) = entry.body {
            link.velocity = body.velocity;
            link.angular_velocity = body.angular_velocity;
        }
        Ok(())
    }

    fn create(&mut self, entry: &Entry, collider: &Collider, shape: rp::SharedShape, scale: Vec2) {
        let thickness = shape.ccd_thickness();
        let t = &entry.transform;
        let translation = rp::Vector::new(t.translation.x, t.translation.y);
        let shape = rp::ColliderBuilder::new(shape)
            .friction(collider.friction)
            .restitution(collider.restitution)
            .density(collider.density)
            .sensor(collider.sensor)
            .user_data(u128::from(entry.entity.to_bits()))
            .active_events(rp::ActiveEvents::COLLISION_EVENTS)
            // Une zone voit aussi ce qui est déplacé à la main.
            .active_collision_types(if collider.sensor {
                rp::ActiveCollisionTypes::all()
            } else {
                rp::ActiveCollisionTypes::default()
            })
            .active_hooks(hooks_of(&self.families, &self.pairs, entry.entity));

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
                    // Un tir touche dès son premier tick.
                    .ccd_enabled(
                        body.ccd || too_fast(body.velocity.length(), 1.0 / 60.0, thickness),
                    )
                    .user_data(u128::from(entry.entity.to_bits()));
                if body.lock_rotation {
                    builder = builder.lock_rotations();
                }
                let (b, c) = self.world.insert(builder, shape);
                self.new_bodies = true;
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
                id: entry.id,
                body: body_handle,
                collider: collider_handle,
                body_settings: entry.body,
                collider_settings: collider.clone(),
                scale,
                thickness,
                translation: t.translation,
                rotation: t.rotation,
                velocity: entry.body.map_or(Vec2::ZERO, |b| b.velocity),
                angular_velocity: entry.body.map_or(0.0, |b| b.angular_velocity),
            },
        );
    }

    fn write_back(&mut self, world: &mut World, handle: rp::RigidBodyHandle) {
        let Some(rb) = self.world.bodies.get(handle) else {
            return;
        };
        if rb.is_fixed() {
            return;
        }
        let entity = Entity::from_bits(rb.user_data as u64);
        let Some(link) = self.links.get_mut(&entity) else {
            return;
        };
        if link.body != Some(handle) {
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

/// Système exclusif : un pas de physique par tick (durée = ressource [`FixedStep`]).
///
/// Ajoute [`Physics`] et [`PhysicsConfig`] s'ils manquent.
pub fn physics_step(world: &mut World) {
    let dt = world
        .get_resource::<FixedStep>()
        .map_or(1.0 / se_core::DEFAULT_TICK_RATE as f32, |s| s.0);
    let config = *world.get_resource_or_insert_with(PhysicsConfig::default);
    world.get_resource_or_insert_with(Physics::default);
    crate::controller::step_2d(world, dt);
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
    registry.register::<Collider>("Collider")?;
    registry.register::<Joints2d>("Joints2d")?;
    crate::joints::link_entities(registry, "Joints2d");
    register_controller(registry)
}

/// « CharacterController », commun à la 2D et à la 3D.
pub(crate) fn register_controller(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("CharacterController") {
        return Ok(());
    }
    registry.register::<crate::CharacterController>("CharacterController")?;
    registry.register::<crate::Burden>("Burden")?;
    registry.register::<crate::Climbable>("Climbable")?;
    registry.register::<crate::Trek>("Trek")
}

/// Ajoute les ressources et le système [`physics_step`] à la logique à pas fixe.
///
/// À appeler après les systèmes qui déplacent les entités (scripts) pour que la
/// physique voie leurs changements dans le même tick.
pub fn add_physics_systems(engine: &mut Engine, config: PhysicsConfig) {
    engine.world.insert_resource(config);
    engine.world.insert_resource(Physics::default());
    // Partie rejouable (phase 111) : le monde rapier est refait depuis l'ECS au départ.
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("physics2d", |world, _| {
            world.insert_resource(Physics::default());
        });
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
