//! Un pas de la voiture réaliste : corps rigide à six degrés de liberté, quatre roues.
//!
//! Repère du véhicule : X à droite, Y en haut, −Z devant. Le sol est lu sous
//! chaque roue du début à la fin du pas, puis la physique avance en sous-pas de 2,5 à 12,5 ms :
//! chaque roue choisit les siens ([`super::corner`]). Aucun hasard, aucune mémoire hors de [`VehicleState`] : le serveur et le
//! conducteur calculent la même chose.

use glam::{EulerRot, Quat, Vec2, Vec3};
use se_detail::Beat;
use se_net::MoveInput;

use super::corner::{Body, Grip, Held, Motor, center, corners, finest, paces, suspension};
use super::engine::{FUEL_DENSITY, shift, shift_by_hand, total_ratio};
use super::params::{AIR_DENSITY, RealCarParams};
use super::rubber::{Effort, End};
use super::state::{AIR_TEMPERATURE, CarState, ENGINE_CUT, WHEELS};
use super::tyre::{BURST_TEMPERATURE, heat_and_wear, leak, over_inflated};
use crate::controls::BUTTON_HANDBRAKE;
use crate::ground::{Ground, water_depth};
use crate::land::trailer::{Convoy, Pull, Trailer};
use crate::mechanics::{HEAVY_STEERING, LOOSE_MOUNT, STOPPED};
use crate::physics::{GRAVITY, wrap_angle};
use crate::soft;
use crate::state::{FLAG_AIDS_OFF, FLAG_GROUNDED, FLAG_IN_WATER, VehicleState};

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
    // Sur un silentbloc mort, le moteur bascule avant de pousser.
    let soft = if car.health.has(LOOSE_MOUNT) {
        0.35
    } else {
        1.0
    };
    car.gas = approach(car.gas, gas, PEDAL_RATE * soft);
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
    // Dérive que l'aide va chercher à l'avant.
    let reach = p.steer_reach * peak.0;
    // Direction du mouvement de chaque essieu, dans le sens du braquage.
    let front_way = (swing - local.x).atan2(speed);
    let rear_way = (-swing - local.x).atan2(speed);
    // Part de dérive de l'arrière au-delà de ce qu'il tient, vers l'extérieur du virage.
    let over = (-rear_way * wish / peak.1 - 0.6).max(0.0);
    // Lacet au-delà de ce que l'adhérence permet de tenir à cette vitesse.
    let rush = (n.yaw_rate * wish - 0.97 * grip * GRAVITY / speed).max(0.0);
    let hold = (p.wheelbase * grip * GRAVITY / (speed * speed)).atan() + reach;
    let slow = wish * hold.min(p.max_steer);
    // Lancée : les roues avant travaillent à leur meilleure dérive par rapport à la route, et
    // rendent la main (contre-braquage) dès que l'arrière décroche.
    let fast = if input.x == 0 {
        (front_way.abs() - 0.03).max(0.0).copysign(front_way)
    } else {
        front_way + wish * (reach * (1.0 - over).max(-1.0) - (0.4 * rush).min(reach))
    };
    let quick = ((forward - 4.0) / 6.0).clamp(0.0, 1.0);
    let helped = slow + (fast - slow) * quick;
    let free = wish * p.max_steer;
    let target =
        (free + (helped - free) * p.steer_help.clamp(0.0, 1.0)).clamp(-p.max_steer, p.max_steer);
    // Sans assistance, le volant est lourd, surtout à l'arrêt.
    let light = if n.car.health.has(HEAVY_STEERING) {
        0.3 + 0.5 * (forward.abs() / 20.0).min(1.0)
    } else {
        1.0
    };
    n.steer = approach(n.steer, target, p.steer_rate * light);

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

/// Énergies dépensées pendant un pas (J).
#[derive(Default)]
struct Spent {
    slip: [f32; WHEELS],
    roll: [f32; WHEELS],
    brake: [f32; WHEELS],
    /// Travail du moteur.
    work: f32,
    /// Pneus mesurés : ce que chacun a subi.
    efforts: [Effort; WHEELS],
}

impl Spent {
    /// Températures, usure, carburant.
    fn age(&self, p: &RealCarParams, car: &mut CarState, speed: f32, dt: f32) {
        for i in 0..WHEELS {
            let measured = p.has_measured_tyres();
            let (temp, ends) = if measured {
                let effort = Effort {
                    speed,
                    wet: car.wet,
                    ..self.efforts[i]
                };
                let before = (car.tyre_temp[i], car.tyre_air[i], car.is_burst(i));
                let (skin, end) = car.rubber.age(p, i, before, &effort, dt);
                car.tyre_temp[i] = skin;
                car.tyre_wear[i] = car.rubber.wear(i);
                (car.rubber.air[i], end == End::Burst)
            } else {
                let state = (car.tyre_temp[i], car.tyre_wear[i]);
                let (temp, wear) = heat_and_wear(
                    p,
                    state,
                    self.slip[i] / dt,
                    self.roll[i] / dt,
                    speed,
                    car.wet,
                    dt,
                );
                car.tyre_temp[i] = temp;
                car.tyre_wear[i] = wear;
                (temp, temp > BURST_TEMPERATURE || wear >= 1.0)
            };
            car.tyre_air[i] = leak(
                p,
                car.tyre_air[i],
                f32::from(car.tyre_hole[i]) * 0.1,
                temp,
                dt,
            );
            if ends || over_inflated(p, car.tyre_air[i], temp) {
                car.burst |= 1 << i;
            }
            let drum = i >= 2 && p.drum_rear > 0.5;
            let disc = if i < 2 { p.disc_front } else { p.disc_rear };
            let cooling = (3.0 + 0.7 * speed) * (disc / 6.5).sqrt() * if drum { 0.45 } else { 1.0 };
            let heat = self.brake[i] - cooling * (car.brake_temp[i] - AIR_TEMPERATURE) * dt;
            car.brake_temp[i] =
                (car.brake_temp[i] + heat / (disc * IRON_HEAT)).clamp(AIR_TEMPERATURE, 1200.0);
        }
        if p.electric > 0.5 {
            car.fuel_used += self.work / 0.9 / 3.6e6;
        } else {
            // Le ralenti consomme environ 0,8 L par heure.
            car.fuel_used += self.work / 3.6e6 * p.fuel_consumption / (1000.0 * FUEL_DENSITY)
                + 0.8 / 3600.0 * dt;
        }
        car.fuel_used = car.fuel_used.min(p.fuel_capacity);
    }
}

/// Laisse passer `dt` secondes pour une voiture arrêtée : ses pneus et ses freins refroidissent,
/// un pneu crevé se vide, le moteur au ralenti consomme.
pub fn idle(p: &RealCarParams, car: &mut CarState, dt: f32) {
    Spent::default().age(p, car, 0.0, dt);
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
pub fn step_towing(
    p: &RealCarParams,
    tow: Option<(&[Trailer], Vec3)>,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    advance(p, tow, s, input, ground, (dt, false))
}

/// Comme [`step`], chaque roue au plus fin : la référence des essais, trop chère en jeu.
#[must_use]
pub fn step_exact(
    p: &RealCarParams,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    advance(p, None, s, input, ground, (dt, true))
}

#[allow(clippy::too_many_lines)]
fn advance(
    p: &RealCarParams,
    tow: Option<(&[Trailer], Vec3)>,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    (dt, exact): (f32, bool),
) -> VehicleState {
    let bare;
    let rolls_back = p.steer_help > 0.0;
    let p = if s.has(FLAG_AIDS_OFF) {
        bare = p.without_aids();
        &bare
    } else {
        p
    };
    let mut n = *s;
    let mut q = Quat::from_euler(EulerRot::YXZ, s.yaw, s.pitch, s.roll);
    let mass = current_mass(p, &s.car);
    let half = p.wheelbase * 0.5;
    let cg = center(p);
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

    // Sol sous chaque roue, du début à la fin du pas.
    let speed = s.ground_speed();
    let (mut corners, at) = corners(p, s, q, ground, dt);
    let normal = if (q * Vec3::Y).y < 0.5 {
        // Sur le flanc ou le toit, les roues ne dessinent plus le sol.
        ground.normal(s.position.x, s.position.z)
    } else {
        let point = |i: usize| Vec3::new(at[i].x, corners[i].road.start(), at[i].z);
        let along = point(0) + point(1) - point(2) - point(3);
        let across = point(1) + point(3) - point(0) - point(2);
        across.cross(along).normalize_or(Vec3::Y)
    };
    let belly = (corners.iter().any(|c| c.mire > 0.0) || ground.soft(s.position).is_some())
        .then(|| {
            let low = CLEARANCE - p.ride_height;
            soft::Belly::read(ground, (s.position, q), low, (p.width, p.length))
        })
        .flatten();
    let depth = water_depth(ground, s.position.x, s.position.z);
    let drowned = depth > p.max_wade_depth;
    let wind = ground.wind(s.position + Vec3::Y);
    let wind = if wind.is_finite() { wind } else { Vec3::ZERO };
    let windy = wind.length_squared() > 0.01;
    // Traînée du flanc en plus de celle de l'avant : Cx d'environ 1, vitres et bas de caisse
    // arrondis.
    let flank = (0.85 * p.length * p.height - p.drag_area).max(0.0);

    let grip = corners.iter().map(|c| c.tyre.mu).sum::<f32>() / WHEELS as f32;
    let local = q.inverse() * s.velocity;
    let best = |i: usize| corners[i].tyre.peak_angle;
    let peak = (best(0).min(best(1)), best(2).min(best(3)));
    let demand = driver(p, &mut n, input, local, grip, peak, dt);
    let car = &mut n.car;
    for (i, c) in corners.iter_mut().enumerate() {
        c.point(p, i, n.steer, car.damage);
    }

    let inertia = inertia(p, mass);
    let ratio = total_ratio(p, car.gear);
    let engine_health = (1.0 - 0.7 * car.damage[0]) * car.health.power();
    let empty = car.fuel_used >= p.fuel_capacity;

    let body = Body {
        q,
        com,
        velocity,
        spin,
    };
    let calm = convoy.is_none() && !exact;
    let pace = if calm {
        paces(p, &corners, &body, normal, car, dt)
    } else {
        [finest(dt); WHEELS]
    };
    let fastest = pace.iter().copied().max().unwrap_or_default();
    let h = dt / fastest.steps() as f32;
    // Les roues motrices partagent la cadence du moteur.
    let engine = (0..WHEELS)
        .filter(|i| corners[*i].drive > 0.0)
        .map(|i| pace[i])
        .max()
        .unwrap_or(fastest);
    let mut slip_energy = [0.0f32; WHEELS];
    let mut roll_energy = [0.0f32; WHEELS];
    let mut brake_energy = [0.0f32; WHEELS];
    let mut work = 0.0f32;
    let measured = p.has_measured_tyres();
    let mut efforts: [Effort; WHEELS] = std::array::from_fn(|i| Effort {
        rest: corners[i].rest,
        ..Effort::default()
    });
    let mut loaded = false;
    let powered_now = !drowned && !empty && car.asked != ENGINE_CUT && !car.health.has(STOPPED);
    let mut motor = Motor::default();
    let mut held = [Held::default(); WHEELS];
    for beat in Beat::over(fastest) {
        let time = (beat.now as f32 + 0.5) * h;
        let body = Body {
            q,
            com,
            velocity,
            spin,
        };
        let up = q * Vec3::Y;
        let omega = q * spin;
        let origin = com - q * cg;
        let hang = suspension(p, &corners, &body, car, time);
        loaded = hang.load.iter().any(|l| *l > 0.0);
        if beat.starts(engine) {
            let step = dt / engine.steps() as f32;
            motor = Motor::turn(
                p,
                car,
                &corners,
                ratio,
                (demand.power, engine_health),
                powered_now,
                (beat.now as f32 * h, step),
            );
            work += motor.work;
        }

        let mut force = Vec3::new(0.0, -mass * GRAVITY, 0.0);
        let mut moment = Vec3::ZERO;
        for (i, c) in corners.iter().enumerate() {
            let load = hang.load[i];
            efforts[i].peak = efforts[i].peak.max(load);
            let contact = hang.arm[i] + up * hang.squash[i].max(0.0);
            if beat.starts(pace[i]) {
                let h = dt / pace[i].steps() as f32;
                let slide = velocity + omega.cross(contact);
                let g = Grip::read(p, c, &body, normal, slide, car.wheel_speed[i]);
                let radius = p.wheel_radius;
                let (tyre, base) = (&c.tyre, g.base);
                let wheel = car.wheel_speed[i];
                let bears = tyre.under(load);
                let f = bears.force(g.ratio, g.angle, g.lean);
                // Roue : effort du pneu linéarisé, donc stable quel que soit le sous-pas.
                let gain = f.stiffness * radius / base;
                let inertia = p.wheel_inertia + motor.carried * c.drive + h * radius * gain;
                let mut drive = motor.torque * c.drive;
                if p.diff_lock > 0.0 && c.drive > 0.0 {
                    // Différentiel à glissement limité : freine la roue la plus rapide.
                    let gap = car.wheel_speed[i ^ 1] - wheel;
                    let most =
                        p.diff_lock * (0.5 * load.max(hang.load[i ^ 1]) * radius + drive.abs());
                    drive += (gap * inertia * 0.5 / h).clamp(-most, most);
                }
                let roll = tyre.rolling * load * radius;
                let mut next = wheel + h * (drive - radius * f.long) / inertia;
                // Freins : ils arrêtent la roue sans jamais la faire repartir à l'envers.
                let mut brake = c.brake * car.brake + demand.correction[i];
                let locked = demand.handbrake && i >= 2;
                if locked {
                    brake += 1.5 * load * radius;
                }
                let share = (g.angle / bears.angle).clamp(-0.95, 0.95);
                let room = bears.ratio * (1.0 - share * share).sqrt() * base;
                let free = next;
                next -= (h * brake / inertia).min(next.abs()).copysign(next);
                if p.abs > 0.5 && !locked && g.long.abs() > 1.0 {
                    // Antiblocage : garde la roue au glissement qui freine le mieux.
                    let slowest = (g.long.abs() - room).max(0.0) / radius;
                    if next.abs() < slowest && free.abs() > next.abs() {
                        next = slowest.min(free.abs()).copysign(free);
                    }
                }
                brake_energy[i] += ((free - next) * inertia * 0.5 * (free + next)).abs();
                next -= (h * roll / inertia).min(next.abs()).copysign(next);
                if p.traction_control > 0.5 && car.gas > 0.0 && powered_now && car.shift <= 0.0 {
                    let fastest = (g.long.abs() + room) / radius;
                    if next.abs() > fastest && next * ratio > 0.0 {
                        next = fastest
                            .max(wheel.abs().min(next.abs()) * 0.9)
                            .copysign(next);
                    }
                }
                car.wheel_speed[i] = next;
                let most = bears.most;
                let long = (f.long + gain * (next - wheel)).clamp(-most, most);
                // L'effort en travers suit la vitesse que la roue vient de prendre : avec celle
                // d'avant, une voiture qui accélère dériverait selon la longueur du pas.
                let ratio = (next * radius - g.long) / base;
                let lat = bears.force(ratio, g.angle, g.lean).lat;
                let slipped = ((long * (next * radius - g.long)).abs() + (lat * g.lat).abs()) * h;
                slip_energy[i] += slipped;
                if measured {
                    // Vers le bord extérieur : la roue penche dehors, ou pousse vers la caisse.
                    let out = if i.is_multiple_of(2) { -1.0 } else { 1.0 };
                    let e = &mut efforts[i];
                    e.slip += slipped;
                    e.flex += tyre.flex * load * g.long.abs() * h;
                    e.tilt += slipped * out * (4.0 * g.lean - 0.5 * lat / load.max(1.0));
                    if next.abs() * radius < 0.1 * g.long.abs() && g.long.abs() > 1.0 {
                        e.locked += slipped;
                    }
                }
                roll_energy[i] += tyre.rolling * load * g.long.abs() * h;
                held[i] = Held::new(load, g.ahead * long + g.right * lat);
            }
            let mut push = normal * load + held[i].at(load);
            if c.mire > 0.0 {
                let slide = velocity + omega.cross(contact);
                let most = c.mire * (load / c.rest).min(1.5);
                push += soft::resist(slide, normal, most, 0.25 * mass / h);
            }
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
            corners.iter().map(|c| c.road.at(time).0).sum::<f32>() / WHEELS as f32,
            normal,
            &mut force,
            &mut moment,
        );

        if let Some(belly) = &belly {
            let (push, turned) = belly.press((q, origin, com), (velocity, omega), mass, h);
            force += push;
            moment += turned;
        }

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

    let spent = Spent {
        slip: slip_energy,
        roll: roll_energy,
        brake: brake_energy,
        work,
        efforts: efforts.map(|e| Effort {
            tilt: if e.slip > 0.0 { e.tilt / e.slip } else { 0.0 },
            ..e
        }),
    };
    spent.age(p, car, speed, dt);

    // Sur le toit et presque arrêtée : tourner le volant la remet sur ses roues.
    // Près du sol seulement : en l'air, elle monterait sans fin.
    let up = q * Vec3::Y;
    let floor = corners.iter().map(|c| c.road.at(dt).0).sum::<f32>() / WHEELS as f32;
    let low = (com - q * cg).y - floor < 0.5 * p.length.max(p.width) + 0.3;
    if input.x != 0 && rolls_back && up.y < 0.5 && velocity.length() < 4.0 && low {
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

/// Garde au sol sous le ventre d'une voiture (m).
const CLEARANCE: f32 = 0.18;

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
    let bottom = CLEARANCE - p.ride_height;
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

/// Enfoncement (m) d'un flanc qui détruit ce qu'il porte.
const SIDE_LOST: f32 = 0.4;

/// Dégâts de conduite d'une tôle poussée vers `push` (à plat, unitaire, dans le monde), qui
/// s'enfonce de `depth` m de plus. L'avant et l'arrière perdent d'autant de leur longueur
/// ([`crate::damage::crushed`]).
pub fn dent(p: &RealCarParams, state: &mut VehicleState, push: Vec2, depth: f32) {
    if depth <= 0.0 {
        return;
    }
    let (sin, cos) = state.yaw.sin_cos();
    let ahead = Vec2::new(-sin, -cos);
    let right = Vec2::new(cos, -sin);
    let ends = depth / (crate::damage::MOST_CRUSHED * p.length);
    let sides = depth / SIDE_LOST;
    // Poussée vers l'arrière : choc à l'avant. Poussée vers la droite : choc à gauche.
    let parts = [
        -push.dot(ahead) * ends,
        push.dot(ahead) * ends,
        push.dot(right) * sides,
        -push.dot(right) * sides,
    ];
    for (d, part) in state.car.damage.iter_mut().zip(parts) {
        *d = (*d + part.max(0.0)).min(1.0);
    }
    // Une roue écrasée perd son pneu.
    for (wheel, side) in [(0, 2), (2, 2), (1, 3), (3, 3)] {
        let end = if wheel < 2 { 0 } else { 1 };
        if state.car.damage[side] > 0.7 && state.car.damage[end] > 0.25 {
            state.car.burst |= 1 << wheel;
        }
    }
}
