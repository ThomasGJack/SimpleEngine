//! Ce que voit la caméra : les passagers dans leur vaisseau, les astres à l'horizon.

use std::collections::VecDeque;

use glam::{DQuat, DVec3, Vec3};
use se_core::PreviousTransform3d;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{With, Without};
use se_ecs::world::World;
use se_ecs::{Camera3d, LocalTransform, Transform3d};

use crate::cabin::{bay, bay_around, set_zones};
use crate::components::{SpaceClock, SpaceFlight, SpaceSystem, SpaceTrack, Spaceship};
use crate::frame::Frame;
use crate::sky::Sky;
use crate::system::{nose_transform, system_of};

/// Passagers déplacés de leur baie à leur vaisseau le temps d'une image.
#[derive(Debug, Default)]
pub struct Aboard {
    people: Vec<(Entity, Transform3d, Option<PreviousTransform3d>)>,
    /// Points que regardent les caméras à bord.
    targets: Vec<(Entity, Vec3)>,
}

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
        se_ecs::query::Without<crate::components::CabinSolid>,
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
    let mut targets = Vec::new();
    for (entity, (t, before), (shown, previous)) in moved {
        originals.push((entity, t, before));
        let mut seen = world.entity_mut(entity);
        seen.insert(shown);
        if let Some(previous) = previous {
            seen.insert(previous);
        }
        // Le point regardé est lui aussi dans la baie.
        if let Some(mut camera) = seen.get_mut::<Camera3d>()
            && let Some(target) = camera.target
            && let Some(center) = bay_around(target.as_dvec3())
            && let Some(ship) = ships.iter().find(|s| s.center == center)
        {
            let there = carried(&ship.now, center, &Transform3d::at(target.as_dvec3()));
            camera.target = Some(there.position().as_vec3());
            targets.push((entity, target));
        }
    }
    Aboard {
        people: originals,
        targets,
    }
}

impl Aboard {
    /// Remet chacun dans sa baie.
    pub fn leave(self, world: &mut World) {
        for (entity, t, before) in self.people {
            let Ok(mut entity) = world.get_entity_mut(entity) else {
                continue;
            };
            entity.insert(t);
            if let Some(before) = before {
                entity.insert(before);
            }
        }
        for (entity, target) in self.targets {
            if let Some(mut camera) = world.get_mut::<Camera3d>(entity) {
                camera.target = Some(target);
            }
        }
    }

    /// Personne n'est à bord.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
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

/// Point de vue libre `point`, pour l'image prise `alpha` entre les deux derniers ticks. Un point
/// d'une baie est vu depuis le vaisseau ; un point à moins de 2 km d'un vaisseau garde sa place
/// par rapport à lui, sinon un vaisseau en orbite, qui fait 380 m par tick, serait déjà loin.
#[must_use]
pub fn free_view(world: &mut World, point: DVec3, alpha: f32) -> Transform3d {
    let ships = vessels(world);
    let shown = |s: &Vessel| s.before.lerp(&s.now, alpha);
    if let Some(center) = bay_around(point) {
        return (ships.iter().find(|s| s.center == center)).map_or(Transform3d::at(point), |s| {
            carried(&shown(s), center, &Transform3d::at(point))
        });
    }
    let near = ships
        .iter()
        .map(|s| (s.now.position().distance(point), s))
        .filter(|(d, _)| *d < 2_000.0)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match near {
        Some((_, s)) => Transform3d::at(point + shown(s).position() - s.now.position()),
        None => Transform3d::at(point),
    }
}

/// Client : trajectoires reçues d'un vaisseau, de la plus ancienne à la plus récente. L'écran
/// montre un instant déjà passé : une trajectoire arrive avant l'heure où elle commence, et ne dit
/// rien de ce qui la précède. Prolongée en arrière, une navette qui décolle sautait d'un mètre
/// puis redescendait au sol avant de partir.
#[derive(Component, Debug, Default)]
struct Tracks(VecDeque<SpaceTrack>);

/// Trajectoires gardées au plus : une part tous les deux ticks, l'écran a quelques ticks de retard.
const TRACKS_KEPT: usize = 32;

impl Tracks {
    /// Range `track` si elle est nouvelle. Une heure qui recule (scène relancée) efface le passé.
    fn receive(&mut self, track: &SpaceTrack) {
        match self.0.back() {
            Some(last) if last == track => return,
            Some(last) if track.time < last.time => self.0.clear(),
            Some(last) if track.time <= last.time => {
                self.0.pop_back();
            }
            _ => {}
        }
        if self.0.len() == TRACKS_KEPT {
            self.0.pop_front();
        }
        self.0.push_back(track.clone());
    }

    /// Trajectoire en cours à l'heure `time` ; celles d'avant sont oubliées.
    fn current(&mut self, time: f64) -> Option<&SpaceTrack> {
        while self.0.get(1).is_some_and(|next| next.time <= time) {
            self.0.pop_front();
        }
        self.0.front()
    }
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
    let new: Vec<Entity> = (world.query_filtered::<Entity, (With<SpaceTrack>, Without<Tracks>)>())
        .iter(world)
        .collect();
    for entity in new {
        world.entity_mut(entity).insert(Tracks::default());
    }
    let mut ships = world.query::<(Entity, &SpaceTrack, &mut Tracks)>();
    for (entity, received, mut tracks) in ships.iter_mut(world) {
        cabins.extend(received.cabin);
        tracks.receive(received);
        let Some(track) = tracks.current(time) else {
            continue;
        };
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
    /// Hauteur (m) où l'air est e fois moins dense ; 0 sans air.
    pub air: f64,
    /// Modèle affiché.
    pub model: String,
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
            air: b.air.map_or(0.0, |a| a.scale),
            model: b.model.clone().unwrap_or_else(|| {
                let blue = b.air.is_some();
                if blue {
                    "@planete_bleue"
                } else {
                    "@planete_grise"
                }
                .to_owned()
            }),
            home: i == home,
        })
        .collect()
}
