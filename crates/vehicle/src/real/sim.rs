//! Un pas de la voiture réaliste : corps rigide à six degrés de liberté, quatre roues.
//!
//! Repère du véhicule : X à droite, Y en haut, −Z devant. Le sol est lu sous
//! chaque roue du début à la fin du pas ([`Road`]), puis la physique avance en sous-pas de
//! 2,5 ms. Aucun hasard, aucune mémoire hors de [`VehicleState`] : le serveur et le
//! conducteur calculent la même chose.

use glam::{EulerRot, Quat, Vec2, Vec3};
use se_net::MoveInput;

use super::engine::{FUEL_DENSITY, RPM, full_torque, shift, shift_by_hand, total_ratio};
use super::params::{AIR_DENSITY, RealCarParams};
use super::road::Road;
use super::state::{AIR_TEMPERATURE, CarState, ENGINE_CUT, WHEELS};
use super::tyre::{
    BURST_TEMPERATURE, FLAT_DROP, Tyre, flatness, heat_and_wear, leak, over_inflated,
};
use crate::controls::BUTTON_HANDBRAKE;
use crate::ground::{Ground, water_depth};
use crate::land::trailer::{Convoy, Pull, Trailer};
use crate::physics::{GRAVITY, wrap_angle};
use crate::state::{FLAG_GROUNDED, FLAG_IN_WATER, VehicleState};

/// Durée d'un sous-pas visée (s).
const SUBSTEP: f32 = 0.0025;
/// Vitesse (m/s) sous laquelle le glissement est rapporté à cette vitesse, pour rester fini.
const SLIP_SPEED: f32 = 2.0;
/// Chaleur massique de la fonte (J/kg/K).
const IRON_HEAT: f32 = 480.0;
/// Course d'une pédale (par seconde) : 0,1 s du repos au plancher.
const PEDAL_RATE: f32 = 10.0;

/// Force restante d'un frein à `temperature` (°C) : pleine jusqu'à `fade`, 35 % à +350 °C.
#[must_use]
pub fn brake_heat_factor(temperature: f32, fade: f32) -> f32 {
    let t = ((temperature - fade) / 350.0).clamp(0.0, 1.0);
    1.0 - 0.65 * t * t * (3.0 - 2.0 * t)
}

/// Ce que le conducteur et les aides demandent pendant ce pas.
struct Demand {
    reverse: bool,
    handbrake: bool,
    /// Couple de freinage demandé en plus à chaque roue (N·m), par le correcteur.
    correction: [f32; WHEELS],
    /// Part des gaz que le correcteur laisse passer.
    power: f32,
}

/// Masse actuelle, carburant compris (kg).
#[must_use]
pub fn current_mass(p: &RealCarParams, car: &CarState) -> f32 {
    if p.electric > 0.5 {
        return p.mass;
    }
    p.mass + (p.fuel_capacity - car.fuel_used).max(0.0) * FUEL_DENSITY
}

/// Position de chaque roue (repère du véhicule, sol au repos) et empattement partagé.
fn wheel_at(p: &RealCarParams, i: usize) -> Vec3 {
    let side = if i.is_multiple_of(2) { -0.5 } else { 0.5 };
    let end = if i < 2 { -0.5 } else { 0.5 };
    Vec3::new(side * p.track, -p.ride_height, end * p.wheelbase)
}

/// Pédales, rapport et braquage.
fn driver(
    p: &RealCarParams,
    n: &mut VehicleState,
    input: MoveInput,
    local: Vec3,
    grip: f32,
    peak: (f32, f32),
    dt: f32,
) -> Demand {
    let forward = -local.z;
    let approach = |x: f32, to: f32, rate: f32| x + (to - x).clamp(-rate * dt, rate * dt);
    let car = &mut n.car;
    let handbrake = input.pressed(BUTTON_HANDBRAKE);
    let (gas, brake, reverse) = match input.y {
        1.. if forward < -0.5 => (0.0, 1.0, true),
        1.. => (1.0, 0.0, false),
        ..=-1 if forward > 0.5 => (0.0, 1.0, false),
        ..=-1 => (1.0, 0.0, true),
        // À l'arrêt sans rien toucher : la voiture se retient, comme avec un frein à main.
        0 if forward.abs() < 0.5 => (0.0, 0.4, car.gear < 0),
        0 => (0.0, 0.0, car.gear < 0),
    };
    // Boîte manuelle : la pédale de frein ne fait que freiner, et au point mort la voiture roule.
    let manual = car.asked != 0;
    let (gas, brake, reverse) = if manual {
        let rest = if forward.abs() < 0.5 && car.gear != 0 {
            0.4
        } else {
            0.0
        };
        match input.y {
            1.. => (1.0, 0.0, car.gear < 0),
            0 => (0.0, rest, car.gear < 0),
            ..=-1 => (0.0, 1.0, car.gear < 0),
        }
    } else {
        (gas, brake, reverse)
    };
    car.gas = approach(car.gas, gas, PEDAL_RATE);
    car.brake = approach(car.brake, brake, PEDAL_RATE);
    if manual {
        shift_by_hand(p, car, forward, dt);
    } else {
        shift(p, car, forward.abs(), reverse, dt);
    }

    // Braquage au clavier : pas plus que ce que les pneus avant peuvent tenir.
    let speed = forward.abs().max(1.0);
    let wish = -f32::from(input.x);
    let swing = n.yaw_rate * p.wheelbase * 0.5;
    // Direction du mouvement de chaque essieu, dans le sens du braquage.
    let front_way = (swing - local.x).atan2(speed);
    let rear_way = (-swing - local.x).atan2(speed);
    // Part de dérive de l'arrière au-delà de ce qu'il tient, vers l'extérieur du virage.
    let over = (-rear_way * wish / peak.1 - 0.6).max(0.0);
    // Lacet au-delà de ce que l'adhérence permet de tenir à cette vitesse.
    let rush = (n.yaw_rate * wish - 0.97 * grip * GRAVITY / speed).max(0.0);
    let hold = (p.wheelbase * grip * GRAVITY / (speed * speed)).atan() + peak.0;
    let slow = wish * hold.min(p.max_steer);
    // Lancée : les roues avant travaillent à leur meilleure dérive par rapport à la route, et
    // rendent la main (contre-braquage) dès que l'arrière décroche.
    let fast = if input.x == 0 {
        (front_way.abs() - 0.03).max(0.0).copysign(front_way)
    } else {
        front_way + wish * (peak.0 * (1.0 - over).max(-1.0) - (0.4 * rush).min(peak.0))
    };
    let quick = ((forward - 4.0) / 6.0).clamp(0.0, 1.0);
    let helped = slow + (fast - slow) * quick;
    let free = wish * p.max_steer;
    let target =
        (free + (helped - free) * p.steer_help.clamp(0.0, 1.0)).clamp(-p.max_steer, p.max_steer);
    n.steer = approach(n.steer, target, p.steer_rate);

    // Correcteur de trajectoire : freine une roue et réduit les gaz quand la voiture tourne
    // trop, pas assez, ou que l'arrière dérive au-delà de son maximum.
    let mut correction = [0.0; WHEELS];
    let mut power = 1.0;
    if p.stability_control > 0.0 && forward > 6.0 && !handbrake {
        let limit = grip * GRAVITY / speed;
        let wanted =
            (forward * n.steer / (p.wheelbase + 0.003 * speed * speed)).clamp(-limit, limit);
        let excess = n.yaw_rate - wanted;
        let drifts = (rear_way.abs() / peak.1 - 1.0).max(0.0);
        let spins = n.yaw_rate.abs() > wanted.abs() || n.yaw_rate * wanted < 0.0;
        let error = (excess.abs() - 0.08).max(0.0) + if spins { 0.3 * drifts } else { 0.0 };
        power = (1.0 - p.stability_control * (3.0 * error + drifts)).clamp(0.0, 1.0);
        let torque = p.stability_control * error * 6.0 * p.mass * p.wheel_radius;
        // Lacet positif = à gauche. Survirage : roue avant extérieure ; sous-virage : roue
        // arrière intérieure.
        let left = n.yaw_rate > 0.0;
        let wheel = match (spins, left) {
            (true, true) => 1,
            (true, false) => 0,
            (false, true) => 2,
            (false, false) => 3,
        };
        correction[wheel] = torque;
    }
    Demand {
        reverse,
        handbrake,
        correction,
        power,
    }
}

/// Avance `s` d'un pas de `dt` secondes.
#[must_use]
pub fn step(
    p: &RealCarParams,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    step_towing(p, None, s, input, ground, dt)
}

/// Comme [`step`], avec des remorques et le point d'attelage (repère du véhicule).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn step_towing(
    p: &RealCarParams,
    tow: Option<(&[Trailer], Vec3)>,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let mut n = *s;
    let mut q = Quat::from_euler(EulerRot::YXZ, s.yaw, s.pitch, s.roll);
    let mass = current_mass(p, &s.car);
    let half = p.wheelbase * 0.5;
    // Centre de gravité par rapport à la position du véhicule (milieu des essieux).
    let cg = Vec3::new(
        0.0,
        p.cg_height - p.ride_height,
        -p.wheelbase * (p.front_weight - 0.5),
    );
    let mut spin = Vec3::new(s.car.pitch_rate, s.yaw_rate, s.car.roll_rate);
    let mut com = s.position + q * cg;
    let mut velocity = s.velocity + (q * spin).cross(q * cg);
    let mut convoy = tow.map(|(trailers, hook)| {
        let convoy = Convoy::start(
            trailers,
            &s.land.tows,
            (s.position, q, hook),
            (s.velocity, q * spin),
            ground,
            (s.car.wet, s.car.snow),
            dt,
        );
        (convoy, hook - cg)
    });

    // Sol sous chaque roue, au début et à la fin du pas.
    let travel = s.velocity * dt;
    let turn = Quat::from_rotation_y(s.yaw_rate * dt);
    let mut roads = [Road::FLAT; WHEELS];
    let mut at = [Vec3::ZERO; WHEELS];
    let mut tyres = [None; WHEELS];
    let mut flat = [0.0f32; WHEELS];
    let speed = s.ground_speed();
    let axle_load = |i: usize, m: f32| {
        let share = if i < 2 {
            p.front_weight
        } else {
            1.0 - p.front_weight
        };
        share * 0.5 * m * GRAVITY
    };
    for i in 0..WHEELS {
        let wheel = wheel_at(p, i);
        let a = s.position + q * wheel;
        let b = s.position + travel + turn * (q * wheel);
        let way = b - a;
        roads[i] = Road::read(way.length(), p.wheel_radius, dt, |part| {
            let at = a + way * part;
            ground.height(at.x, at.z)
        });
        at[i] = a;
        let surface = ground.surface(a.x, a.z);
        let (air, load) = (s.car.tyre_air[i], axle_load(i, p.mass));
        flat[i] = if s.car.is_burst(i) {
            1.0
        } else {
            flatness(p, air, s.car.tyre_temp[i], load)
        };
        // Un pneu éclaté garde les réglages d'un pneu plein : `flat` dit déjà tout.
        let air = if s.car.is_burst(i) { 1.0 } else { air };
        tyres[i] = Some(Tyre::new(
            p,
            surface.grip(s.car.wet, s.car.snow, p.tyre_winter),
            s.car.wet,
            speed,
            s.car.tyre_temp[i],
            s.car.tyre_wear[i],
            (air, flat[i]),
            load,
        ));
    }
    let normal = if (q * Vec3::Y).y < 0.5 {
        // Sur le flanc ou le toit, les roues ne dessinent plus le sol.
        ground.normal(s.position.x, s.position.z)
    } else {
        let point = |i: usize| Vec3::new(at[i].x, roads[i].start(), at[i].z);
        let along = point(0) + point(1) - point(2) - point(3);
        let across = point(1) + point(3) - point(0) - point(2);
        across.cross(along).normalize_or(Vec3::Y)
    };
    let depth = water_depth(ground, s.position.x, s.position.z);
    let drowned = depth > p.max_wade_depth;
    let wind = ground.wind(s.position + Vec3::Y);
    let wind = if wind.is_finite() { wind } else { Vec3::ZERO };
    let windy = wind.length_squared() > 0.01;
    // Traînée du flanc en plus de celle de l'avant : Cx d'environ 1, vitres et bas de caisse
    // arrondis.
    let flank = (0.85 * p.length * p.height - p.drag_area).max(0.0);

    let grip = tyres.iter().flatten().map(|t| t.mu).sum::<f32>() / WHEELS as f32;
    let local = q.inverse() * s.velocity;
    let best = |i: usize| tyres[i].map_or(p.tyre_peak_angle, |t| t.peak_angle);
    let peak = (best(0).min(best(1)), best(2).min(best(3)));
    let demand = driver(p, &mut n, input, local, grip, peak, dt);
    let car = &mut n.car;

    let inertia = inertia(p, mass);
    let spring = |i: usize| {
        let f = if i < 2 { p.spring_front } else { p.spring_rear };
        let w = std::f32::consts::TAU * f;
        let corner = axle_load(i, p.mass) / GRAVITY;
        (w * w * corner, 2.0 * w * corner)
    };
    let springs: [(f32, f32); WHEELS] = std::array::from_fn(spring);
    let ratio = total_ratio(p, car.gear);
    let engine_health = 1.0 - 0.7 * car.damage[0];
    let empty = car.fuel_used >= p.fuel_capacity;
    let drive_share = |i: usize| {
        0.5 * if i < 2 {
            p.front_drive
        } else {
            1.0 - p.front_drive
        }
    };
    let brake_share = |i: usize| {
        0.5 * if i < 2 {
            p.brake_bias
        } else {
            1.0 - p.brake_bias
        }
    };

    let steps = (dt / SUBSTEP).ceil().max(1.0);
    let h = dt / steps;
    let mut slip_energy = [0.0f32; WHEELS];
    let mut roll_energy = [0.0f32; WHEELS];
    let mut brake_energy = [0.0f32; WHEELS];
    let mut work = 0.0f32;
    let mut loaded = false;
    for k in 0..steps as u32 {
        let time = (k as f32 + 0.5) * h;
        let up = q * Vec3::Y;
        let omega = q * spin;
        let origin = com - q * cg;

        // Suspension : écrasement de chaque roue par rapport au repos.
        let mut squash = [0.0f32; WHEELS];
        let mut rate = [0.0f32; WHEELS];
        let mut arm = [Vec3::ZERO; WHEELS];
        for i in 0..WHEELS {
            let rest = origin + q * wheel_at(p, i);
            let drop = FLAT_DROP * p.wheel_radius * flat[i];
            let (floor, climb) = roads[i].at(time);
            squash[i] = (floor - rest.y) * up.y.max(0.0) - drop;
            arm[i] = rest - com;
            rate[i] = climb - (velocity + omega.cross(arm[i])).y;
        }
        let mut load = [0.0f32; WHEELS];
        for i in 0..WHEELS {
            let (stiff, critical) = springs[i];
            let other = squash[i ^ 1];
            let bar = if i < 2 {
                p.antiroll_front
            } else {
                p.antiroll_rear
            };
            let damper = if rate[i] > 0.0 {
                p.damper_bump
            } else {
                p.damper_rebound
            };
            let stop = 15.0 * stiff * (squash[i] - p.suspension_travel).max(0.0);
            let force = axle_load(i, p.mass)
                + stiff * squash[i]
                + stop
                + bar * (squash[i] - other)
                + critical * damper * rate[i];
            // Une roue en l'air ne tire pas la voiture vers le bas.
            load[i] = if up.y > 0.2 && !car.is_lost(i) {
                force.max(0.0)
            } else {
                0.0
            };
        }
        loaded = load.iter().any(|l| *l > 0.0);

        // Moteur : embrayé, il suit les roues ; au démarrage, l'embrayage patine.
        let driven: f32 = (0..WHEELS)
            .map(|i| car.wheel_speed[i] * drive_share(i))
            .sum();
        let wheel_rpm = driven * ratio * RPM;
        let cut = car.asked == ENGINE_CUT;
        let launch = if p.electric > 0.5 {
            0.0
        } else if cut {
            // Contact coupé : le moteur s'arrête en un instant.
            (car.rpm - 2500.0 * h).max(0.0)
        } else if car.gear == 0 {
            p.idle_rpm + car.gas * (0.92 * p.redline_rpm - p.idle_rpm).max(0.0)
        } else {
            p.idle_rpm + car.gas * 0.9 * (p.torque_rpm - p.idle_rpm).max(0.0)
        };
        let slipping = wheel_rpm < launch;
        car.rpm = wheel_rpm.max(launch).min(p.redline_rpm * 1.05);
        let powered = car.shift <= 0.0 && !drowned && !empty && !cut;
        let mut torque = if powered {
            car.gas * demand.power * full_torque(p, car.rpm) * engine_health
        } else {
            0.0
        };
        work += torque * car.rpm / RPM * h;
        if car.shift <= 0.0 && !slipping {
            torque -= (1.0 - car.gas) * p.engine_brake * wheel_rpm / p.redline_rpm;
        }
        let torque = torque.clamp(-p.clutch_torque, p.clutch_torque) * ratio;
        let torque = if torque * ratio > 0.0 {
            torque * p.driveline_efficiency
        } else {
            torque
        };
        let carried = if slipping || car.shift > 0.0 {
            0.0
        } else {
            p.engine_inertia * ratio * ratio
        };

        let mut force = Vec3::new(0.0, -mass * GRAVITY, 0.0);
        let mut moment = Vec3::ZERO;
        for i in 0..WHEELS {
            let steer = if i < 2 { steer_of(p, n.steer, i) } else { 0.0 };
            let side = if i.is_multiple_of(2) { -1.0 } else { 1.0 };
            // Pincement, et train faussé par un choc sur le côté.
            let toe = if i < 2 { p.toe_front } else { p.toe_rear }.to_radians() * side
                + if i < 2 {
                    0.05 * (car.damage[2] - car.damage[3])
                } else {
                    0.0
                };
            let heading = q * Quat::from_rotation_y(steer + toe) * Vec3::NEG_Z;
            let ahead = (heading - normal * heading.dot(normal)).normalize_or(heading);
            let right = ahead.cross(normal);
            let contact = arm[i] + up * squash[i].max(0.0);
            let slide = velocity + omega.cross(contact);
            let (v_long, v_lat) = (slide.dot(ahead), slide.dot(right));
            let base = v_long.abs().max(SLIP_SPEED);
            let radius = p.wheel_radius;
            let camber = if i < 2 { p.camber_front } else { p.camber_rear }.to_radians() * side;
            let lean = up.dot(right) * (1.0 - p.camber_gain) - camber;
            let Some(tyre) = &tyres[i] else { continue };

            let wheel = car.wheel_speed[i];
            let f = tyre.force(
                (wheel * radius - v_long) / base,
                v_lat / base,
                load[i],
                lean,
            );
            // Roue : effort du pneu linéarisé, donc stable quel que soit le sous-pas.
            let gain = f.stiffness * radius / base;
            let inertia = p.wheel_inertia + carried * drive_share(i) + h * radius * gain;
            let mut drive = torque * drive_share(i);
            if p.diff_lock > 0.0 && drive_share(i) > 0.0 {
                // Différentiel à glissement limité : freine la roue la plus rapide.
                let gap = car.wheel_speed[i ^ 1] - wheel;
                let most = p.diff_lock * (0.5 * load[i].max(load[i ^ 1]) * radius + drive.abs());
                drive += (gap * inertia * 0.5 / h).clamp(-most, most);
            }
            let roll = tyre.rolling * load[i] * radius;
            let mut next = wheel + h * (drive - radius * f.long) / inertia;
            // Freins : ils arrêtent la roue sans jamais la faire repartir à l'envers.
            let heat = brake_heat_factor(
                car.brake_temp[i],
                if i >= 2 && p.drum_rear > 0.5 {
                    0.7 * p.brake_fade_temp
                } else {
                    p.brake_fade_temp
                },
            );
            let full = p.brake_force * p.mass * GRAVITY * radius * brake_share(i);
            let mut brake = full * heat * car.brake + demand.correction[i];
            let locked = demand.handbrake && i >= 2;
            if locked {
                brake += 1.5 * load[i] * radius;
            }
            let share = (v_lat / base / tyre.peak_angle).clamp(-0.95, 0.95);
            let room = tyre.peak_ratio * (1.0 - share * share).sqrt() * base;
            let free = next;
            next -= (h * brake / inertia).min(next.abs()).copysign(next);
            if p.abs > 0.5 && !locked && v_long.abs() > 1.0 {
                // Antiblocage : garde la roue au glissement qui freine le mieux.
                let slowest = (v_long.abs() - room).max(0.0) / radius;
                if next.abs() < slowest && free.abs() > next.abs() {
                    next = slowest.min(free.abs()).copysign(free);
                }
            }
            brake_energy[i] += ((free - next) * inertia * 0.5 * (free + next)).abs();
            next -= (h * roll / inertia).min(next.abs()).copysign(next);
            if p.traction_control > 0.5 && car.gas > 0.0 && powered {
                let fastest = (v_long.abs() + room) / radius;
                if next.abs() > fastest && next * ratio > 0.0 {
                    next = fastest
                        .max(wheel.abs().min(next.abs()) * 0.9)
                        .copysign(next);
                }
            }
            car.wheel_speed[i] = next;
            let long = (f.long + gain * (next - wheel)).clamp(
                -tyre.grip_at(load[i]) * load[i],
                tyre.grip_at(load[i]) * load[i],
            );
            slip_energy[i] += ((long * (next * radius - v_long)).abs() + (f.lat * v_lat).abs()) * h;
            roll_energy[i] += tyre.rolling * load[i] * v_long.abs() * h;
            let push = normal * load[i] + ahead * long + right * f.lat;
            force += push;
            moment += contact.cross(push);
        }

        // Air : traînée et appui sur chaque essieu.
        let flow = velocity - wind;
        let air = flow.length();
        let press = 0.5 * AIR_DENSITY * air;
        force -= flow * (press * p.drag_area * (1.0 + 0.3 * car.damage[0]));
        if windy {
            // Le flanc offre plus de prise que l'avant (phase 158).
            let side = q * Vec3::X;
            let still = 0.5 * AIR_DENSITY * velocity.length() * velocity.dot(side);
            force -= side * ((press * flow.dot(side) - still) * flank);
        }
        for (area, z) in [(p.downforce_front, -half), (p.downforce_rear, half)] {
            let down = up * (-press * air * area);
            force += down;
            moment += (q * (Vec3::new(0.0, 0.0, z) - cg)).cross(down);
        }
        hull(
            (p, car.burst >> WHEELS != 0),
            (q, origin, com),
            (velocity, omega),
            roads.iter().map(|r| r.at(time).0).sum::<f32>() / WHEELS as f32,
            normal,
            &mut force,
            &mut moment,
        );

        if let Some((convoy, hook)) = &mut convoy {
            let pull = Pull {
                com,
                rotation: q,
                velocity,
                omega,
                mass,
                inertia,
                force,
                moment,
                hook: *hook,
            };
            let brake = if demand.handbrake { 1.0 } else { car.brake };
            let (pushed, twisted) = convoy.substep(h, time, &pull, brake);
            force += pushed;
            moment += twisted;
        }
        velocity += force / mass * h;
        let m = q.inverse() * moment;
        spin += (m - spin.cross(inertia * spin)) / inertia * h;
        com += velocity * h;
        q = (q * Quat::from_scaled_axis(spin * h)).normalize();
    }

    // Températures, usure, carburant.
    for i in 0..WHEELS {
        let state = (car.tyre_temp[i], car.tyre_wear[i]);
        let (temp, wear) = heat_and_wear(
            p,
            state,
            slip_energy[i] / dt,
            roll_energy[i] / dt,
            speed,
            car.wet,
            dt,
        );
        car.tyre_temp[i] = temp;
        car.tyre_wear[i] = wear;
        car.tyre_air[i] = leak(
            p,
            car.tyre_air[i],
            f32::from(car.tyre_hole[i]) * 0.1,
            temp,
            dt,
        );
        if temp > BURST_TEMPERATURE || wear >= 1.0 || over_inflated(p, car.tyre_air[i], temp) {
            car.burst |= 1 << i;
        }
        let drum = i >= 2 && p.drum_rear > 0.5;
        let disc = if i < 2 { p.disc_front } else { p.disc_rear };
        let cooling = (3.0 + 0.7 * speed) * (disc / 6.5).sqrt() * if drum { 0.45 } else { 1.0 };
        let heat = brake_energy[i] - cooling * (car.brake_temp[i] - AIR_TEMPERATURE) * dt;
        car.brake_temp[i] =
            (car.brake_temp[i] + heat / (disc * IRON_HEAT)).clamp(AIR_TEMPERATURE, 1200.0);
    }
    if p.electric > 0.5 {
        car.fuel_used += work / 0.9 / 3.6e6;
    } else {
        // Le ralenti consomme environ 0,8 L par heure.
        car.fuel_used +=
            work / 3.6e6 * p.fuel_consumption / (1000.0 * FUEL_DENSITY) + 0.8 / 3600.0 * dt;
    }
    car.fuel_used = car.fuel_used.min(p.fuel_capacity);

    // Sur le toit et presque arrêtée : tourner le volant la remet sur ses roues.
    // Près du sol seulement : en l'air, elle monterait sans fin.
    let up = q * Vec3::Y;
    let floor = roads.iter().map(|r| r.at(dt).0).sum::<f32>() / WHEELS as f32;
    let low = (com - q * cg).y - floor < 0.5 * p.length.max(p.width) + 0.3;
    if input.x != 0 && p.steer_help > 0.0 && up.y < 0.5 && velocity.length() < 4.0 && low {
        spin = if (q * Vec3::NEG_Z).y.abs() > 0.7 {
            // Debout sur son nez ou sa malle : elle bascule par le plus court.
            q.inverse() * up.cross(Vec3::Y).normalize_or(q * Vec3::X) * 2.5
        } else {
            Vec3::new(0.0, 0.0, -f32::from(input.x) * 2.5)
        };
        velocity.y = velocity.y.max(1.0);
    }
    velocity -= (q * spin).cross(q * cg);
    let position = com - q * cg;
    // Presque arrêtée et retenue : elle ne glisse pas au fil des minutes.
    let holds = demand.handbrake || (input.y == 0 && car.brake > 0.2);
    let slope = (1.0 - normal.y * normal.y).max(0.0).sqrt();
    if holds && loaded && velocity.length() < 0.12 && slope < 0.8 * grip * normal.y {
        velocity.x = 0.0;
        velocity.z = 0.0;
        spin.y = 0.0;
        n.position = Vec3::new(s.position.x, position.y, s.position.z);
    } else {
        n.position = position;
    }
    if let Some((convoy, _)) = &convoy {
        convoy.finish(q, &mut n.land.tows);
    }
    n.velocity = velocity;
    let (yaw, pitch, roll) = q.to_euler(EulerRot::YXZ);
    n.yaw = wrap_angle(yaw);
    n.pitch = pitch;
    n.roll = roll;
    n.yaw_rate = spin.y;
    n.car.pitch_rate = spin.x;
    n.car.roll_rate = spin.z;
    n.speed = velocity.dot(q * Vec3::NEG_Z);
    n.throttle = n.car.gas * if demand.reverse { -1.0 } else { 1.0 };
    n.flags &= !(FLAG_GROUNDED | FLAG_IN_WATER);
    if loaded {
        n.flags |= FLAG_GROUNDED;
    }
    if depth > 0.05 {
        n.flags |= FLAG_IN_WATER;
    }
    n
}

/// Braquage d'une roue avant : la roue intérieure tourne plus (Ackermann).
fn steer_of(p: &RealCarParams, steer: f32, wheel: usize) -> f32 {
    if steer.abs() < 1e-4 {
        return steer;
    }
    let radius = p.wheelbase / steer.tan();
    let side = if wheel == 0 { -0.5 } else { 0.5 };
    let own = (p.wheelbase / (radius + side * p.track)).atan();
    steer + (own - steer) * p.ackermann
}

/// Carrosserie qui touche le sol (tonneau, bosse) : huit coins retenus par un ressort.
fn hull(
    (p, wheel_lost): (&RealCarParams, bool),
    (q, origin, com): (Quat, Vec3, Vec3),
    (velocity, omega): (Vec3, Vec3),
    floor: f32,
    normal: Vec3,
    force: &mut Vec3,
    moment: &mut Vec3,
) {
    let radius = 0.5 * Vec3::new(p.width, p.height, p.length).length();
    if !wheel_lost && (q * Vec3::Y).y > 0.9 && origin.y - floor > 0.6 * p.ride_height
        || origin.y - floor > radius + p.height
    {
        return;
    }
    let bottom = 0.18 - p.ride_height;
    let top = p.height - p.ride_height;
    let stiff = p.mass * 60.0;
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { -0.45 } else { 0.45 } * p.width,
            if i & 2 == 0 { bottom } else { top },
            if i & 4 == 0 { -0.48 } else { 0.48 } * p.length,
        );
        let at = origin + q * corner;
        let flat = at - Vec3::new(origin.x, floor, origin.z);
        let sunk = -flat.dot(normal);
        if sunk <= 0.0 {
            continue;
        }
        let arm = at - com;
        let v = velocity + omega.cross(arm);
        let into = v.dot(normal);
        let press = (stiff * sunk - p.mass * 6.0 * into).max(0.0);
        let along = v - normal * into;
        let rub = -along.normalize_or_zero() * (0.5 * press).min(p.mass * 4.0 * along.length());
        let push = normal * press + rub;
        *force += push;
        *moment += arm.cross(push);
    }
}

/// Inertie autour de X, Y et Z (kg·m²) : donnée, sinon celle d'une boîte.
fn inertia(p: &RealCarParams, mass: f32) -> Vec3 {
    let of_box = Vec3::new(
        p.length * p.length + p.height * p.height,
        p.length * p.length + p.width * p.width,
        p.width * p.width + p.height * p.height,
    ) * (mass / 12.0);
    let given = Vec3::new(p.inertia_pitch, p.inertia_yaw, p.inertia_roll);
    Vec3::select(given.cmpgt(Vec3::ZERO), given, of_box)
}

/// Inertie autour de la verticale (kg·m²).
#[must_use]
pub fn yaw_inertia(p: &RealCarParams, mass: f32) -> f32 {
    inertia(p, mass).y
}

/// Dégâts d'un choc : `change` est le changement de vitesse subi (m/s, à plat, dans le
/// monde). Rien sous 2 m/s (pare-chocs) ; un choc de 20 m/s détruit le côté touché.
pub fn damage(p: &RealCarParams, state: &mut VehicleState, change: Vec2) {
    let hit = change.length();
    let amount = p.damage_rate * ((hit - 2.0) / 18.0).max(0.0);
    if amount <= 0.0 {
        return;
    }
    let (sin, cos) = state.yaw.sin_cos();
    let ahead = Vec2::new(-sin, -cos);
    let right = Vec2::new(cos, -sin);
    let direction = change / hit;
    // Poussée vers l'arrière : choc à l'avant. Poussée vers la droite : choc à gauche.
    let parts = [
        -direction.dot(ahead),
        direction.dot(ahead),
        direction.dot(right),
        -direction.dot(right),
    ];
    for (d, part) in state.car.damage.iter_mut().zip(parts) {
        *d = (*d + amount * part.max(0.0)).min(1.0);
    }
    // Une roue écrasée perd son pneu.
    for (wheel, side) in [(0, 2), (2, 2), (1, 3), (3, 3)] {
        let end = if wheel < 2 { 0 } else { 1 };
        if state.car.damage[side] > 0.7 && state.car.damage[end] > 0.25 {
            state.car.burst |= 1 << wheel;
        }
    }
}
