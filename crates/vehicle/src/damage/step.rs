//! La casse à chaque pas : chocs du tick, balles, souffles, feu, pièces tombées.
//!
//! Seul le serveur (ou la partie locale) la calcule, dans l'ordre des `EntityId`.

use std::collections::BTreeMap;

use bevy_ecs::change_detection::{DetectChanges, Tick};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::{Resource, With, Without};
use bevy_ecs::world::World;
use glam::{Quat, Vec3};
use se_command::{EntityId, MatterLibrary};
use se_core::FixedStep;
use se_ecs::{Model3d, Transform3d};
use se_gas::GasReport;
use se_matter::Property;
use se_net::Replicated;
use se_physics::{
    BodyKind, BulletImpacts, Collider3d, ColliderShape3d, CollisionLayer, CollisionMask,
    RigidBody3d,
};

use super::parts::{Layout, Parts, Role};
use super::shape::bent;
use super::strike::{Frame, Outcome, blast, pierce, strike, torn_by_wind};
use super::tools::announce;
use super::{Crash, EngineTrouble, VehicleDamage, VehicleDebris, VehicleShell};
use crate::components::Vehicle;
use crate::params::{VehicleKind, VehicleParams};
use crate::solid::default_collider;
use crate::state::VehicleState;

/// Chocs reçus depuis le dernier pas de la casse.
#[derive(Resource, Debug, Default)]
pub struct Crashes(pub Vec<(Entity, Crash)>);

/// Pièces tombées gardées dans une partie ; au-delà, la plus ancienne disparaît.
pub const MAX_DEBRIS: usize = 80;

/// Temps du feu et mémoire des dégâts de conduite, sur le serveur seul.
#[derive(Component, Debug, Clone, Copy, Default)]
struct Wear {
    /// Secondes de feu.
    burning: f32,
    /// Dégâts de conduite au dernier pas : revenus à zéro, la voiture a été réparée.
    felt: f32,
    /// Dernier changement connu de la tôle : un outil qui vient de l'écrire a déjà décidé.
    seen: Option<Tick>,
}

/// Âge d'une pièce tombée.
#[derive(Component, Debug, Clone, Copy)]
struct Age {
    left: f32,
    order: u64,
}

/// Compteur des pièces tombées.
#[derive(Resource, Debug, Default)]
struct Dropped(u64);

/// Impacts de balles laissés à la destruction, au plus.
const MAX_WAITING_SHOTS: usize = 512;

/// Limite élastique de l'acier doux (MPa), la tôle de référence.
const MILD_STEEL: f64 = 235.0;

/// Raideur et tenue d'une matière à épaisseur égale : la force qui plisse une tôle croît
/// comme sa limite élastique. Une matière sans limite élastique casse au lieu de plier.
///
/// # Errors
/// Matière inconnue : les noms proches et ceux qui existent.
pub fn metal(world: &World, name: &str) -> Result<(f32, f32), String> {
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let material = library.material(name).map_err(|e| e.to_string())?;
    let ratio = |mpa: f64| (mpa / MILD_STEEL).clamp(0.1, 6.0) as f32;
    if let Some(mpa) = material.value(Property::YieldStrength) {
        return Ok((ratio(mpa), 1.0));
    }
    match material.value(Property::TensileStrength) {
        Some(mpa) => Ok((ratio(mpa), 0.5)),
        None => Err(format!(
            "la matière « {name} » n'a ni limite élastique ni résistance à la traction \
             connues ; essayer « steel » ou « aluminium_alloy »"
        )),
    }
}

/// Une carrosserie se plie : ni cheval, ni ballon, ni train.
pub(super) fn bends(params: &VehicleParams) -> bool {
    !matches!(
        params.kind(),
        VehicleKind::Horse | VehicleKind::Aerostat | VehicleKind::Train
    )
}

/// Coins de la caisse d'un véhicule, dans son repère.
#[must_use]
pub fn body_box(params: &VehicleParams) -> (Vec3, Vec3) {
    let shape = default_collider(params);
    let half = match shape.shape {
        ColliderShape3d::Box { half_extents } => half_extents,
        _ => Vec3::new(params.width(), 1.0, params.length()) * 0.5,
    };
    (shape.offset - half, shape.offset + half)
}

/// Ce que la casse sait d'un véhicule le temps d'un pas.
pub(super) struct Subject {
    entity: Entity,
    shell: VehicleShell,
    pub(super) low: Vec3,
    pub(super) high: Vec3,
    layout: std::sync::Arc<Layout>,
    stiffness: f32,
    hold: f32,
}

impl Subject {
    pub(super) fn of(world: &World, entity: Entity) -> Option<Self> {
        let vehicle = world.get::<Vehicle>(entity)?;
        let shell = world
            .get::<VehicleShell>(entity)
            .cloned()
            .unwrap_or_default();
        if !shell.enabled || !bends(&vehicle.params) {
            return None;
        }
        // Le réglage « pas de dégâts » d'une voiture réaliste vaut aussi pour sa tôle.
        if vehicle
            .params
            .real_car()
            .is_some_and(|p| p.damage_rate <= 0.0)
        {
            return None;
        }
        let (low, high) = body_box(&vehicle.params);
        let layout = world
            .get::<Model3d>(entity)
            .map_or_else(Default::default, |m| Layout::of_model(&m.model));
        let (stiffness, hold) = if shell.material == "steel" {
            (1.0, 1.0)
        } else {
            metal(world, &shell.material).unwrap_or((1.0, 1.0))
        };
        Some(Self {
            entity,
            low,
            high,
            layout,
            stiffness: stiffness * shell.stiffness,
            hold: hold * shell.hold,
            shell,
        })
    }

    pub(super) fn frame(&self) -> Frame<'_> {
        Frame {
            low: self.low,
            high: self.high,
            layout: &self.layout,
            stiffness: self.stiffness,
            hold: self.hold,
            glass: self.shell.glass,
            fire: self.shell.fire,
        }
    }
}

/// Une chose qui abîme un véhicule pendant ce pas.
enum Blow {
    Crash(Crash),
    /// Point, direction (repère du véhicule) et énergie d'une balle.
    Bullet(Vec3, Vec3, f32, f32),
    /// Origine (repère du véhicule) et surpression d'un souffle.
    Blast(Vec3, f32),
}

/// Système exclusif, après les pas et les chocs des véhicules.
pub fn damage_system(world: &mut World) {
    let blows = gather(world);
    for ((_, entity), list) in blows {
        let Some(subject) = Subject::of(world, entity) else {
            continue;
        };
        suffer(world, &subject, list);
    }
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    live_on(world, dt);
    age_debris(world, dt);
}

/// Coups reçus pendant le pas, par véhicule, dans l'ordre des identifiants.
fn gather(world: &mut World) -> BTreeMap<(EntityId, Entity), Vec<Blow>> {
    let mut found: BTreeMap<(EntityId, Entity), Vec<Blow>> = BTreeMap::new();
    let crashes = world
        .get_resource_mut::<Crashes>()
        .filter(|c| !c.0.is_empty())
        .map_or_else(Vec::new, |mut c| std::mem::take(&mut c.0));
    let id = |world: &World, e: Entity| world.get::<EntityId>(e).copied();
    for (entity, crash) in crashes {
        if let Some(id) = id(world, entity) {
            found
                .entry((id, entity))
                .or_default()
                .push(Blow::Crash(crash));
        }
    }
    let shots = world
        .get_resource::<BulletImpacts>()
        .filter(|b| !b.0.is_empty())
        .map_or_else(Vec::new, |b| b.0.clone());
    let mut taken = false;
    for shot in shots {
        let (Some(id), Some(t), true) = (
            id(world, shot.entity),
            world.get::<Transform3d>(shot.entity).copied(),
            world.get::<Vehicle>(shot.entity).is_some(),
        ) else {
            continue;
        };
        taken = true;
        let turn = t.quat().inverse();
        let energy = 0.5 * shot.mass * shot.speed * shot.speed;
        found
            .entry((id, shot.entity))
            .or_default()
            .push(Blow::Bullet(
                turn * (shot.point - t.translation),
                turn * shot.direction,
                energy,
                shot.radius,
            ));
    }
    // Les autres impacts sont pour la destruction ; sans elle, ils ne s'entassent pas.
    let crowded = world
        .get_resource::<BulletImpacts>()
        .is_some_and(|b| b.0.len() > MAX_WAITING_SHOTS);
    if taken || crowded {
        let mut shots = world.remove_resource::<BulletImpacts>().unwrap_or_default();
        shots
            .0
            .retain(|b| !crowded && world.get::<Vehicle>(b.entity).is_none());
        world.insert_resource(shots);
    }
    let blasts: Vec<(EntityId, [f32; 3], f32)> = world
        .get_resource::<GasReport>()
        .into_iter()
        .flat_map(|r| &r.blasts)
        .flat_map(|b| b.hits.iter().map(|h| (h.id, b.position, h.pressure)))
        .collect();
    if !blasts.is_empty() {
        let vehicles: BTreeMap<EntityId, (Entity, Transform3d)> = world
            .query_filtered::<(Entity, &EntityId, &Transform3d), With<Vehicle>>()
            .iter(world)
            .map(|(e, id, t)| (*id, (e, *t)))
            .collect();
        for (id, from, pressure) in blasts {
            if let Some((entity, t)) = vehicles.get(&id) {
                let from = t.quat().inverse() * (Vec3::from_array(from) - t.translation);
                let blow = Blow::Blast(from, pressure);
                found.entry((id, *entity)).or_default().push(blow);
            }
        }
    }
    found
}

/// Applique les coups d'un pas à un véhicule.
fn suffer(world: &mut World, subject: &Subject, blows: Vec<Blow>) {
    let entity = subject.entity;
    let frame = subject.frame();
    let mut damage = world
        .get::<VehicleDamage>(entity)
        .cloned()
        .unwrap_or_default();
    let mut all = Outcome::default();
    let mut holes = Vec::new();
    let mut jolt = 0.0f32;
    for blow in blows {
        let out = match blow {
            Blow::Crash(crash) => {
                jolt = jolt.max(crash.jolt);
                strike(&frame, &mut damage, &crash)
            }
            Blow::Bullet(at, way, energy, radius) => {
                let (out, wheel) = pierce(&frame, &mut damage, at, way, energy);
                holes.extend(wheel.map(|w| (w, radius)));
                out
            }
            Blow::Blast(from, pressure) => blast(&frame, &mut damage, from, pressure),
        };
        all.fallen.extend(out.fallen);
        all.shattered.extend(out.shattered);
        all.changed |= out.changed;
    }
    if !holes.is_empty()
        && let Some(mut state) = world.get_mut::<VehicleState>(entity)
    {
        for (wheel, radius) in holes {
            // Trou de la balle, en dixièmes de millimètre : le pneu se dégonfle (phase 156).
            let hole = (radius * 2.0 * 10_000.0).clamp(1.0, 255.0) as u8;
            state.car.tyre_hole[wheel] = state.car.tyre_hole[wheel].max(hole);
        }
    }
    if all.changed {
        settle(world, subject, damage, &all.fallen, jolt);
    }
}

/// La conduite suit la casse : roues arrachées, moteur en feu.
pub(super) fn feel(state: &mut VehicleState, damage: &VehicleDamage, fallen: &[Role]) {
    for role in fallen {
        if let Some(wheel) = role.wheel() {
            state.car.lose_wheel(wheel);
        }
    }
    if damage.engine == EngineTrouble::Fire {
        // Ne tourne plus que sur sa lancée.
        state.car.damage[0] = state.car.damage[0].max(1.0);
    }
}

/// Écrit les dégâts, fait tomber les pièces et prévient les scripts.
fn settle(world: &mut World, subject: &Subject, damage: VehicleDamage, fallen: &[Role], jolt: f32) {
    let entity = subject.entity;
    if let Some(mut state) = world.get_mut::<VehicleState>(entity) {
        feel(&mut state, &damage, fallen);
    }
    let before = world.get::<VehicleDamage>(entity).cloned();
    announce(world, entity, &before.unwrap_or_default(), &damage, jolt);
    for role in fallen {
        drop_piece(world, subject, &damage, *role);
    }
    let known = world.get::<Wear>(entity).copied().unwrap_or_default();
    let felt = world
        .get::<VehicleState>(entity)
        .map_or(0.0, |s| s.car.damage.iter().sum());
    world
        .entity_mut(entity)
        .insert((damage, Wear { felt, ..known }));
}

/// Une pièce quitte le véhicule et devient un objet de la scène.
fn drop_piece(world: &mut World, subject: &Subject, damage: &VehicleDamage, role: Role) {
    let Some(piece) = fallen_piece(world, subject, damage, role) else {
        return;
    };
    let order = next_order(world);
    let left = subject.shell.debris_seconds;
    world.spawn((piece, Age { left, order }, Replicated));
}

fn next_order(world: &mut World) -> u64 {
    let mut dropped = world.get_resource_or_insert_with(Dropped::default);
    dropped.0 += 1;
    dropped.0
}

/// Pièce tombée, prête à être posée dans la scène ; `None` : le modèle ne l'a pas, ou les
/// pièces ne restent pas au sol.
pub(super) fn fallen_piece(
    world: &World,
    subject: &Subject,
    damage: &VehicleDamage,
    role: Role,
) -> Option<(VehicleDebris, Transform3d, Collider3d, RigidBody3d)> {
    let entity = subject.entity;
    if subject.shell.debris_seconds <= 0.0 {
        return None;
    }
    let place = subject.layout.places.get(&role)?;
    let at = world.get::<Transform3d>(entity).copied()?;
    let model = world.get::<Model3d>(entity).cloned()?;
    let state = world
        .get::<VehicleState>(entity)
        .copied()
        .unwrap_or_default();
    let center = subject.frame().center();
    let wheel = role.wheel().is_some();
    let rest = place.center();
    let seat = if wheel {
        rest
    } else {
        bent(rest, &damage.dents, center)
    };
    let half = ((place.high - place.low) * 0.5).max(Vec3::splat(0.03));
    let q = at.quat();
    let out = q * Vec3::new((seat - center).x, 0.4, (seat - center).z).normalize_or(Vec3::Y);
    let arm = q * seat;
    let velocity = state.velocity + Vec3::Y.cross(arm) * state.yaw_rate + out * 1.6;
    let (shape, turn, mass) = if wheel {
        // Le cylindre de la physique est debout : la roue roule sur son axe.
        let shape = ColliderShape3d::Cylinder {
            half_height: half.x,
            radius: half.y.max(half.z),
        };
        (shape, WHEEL_TURN, 20.0)
    } else {
        let mass = match role {
            Role::Hood | Role::Trunk => 16.0,
            _ if role.is_door() => 28.0,
            Role::MirrorL | Role::MirrorR => 1.5,
            _ => 6.0,
        };
        (
            ColliderShape3d::Box { half_extents: half },
            Quat::IDENTITY,
            mass,
        )
    };
    let volume = match &shape {
        ColliderShape3d::Cylinder {
            half_height,
            radius,
        } => std::f32::consts::TAU * radius * radius * half_height,
        _ => 8.0 * half.x * half.y * half.z,
    };
    let mut missing = Parts::NONE;
    for other in Role::ALL {
        if other.carrier() == Some(role) && (damage.gone.has(other) || damage.broken.has(other)) {
            missing.add(other);
        }
    }
    let spin = q * Vec3::new(seat.z.signum() * 3.0, 1.0, -seat.x.signum() * 2.5);
    let spin = if wheel {
        // Elle continue de rouler.
        q * Vec3::NEG_X * (state.speed / half.y.max(0.1))
    } else {
        spin
    };
    let rotation = q * turn;
    let (yaw, pitch, roll) = rotation.to_euler(glam::EulerRot::YXZ);
    let mut pose = Transform3d {
        rotation: Vec3::new(pitch, yaw, roll).map(f32::to_degrees),
        ..Transform3d::IDENTITY
    };
    pose.set_position(at.position() + arm.as_dvec3());
    let mut mask = CollisionMask::ALL;
    // Ni la voiture dont elle vient, ni les autres : les roues l'écrasent au passage.
    for layer in [CollisionLayer::Vehicle, CollisionLayer::Character] {
        mask = mask.without(layer);
    }
    let mut collider = Collider3d::new(shape).in_layer(CollisionLayer::Debris);
    collider.collides_with = mask;
    collider.friction = if wheel { 0.8 } else { 0.45 };
    collider.restitution = if wheel { 0.45 } else { 0.1 };
    collider.density = (mass / volume.max(1e-4)).clamp(1.0, 8000.0);
    let mut body = RigidBody3d::new(BodyKind::Dynamic);
    body.velocity = velocity;
    body.angular_velocity = spin;
    body.angular_damping = if wheel { 0.05 } else { 0.4 };
    Some((
        VehicleDebris {
            model: model.model,
            tint: model.tint,
            part: role,
            missing,
            seat,
            dents: damage.dents.clone(),
            center,
            owner: world.get::<EntityId>(entity).copied(),
        },
        pose,
        collider,
        body,
    ))
}

/// Rotation d'une roue tombée : son axe (X du modèle) devient celui du cylindre (Y).
pub const WHEEL_TURN: Quat = Quat::from_xyzw(
    0.0,
    0.0,
    -std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
);

/// Entre deux chocs : feu, vent sur ce qui pend, voiture réparée.
fn live_on(world: &mut World, dt: f32) {
    let hurt: Vec<Entity> = world
        .query_filtered::<Entity, (With<Vehicle>, With<VehicleDamage>)>()
        .iter(world)
        .collect();
    for entity in hurt {
        let Some(old) = world.get::<VehicleDamage>(entity) else {
            continue;
        };
        let (engine, hangs) = (old.engine, !old.loose.is_none());
        let state = world.get::<VehicleState>(entity).copied();
        let mut wear = world.get::<Wear>(entity).copied().unwrap_or_default();
        let now: f32 = state.map_or(0.0, |s| s.car.damage.iter().sum());
        let changed = |world: &World| {
            let damage = world.entity(entity).get_ref::<VehicleDamage>();
            damage.map(|d| d.last_changed())
        };
        if wear.felt > 0.0 && now == 0.0 && wear.seen == changed(world) {
            // Réparée ou remise en piste par une autre voie : la tôle suit.
            world.entity_mut(entity).remove::<(VehicleDamage, Wear)>();
            continue;
        }
        if engine != EngineTrouble::Fire {
            wear.burning = 0.0;
        }
        let speed = state.map_or(0.0, |s| s.velocity.length());
        if hangs
            && speed > 10.0
            && let Some(subject) = Subject::of(world, entity)
        {
            let mut damage = world
                .get::<VehicleDamage>(entity)
                .cloned()
                .unwrap_or_default();
            let out = torn_by_wind(&mut damage, speed, subject.hold);
            if out.changed {
                settle(world, &subject, damage, &out.fallen, 0.0);
            }
        }
        if engine == EngineTrouble::Fire {
            wear.burning += dt;
            let limit = world
                .get::<VehicleShell>(entity)
                .map_or_else(|| VehicleShell::default().fire_seconds, |s| s.fire_seconds);
            if wear.burning >= limit {
                burn_out(world, entity);
                wear.burning = 0.0;
            }
        }
        wear.felt = now;
        wear.seen = changed(world);
        world.entity_mut(entity).insert(wear);
    }
}

/// Le feu s'éteint : plus de vitres, plus de carburant.
fn burn_out(world: &mut World, entity: Entity) {
    let Some(subject) = Subject::of(world, entity) else {
        return;
    };
    let capacity = world
        .get::<Vehicle>(entity)
        .and_then(|v| v.params.real_car().map(|p| p.fuel_capacity));
    if let (Some(capacity), Some(mut state)) = (capacity, world.get_mut::<VehicleState>(entity)) {
        state.car.fuel_used = capacity;
    }
    let before = world.get::<VehicleDamage>(entity).cloned();
    if let Some(mut damage) = world.get_mut::<VehicleDamage>(entity) {
        damage.engine = EngineTrouble::Burnt;
        if subject.shell.glass {
            for role in subject.layout.places.keys().filter(|r| r.is_glass()) {
                damage.broken.add(*role);
            }
        }
    }
    if let (Some(before), Some(after)) = (before, world.get::<VehicleDamage>(entity).cloned()) {
        announce(world, entity, &before, &after, 0.0);
    }
}

/// Les pièces tombées disparaissent avec le temps, les plus anciennes d'abord.
fn age_debris(world: &mut World, dt: f32) {
    // Relues d'une sauvegarde, ou posées par un outil : elles repartent pour un tour.
    let lost: Vec<Entity> = world
        .query_filtered::<Entity, (With<VehicleDebris>, Without<Age>)>()
        .iter(world)
        .collect();
    for entity in lost {
        let owner = world.get::<VehicleDebris>(entity).and_then(|d| d.owner);
        let left = owner
            .and_then(|id| crate::seats::entity_of(world, id))
            .and_then(|e| world.get::<VehicleShell>(e))
            .map_or(VehicleShell::default().debris_seconds, |s| s.debris_seconds);
        let order = next_order(world);
        world
            .entity_mut(entity)
            .insert((Age { left, order }, Replicated));
    }
    let mut old: Vec<(u64, Entity)> = Vec::new();
    let mut ended = Vec::new();
    for (entity, mut age) in world.query::<(Entity, &mut Age)>().iter_mut(world) {
        age.left -= dt;
        if age.left <= 0.0 {
            ended.push(entity);
        } else {
            old.push((age.order, entity));
        }
    }
    if old.len() > MAX_DEBRIS {
        old.sort_unstable();
        let extra = old.len() - MAX_DEBRIS;
        ended.extend(old.into_iter().take(extra).map(|(_, e)| e));
    }
    for entity in ended {
        world.despawn(entity);
    }
}

/// Répare la tôle et les pièces d'un véhicule, ou une seule pièce ; les roues retrouvent
/// leur place. Ne touche pas aux autres dégâts de conduite.
pub fn mend(damage: &mut VehicleDamage, state: &mut VehicleState, role: Option<Role>) {
    damage.repair(role);
    for (wheel, own) in Role::WHEELS.into_iter().enumerate() {
        if role.is_none_or(|r| r == own) {
            state.car.fit_wheel(wheel);
        }
    }
}
