//! Occupants d'un véhicule : corps posé à sa place, montée, descente et éjection.
//!
//! Chaque machine (serveur, client, jeu solo) déduit [`Sitting`] de la place occupée
//! ([`Seated`], répliqué) : la pose elle-même n'est jamais envoyée, et tous les joueurs voient
//! la même. Seule l'éjection se décide là où le véhicule est simulé.

use std::collections::HashMap;

use glam::{DVec3, Vec3};
use se_command::EntityId;
use se_core::SceneOrder;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::world::World;
use se_ecs::{Model3d, SeatStyle, Sitting, Thrown, Transform3d};
use se_physics::{Physics3d, QueryFilter3d, RayQuery3d};

use crate::components::{ScriptedMotion, Seated, Seats, Vehicle};
use crate::params::VehicleParams;
use crate::seats::MAX_EXIT_SPEED;
use crate::solid::{any, kept};
use crate::state::VehicleState;

/// Temps (s) pour s'installer depuis la portière, pour enfourcher, et pour descendre.
const BOARD_TIME: f32 = 1.3;
const MOUNT_TIME: f32 = 1.0;
const LEAVE_TIME: f32 = 1.25;
/// Pas d'une personne qui rejoint sa portière (m/s).
const APPROACH_SPEED: f32 = 2.2;
/// Trajet au-delà duquel (m) on part directement de la portière.
const LONGEST_APPROACH: f32 = 7.0;
/// Rotation du volant par rotation des roues, et sa butée visible (rad).
const WHEEL_RATIO: f32 = 5.0;
const WHEEL_LOCK: f32 = 1.4;
/// Part de la vitesse perdue gardée par un corps éjecté, et ce qu'il gagne vers le haut (m/s).
const THROW_KEEP: f32 = 0.7;
const THROW_LIFT: f32 = 2.2;
const THROW_MOST: f32 = 16.0;

/// Où était debout, juste avant, quelqu'un qui vient de monter.
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct CameFrom(pub(crate) Transform3d);

/// Place d'où vient un [`Sitting`], pour la suivre quand le passager descend.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Berth {
    vehicle: Entity,
    seat: u8,
    /// Durée de la montée (s).
    time: f32,
}

/// Vitesses d'un véhicule occupé aux deux derniers pas, et sa place.
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct Momentum {
    was: [Vec3; 2],
    at: DVec3,
}

/// Ouverture de chaque portière, 0 à 1 : avant gauche, avant droite, arrière gauche, arrière
/// droite. Local à chaque machine, présent seulement quand quelqu'un monte ou descend.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct OpenDoors(pub [f32; 4]);

/// Portière ouverte par un corps en train de monter (`frame` absent) ou de descendre.
fn door_opening(s: &Sitting, time: f32) -> f32 {
    if s.space.style != SeatStyle::Chair || s.progress >= 1.0 {
        return 0.0;
    }
    let ramp = |v: f32| v.clamp(0.0, 1.0);
    if s.progress < s.approach {
        // Il tend la main vers la poignée juste avant d'arriver.
        let left = (s.approach - s.progress) * time;
        return ramp(1.0 - left / 0.35);
    }
    let u = (s.progress - s.approach) / (1.0 - s.approach).max(1e-3);
    ramp((1.0 - u) / 0.2)
        * if s.frame.is_some() {
            ramp(u / 0.15)
        } else {
            1.0
        }
}

/// Corps à bord : (personne, véhicule, 0 au sol à 1 installé).
#[must_use]
pub fn riders(world: &mut World) -> Vec<(Entity, Entity, f32)> {
    let mut query = world.query::<(Entity, &Sitting, &Berth)>();
    query
        .iter(world)
        .map(|(e, s, b)| (e, b.vehicle, s.progress))
        .collect()
}

/// Angle du volant (rad, positif vers la gauche) pour des roues braquées de `steer`.
fn wheel_turn(style: SeatStyle, steer: f32) -> f32 {
    if style == SeatStyle::Saddle {
        steer
    } else {
        (steer * WHEEL_RATIO).clamp(-WHEEL_LOCK, WHEEL_LOCK)
    }
}

/// Braquage des roues qui explique un virage vu de l'extérieur.
pub(crate) fn steer_from_turn(params: &VehicleParams, speed: f32, yaw_rate: f32) -> f32 {
    let wheelbase = match params {
        VehicleParams::Car(p) => p.wheelbase,
        VehicleParams::RealCar(p) => p.wheelbase,
        VehicleParams::Moto(p) => p.wheelbase,
        _ => params.real_car().map_or(2.7, |p| p.wheelbase),
    };
    if speed.abs() < 0.8 {
        return 0.0;
    }
    (wheelbase * yaw_rate / speed).atan().clamp(-0.7, 0.7)
}

/// Place d'un véhicule dans le monde, pour un occupant : (repère, composant, braquage, vitesse).
struct Ride {
    entity: Entity,
    vehicle: Vehicle,
    place: Transform3d,
    steer: f32,
    speed: f32,
}

/// Place `seat` de `vehicle`, le véhicule étant en `place` (sans échelle).
pub(crate) fn seat_in(vehicle: &Vehicle, place: &Transform3d, seat: usize) -> Transform3d {
    let mut pose = Transform3d {
        scale: Vec3::ONE,
        ..*place
    };
    pose.translate(place.quat() * vehicle.seat_place(seat).offset);
    pose
}

/// Assied, fait monter et fait descendre les occupants. `live` : appelé à chaque image dans le
/// monde miroir d'un client, où `Seated` cite des identifiants réseau ; sinon à chaque pas.
/// `drive` donne le braquage et la vitesse d'un véhicule.
pub(crate) fn seat_bodies(
    world: &mut World,
    dt: f32,
    live: bool,
    drive: impl Fn(&World, Entity, &Vehicle) -> (f32, f32),
) {
    if !any::<Seated>(world) && !any::<Sitting>(world) {
        return;
    }
    let mut seated: Vec<(Entity, Seated)> = world
        .query::<(Entity, &Seated)>()
        .iter(world)
        .map(|(e, s)| (e, *s))
        .collect();
    seated.sort_unstable_by_key(|(e, _)| *e);
    let mut leaving: Vec<Entity> = world
        .query_filtered::<(Entity, Option<&Seated>), With<Sitting>>()
        .iter(world)
        .filter(|(_, s)| s.is_none())
        .map(|(e, _)| e)
        .collect();
    leaving.sort_unstable();
    if seated.is_empty() && leaving.is_empty() {
        return;
    }
    let mut by_id: HashMap<u64, Entity> = HashMap::new();
    if live {
        let mut q = world.query_filtered::<(Entity, &SceneOrder), With<Vehicle>>();
        by_id.extend(q.iter(world).map(|(e, o)| (o.0, e)));
    } else {
        let mut q = world.query_filtered::<(Entity, &EntityId), With<Vehicle>>();
        by_id.extend(q.iter(world).map(|(e, id)| (id.0, e)));
    }
    let ride = |world: &World, entity: Entity| -> Option<Ride> {
        let vehicle = world.get::<Vehicle>(entity)?.clone();
        let place = *world.get::<Transform3d>(entity)?;
        let (steer, speed) = drive(world, entity, &vehicle);
        Some(Ride {
            entity,
            vehicle,
            place,
            steer,
            speed,
        })
    };
    for (entity, seat) in seated {
        let Some(ride) = by_id.get(&seat.vehicle.0).and_then(|v| ride(world, *v)) else {
            continue;
        };
        sit(world, entity, seat, &ride, dt, live);
    }
    for entity in leaving {
        let ride = world
            .get::<Berth>(entity)
            .and_then(|b| ride(world, b.vehicle));
        leave(world, entity, ride.as_ref(), dt, live);
    }
    let mut open: HashMap<Entity, OpenDoors> = HashMap::new();
    let mut query = world.query::<(&Sitting, &Berth)>();
    for (s, b) in query.iter(world) {
        let wide = door_opening(s, b.time);
        if wide > 0.0
            && let Some(door) = open
                .entry(b.vehicle)
                .or_default()
                .0
                .get_mut(usize::from(b.seat))
        {
            *door = door.max(wide);
        }
    }
    let mut query = world.query_filtered::<Entity, With<OpenDoors>>();
    let shut: Vec<Entity> = query
        .iter(world)
        .filter(|e| !open.contains_key(e))
        .collect();
    for vehicle in shut {
        world.entity_mut(vehicle).remove::<OpenDoors>();
    }
    for (vehicle, doors) in open {
        if let Ok(mut e) = world.get_entity_mut(vehicle) {
            e.insert(doors);
        }
    }
}

fn sit(world: &mut World, entity: Entity, seat: Seated, ride: &Ride, dt: f32, live: bool) {
    let index = usize::from(seat.seat);
    let place = ride.vehicle.seat_place(index);
    let shown = seat_in(&ride.vehicle, &ride.place, index);
    let Ok(e) = world.get_entity(entity) else {
        return;
    };
    let before = e.get::<Transform3d>().copied();
    let came = e.get::<CameFrom>().map(|c| c.0).or(before);
    let old = e
        .get::<Sitting>()
        .copied()
        .zip(e.get::<Berth>().copied())
        .filter(|(s, b)| s.frame.is_none() && b.vehicle == ride.entity && b.seat == seat.seat);
    let human = e.contains::<Model3d>();
    // Créé déjà assis (scène chargée, joueur qui rejoint la partie) : il ne monte pas.
    let born = |ticks: Option<se_ecs::change_detection::ComponentTicks>| ticks.map(|t| t.added);
    let installed = born(e.get_change_ticks::<Seated>())
        == born(e.get_change_ticks::<Transform3d>())
        && e.get::<CameFrom>().is_none();
    let mut now = shown;
    if let Some(before) = before {
        // La taille du personnage reste la sienne.
        now.scale = before.scale;
    }
    let space = place.space;
    let turn = space
        .wheel
        .map_or(0.0, |_| wheel_turn(space.style, ride.steer));
    let made = human.then(|| match old {
        Some((mut s, berth)) => {
            s.space = space;
            s.progress = (s.progress + dt / berth.time.max(0.05)).min(1.0);
            let left = 1.0 - s.progress;
            s.rate = if live {
                0.0
            } else {
                (1.0 / berth.time.max(0.05)).min(left / dt.max(1e-4))
            };
            // Le volant suit sans à-coup.
            let next = s.turn.0 + (turn - s.turn.0) * (1.0 - (-14.0 * dt).exp());
            let speed = (next - s.turn.0) / dt.max(1e-4);
            s.turn = (next, if live { 0.0 } else { speed });
            (s, berth)
        }
        None => {
            let from = came.map(|c| {
                let to = shown.quat().inverse();
                let at = to * (c.position() - shown.position()).as_vec3();
                let ahead = to * c.forward();
                (at, (-ahead.x).atan2(-ahead.z))
            });
            let way = |f: &(Vec3, f32)| Vec3::new(f.0.x - space.door.x, 0.0, f.0.z - space.door.z);
            // Trop loin, ou déjà dans l'habitacle : il part de la portière.
            let from = from.filter(|f| {
                way(f).length() < LONGEST_APPROACH && Vec3::new(f.0.x, 0.0, f.0.z).length() > 0.35
            });
            let from = from.unwrap_or((space.door, 0.0));
            let board = if space.style == SeatStyle::Saddle {
                MOUNT_TIME
            } else {
                BOARD_TIME
            };
            let walk = way(&from).length();
            let walk = if walk < 0.25 {
                0.0
            } else {
                walk / APPROACH_SPEED + 0.25
            };
            let time = walk + board;
            let still = ride.speed.abs() <= MAX_EXIT_SPEED;
            let progress = if installed || !still { 1.0 } else { 0.0 };
            let sitting = Sitting {
                space,
                progress,
                rate: if live || progress >= 1.0 {
                    0.0
                } else {
                    1.0 / time
                },
                approach: walk / time,
                from,
                frame: None,
                turn: (turn, 0.0),
            };
            let berth = Berth {
                vehicle: ride.entity,
                seat: seat.seat,
                time,
            };
            (sitting, berth)
        }
    });
    let mut e = world.entity_mut(entity);
    e.remove::<CameFrom>();
    e.insert(now);
    if let Some(made) = made {
        e.insert(made);
    }
}

fn leave(world: &mut World, entity: Entity, ride: Option<&Ride>, dt: f32, live: bool) {
    let Some(mut s) = world.get::<Sitting>(entity).copied() else {
        return;
    };
    let mut e = world.entity_mut(entity);
    let berth = e.get::<Berth>().copied();
    if s.frame.is_none() {
        // Encore en chemin vers la portière, véhicule disparu ou lancé : plus rien à montrer.
        let gone = ride.is_none_or(|r| r.speed.abs() > MAX_EXIT_SPEED + 1.0);
        if gone || s.progress <= s.approach {
            e.remove::<(Sitting, Berth)>();
            return;
        }
        s.progress = (s.progress - s.approach) / (1.0 - s.approach).max(0.05);
        s.approach = 0.0;
    }
    if let (Some(ride), Some(berth)) = (ride, berth) {
        s.frame = Some(seat_in(&ride.vehicle, &ride.place, usize::from(berth.seat)));
    }
    s.progress -= dt / LEAVE_TIME;
    s.rate = if live { 0.0 } else { -1.0 / LEAVE_TIME };
    if s.progress <= 0.0 || s.frame.is_none() {
        e.remove::<(Sitting, Berth)>();
    } else {
        e.insert(s);
    }
}

/// Après un pas : un véhicule qui vient de perdre d'un coup plus que son seuil
/// ([`Vehicle::eject_speed`]) lance ses occupants. Dans une voiture, seuls ceux de l'avant
/// partent, par le pare-brise, et seulement si le choc vient de l'avant.
pub(crate) fn eject_occupants(world: &mut World, dt: f32) {
    if !any::<Seats>(world) {
        return;
    }
    let mut rides: Vec<(Entity, Seats, f32)> = kept::<
        (Entity, &Vehicle, &Seats, Option<&ScriptedMotion>),
        (),
        _,
    >(world, |query, world| {
        query
            .iter(world)
            .filter(|(_, _, s, scripted)| s.count() > 0 && scripted.is_none())
            .filter_map(|(e, v, s, _)| Some((e, s.clone(), v.eject_speed()?)))
            .collect()
    });
    rides.sort_unstable_by_key(|(e, ..)| *e);
    for (entity, seats, limit) in rides {
        let Some(state) = world.get::<VehicleState>(entity).copied() else {
            continue;
        };
        let now = state.velocity;
        let old = world.get::<Momentum>(entity).copied();
        world.entity_mut(entity).insert(Momentum {
            was: [old.map_or(now, |o| o.was[1]), now],
            at: state.exact(),
        });
        let Some(old) = old else { continue };
        // Déplacé par un script ou remis sur la route : pas un choc.
        let moved = (state.exact() - old.at).length() as f32;
        if moved > (old.was[1].length().max(now.length()) + 5.0) * dt * 2.0 {
            world.entity_mut(entity).remove::<Momentum>();
            continue;
        }
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let lost = flat(old.was[0] - now);
        if lost.length() < limit {
            continue;
        }
        world.entity_mut(entity).remove::<Momentum>();
        for (seat, occupant) in seats.occupants.iter().enumerate() {
            if let Some(id) = occupant {
                eject(world, (entity, &state), seat, *id, lost, limit);
            }
        }
    }
}

fn eject(
    world: &mut World,
    (vehicle, state): (Entity, &VehicleState),
    seat: usize,
    id: EntityId,
    lost: Vec3,
    limit: f32,
) {
    let (Some(body), Some(v)) = (
        se_ecs::find_entity(world, id),
        world.get::<Vehicle>(vehicle).cloned(),
    ) else {
        return;
    };
    if !world
        .get::<Model3d>(body)
        .is_some_and(|m| !m.model.is_empty())
    {
        return;
    }
    let forward = state.rotation() * Vec3::NEG_Z;
    let place = v.seat_place(seat);
    let open = place.space.style == SeatStyle::Saddle || place.space.roof.is_none();
    if !open && (seat > 1 || lost.dot(forward) < limit * 0.8) {
        return;
    }
    let shown = seat_in(&v, &state.transform(&Transform3d::IDENTITY), seat);
    let way = lost.normalize_or(forward);
    // Il quitte la carrosserie : devant s'il y a la place, sinon au-dessus du capot.
    let out = if open {
        way * 0.4 + Vec3::Y * 0.35
    } else {
        let nose = v.params.length() * 0.5 + 0.7 + place.offset.z;
        let start = shown.position() + DVec3::Y * 0.6;
        let clear = world.get_resource::<Physics3d>().is_none_or(|physics| {
            let origin = se_ecs::local_origin(start);
            let query = RayQuery3d {
                origin: (start - origin).as_vec3(),
                dir: forward,
                max_distance: nose + 0.8,
            };
            let filter = QueryFilter3d {
                exclude: Some(vehicle),
                origin,
                ..QueryFilter3d::solid_ground()
            };
            physics.cast_ray(&query, &filter).is_none()
        });
        if clear {
            forward * nose + Vec3::Y * 0.45
        } else {
            let top = place.space.roof.map_or(1.2, |r| r + 0.1);
            forward * (nose * 0.45) + Vec3::Y * top
        }
    };
    let mut launch = shown;
    launch.translate(out);
    let speed = (lost * THROW_KEEP).clamp_length_max(THROW_MOST) + Vec3::Y * THROW_LIFT;
    if let Some(mut seats) = world.get_mut::<Seats>(vehicle)
        && let Some(slot) = seats.occupants.get_mut(seat)
    {
        *slot = None;
    }
    let mut e = world.entity_mut(body);
    e.remove::<(Seated, Berth)>();
    // Le corps part dans la pose où il était assis.
    if let Some(mut s) = e.get_mut::<Sitting>() {
        s.frame = Some(launch);
        s.space.wheel = None;
        s.approach = 0.0;
        s.progress = 1.0;
        s.rate = 0.0;
    }
    if let Some(mut t) = e.get_mut::<Transform3d>() {
        t.set_position(launch.position());
        t.rotation = Vec3::new(0.0, launch.rotation.y, 0.0);
    }
    e.insert(Thrown(speed));
}
