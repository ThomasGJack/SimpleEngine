//! Ce que voit la caméra : les passagers dans leur vaisseau, les astres à l'horizon.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DQuat, DVec3};
use se_core::PreviousTransform3d;
use se_ecs::{LocalTransform, Transform3d};

use crate::cabin::{bay, bay_around, set_zones};
use crate::components::{SpaceClock, SpaceFlight, SpaceSystem, SpaceTrack, Spaceship};
use crate::frame::Frame;
use crate::sky::Sky;
use crate::system::{nose_transform, system_of};

/// Passagers déplacés de leur baie à leur vaisseau le temps d'une image.
#[derive(Debug, Default)]
pub struct Aboard(Vec<(Entity, Transform3d, Option<PreviousTransform3d>)>);

struct Vessel {
    center: DVec3,
    now: Transform3d,
    before: Transform3d,
}

fn vessels(world: &mut World) -> Vec<Vessel> {
    world
        .query::<(
            &Transform3d,
            Option<&PreviousTransform3d>,
            Option<&SpaceFlight>,
            Option<&SpaceTrack>,
            &Spaceship,
        )>()
        .iter(world)
        .filter_map(|(t, before, flight, track, _)| {
            let number = flight
                .and_then(|f| f.bay)
                .or_else(|| track.and_then(|t| t.cabin).map(|c| c.0))?;
            Some(Vessel {
                center: bay(number),
                now: *t,
                before: before.map_or(*t, |b| b.0),
            })
        })
        .collect()
}

fn carried(ship: &Transform3d, center: DVec3, inside: &Transform3d) -> Transform3d {
    let mut local = *inside;
    local.set_position(inside.position() - center);
    match LocalTransform::D3(*ship).compose(&LocalTransform::D3(local)) {
        Some(LocalTransform::D3(t)) => t,
        _ => *inside,
    }
}

/// Montre les passagers et la caméra dans leur vaisseau. À défaire avec [`Aboard::leave`] une
/// fois l'image lue.
#[must_use]
pub fn show_aboard(world: &mut World) -> Aboard {
    let ships = vessels(world);
    if ships.is_empty() {
        return Aboard::default();
    }
    let mut moved = Vec::new();
    let mut found = world.query_filtered::<
        (Entity, &Transform3d, Option<&PreviousTransform3d>),
        bevy_ecs::query::Without<crate::components::CabinSolid>,
    >();
    for (entity, t, before) in found.iter(world) {
        // Test rapide : presque tout le monde est au-dessus.
        if t.translation.y > -40_000.0 {
            continue;
        }
        if let Some(center) = bay_around(t.position())
            && let Some(ship) = ships.iter().find(|s| s.center == center)
        {
            let shown = carried(&ship.now, center, t);
            let previous = before.map(|b| PreviousTransform3d(carried(&ship.before, center, &b.0)));
            moved.push((entity, (*t, before.copied()), (shown, previous)));
        }
    }
    let mut originals = Vec::with_capacity(moved.len());
    for (entity, (t, before), (shown, previous)) in moved {
        originals.push((entity, t, before));
        let mut entity = world.entity_mut(entity);
        entity.insert(shown);
        if let Some(previous) = previous {
            entity.insert(previous);
        }
    }
    Aboard(originals)
}

impl Aboard {
    /// Remet chacun dans sa baie.
    pub fn leave(self, world: &mut World) {
        for (entity, t, before) in self.0 {
            let Ok(mut entity) = world.get_entity_mut(entity) else {
                continue;
            };
            entity.insert(t);
            if let Some(before) = before {
                entity.insert(before);
            }
        }
    }

    /// Personne n'est à bord.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Point du monde tel qu'on le voit : un point d'une baie est montré dans son vaisseau.
#[must_use]
pub fn shown_position(world: &mut World, t: &Transform3d) -> Transform3d {
    let Some(center) = bay_around(t.position()) else {
        return *t;
    };
    (vessels(world).iter())
        .find(|s| s.center == center)
        .map_or(*t, |s| carried(&s.now, center, t))
}

/// Client : place chaque vaisseau sur sa trajectoire au tick affiché `tick`, et donne à la
/// prédiction la pesanteur du bord.
pub fn follow_tracks(world: &mut World, tick: f64) {
    let Some((sky, home, system, clock)) = known_sky(world) else {
        return;
    };
    let time = clock.at(tick);
    let frame = Frame::at(
        &sky.bodies()[home],
        (system.latitude, system.longitude),
        time,
    );
    let bodies = sky.motions(time);
    let mut placed = Vec::new();
    let mut cabins = Vec::new();
    for (entity, track) in world.query::<(Entity, &SpaceTrack)>().iter(world) {
        cabins.extend(track.cabin);
        if let Some((at, mut motion, attitude)) = track.at(&sky, time) {
            motion.position += bodies[at].position - bodies[home].position;
            placed.push((
                entity,
                nose_transform(&frame, &motion, attitude, track.nose),
            ));
        }
    }
    for (entity, t) in placed {
        world.entity_mut(entity).insert(t);
        se_ecs::refresh_children(world, entity);
    }
    set_zones(world, cabins.into_iter());
}

fn known_sky(world: &mut World) -> Option<(Sky, usize, SpaceSystem, SpaceClock)> {
    let (_, system, clock) = system_of(world)?;
    let sky = system.sky().ok()?;
    let home = sky.find(&system.home)?;
    Some((sky, home, system, clock))
}

/// Astre vu depuis un point du monde.
#[derive(Debug, Clone, PartialEq)]
pub struct Horizon {
    /// Nom.
    pub name: String,
    /// Centre, dans le monde du jeu (m).
    pub center: DVec3,
    /// Rayon (m).
    pub radius: f64,
    /// Orientation de l'astre dans le monde du jeu : Y vers son nord.
    pub turn: DQuat,
    /// Hauteur de l'atmosphère (m) ; 0 sans air.
    pub air: f64,
    /// C'est l'astre où se trouve le centre du monde.
    pub home: bool,
}

/// Astres du ciel au tick `tick`, dans le monde du jeu.
#[must_use]
pub fn horizons(world: &mut World, tick: f64) -> Vec<Horizon> {
    let Some((sky, home, system, clock)) = known_sky(world) else {
        return Vec::new();
    };
    let time = clock.at(tick);
    let frame = Frame::at(
        &sky.bodies()[home],
        (system.latitude, system.longitude),
        time,
    );
    let motions = sky.motions(time);
    (sky.bodies().iter().enumerate())
        .map(|(i, b)| Horizon {
            name: b.name.clone(),
            center: frame.to_world(motions[i].position - motions[home].position),
            radius: b.radius,
            turn: frame.turn.inverse()
                * DQuat::from_rotation_y((b.spin() * time) % std::f64::consts::TAU),
            air: b.air.map_or(0.0, |a| a.top),
            home: i == home,
        })
        .collect()
}
