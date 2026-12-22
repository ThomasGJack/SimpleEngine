//! Conduite des deux-roues et des trains : touches du joueur, puis physique, puis état
//! commun des véhicules.

use glam::{EulerRot, Quat, Vec3};
use se_net::MoveInput;

use super::bike::{self, BikeInput, BikeState};
use super::rail::Rail;
use super::train::{Train, TrainInput};
use crate::controls::{BUTTON_HANDBRAKE, BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP};
use crate::ground::Ground;
use crate::machine::{Built, Machine, works};
use crate::physics::{GRAVITY, wrap_angle};
use crate::state::{FLAG_CRASHED, FLAG_GROUNDED, VehicleState};
use crate::workshop::PartKind;

/// État moyen des pièces d'une sorte, à l'avant ou à l'arrière (0 à 1).
fn health(b: &Built, s: &VehicleState, kind: PartKind, front: Option<bool>) -> f32 {
    let (mut sum, mut count) = (0.0, 0.0);
    for (part, h) in b.fitted.iter().zip(s.machine.health) {
        if part.kind == kind && front.is_none_or(|f| f == (part.at.z < 0.0)) {
            sum += f32::from(h) / 100.0;
            count += 1.0;
        }
    }
    works(if count > 0.0 { sum / count } else { 1.0 })
}

/// État d'une moto tel que [`bike::step`] le lit.
#[must_use]
pub fn bike_state(b: &Built, s: &VehicleState) -> BikeState {
    let q = s.rotation();
    let omega = q * s.machine.spin;
    BikeState {
        position: s.position + q * b.land.foot,
        rotation: q,
        velocity: s.velocity + omega.cross(q * b.masses.center),
        spin: s.machine.spin,
        steer: s.steer,
        wheel_speed: s.land.wheels,
        rider: s.land.rider,
        load: [0.0; 2],
        fallen: s.land.fallen,
    }
}

/// Recopie l'état d'une moto dans celui du véhicule.
pub fn write_bike(b: &Built, bike: &BikeState, n: &mut VehicleState) {
    let q = bike.rotation;
    let omega = q * bike.spin;
    n.position = bike.position - q * b.land.foot;
    n.velocity = bike.velocity - omega.cross(q * b.masses.center);
    (n.yaw, n.pitch, n.roll) = q.to_euler(EulerRot::YXZ);
    n.machine.spin = bike.spin;
    n.yaw_rate = omega.y;
    n.steer = bike.steer;
    n.speed = bike.speed();
    n.sink = -n.velocity.y;
    n.land.wheels = bike.wheel_speed;
    n.land.rider = bike.rider;
    n.land.fallen = bike.fallen;
    n.flags &= !FLAG_GROUNDED;
    if bike.load[0] + bike.load[1] > 0.0 || bike.fallen {
        n.flags |= FLAG_GROUNDED;
    }
}

/// Avance une moto ou un vélo.
///
/// Gauche et droite penchent, avant accélère, arrière freine puis recule à pied. Le frein à
/// main bloque l'arrière. « Monter » tire sur le guidon (roue arrière), « descendre » charge
/// l'avant. Tombée et arrêtée, elle se relève en accélérant.
#[must_use]
pub fn step_bike(
    b: &Built,
    m: &Machine,
    p: &bike::BikeParams,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let mut n = *s;
    let mut p = *p;
    let engine = health(b, s, PartKind::Engine, None);
    let dry = m.endurance > 0.0 && s.machine.used >= 1.0;
    p.power *= if dry { 0.0 } else { engine.max(0.01) };
    p.thrust *= if dry { 0.0 } else { engine.max(0.01) };
    p.brakes[0] *= health(b, s, PartKind::Brake, Some(true));
    p.brakes[1] *= health(b, s, PartKind::Brake, Some(false));
    p.grip *= 0.4 + 0.6 * health(b, s, PartKind::Wheel, None);
    p.damping *= health(b, s, PartKind::Suspension, None).max(0.1);
    let on =
        ground
            .surface(s.position.x, s.position.z)
            .grip(s.land.road[0], s.land.road[1], p.winter);
    let dry_grip = ground
        .surface(s.position.x, s.position.z)
        .grip(0.0, 0.0, 0.0)
        .grip;
    p.grip *= on.grip / dry_grip.max(0.01);

    let (x, y) = (f32::from(input.x), f32::from(input.y));
    let (up, down) = (
        input.pressed(BUTTON_THROTTLE_UP),
        input.pressed(BUTTON_THROTTLE_DOWN),
    );
    let speed = s.speed;
    let mu = p.grip * dry_grip;
    // Il garde une marge d'adhérence, d'autant plus que l'aide est forte.
    // Sur les freins il se relève un peu : le même pneu ne peut pas tout faire.
    let share = if y < 0.0 && m.assist >= 0.3 { 0.7 } else { 1.0 };
    let most = p
        .max_lean
        .min(((0.95 - 0.15 * m.assist) * share * mu).atan());
    let mut ask = BikeInput {
        lean: -x * most,
        weight_back: f32::from(i8::from(up)) - f32::from(i8::from(down)),
        wheelie: up,
        ..BikeInput::default()
    };
    if y > 0.0 {
        ask.gas = 1.0;
    } else if y < 0.0 && speed > 0.4 {
        ask.front_brake = 1.0;
        ask.rear_brake = 0.7;
    } else if y < 0.0 {
        ask.walk = -1.0;
    }
    if m.assist >= 0.3 {
        // Penché, le pneu tient déjà le virage : il reste moins pour freiner ou accélérer.
        let used = (s.roll.tan().abs() / mu.max(0.05)).min(1.0);
        let left = (1.0 - used * used).sqrt().max(0.1);
        ask.front_brake *= left;
        ask.rear_brake *= left;
        ask.gas *= left.max(0.35);
    }
    if input.pressed(BUTTON_HANDBRAKE) {
        ask.rear_brake = 1.0;
        ask.gas = 0.0;
    }
    if ask.gas == 0.0 && y >= 0.0 && speed.abs() < 0.5 {
        ask.rear_brake = 1.0;
    }
    if down {
        p.abs = false;
    }

    let mut bike = bike_state(b, s);
    let before = bike.velocity;
    if bike.fallen && y > 0.0 && bike.velocity.length() < 0.6 {
        bike = bike.pick_up(&p, ground);
        n.flags &= !FLAG_CRASHED;
    }
    ask.lean = (ask.lean + bike::crosswind_lean(&p, &bike, ground)).clamp(-most, most);
    let was = bike.fallen;
    let next = bike::step(&p, &bike, &ask, ground, dt);
    write_bike(b, &next, &mut n);
    let lost = (next.velocity - before).length() - 1.5 * GRAVITY * dt;
    if next.fallen && lost > 2.0 {
        let change = next.rotation.inverse() * (next.velocity - before);
        b.strike(&mut n.machine.health, change);
    }
    if next.fallen && !was {
        n.flags |= FLAG_CRASHED;
    }
    n.machine.gas = ask.gas;
    b.age(&mut n.machine, ask.gas, dt);
    if m.endurance > 0.0 && !dry {
        n.machine.used = (n.machine.used + ask.gas * dt / m.endurance).min(1.0);
    }
    n
}

/// Voie du train, posé si besoin : `None` loin de tout rail.
fn rail_of<'a>(
    train: &Train,
    s: &VehicleState,
    rails: &'a [std::sync::Arc<Rail>],
) -> Option<(&'a Rail, super::train::RailState)> {
    let known = rails.iter().find(|r| r.id == s.land.rail.rail);
    if let Some(rail) = known {
        let seen = train.poses(rail, &s.land.rail);
        // Déplacé à la main : il se repose là où il est.
        if s.land.rail.tipped != 0.0
            || seen
                .first()
                .is_some_and(|(at, _)| at.distance(s.position) < 1.0)
        {
            return Some((rail, s.land.rail));
        }
    }
    let state = train.place(rails, s.position, s.rotation())?;
    let rail = rails.iter().find(|r| r.id == state.rail)?;
    Some((rail, state))
}

/// Avance un train sur sa voie. Avant accélère, arrière freine puis recule, le frein à main
/// est le freinage d'urgence. Sans voie à portée, il ne bouge pas.
#[must_use]
pub fn step_train(
    b: &Built,
    m: &Machine,
    train: &Train,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let mut n = *s;
    let Some((rail, state)) = rail_of(train, s, ground.rails()) else {
        n.velocity = Vec3::ZERO;
        n.speed = 0.0;
        n.yaw_rate = 0.0;
        n.land.rail = super::train::RailState::default();
        n.flags |= FLAG_GROUNDED;
        return n;
    };
    let engine = health(b, s, PartKind::Engine, None);
    let dry = m.endurance > 0.0 && s.machine.used >= 1.0;
    let mut ask = TrainInput::default();
    if input.y > 0 {
        if s.speed < -0.3 {
            ask.brake = 1.0;
        } else {
            ask.gas = 1.0;
        }
    } else if input.y < 0 {
        if s.speed > 0.3 {
            ask.brake = 1.0;
        } else {
            ask.gas = -0.4;
        }
    } else if s.speed.abs() < 0.3 {
        ask.brake = 1.0;
    }
    if input.pressed(BUTTON_HANDBRAKE) {
        ask = TrainInput {
            gas: 0.0,
            brake: 1.0,
        };
    }
    ask.gas *= if dry { 0.0 } else { engine };
    let (next, speed, _) = train.step(rail, &state, s.speed, &ask, dt);
    let work = next.gas.abs();
    n.land.rail = next;
    if let Some((at, q)) = train.poses(rail, &next).first() {
        n.position = *at;
        let yaw = s.yaw;
        (n.yaw, n.pitch, n.roll) = q.to_euler(EulerRot::YXZ);
        n.yaw_rate = wrap_angle(n.yaw - yaw) / dt.max(1e-4);
        n.velocity = *q * Vec3::NEG_Z * speed;
    }
    n.speed = speed;
    n.sink = -n.velocity.y;
    n.flags |= FLAG_GROUNDED;
    if next.tipped != 0.0 && state.tipped == 0.0 {
        n.flags |= FLAG_CRASHED;
        let side = Vec3::X * next.tipped.signum() * s.speed.abs().min(20.0) * 0.5;
        b.strike(&mut n.machine.health, side);
    }
    n.machine.gas = next.gas;
    b.age(&mut n.machine, work, dt);
    if m.endurance > 0.0 && !dry {
        n.machine.used = (n.machine.used + work * dt / m.endurance).min(1.0);
    }
    n
}

/// Orientation du train posé en `position`, pour l'aligner dès sa création.
#[must_use]
pub fn set_on_rail(
    train: &Train,
    rails: &[std::sync::Arc<Rail>],
    position: Vec3,
    rotation: Quat,
) -> Option<(super::train::RailState, Vec3, Quat)> {
    let state = train.place(rails, position, rotation)?;
    let rail = rails.iter().find(|r| r.id == state.rail)?;
    let (at, q) = *train.poses(rail, &state).first()?;
    Some((state, at, q))
}
