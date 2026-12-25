//! Ce que fait la mécanique d'une voiture, d'après ce que cette machine en sait : tout si elle la
//! simule ou la conduit, sinon ce qui se déduit de son mouvement et de ses feux.

use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_vehicle::equipment::Gearbox;
use se_vehicle::mechanics::STOPPED;
use se_vehicle::mechanism::Drive;
use se_vehicle::real::engine::likely_gear;
use se_vehicle::real::state::ENGINE_CUT;
use se_vehicle::state::FLAG_ENGINE_OFF;
use se_vehicle::{
    ShownDrive, Vehicle, VehicleEquipment, VehicleGears, VehicleLights, VehicleMechanics,
    VehicleState,
};

use super::wheels::Motion;

/// Vitesse (m/s) sous laquelle le conducteur débraye pour ne pas caler.
const CREEP: f32 = 1.8;

/// Conduite montrée par la mécanique de `car`.
pub(super) fn drive(
    world: &World,
    car: Entity,
    vehicle: &Vehicle,
    own: &VehicleEquipment,
    motion: &Motion,
) -> Drive {
    let lights = world.get::<VehicleLights>(car).copied().unwrap_or_default();
    let driven = world
        .get_resource::<ShownDrive>()
        .and_then(|d| d.0)
        .filter(|(e, _)| *e == car)
        .map(|(_, state)| state);
    let state = driven.or_else(|| world.get::<VehicleState>(car).copied());
    let running = own.engine
        && lights.running
        && state.is_none_or(|s| s.flags & FLAG_ENGINE_OFF == 0 && s.car.asked != ENGINE_CUT)
        && world
            .get::<VehicleMechanics>(car)
            .is_none_or(|m| !m.of(Some(vehicle)).has(STOPPED));
    let manual = own.gearbox == Gearbox::Manual;
    let real = vehicle.params.real_car();
    let (gas, brake, gear, shifting) = match (&state, real) {
        (Some(s), Some(_)) => (s.car.gas, s.car.brake, s.car.gear, s.car.shift > 0.0),
        (Some(s), None) => (
            s.throttle.max(0.0),
            0.0,
            i8::from(s.speed >= 0.0) * 2 - 1,
            false,
        ),
        (None, _) => {
            let sent = world.get::<VehicleGears>(car);
            let gear = if let Some(sent) = sent {
                sent.gear
            } else if manual {
                own.gear
            } else if lights.reverse {
                -1
            } else {
                real.map_or(1, |p| likely_gear(p, motion.speed))
            };
            let gas = sent.map_or(0.0, VehicleGears::gas);
            (gas, f32::from(u8::from(lights.brake)), gear, false)
        }
    };
    let own_mechanics = world.get::<VehicleMechanics>(car);
    let creeps = gear != 0 && motion.speed.abs() < CREEP && gas < 0.2;
    Drive {
        running,
        rpm: motion.rpm,
        gas,
        brake,
        clutch: f32::from(u8::from(shifting || creeps)),
        gear,
        steer: motion.steer,
        rolled: motion.rolled,
        turn: lights.turn,
        faults: own_mechanics.map(|m| m.faults.clone()).unwrap_or_default(),
        dead: own_mechanics.map_or(0.0, |m| 1.0 - m.of(Some(vehicle)).power()),
        inertia: real.map_or(0.15, |p| p.engine_inertia),
    }
}
