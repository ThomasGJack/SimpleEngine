//! Ce que fait la mécanique d'une voiture, d'après ce que cette machine en sait : tout si elle la
//! simule ou la conduit, sinon ce qui se déduit de son mouvement et de ses feux.

use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_vehicle::equipment::Gearbox;
use se_vehicle::mechanics::{STOPPED, bench_wheels, health_of};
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

/// Pluie (mm/h) qui tombe sur `car`.
fn rain_on(world: &World, car: Entity) -> f32 {
    let Some(at) = world.get::<se_ecs::Transform3d>(car).map(|t| t.position()) else {
        return 0.0;
    };
    world
        .get_resource::<se_vehicle::Puddles>()
        .map_or(0.0, |p| p.rain_at(at))
}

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
    let health = health_of(world, car);
    let running = own.engine
        && lights.running
        && state.is_none_or(|s| s.flags & FLAG_ENGINE_OFF == 0 && s.car.asked != ENGINE_CUT)
        && !health.has(STOPPED);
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
    let bench = motion.speed.abs() < 0.3 && own_mechanics.is_some_and(|m| m.bench);
    let rolled = match real.filter(|_| bench && running && !shifting) {
        Some(p) => bench_wheels(p, gear, motion.rpm).map(|w| w * motion.dt.clamp(-0.2, 0.2)),
        None => motion.rolled,
    };
    let creeps = !bench && gear != 0 && motion.speed.abs() < CREEP && gas < 0.2;
    Drive {
        running,
        rpm: motion.rpm,
        gas,
        brake,
        clutch: f32::from(u8::from(shifting || creeps)),
        gear,
        steer: motion.steer,
        rolled,
        turn: lights.turn,
        faults: own_mechanics.map(|m| m.faults.clone()).unwrap_or_default(),
        dead: 1.0 - health.power(),
        inertia: real.map_or(0.15, |p| p.engine_inertia),
        rain: rain_on(world, car),
    }
}
