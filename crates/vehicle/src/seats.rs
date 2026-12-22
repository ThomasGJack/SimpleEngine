//! Monter et descendre : conducteur et passagers.
//!
//! Les fonctions `plan_*` ne font que lire le monde et renvoyer les composants à écrire :
//! le MCP en fait des `Command` annulables, le gameplay (bouton « monter » d'un joueur) les
//! applique directement avec [`enter_vehicle`] / [`exit_vehicle`].

use bevy_ecs::entity::Entity;
use bevy_ecs::query::Without;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::{EntityId, IdAllocator};
use se_ecs::Transform3d;

use crate::VehicleError;
use crate::components::{Seated, Seats, Vehicle, VehicleAi};
use crate::ground::Ground;
use crate::occupants::CameFrom;
use crate::state::VehicleState;

/// Vitesse (m/s) au-delà de laquelle on ne peut pas descendre (sauf `force`).
pub const MAX_EXIT_SPEED: f32 = 2.5;
/// Distance (m) au bord du véhicule en deçà de laquelle un joueur peut monter.
pub const ENTER_REACH: f32 = 3.0;

/// Entité portant l'identifiant `id`, s'il existe.
#[must_use]
pub fn entity_of(world: &mut World, id: EntityId) -> Option<Entity> {
    let mut query = world.query::<(Entity, &EntityId)>();
    query.iter(world).find(|(_, i)| **i == id).map(|(e, _)| e)
}

/// Identifiant de `entity`, attribué s'il n'en a pas (avatars des joueurs côté serveur).
pub fn ensure_id(world: &mut World, entity: Entity) -> EntityId {
    if let Some(id) = world.get::<EntityId>(entity) {
        return *id;
    }
    // Ne jamais redonner un identifiant déjà vu (le monde a pu être chargé sans allocateur).
    let max = {
        let mut q = world.query::<&EntityId>();
        q.iter(world).map(|i| i.0).max().unwrap_or(0)
    };
    let mut alloc = world.get_resource_or_insert_with(IdAllocator::default);
    alloc.reserve(EntityId(max));
    let id = alloc.allocate();
    world.entity_mut(entity).insert(id);
    id
}

/// IDs des véhicules existants (messages d'erreur).
#[must_use]
pub fn vehicle_ids(world: &mut World) -> String {
    let mut q = world.query::<(&EntityId, &Vehicle)>();
    let mut ids: Vec<u64> = q.iter(world).map(|(i, _)| i.0).collect();
    ids.sort_unstable();
    if ids.is_empty() {
        "aucun".into()
    } else {
        ids.iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Véhicule d'identifiant `id` : (entité, composant, état, places).
///
/// # Errors
/// Introuvable ou pas un véhicule, avec la liste des véhicules.
pub fn vehicle_of(
    world: &mut World,
    id: EntityId,
) -> Result<(Entity, Vehicle, VehicleState, Seats), VehicleError> {
    let Some(entity) = entity_of(world, id) else {
        return Err(VehicleError::NotFound {
            id: id.0,
            existing: vehicle_ids(world),
        });
    };
    let Some(vehicle) = world.get::<Vehicle>(entity).cloned() else {
        return Err(VehicleError::NotAVehicle {
            id: id.0,
            existing: vehicle_ids(world),
        });
    };
    let state = world
        .get::<VehicleState>(entity)
        .copied()
        .unwrap_or_default();
    let mut seats = world.get::<Seats>(entity).cloned().unwrap_or_default();
    seats.occupants.resize(vehicle.seat_count(), None);
    Ok((entity, vehicle, state, seats))
}

/// Composants à écrire pour faire monter `passenger` dans `vehicle`.
#[derive(Debug, Clone, PartialEq)]
pub struct EnterPlan {
    /// Places du véhicule après la montée.
    pub seats: Seats,
    /// Composant à poser sur le passager.
    pub seated: Seated,
    /// Pose du passager à sa place.
    pub transform: Transform3d,
}

/// Prépare la montée (place `seat`, ou la première libre en commençant par le volant).
///
/// # Errors
/// Véhicule introuvable, plein, place prise, passager déjà assis.
pub fn plan_enter(
    world: &mut World,
    passenger: EntityId,
    vehicle: EntityId,
    seat: Option<usize>,
) -> Result<EnterPlan, VehicleError> {
    let (_, v, state, mut seats) = vehicle_of(world, vehicle)?;
    if let Some(entity) = entity_of(world, passenger)
        && let Some(s) = world.get::<Seated>(entity)
    {
        return Err(VehicleError::AlreadySeated {
            id: passenger.0,
            vehicle: s.vehicle.0,
            seat: usize::from(s.seat),
        });
    }
    let free = seats.free();
    let index = match seat {
        Some(i) if i >= seats.occupants.len() => {
            return Err(VehicleError::Seat {
                id: vehicle.0,
                seat: i,
                reason: format!(
                    "le véhicule n'a que {} places (0 à {})",
                    seats.occupants.len(),
                    seats.occupants.len().saturating_sub(1)
                ),
                free: list(&free),
            });
        }
        Some(i) if seats.occupants[i].is_some() => {
            return Err(VehicleError::Seat {
                id: vehicle.0,
                seat: i,
                reason: "occupée".into(),
                free: list(&free),
            });
        }
        Some(i) => i,
        None => *free.first().ok_or(VehicleError::Full {
            id: vehicle.0,
            seats: seats.occupants.len(),
        })?,
    };
    seats.occupants[index] = Some(passenger);
    Ok(EnterPlan {
        seats,
        seated: Seated {
            vehicle,
            seat: index as u8,
        },
        transform: seat_transform(&v, &state, index),
    })
}

fn list(free: &[usize]) -> String {
    if free.is_empty() {
        "aucune".into()
    } else {
        free.iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Pose d'un passager assis à la place `seat`.
#[must_use]
pub fn seat_transform(vehicle: &Vehicle, state: &VehicleState, seat: usize) -> Transform3d {
    let offset = vehicle.seat_place(seat).offset;
    let mut pose = state.transform(&Transform3d::IDENTITY);
    pose.translate(state.rotation() * offset);
    pose
}

/// Composants à écrire pour faire descendre un passager.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitPlan {
    /// Véhicule quitté.
    pub vehicle: EntityId,
    /// Ses places après la descente.
    pub seats: Seats,
    /// Pose du passager, à côté du véhicule, au sol.
    pub transform: Transform3d,
}

/// Prépare la descente de `passenger` (refusée au-delà de [`MAX_EXIT_SPEED`] sauf `force`).
///
/// # Errors
/// Pas assis, véhicule trop rapide.
pub fn plan_exit(
    world: &mut World,
    passenger: EntityId,
    force: bool,
) -> Result<ExitPlan, VehicleError> {
    let seated = entity_of(world, passenger)
        .and_then(|e| world.get::<Seated>(e).copied())
        .ok_or(VehicleError::NotSeated { id: passenger.0 })?;
    let (_, v, state, mut seats) = vehicle_of(world, seated.vehicle)?;
    let speed = state.velocity.length();
    if speed > MAX_EXIT_SPEED && !force {
        return Err(VehicleError::TooFast {
            id: seated.vehicle.0,
            speed,
            max: MAX_EXIT_SPEED,
        });
    }
    for slot in &mut seats.occupants {
        if *slot == Some(passenger) {
            *slot = None;
        }
    }
    let own = entity_of(world, seated.vehicle);
    let ground = crate::WorldGround::around(world, own, state.exact());
    let origin = ground.origin();
    let state = state.seen_from(origin);
    // Côté conducteur (gauche) pour les places paires, droite sinon.
    let side = if seated.seat % 2 == 0 { -1.0 } else { 1.0 };
    let (sin, cos) = state.yaw.sin_cos();
    let right = Vec3::new(cos, 0.0, -sin);
    // À la hauteur de son siège, sans dépasser le nez ni la queue.
    let along = v.seat_place(usize::from(seated.seat)).offset.z;
    let half = v.params.length() * 0.45;
    let mut at = state.position
        + right * side * (v.params.width() * 0.5 + 0.8)
        + Vec3::new(sin, 0.0, cos) * along.clamp(-half, half);
    at.y = ground.height_from(at.x, at.z, at.y);
    // Jamais dans un mur ni dans la voiture d'à côté (phase 114).
    if let Some(physics) = world.get_resource::<se_physics::Physics3d>() {
        let config = se_physics::CharacterConfig::default();
        at = (physics.stand_at_exact(&config, origin + at.as_dvec3()) - origin).as_vec3();
    }
    if let Some(level) = ground.water_level(at.x, at.z) {
        at.y = at.y.max(level);
    }
    Ok(ExitPlan {
        vehicle: seated.vehicle,
        seats,
        transform: Transform3d {
            rotation: Vec3::new(0.0, state.yaw.to_degrees(), 0.0),
            ..Transform3d::at(origin + at.as_dvec3())
        },
    })
}

/// Fait monter `passenger` (gameplay, sans commande). Renvoie la place.
///
/// # Errors
/// Voir [`plan_enter`].
pub fn enter_vehicle(
    world: &mut World,
    passenger: Entity,
    vehicle: Entity,
    seat: Option<usize>,
) -> Result<usize, VehicleError> {
    let passenger_id = ensure_id(world, passenger);
    let vehicle_id = ensure_id(world, vehicle);
    let plan = plan_enter(world, passenger_id, vehicle_id, seat)?;
    let seat = usize::from(plan.seated.seat);
    world.entity_mut(vehicle).insert(plan.seats);
    let mut p = world.entity_mut(passenger);
    p.insert(plan.seated);
    if let Some(t) = p.get::<Transform3d>().copied() {
        p.insert(CameFrom(t));
    }
    if let Some(mut t) = p.get_mut::<Transform3d>() {
        t.set_position(plan.transform.position());
        t.rotation = Vec3::new(0.0, plan.transform.rotation.y, 0.0);
    }
    Ok(seat)
}

/// Fait descendre `passenger` (gameplay, sans commande).
///
/// # Errors
/// Voir [`plan_exit`].
pub fn exit_vehicle(world: &mut World, passenger: Entity, force: bool) -> Result<(), VehicleError> {
    let id = ensure_id(world, passenger);
    let plan = plan_exit(world, id, force)?;
    if let Some(vehicle) = entity_of(world, plan.vehicle) {
        world.entity_mut(vehicle).insert(plan.seats);
    }
    let mut p = world.entity_mut(passenger);
    p.remove::<Seated>();
    if let Some(mut t) = p.get_mut::<Transform3d>() {
        t.set_position(plan.transform.position());
        t.rotation = plan.transform.rotation;
    }
    Ok(())
}

/// Véhicule le plus proche de `at` avec une place libre, à portée de main (hors bots).
#[must_use]
pub fn nearest_free_vehicle(world: &mut World, at: Vec3) -> Option<Entity> {
    // Un véhicule conduit par un bot (`VehicleAi`) n'est pas libre.
    // Chez un joueur en ligne, un véhicule garé n'a que sa place dans la scène, sans état simulé.
    let mut q = world.query_filtered::<(
        Entity,
        &Vehicle,
        Option<&VehicleState>,
        Option<&Transform3d>,
        Option<&Seats>,
    ), Without<VehicleAi>>();
    let mut best: Option<(f32, Entity)> = None;
    for (entity, v, state, placed, seats) in q.iter(world) {
        let Some(position) = state
            .map(|s| s.position)
            .or_else(|| placed.map(|t| t.translation))
        else {
            continue;
        };
        let occupied = seats.map_or(0, Seats::count);
        if occupied >= v.seat_count() {
            continue;
        }
        let d = Vec2::new(position.x - at.x, position.z - at.z).length();
        let reach = v.params.length() * 0.5 + ENTER_REACH;
        if d <= reach && (position.y - at.y).abs() < 4.0 && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, entity));
        }
    }
    best.map(|(_, e)| e)
}
