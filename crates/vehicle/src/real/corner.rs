//! Une roue et sa suspension : ce qui ne change pas pendant un pas, sa charge, son glissement, et
//! la finesse de calcul qu'elle demande.

use std::f32::consts::TAU;

use glam::{EulerRot, Quat, Vec3};
use se_detail::Rhythm;
use serde::Serialize;

use super::engine::{RPM, full_torque};
use super::params::RealCarParams;
use super::road::Road;
use super::sim::{brake_heat_factor, current_mass};
use super::state::{CarState, ENGINE_CUT, WHEELS};
use super::tyre::{FLAT_DROP, Tyre, UnderWheel, flatness};
use crate::ground::Ground;
use crate::physics::GRAVITY;
use crate::soft;
use crate::state::VehicleState;

/// Vitesse (m/s) sous laquelle le glissement est rapporté à cette vitesse, pour rester fini.
const SLIP_SPEED: f32 = 2.0;
/// Pas le plus long d'une roue tranquille (s).
const CALM: f32 = 0.0125;
/// Pas le plus court (s) : une roue qui tape une bosse ou une butée.
const FINE: f32 = 0.0025;
/// Pas (s) d'une roue près de sa limite d'adhérence.
const SLIDING: f32 = 0.006_25;

/// Durée (s) d'un tick. Un pas plus long n'arrive que si personne n'est près de la voiture : elle
/// rattrape plusieurs ticks d'un coup (phase 99), avec les mêmes lois et des sous-pas plus longs.
const TICK: f32 = 0.05;
/// Allongement maximal des sous-pas d'une voiture lointaine : au-delà, la butée oscille.
const FAR: f32 = 4.0;

/// Allongement des sous-pas pour un pas de `dt` secondes.
fn stretch(dt: f32) -> f32 {
    (dt / TICK).clamp(1.0, FAR)
}

/// Caisse à un instant du pas.
#[derive(Clone, Copy)]
pub(super) struct Body {
    pub(super) q: Quat,
    pub(super) com: Vec3,
    pub(super) velocity: Vec3,
    /// Vitesse de rotation (rad/s, repère du véhicule).
    pub(super) spin: Vec3,
}

/// Roue pendant un pas.
#[derive(Clone, Copy)]
pub(super) struct Corner {
    pub(super) tyre: Tyre,
    pub(super) road: Road,
    /// Place au repos, au sol, par rapport au centre de gravité (repère du véhicule).
    place: Vec3,
    /// Ce que le sable, la neige ou la boue retient (N à la charge au repos), nul sur sol dur.
    pub(super) mire: f32,
    /// Hauteur perdue par un pneu dégonflé (m).
    drop: f32,
    /// Charge au repos (N), raideur (N/m) et amortissement critique (N·s/m).
    pub(super) rest: f32,
    stiff: f32,
    critical: f32,
    bar: f32,
    /// Plus grande charge que porte le sol sous la roue (N).
    most: f32,
    /// Part du couple moteur.
    pub(super) drive: f32,
    /// Couple des freins, pédale au plancher, à la température du moment (N·m).
    pub(super) brake: f32,
    /// Direction de la roue (repère du véhicule) et braquage (rad).
    heading: Vec3,
    pub(super) steer: f32,
    camber: f32,
}

/// Charge où un sol meuble cède sous une roue lancée contre un talus, rapportée à celle du repos :
/// elle s'y taille un chemin au lieu de lancer la voiture en l'air.
const YIELDS: f32 = 2.0;

/// Charge au repos de la roue `i` pour une voiture de masse `mass` (N).
fn resting_load(p: &RealCarParams, i: usize, mass: f32) -> f32 {
    let share = if i < 2 {
        p.front_weight
    } else {
        1.0 - p.front_weight
    };
    share * 0.5 * mass * GRAVITY
}

/// Position de la roue `i` (repère du véhicule, sol au repos).
fn wheel_at(p: &RealCarParams, i: usize) -> Vec3 {
    let side = if i.is_multiple_of(2) { -0.5 } else { 0.5 };
    let end = if i < 2 { -0.5 } else { 0.5 };
    Vec3::new(side * p.track, -p.ride_height, end * p.wheelbase)
}

/// Centre de gravité par rapport à la position du véhicule (milieu des essieux).
pub(super) fn center(p: &RealCarParams) -> Vec3 {
    Vec3::new(
        0.0,
        p.cg_height - p.ride_height,
        -p.wheelbase * (p.front_weight - 0.5),
    )
}

/// Les quatre roues au début d'un pas de `dt` secondes, et leur place dans le monde.
pub(super) fn corners(
    p: &RealCarParams,
    s: &VehicleState,
    q: Quat,
    ground: &dyn Ground,
    dt: f32,
) -> ([Corner; WHEELS], [Vec3; WHEELS]) {
    let cg = center(p);
    let travel = s.velocity * dt;
    let turn = Quat::from_rotation_y(s.yaw_rate * dt);
    let speed = s.ground_speed();
    let car = &s.car;
    let mut at = [Vec3::ZERO; WHEELS];
    let corners = std::array::from_fn(|i| {
        let wheel = wheel_at(p, i);
        let a = s.position + q * wheel;
        let b = s.position + travel + turn * (q * wheel);
        let way = b - a;
        let rest = resting_load(p, i, p.mass);
        let tread = soft::tread(p, car.tyre_air[i]);
        let mire = soft::Mire::under(ground, (a, way), q * Vec3::NEG_Z, rest, &tread);
        let road = Road::read(way.length(), p.wheel_radius, (dt, stretch(dt)), |part| {
            let at = a + way * part;
            if mire.is_some() {
                // Du fond de l'ornière à la neige vierge, l'enfoncement change d'un coup.
                soft::Mire::bearing(ground, at.x, at.z, rest, &tread)
            } else {
                ground.height(at.x, at.z)
            }
        });
        at[i] = a;
        let surface = ground.surface(a.x, a.z);
        let water = ground.puddle(a).map_or_else(
            || UnderWheel::from(car.wet),
            |p| {
                let mm = p.film + p.depth;
                UnderWheel {
                    wet: (mm / se_sky::FILM).clamp(0.0, 1.0),
                    depth: Some(mm),
                }
            },
        );
        // Un pneu éclaté garde les réglages d'un pneu plein : `flat` dit déjà tout.
        let (air, flat) = if car.is_burst(i) {
            (1.0, 1.0)
        } else {
            let air = car.tyre_air[i];
            (air, flatness(p, air, car.tyre_temp[i], rest))
        };
        let front = i < 2;
        let hertz = if front { p.spring_front } else { p.spring_rear };
        let beat = TAU * hertz;
        let corner = rest / GRAVITY;
        let fade = if !front && p.drum_rear > 0.5 {
            0.7 * p.brake_fade_temp
        } else {
            p.brake_fade_temp
        };
        let bias = if front {
            p.brake_bias
        } else {
            1.0 - p.brake_bias
        };
        let drive = if front {
            p.front_drive
        } else {
            1.0 - p.front_drive
        };
        Corner {
            tyre: {
                let mut tyre = Tyre::new(
                    p,
                    surface.grip(water.wet, car.snow, p.tyre_winter),
                    water,
                    speed,
                    car.tyre_temp[i],
                    car.tyre_wear[i],
                    (air, flat),
                    rest,
                );
                tyre.rolling += rubbing(car.damage[i / 2]);
                if let Some(mire) = mire {
                    // Le sol cède avant la gomme, et il faut patiner plus pour qu'il pousse.
                    tyre.mu = tyre.mu.min(mire.grip);
                    tyre.slide = 1.0;
                    tyre.peak_ratio *= 2.5;
                }
                tyre
            },
            road,
            mire: mire.map_or(0.0, |m| m.drag),
            place: wheel - cg,
            drop: FLAT_DROP * p.wheel_radius * flat,
            rest,
            stiff: beat * beat * corner,
            critical: 2.0 * beat * corner,
            bar: if front {
                p.antiroll_front
            } else {
                p.antiroll_rear
            },
            most: if mire.is_some() {
                YIELDS * rest
            } else {
                f32::MAX
            },
            drive: 0.5 * drive,
            brake: p.brake_force
                * p.mass
                * GRAVITY
                * p.wheel_radius
                * (0.5 * bias)
                * brake_heat_factor(car.brake_temp[i], fade),
            heading: Vec3::NEG_Z,
            steer: 0.0,
            camber: 0.0,
        }
    });
    (corners, at)
}

impl Corner {
    /// Oriente la roue `i` pour un braquage `steer` : Ackermann, pincement, et train faussé par
    /// un choc sur le côté.
    pub(super) fn point(&mut self, p: &RealCarParams, i: usize, steer: f32, damage: [f32; 4]) {
        let side = if i.is_multiple_of(2) { -1.0 } else { 1.0 };
        let (toe, camber) = if i < 2 {
            self.steer = steer_of(p, steer, i);
            let bent = 0.05 * (damage[2] - damage[3]);
            (p.toe_front.to_radians() * side + bent, p.camber_front)
        } else {
            (p.toe_rear.to_radians() * side, p.camber_rear)
        };
        self.camber = camber.to_radians() * side;
        self.heading = Quat::from_rotation_y(self.steer + toe) * Vec3::NEG_Z;
    }
}

/// Tôle froissée qui frotte sur les roues de son bout de la voiture : roulement ajouté, pour un
/// bout abîmé de `damage` (0 à 1). Une épave s'arrête en un mètre ou deux au lieu de repartir
/// en roue libre ; un choc de ville laisse rouler.
fn rubbing(damage: f32) -> f32 {
    let t = ((damage - 0.45) / 0.25).clamp(0.0, 1.0);
    0.35 * t * t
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

/// Suspension des quatre roues à un instant.
#[derive(Clone, Copy, Default)]
pub(super) struct Hang {
    /// Écrasement par rapport au repos (m).
    pub(super) squash: [f32; WHEELS],
    /// Vitesse d'écrasement (m/s).
    pub(super) rate: [f32; WHEELS],
    /// Du centre de gravité au point de repos de la roue (repère du monde).
    pub(super) arm: [Vec3; WHEELS],
    /// Charge sur le sol (N).
    pub(super) load: [f32; WHEELS],
}

/// Ressorts, amortisseurs, butées et barres antiroulis à l'instant `time` du pas.
pub(super) fn suspension(
    p: &RealCarParams,
    corners: &[Corner; WHEELS],
    body: &Body,
    car: &CarState,
    time: f32,
) -> Hang {
    let mut hang = Hang::default();
    let up = (body.q * Vec3::Y).y;
    let omega = body.q * body.spin;
    for (i, c) in corners.iter().enumerate() {
        let arm = body.q * c.place;
        let (floor, climb) = c.road.at(time);
        hang.squash[i] = (floor - (body.com.y + arm.y)) * up.max(0.0) - c.drop;
        hang.arm[i] = arm;
        hang.rate[i] = climb - (body.velocity.y + omega.z * arm.x - omega.x * arm.z);
    }
    for (i, c) in corners.iter().enumerate() {
        let (squash, rate) = (hang.squash[i], hang.rate[i]);
        let damper = if rate > 0.0 {
            p.damper_bump
        } else {
            p.damper_rebound
        };
        let stop = 15.0 * c.stiff * (squash - p.suspension_travel).max(0.0);
        let force = c.rest
            + c.stiff * squash
            + stop
            + c.bar * (squash - hang.squash[i ^ 1])
            + c.critical * damper * rate;
        // Une roue en l'air ne tire pas la voiture vers le bas.
        hang.load[i] = if up > 0.2 && !car.is_lost(i) {
            force.clamp(0.0, c.most)
        } else {
            0.0
        };
    }
    hang
}

/// Glissement d'une roue sur le sol.
pub(super) struct Grip {
    /// Direction de la roue et sa droite, à plat sur le sol.
    pub(super) ahead: Vec3,
    pub(super) right: Vec3,
    /// Vitesse du point de contact vers l'avant et vers la droite de la roue (m/s).
    pub(super) long: f32,
    pub(super) lat: f32,
    /// Vitesse à laquelle le glissement est rapporté (m/s).
    pub(super) base: f32,
    /// Glissement dans le sens de la roue, et tangente de la dérive.
    pub(super) ratio: f32,
    pub(super) angle: f32,
    /// Écart de la roue à la verticale (rad).
    pub(super) lean: f32,
}

impl Grip {
    pub(super) fn read(
        p: &RealCarParams,
        c: &Corner,
        body: &Body,
        normal: Vec3,
        slide: Vec3,
        wheel: f32,
    ) -> Self {
        let heading = body.q * c.heading;
        let ahead = (heading - normal * heading.dot(normal)).normalize_or(heading);
        let right = ahead.cross(normal);
        let (long, lat) = (slide.dot(ahead), slide.dot(right));
        let base = long.abs().max(SLIP_SPEED);
        let up = body.q * Vec3::Y;
        Self {
            ahead,
            right,
            long,
            lat,
            base,
            ratio: (wheel * p.wheel_radius - long) / base,
            angle: lat / base,
            lean: up.dot(right) * (1.0 - p.camber_gain) - c.camber,
        }
    }
}

/// Effort d'un pneu gardé entre deux pas de sa roue, rapporté à sa charge : quand la charge
/// varie, l'effort la suit et ne dépasse jamais l'adhérence.
#[derive(Clone, Copy, Default)]
pub(super) struct Held {
    push: Vec3,
    load: f32,
}

impl Held {
    pub(super) fn new(load: f32, push: Vec3) -> Self {
        Self { push, load }
    }

    pub(super) fn at(&self, load: f32) -> Vec3 {
        if self.load == load {
            self.push
        } else if self.load > 0.0 {
            self.push * (load / self.load)
        } else {
            Vec3::ZERO
        }
    }
}

/// Ce que le moteur donne aux roues pendant un de ses pas.
#[derive(Clone, Copy, Default)]
pub(super) struct Motor {
    /// Couple à la sortie du pont (N·m).
    pub(super) torque: f32,
    /// Inertie du moteur ramenée aux roues (kg·m²), embrayage fermé.
    pub(super) carried: f32,
    /// Travail fourni (J).
    pub(super) work: f32,
}

impl Motor {
    /// Moteur : embrayé, il suit les roues ; au démarrage, l'embrayage patine.
    pub(super) fn turn(
        p: &RealCarParams,
        car: &mut CarState,
        corners: &[Corner; WHEELS],
        ratio: f32,
        (gas, health): (f32, f32),
        powered: bool,
        (time, h): (f32, f32),
    ) -> Self {
        let driven: f32 = corners
            .iter()
            .zip(car.wheel_speed)
            .map(|(c, wheel)| wheel * c.drive)
            .sum();
        let wheel_rpm = driven * ratio * RPM;
        let launch = if p.electric > 0.5 {
            0.0
        } else if car.asked == ENGINE_CUT {
            // Contact coupé : le moteur s'arrête en un instant.
            (car.rpm - 2500.0 * h).max(0.0)
        } else if car.gear == 0 {
            p.idle_rpm + car.gas * (0.92 * p.redline_rpm - p.idle_rpm).max(0.0)
        } else {
            p.idle_rpm + car.gas * (p.launch_rpm() - p.idle_rpm).max(0.0)
        };
        let slipping = wheel_rpm < launch;
        if p.flywheel > 0.5 && !slipping && car.gear != 0 && car.shift != 0.0 {
            let gas = if powered { gas * health } else { 0.0 };
            let left = car.shift - time;
            return Self::spin_down(p, car, (ratio, wheel_rpm), gas, left, h);
        }
        car.rpm = wheel_rpm.max(launch).min(p.redline_rpm * 1.05);
        let mut torque = if powered && car.shift <= 0.0 {
            car.gas * gas * full_torque(p, car.rpm) * health
        } else {
            0.0
        };
        let work = torque * car.rpm / RPM * h;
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
        Self {
            torque,
            carried,
            work,
        }
    }
}

/// Embrayage pendant un passage de rapport, en part de sa durée : ouvert jusqu'à la première,
/// refermé en entier à la seconde (relevé sur la fiche 17 : 0,2 s puis 0,4 s sur 0,47 s).
const CLUTCH: [f32; 2] = [0.43, 0.85];

/// Part du régime maximal au-delà de laquelle les frottements d'un moteur débrayé ne montent plus
/// (fiche 17 : 48 N·m à 4 700 tr/min, 47 à 6 300).
const FLAT_DRAG: f32 = 0.65;

impl Motor {
    /// Passage de rapport d'un moteur qui garde son élan : gaz coupés, il ralentit seul ;
    /// l'embrayage qui se referme donne cet élan aux roues, puis le moteur reprend. `left` : temps
    /// qui reste au passage (s).
    fn spin_down(
        p: &RealCarParams,
        car: &mut CarState,
        (ratio, wheel_rpm): (f32, f32),
        gas: f32,
        left: f32,
        h: f32,
    ) -> Self {
        let cut = left > 0.0;
        let pull = if cut {
            -p.engine_brake * (car.rpm / p.redline_rpm).min(FLAT_DRAG)
        } else {
            car.gas * gas * full_torque(p, car.rpm)
        };
        let done = 1.0 - left.max(0.0) / p.shift_time.max(1e-3);
        let closed = ((done - CLUTCH[0]) / (CLUTCH[1] - CLUTCH[0])).clamp(0.0, 1.0);
        let push = p.clutch_torque * closed;
        car.rpm += (pull - push) / p.engine_inertia.max(0.01) * RPM * h;
        let synced = car.rpm <= wheel_rpm;
        car.rpm = car.rpm.max(wheel_rpm);
        if synced && !cut {
            car.shift = 0.0;
        }
        Self {
            torque: if synced {
                0.0
            } else {
                push * ratio * p.driveline_efficiency
            },
            carried: if synced && closed > 0.0 {
                p.engine_inertia * ratio * ratio
            } else {
                0.0
            },
            work: pull.max(0.0) * car.rpm / RPM * h,
        }
    }
}

/// Cadence la plus fine pour un pas de `dt` secondes.
pub(super) fn finest(dt: f32) -> Rhythm {
    Rhythm::of(FINE, dt, Rhythm(10))
}

/// Cadence de chaque roue. Une roue qui tape une bosse ou sa butée, bloque ou glisse se calcule à
/// petits pas ; une roue qui roule droit, à grands pas. Rien d'autre que l'état de la voiture et le
/// sol n'entre ici : le conducteur, qui prédit, choisit les mêmes pas que le serveur.
pub(super) fn paces(
    p: &RealCarParams,
    corners: &[Corner; WHEELS],
    body: &Body,
    normal: Vec3,
    car: &CarState,
    dt: f32,
) -> [Rhythm; WHEELS] {
    let far = stretch(dt);
    let limit = Rhythm::of(FINE * far, dt, finest(dt));
    let up = body.q * Vec3::Y;
    if up.y < 0.9 {
        // Couchée ou sur le toit : la caisse touche par des coins raides.
        return [limit; WHEELS];
    }
    let hang = suspension(p, corners, body, car, 0.0);
    let omega = body.q * body.spin;
    let mut out: [Rhythm; WHEELS] = std::array::from_fn(|i| {
        let c = &corners[i];
        let mut step = CALM * far;
        // Bosse, ou butée atteinte pendant le pas.
        let end = hang.squash[i] + hang.rate[i].max(0.0) * dt;
        if !c.road.is_smooth() || end > p.suspension_travel || hang.rate[i].abs() > 0.5 {
            step = FINE * far;
        } else if hang.load[i] > 0.0 {
            let slide = body.velocity + omega.cross(hang.arm[i] + up * hang.squash[i].max(0.0));
            let g = Grip::read(p, c, body, normal, slide, car.wheel_speed[i]);
            // Temps que met le pneu à redresser la voiture : plus court, le calcul oscille.
            let settle = c.tyre.peak_angle * g.base / (1.5 * c.tyre.mu * GRAVITY);
            step = step.min(0.5 * settle * far.sqrt());
            let (x, y) = (g.ratio / c.tyre.peak_ratio, g.angle / c.tyre.peak_angle);
            if x * x + y * y > 1.0 {
                step = step.min(SLIDING * far);
            }
        }
        Rhythm::of(step, dt, limit)
    });
    // Un même moteur, un même essieu : les roues motrices vont ensemble, finement quand
    // l'embrayage se referme.
    let shifting = p.flywheel > 0.5 && car.shift != 0.0;
    let driven = (0..WHEELS)
        .filter(|i| corners[*i].drive > 0.0)
        .map(|i| out[i])
        .max()
        .unwrap_or_default()
        .max(if shifting { limit } else { Rhythm(0) });
    for (i, r) in out.iter_mut().enumerate() {
        if corners[i].drive > 0.0 {
            *r = driven;
        }
    }
    out
}

/// Ce que fait une roue à un instant donné.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct WheelReading {
    /// Charge sur le sol (N) ; 0 : la roue a décollé.
    pub load: f32,
    /// Charge de cette roue, voiture arrêtée sur sol plat (N).
    pub rest: f32,
    /// Débattement (m) depuis la position de repos, positif quand le ressort s'écrase.
    pub travel: f32,
    /// Dérive (rad) : angle entre la roue et la route qu'elle suit, positif vers la droite.
    pub slip_angle: f32,
    /// Glissement dans le sens de la roue : 0 elle roule, −1 bloquée, positif elle patine.
    pub slip_ratio: f32,
    /// Vitesse de rotation (rad/s).
    pub spin: f32,
    /// Braquage (rad), positif à gauche.
    pub steer: f32,
    /// Part de l'adhérence utilisée (1 = la limite).
    pub used: f32,
    /// Point de contact au sol (repère du sol lu).
    pub contact: Vec3,
}

/// Lit les quatre roues de la voiture `s`. Tout se déduit de son état : rien n'est gardé, rien ne
/// passe sur le réseau, et rien n'est calculé tant que personne ne regarde.
#[must_use]
pub fn readings(
    p: &RealCarParams,
    s: &VehicleState,
    ground: &dyn Ground,
    dt: f32,
) -> [WheelReading; WHEELS] {
    let q = Quat::from_euler(EulerRot::YXZ, s.yaw, s.pitch, s.roll);
    let cg = center(p);
    let spin = Vec3::new(s.car.pitch_rate, s.yaw_rate, s.car.roll_rate);
    let body = Body {
        q,
        com: s.position + q * cg,
        velocity: s.velocity + (q * spin).cross(q * cg),
        spin,
    };
    let (mut corners, _) = corners(p, s, q, ground, dt);
    for (i, c) in corners.iter_mut().enumerate() {
        c.point(p, i, s.steer, s.car.damage);
    }
    let hang = suspension(p, &corners, &body, &s.car, 0.0);
    let normal = ground.normal(s.position.x, s.position.z);
    let up = q * Vec3::Y;
    // Le carburant à bord enfonce un peu les ressorts : c'est cette voiture-là qui est au repos.
    let full = current_mass(p, &s.car) / p.mass;
    std::array::from_fn(|i| {
        let c = &corners[i];
        let arm = hang.arm[i] + up * hang.squash[i].max(0.0);
        let slide = body.velocity + (q * spin).cross(arm);
        let wheel = s.car.wheel_speed[i];
        let g = Grip::read(p, c, &body, normal, slide, wheel);
        let used = (g.ratio / c.tyre.peak_ratio).hypot(g.angle / c.tyre.peak_angle);
        let touches = hang.load[i] > 0.0;
        WheelReading {
            load: hang.load[i],
            rest: c.rest * full,
            travel: hang.squash[i] - c.rest * (full - 1.0) / c.stiff,
            slip_angle: if touches { g.angle.atan() } else { 0.0 },
            slip_ratio: if touches { g.ratio } else { 0.0 },
            spin: wheel,
            steer: c.steer,
            used: if touches { used } else { 0.0 },
            contact: body.com + arm,
        }
    })
}
