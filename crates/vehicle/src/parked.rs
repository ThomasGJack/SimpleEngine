//! Voitures garées : posée, sans conducteur et sans rien qui la touche, une voiture ne se calcule
//! plus. Un pas entier la relit deux fois par seconde (sol qui bouge, vent, pluie) et rattrape le
//! temps passé pour ses freins, ses pneus et son carburant.

use std::collections::BTreeMap;

use bevy_ecs::change_detection::Tick;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_physics::Physics3d;

use crate::components::Vehicle;
use crate::equipment::VehicleEquipment;
use crate::machine::Core;
use crate::params::VehicleParams;
use crate::state::{FLAG_GROUNDED, VehicleState};

/// Ticks immobiles avant de s'endormir.
const CALM: u32 = 20;
/// Ticks entre deux pas entiers d'une voiture endormie.
const NAP: u32 = 10;
/// Vitesse (m/s et rad/s) sous laquelle une voiture ne bouge plus.
const STILL: f32 = 2e-3;

/// Une voiture qui n'a pas bougé.
#[derive(Debug, Clone, Copy)]
struct Rest {
    calm: u32,
    /// Ticks passés sans calcul depuis son dernier pas.
    asleep: u32,
    /// Dernière écriture de son état et de ses réglages : autre chose l'a touchée si l'une change.
    state: Option<Tick>,
    vehicle: Option<Tick>,
}

/// Voitures immobiles du monde. Un cache : vidé, elles se rendorment en une seconde.
#[derive(Resource, Debug, Default)]
pub struct Parked(BTreeMap<Entity, Rest>);

impl Parked {
    /// Voitures endormies en ce moment.
    #[must_use]
    pub fn asleep(&self) -> usize {
        self.0.values().filter(|r| r.calm >= CALM).count()
    }

    /// Oublie les voitures disparues.
    pub(crate) fn forget_lost(&mut self, world: &World) {
        self.0.retain(|e, _| world.get_entity(*e).is_ok());
    }

    /// Vrai si `entity` dort encore pendant ces `ticks` : elle n'a rien à calculer.
    pub(crate) fn sleeps(&mut self, world: &World, entity: Entity, ticks: u32) -> bool {
        let Some(rest) = self.0.get_mut(&entity) else {
            return false;
        };
        if rest.calm < CALM || rest.asleep + ticks >= NAP {
            return false;
        }
        let touched = world
            .get_resource::<Physics3d>()
            .is_some_and(|p| p.has_reaction(entity));
        let asked = world
            .get::<VehicleEquipment>(entity)
            .map_or(0, VehicleEquipment::asked);
        let same = written::<VehicleState>(world, entity) == rest.state
            && written::<Vehicle>(world, entity) == rest.vehicle
            && world
                .get::<VehicleState>(entity)
                .is_some_and(|s| s.car.asked == asked);
        if touched || !same {
            self.0.remove(&entity);
            return false;
        }
        rest.asleep += ticks;
        true
    }

    /// Ticks dormis depuis le dernier pas, à rattraper maintenant.
    pub(crate) fn wake(&mut self, entity: Entity) -> u32 {
        self.0
            .get_mut(&entity)
            .map_or(0, |r| std::mem::take(&mut r.asleep))
    }

    /// Note le résultat d'un pas de `ticks` : `idle` si personne ne conduit.
    pub(crate) fn note(
        &mut self,
        world: &World,
        entity: Entity,
        (before, idle): (&VehicleState, bool),
        params: &VehicleParams,
        ticks: u32,
    ) {
        let still = idle
            && can_sleep(params)
            && world
                .get::<VehicleState>(entity)
                .is_some_and(|now| has_stopped(before, now));
        if !still {
            self.0.remove(&entity);
            return;
        }
        let calm = self.0.get(&entity).map_or(0, |r| r.calm);
        let rest = Rest {
            calm: (calm + ticks).min(CALM),
            asleep: 0,
            state: written::<VehicleState>(world, entity),
            vehicle: written::<Vehicle>(world, entity),
        };
        self.0.insert(entity, rest);
    }
}

/// Tick de la dernière écriture d'un composant.
fn written<T: Component>(world: &World, entity: Entity) -> Option<Tick> {
    world
        .get_entity(entity)
        .ok()?
        .get_change_ticks::<T>()
        .map(|t| t.changed)
}

/// Une voiture seule, posée sur ses roues : un attelage, un bateau ou un train bougent encore
/// quand personne ne les conduit.
fn can_sleep(params: &VehicleParams) -> bool {
    match params {
        VehicleParams::RealCar(_) => true,
        VehicleParams::Built(b) => matches!(b.core, Core::Car(_)) && b.land.trailers.is_empty(),
        _ => false,
    }
}

fn has_stopped(before: &VehicleState, now: &VehicleState) -> bool {
    let slow = [
        now.velocity.length(),
        now.yaw_rate,
        now.car.pitch_rate,
        now.car.roll_rate,
    ];
    let sunk = (now.position - before.position).length();
    now.has(FLAG_GROUNDED) && slow.iter().all(|v| v.abs() < STILL) && sunk < 1e-4
}
