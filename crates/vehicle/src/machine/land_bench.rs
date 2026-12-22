//! Banc des engins terrestres : inclinaison d'un deux-roues, oscillation d'une remorque,
//! arrêt d'un train, pivot d'une chenille, levage et basculement d'un bras.

use std::sync::Arc;

use glam::Vec3;

use super::bench::{Notes, Rig, TICK, thin};
use super::{Built, Element, Machine};
use crate::controls::{BUTTON_HANDBRAKE, BUTTON_THROTTLE_UP, drive_input};
use crate::land::arm::{ArmState, MAX_LINKS, Resistance};
use crate::land::bike::{BikeInput, BikeParams, BikeState, balance_lean, step as bike_step};
use crate::land::rail::{Rail, RailTrack};
use crate::land::trailer::{Tower, critical_speed};
use crate::land::train::Train;
use crate::land::{drive, tracks};
use crate::physics::{GRAVITY, wrap_angle};
use crate::real::RealCarParams;
use crate::state::VehicleState;

/// Longueur de la voie d'essai (m).
const LINE: f32 = 16_000.0;

/// Voie droite du banc.
pub(super) fn line() -> Vec<Arc<Rail>> {
    let ends = vec![Vec3::Z * 1500.0, Vec3::NEG_Z * (LINE - 1500.0)];
    RailTrack::new(ends, false, 1.435)
        .map(|t| vec![Arc::new(Rail::new(&t))])
        .unwrap_or_default()
}

/// Virage tenu à la vitesse `speed`, incliné de `ask` (−1 à 1) : gîte moyenne (rad), rayon
/// (m) et vitesse (m/s).
fn lean(rig: &Rig, s: VehicleState, speed: f32) -> (f32, f32, f32) {
    let mut s = s;
    // Il tient l'allure par petites touches de gaz.
    let keep = |s: &VehicleState, x: i8| rig.drive(s, i8::from(s.speed < speed), x, 0);
    for _ in 0..100 {
        s = keep(&s, 1);
    }
    let (mut sum, mut path, mut turned) = (0.0, 0.0, 0.0);
    let count = 100;
    for _ in 0..count {
        let was = s.velocity.x.atan2(s.velocity.z);
        s = keep(&s, 1);
        let now = s.velocity.x.atan2(s.velocity.z);
        turned += wrap_angle(now - was).abs();
        path += s.ground_speed() * TICK;
        sum += s.roll.abs();
    }
    (
        sum / count as f32,
        path / turned.max(1e-3),
        path / (count as f32 * TICK),
    )
}

/// Le cercle de référence : 30 m de rayon à 15 m/s, ou à la vitesse que le vélo tient.
fn circle(notes: &mut Notes, rig: &Rig, p: &BikeParams, top: f32) {
    const RADIUS: f32 = 30.0;
    let speed = 15f32
        .min(top * 0.7)
        .min((0.8 * p.grip * GRAVITY * RADIUS).sqrt());
    let mut s = BikeState::new(p, Vec3::ZERO, 0.0, speed);
    let (mut lean, mut trim) = (0.0, 0.0);
    let mut points = Vec::new();
    for k in 0..400 {
        let rate = (s.rotation * s.spin).y;
        trim += 0.4 * TICK * (speed / RADIUS - rate);
        let ask = BikeInput {
            lean: balance_lean(s.speed(), RADIUS) + trim,
            gas: (0.3 + (speed - s.speed())).clamp(0.0, 1.0),
            ..BikeInput::default()
        };
        s = bike_step(p, &s, &ask, &rig.ground, TICK);
        points.push([k as f32 * TICK, s.lean().to_degrees()]);
        if k >= 300 {
            lean += s.balance(p) / 100.0;
        }
    }
    notes.check(
        ("inclinaison sur un cercle de 30 m de rayon", "°"),
        lean.to_degrees(),
        (
            if speed < 15.0 {
                "atan(v² ÷ g R), du sol au centre de gravité, à la vitesse que le vélo tient"
            } else {
                "atan(v² ÷ g R) à 15 m/s, du sol au centre de gravité"
            },
            balance_lean(speed, RADIUS).to_degrees(),
        ),
        (0.947, 1.053),
    );
    notes.curve(
        "mise sur l'angle",
        ("temps (s)", "inclinaison (°)"),
        thin(points),
    );
}

pub(super) fn bike(notes: &mut Notes, rig: &Rig, b: &Built, p: &BikeParams) {
    let reach = |goal: f32| {
        let mut s = rig.start(None);
        for _ in 0..1200 {
            if s.speed >= goal {
                break;
            }
            s = rig.drive(&s, 1, 0, 0);
        }
        s
    };
    let top = rig.top();
    let speed = 15f32.min(top * 0.75);
    let s = reach(speed);
    let (tilt, radius, v) = lean(rig, s, speed);
    notes.check(
        ("inclinaison en virage", "°"),
        tilt.to_degrees(),
        (
            "atan(v² ÷ g R), rayon et vitesse mesurés",
            balance_lean(v, radius).to_degrees(),
        ),
        (0.93, 1.12),
    );
    circle(notes, rig, p, top);
    // Freinage des deux roues, limité par l'adhérence ou par le basculement avant.
    let from = reach(top.min(27.8) * 0.9);
    let (mut s, mut metres) = (from, 0.0);
    let mut points = vec![[0.0, s.speed * 3.6]];
    for _ in 0..600 {
        s = rig.drive(&s, -1, 0, 0);
        metres += s.speed.max(0.0) * TICK;
        points.push([metres, s.speed * 3.6]);
        if s.speed < 0.5 {
            break;
        }
    }
    let brakes = (p.brakes[0] + p.brakes[1]) / p.total_mass();
    let most = (p.grip * GRAVITY).min(p.stoppie_deceleration()).min(brakes);
    notes.check(
        ("distance de freinage", "m"),
        metres,
        (
            "v² ÷ 2 a, a limitée par les pneus et le basculement",
            from.speed.powi(2) / (2.0 * most),
        ),
        (0.8, 1.6),
    );
    notes.curve("freinage", ("distance (m)", "vitesse (km/h)"), thin(points));
    // Roue avant décollée : accélération où le poids quitte la roue avant.
    let law = p.wheelie_acceleration();
    let mut free = *p;
    free.wheelie_control = false;
    free.power = free.power.max(1e6);
    let lifts = |a: f32| {
        let mut p = free;
        p.thrust = a * p.total_mass();
        let mut s = drive::bike_state(b, &rig.start(None));
        let mut most = 0.0f32;
        for _ in 0..24 {
            let ask = BikeInput {
                gas: 1.0,
                ..Default::default()
            };
            s = bike_step(&p, &s, &ask, &rig.ground, TICK);
            most = most.max(s.pitch());
        }
        most > 0.17
    };
    if law < p.grip * GRAVITY {
        let (mut low, mut high) = (0.3 * law, 2.0 * law);
        for _ in 0..8 {
            let middle = 0.5 * (low + high);
            if lifts(middle) {
                high = middle;
            } else {
                low = middle;
            }
        }
        notes.check(
            ("accélération qui lève la roue avant", "m/s²"),
            high,
            (
                "g × distance à l'essieu arrière ÷ hauteur, moins si la suspension s'écrase",
                law,
            ),
            (0.65, 1.25),
        );
    }
}

/// Remorque : vitesse où l'oscillation cesse de s'amortir.
pub(super) fn towing(notes: &mut Notes, rig: &Rig, b: &Built, p: &RealCarParams) {
    let Some(first) = b.land.trailers.first() else {
        return;
    };
    notes.check(
        ("poids de la remorque sur l'attelage", "%"),
        first.nose_weight() * 100.0,
        if first.saddle {
            ("un quart à un tiers sur une sellette", 30.0)
        } else {
            ("5 à 15 % du poids de la remorque", 10.0)
        },
        (0.4, 1.8),
    );
    // Secousse en ligne droite, puis dernière oscillation comparée à la première.
    let rest = rig.start(None);
    let swing = |speed: f32, log: &mut Vec<[f32; 2]>| {
        let mut s = rest;
        s.velocity = Vec3::NEG_Z * speed;
        s.speed = speed;
        s.car.wheel_speed = s.car.wheel_speed.map(|_| speed / p.wheel_radius);
        for t in &mut s.land.tows {
            t.spin.x = 0.0;
        }
        s.land.tows[0].turn.x = 0.05;
        let (mut early, mut late) = (0.0f32, 0.0f32);
        for i in 0..200 {
            s = rig.drive(&s, i8::from(s.speed < speed), 0, 0);
            let angle = s.land.tows[0].turn.x.abs();
            log.push([i as f32 * TICK, s.land.tows[0].turn.x.to_degrees()]);
            if (30..80).contains(&i) {
                early = early.max(angle);
            } else if i >= 150 {
                late = late.max(angle);
            }
        }
        late > early
    };
    let law = critical_speed(&Tower::of_car(p, b.land.hook), first, 70.0);
    let limit = p.top_speed().min(60.0);
    let mut log = Vec::new();
    if let Some(law) = law.filter(|v| *v < limit && b.land.trailers.len() == 1) {
        let (mut low, mut high) = (0.4 * law, (1.7 * law).min(limit * 1.2));
        for _ in 0..6 {
            let middle = 0.5 * (low + high);
            if swing(middle, &mut Vec::new()) {
                high = middle;
            } else {
                low = middle;
            }
        }
        swing(high, &mut log);
        notes.check(
            ("vitesse où la remorque se met à osciller", "km/h"),
            0.5 * (low + high) * 3.6,
            ("amortissement nul du modèle linéaire", law * 3.6),
            (0.75, 1.3),
        );
    } else {
        let v = limit.min(25.0);
        let grows = swing(v, &mut log);
        notes.check(
            ("remorque stable à sa vitesse de route", "km/h"),
            if grows { 0.0 } else { v * 3.6 },
            ("aucune oscillation entretenue", v * 3.6),
            (1.0, 1.0),
        );
    }
    notes.curve(
        "oscillation de la remorque",
        ("temps (s)", "angle (°)"),
        thin(log),
    );
}

pub(super) fn train(notes: &mut Notes, rig: &Rig, t: &Train, kmh: f32) {
    let goal = if kmh > 0.0 { kmh } else { 80.0 } / 3.6;
    let goal = goal.min(rig.top() * 0.9);
    let mut s = rig.start(None);
    let mut gain = vec![[0.0, 0.0]];
    let mut time = 0.0;
    while s.speed < goal && time < 900.0 {
        s = rig.drive(&s, 1, 0, 0);
        time += TICK;
        gain.push([time, s.speed * 3.6]);
    }
    let from = s.speed;
    let (mut metres, mut points) = (0.0, vec![[0.0, from * 3.6]]);
    for _ in 0..6000 {
        s = rig.drive(&s, -1, 0, BUTTON_HANDBRAKE);
        metres += s.speed.max(0.0) * TICK;
        points.push([metres, s.speed * 3.6]);
        if s.speed < 0.05 {
            break;
        }
    }
    notes.check(
        ("distance d'arrêt", "m"),
        metres,
        (
            "montée du frein puis v² ÷ 2 a, résistances comprises",
            t.stopping_distance(from),
        ),
        (0.9, 1.1),
    );
    let mass = t.mass();
    let head = t.cars.iter().map(|c| c.mass * c.driven).sum::<f32>();
    let grip = crate::land::train::adhesion(0.0) * head * GRAVITY;
    let power: f32 = t.cars.iter().map(|c| c.power).sum();
    notes.check(
        ("durée jusqu'à la vitesse d'essai", "s"),
        time,
        (
            "m v ÷ adhérence ou m v² ÷ 2 P, au mieux",
            (mass * from / grip.max(1.0)).max(0.5 * mass * from * from / power.max(1.0)),
        ),
        (0.95, 2.6),
    );
    notes.curve("accélération", ("temps (s)", "vitesse (km/h)"), thin(gain));
    notes.curve("freinage", ("distance (m)", "vitesse (km/h)"), thin(points));
}

pub(super) fn crawler(notes: &mut Notes, rig: &Rig, m: &Machine) {
    let Some((apart, track)) = m.elements.iter().find_map(|(at, _, e)| match e {
        Element::Track(t) => Some((at.x.abs() * 2.0, *t)),
        _ => None,
    }) else {
        return;
    };
    let start = rig.start(None);
    let run = rig.run(start, 12.0, (1, 0, 0), |_, _| {});
    notes.check(
        ("vitesse maximale", "km/h"),
        run.speed * 3.6,
        ("vitesse des bandes", track.top * 3.6),
        (0.85, 1.05),
    );
    let mut turned = 0.0;
    let warm = rig.run(start, 3.0, (0, 1, 0), |_, _| {});
    let mut was = warm.yaw;
    rig.run(warm, 6.0, (0, 1, 0), |_, s| {
        turned += wrap_angle(s.yaw - was).abs();
        was = s.yaw;
    });
    let ask = (2.0 * track.top / apart.max(0.5)).min(0.6);
    let bands = tracks::belts(0.0, ask, apart, track.top);
    notes.check(
        ("pivot sur place", "°/s"),
        (turned / 6.0).to_degrees(),
        (
            "écart de vitesse des bandes ÷ voie, moins le ripage",
            ((bands[1] - bands[0]) / apart).to_degrees(),
        ),
        (0.5, 1.02),
    );
    let mass = m.mass;
    notes.check(
        ("pression au sol", "kPa"),
        track.ground_pressure(mass) / 1000.0,
        ("20 à 100 kPa pour un engin à chenilles", 50.0),
        (0.3, 2.0),
    );
}

pub(super) fn arm(notes: &mut Notes, rig: &Rig, b: &Built, m: &Machine) {
    let Some(arm) = &b.land.arm else { return };
    if arm.links.is_empty() {
        return;
    }
    let mut rest = rig.start(None);
    rest.land.arm = ArmState::default();
    let law = arm.lift_limit(&rest.land.arm);
    // Vérins seuls : ce que le premier segment lève encore.
    let raise = |payload: f32| {
        let s = ArmState {
            payload,
            ..rest.land.arm
        };
        let mut ask = [0.0; MAX_LINKS + 1];
        (0..arm.links.len()).all(|i| {
            ask.fill(0.0);
            // Dans le sens où le poids s'oppose au mouvement.
            let need = arm.needed(&s, i, Vec3::NEG_Y);
            ask[i + 1] = if need < 0.0 { -1.0 } else { 1.0 };
            let n = arm.step(&s, &ask, Vec3::NEG_Y, Resistance::default(), m.power, TICK);
            (n.links[i] - s.links[i]).abs() > 1e-6
                || arm.links[i].range[usize::from(need > 0.0)].abs() < 1e-3
        })
    };
    let (mut low, mut high) = (0.0, law.max(100.0) * 3.0);
    for _ in 0..14 {
        let middle = 0.5 * (low + high);
        if raise(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    notes.check(
        ("charge levée par les vérins", "kg"),
        low,
        ("pression × surface × levier ÷ (g × portée)", law),
        (0.9, 1.1),
    );
    // Charge au bout du bras qui fait basculer l'engin autour de son appui avant.
    let edge = m
        .elements
        .iter()
        .filter_map(|(at, _, e)| match e {
            Element::Wheel(_) => Some(at.z),
            Element::Track(t) => Some(at.z + t.roller(0)),
            _ => None,
        })
        .fold(0.0, f32::min);
    // Bras levé : le bout ne doit pas toucher le sol et retenir l'engin.
    let mut reach = 0.0;
    let mut clear = false;
    while !clear {
        let tip = arm.tip(&rest.land.arm).unwrap_or_default();
        reach = edge - (tip.z - m.cg.z);
        clear = rest.position.y + tip.y > 0.2 + 0.25 * reach.max(0.0);
        let next = rest.land.arm.links[0] + 0.05;
        if next > arm.links[0].range[1] {
            break;
        }
        if !clear {
            rest.land.arm.links[0] = next;
        }
    }
    let tips = |payload: f32| {
        let mut s = rest;
        // La charge vient peu à peu : posée d'un coup, elle pèserait double un instant.
        for i in 0..140 {
            s.land.arm.payload = payload * (i as f32 / 80.0).min(1.0);
            s = rig.drive(&s, 0, 0, 0);
            if s.pitch < rest.pitch - 0.2 {
                return true;
            }
        }
        false
    };
    // Le bras a pu bouger : le centre de gravité aussi.
    let shift: f32 = arm
        .weights(&rest.land.arm)
        .iter()
        .map(|(a, b, w)| (b.z - a.z) * w)
        .sum();
    let load = (m.mass * -edge + shift) / reach.max(0.1);
    if clear && reach > 0.1 {
        let (mut low, mut high) = (0.3 * load, 2.5 * load);
        for _ in 0..7 {
            let middle = 0.5 * (low + high);
            if tips(middle) {
                high = middle;
            } else {
                low = middle;
            }
        }
        notes.check(
            ("charge de basculement", "kg"),
            0.5 * (low + high),
            ("masse × distance à l'appui ÷ porte-à-faux", load),
            (0.75, 1.25),
        );
    }
    // Le bras bouge au clavier, frein à main serré.
    rest.land.arm = ArmState::default();
    let up = crate::physics::step(
        &rig.params,
        &rest,
        drive_input(1, 0, BUTTON_HANDBRAKE | BUTTON_THROTTLE_UP),
        &rig.ground,
        TICK,
    );
    let link = &arm.links[0];
    notes.check(
        ("vitesse du premier segment", "°/s"),
        (up.land.arm.links[0] / TICK).to_degrees(),
        (
            "débit ÷ surface du piston ÷ levier",
            link.rate().to_degrees(),
        ),
        (0.3, 1.05),
    );
}
