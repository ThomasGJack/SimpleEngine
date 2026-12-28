//! Voitures garées : posée, sans conducteur et sans rien qui la touche, une voiture ne se calcule
//! plus. Un pas entier la relit toutes les deux secondes (vent, pluie, crue), ou dans la demi-seconde
//! si le décor a changé, et rattrape le temps passé pour ses freins, ses pneus et son carburant.

use std::collections::BTreeMap;

use se_ecs::change_detection::{DetectChanges, Tick};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_physics::Physics3d;

use crate::components::Vehicle;
use crate::equipment::VehicleEquipment;
use crate::ground::GroundResource;
use crate::machine::Core;
use crate::mechanics::VehicleMechanics;
use crate::params::VehicleParams;
use crate::state::{FLAG_GROUNDED, VehicleState};

/// Ticks immobiles avant de s'endormir.
const CALM: u32 = 20;
/// Ticks entre deux pas entiers d'une voiture endormie quand le décor a changé depuis le dernier.
const NAP: u32 = 10;
/// Et quand rien n'a bougé.
const LONG_NAP: u32 = 40;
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
    equipment: Option<Tick>,
    mechanics: Option<Tick>,
    /// Décor pendant son dernier pas.
    scenery: Scenery,
}

/// De quoi savoir si le sol a changé : décor de la physique (terrains compris) et sol de repli.
type Scenery = (u64, Option<Tick>);

/// Voitures immobiles du monde. Un cache : vidé, elles se rendorment en une seconde.
#[derive(Resource, Debug, Default)]
pub struct Parked {
    cars: BTreeMap<Entity, Rest>,
    scenery: Scenery,
}

impl Parked {
    /// Voitures endormies en ce moment.
    #[must_use]
    pub fn asleep(&self) -> usize {
        self.cars.values().filter(|r| r.calm >= CALM).count()
    }

    /// Oublie les voitures disparues.
    pub(crate) fn forget_lost(&mut self, world: &World) {
        self.cars.retain(|e, _| world.get_entity(*e).is_ok());
    }

    /// Relève l'état du décor, au début d'un tick.
    pub(crate) fn look_down(&mut self, world: &World) {
        self.scenery = (
            world
                .get_resource::<Physics3d>()
                .map_or(0, Physics3d::scenery_revision),
            world
                .get_resource_ref::<GroundResource>()
                .map(|r| r.last_changed()),
        );
    }

    /// Vrai si `entity` dort encore pendant ces `ticks` : elle n'a rien à calculer.
    pub(crate) fn sleeps(&mut self, world: &World, entity: Entity, ticks: u32) -> bool {
        let Some(rest) = self.cars.get_mut(&entity) else {
            return false;
        };
        let nap = if rest.scenery == self.scenery {
            LONG_NAP
        } else {
            NAP
        };
        if rest.calm < CALM || rest.asleep + ticks >= nap {
            return false;
        }
        let touched = world
            .get_resource::<Physics3d>()
            .is_some_and(|p| p.has_reaction(entity));
        let same = written::<VehicleState>(world, entity) == rest.state
            && written::<Vehicle>(world, entity) == rest.vehicle
            && written::<VehicleEquipment>(world, entity) == rest.equipment
            && written::<VehicleMechanics>(world, entity) == rest.mechanics;
        if touched || !same {
            self.cars.remove(&entity);
            return false;
        }
        rest.asleep += ticks;
        true
    }

    /// Ticks dormis depuis le dernier pas, à rattraper maintenant.
    pub(crate) fn wake(&mut self, entity: Entity) -> u32 {
        self.cars
            .get_mut(&entity)
            .map_or(0, |r| std::mem::take(&mut r.asleep))
    }

    /// Note le résultat d'un pas de `ticks` : `still` si personne ne la conduit et qu'elle n'a pas
    /// bougé ([`has_stopped`]).
    pub(crate) fn note(&mut self, world: &World, entity: Entity, still: bool, ticks: u32) {
        let still = still
            && world
                .get::<Vehicle>(entity)
                .is_some_and(|v| can_sleep(&v.params));
        if !still {
            self.cars.remove(&entity);
            return;
        }
        let calm = self.cars.get(&entity).map_or(0, |r| r.calm);
        let rest = Rest {
            calm: (calm + ticks).min(CALM),
            asleep: 0,
            state: written::<VehicleState>(world, entity),
            vehicle: written::<Vehicle>(world, entity),
            equipment: written::<VehicleEquipment>(world, entity),
            mechanics: written::<VehicleMechanics>(world, entity),
            scenery: self.scenery,
        };
        self.cars.insert(entity, rest);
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

/// Vrai si la voiture ne bouge plus d'un pas à l'autre.
pub(crate) fn has_stopped(before: &VehicleState, now: &VehicleState) -> bool {
    let slow = [
        now.velocity.length(),
        now.yaw_rate,
        now.car.pitch_rate,
        now.car.roll_rate,
    ];
    let sunk = (now.position - before.position).length();
    now.has(FLAG_GROUNDED)
        && slow.iter().all(|v| v.abs() < STILL)
        && sunk < 1e-4
        && (now.car.rpm - before.car.rpm).abs() < 1.0
}
