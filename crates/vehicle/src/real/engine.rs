//! Moteur et boîte de vitesses.

use crate::mechanics::{STOPPED, usable};

use super::params::RealCarParams;
use super::state::{CarState, ENGINE_CUT, NEUTRAL};

/// Tours par minute pour un radian par seconde.
pub const RPM: f32 = 9.549_297;
/// Masse d'un litre de carburant (kg).
pub const FUEL_DENSITY: f32 = 0.745;

/// Passage progressif de `a` à `b` quand `x` va de `from` à `to`.
fn ease(x: f32, from: f32, to: f32, a: f32, b: f32) -> f32 {
    let t = ((x - from) / (to - from).max(1.0)).clamp(0.0, 1.0);
    a + (b - a) * t * t * (3.0 - 2.0 * t)
}

/// Couple pleins gaz (N·m) au régime `rpm`. Thermique : monte jusqu'au couple maximal,
/// puis passe par la puissance maximale. Électrique : couple constant, puis puissance
/// constante.
#[must_use]
pub fn full_torque(p: &RealCarParams, rpm: f32) -> f32 {
    let watts = p.power_kw * 1000.0;
    if rpm >= p.redline_rpm {
        return 0.0;
    }
    if p.electric > 0.5 {
        return p.torque_nm.min(watts * RPM / rpm.max(1.0));
    }
    let at_power = (watts * RPM / p.power_rpm).min(p.torque_nm);
    if rpm < p.torque_rpm {
        ease(
            rpm,
            p.idle_rpm,
            p.torque_rpm,
            p.torque_idle * p.torque_nm,
            p.torque_nm,
        )
    } else if rpm < p.power_rpm {
        ease(rpm, p.torque_rpm, p.power_rpm, p.torque_nm, at_power)
    } else {
        // Au-delà, la puissance baisse jusqu'à la zone rouge.
        let power = ease(rpm, p.power_rpm, p.redline_rpm, 1.0, 0.85);
        at_power * power * p.power_rpm / rpm
    }
}

/// Rapports avant, du premier au dernier (0 = rapport absent).
#[must_use]
pub fn gears(p: &RealCarParams) -> [f32; 8] {
    [
        p.gear_1, p.gear_2, p.gear_3, p.gear_4, p.gear_5, p.gear_6, p.gear_7, p.gear_8,
    ]
}

/// Nombre de rapports avant.
#[must_use]
pub fn gear_count(p: &RealCarParams) -> i8 {
    let n = gears(p).iter().take_while(|g| **g > 0.0).count();
    i8::try_from(n).unwrap_or(1).max(1)
}

/// Démultiplication totale du rapport `gear` (négative en marche arrière,
/// nulle au point mort).
#[must_use]
pub fn total_ratio(p: &RealCarParams, gear: i8) -> f32 {
    if gear < 0 {
        return -p.reverse_gear * p.final_drive;
    }
    if gear == 0 {
        return 0.0;
    }
    let index = usize::try_from(gear.clamp(1, gear_count(p)) - 1).unwrap_or(0);
    gears(p)[index] * p.final_drive
}

/// Régime probable (tr/min) à `speed` (m/s), sans connaître le rapport engagé : celui d'une
/// conduite normale. Pour le compte-tours d'une voiture dont on ne reçoit que la place.
#[must_use]
pub fn likely_rpm(p: &RealCarParams, speed: f32) -> f32 {
    rpm_at(p, speed, likely_gear(p, speed))
        .max(p.idle_rpm)
        .min(p.redline_rpm)
}

/// Rapport probable d'une conduite normale à `speed` (m/s).
#[must_use]
pub fn likely_gear(p: &RealCarParams, speed: f32) -> i8 {
    let up = p.idle_rpm + (p.redline_rpm - p.idle_rpm) * 0.62;
    let last = gear_count(p);
    (1..last)
        .find(|g| rpm_at(p, speed, *g) < up)
        .unwrap_or(last)
}

/// Régime (tr/min) du moteur embrayé sur `gear` à `speed` (m/s).
fn rpm_at(p: &RealCarParams, speed: f32, gear: i8) -> f32 {
    speed.abs() / p.wheel_radius.max(0.05) * total_ratio(p, gear).abs() * RPM
}

/// Rapport que la boîte manuelle accepte : celui demandé, sauf s'il ferait exploser le moteur ou
/// s'il part à l'opposé du mouvement.
fn accepted(p: &RealCarParams, car: &CarState, forward: f32) -> i8 {
    let wanted = match car.asked {
        NEUTRAL | ENGINE_CUT => return 0,
        n => usable(p, car.health, n),
    };
    let against = if wanted < 0 {
        forward > 1.5
    } else {
        forward < -1.5
    };
    let too_fast = rpm_at(p, forward, wanted) > p.redline_rpm * 1.05;
    // Le rapport déjà engagé reste, même en descente.
    if wanted != car.gear && (against || too_fast) {
        car.gear
    } else {
        wanted
    }
}

/// Temps qui reste au passage de rapport après `dt` secondes. Négatif : l'embrayage se referme.
fn elapse(p: &RealCarParams, shift: f32, dt: f32) -> f32 {
    let left = shift - dt;
    match (left > 0.0, p.flywheel > 0.5) {
        (true, _) => left,
        (false, true) => -1.0,
        (false, false) => 0.0,
    }
}

/// Le moteur ne tourne pas encore seul : la boîte reste au point mort, le temps du démarreur.
/// Une voiture posée dans le monde a déjà un rapport engagé, moteur en marche.
fn is_starting(p: &RealCarParams, car: &CarState) -> bool {
    p.electric < 0.5 && (car.health.has(STOPPED) || car.gear == 0 && car.rpm < 0.85 * p.idle_rpm)
}

/// Boîte manuelle : engage le rapport demandé, le temps d'un débrayage.
pub fn shift_by_hand(p: &RealCarParams, car: &mut CarState, forward: f32, dt: f32) {
    if is_starting(p, car) && !matches!(car.asked, NEUTRAL | ENGINE_CUT) {
        car.gear = 0;
        return;
    }
    if car.shift > 0.0 {
        car.shift = elapse(p, car.shift, dt);
        return;
    }
    let gear = accepted(p, car, forward);
    if gear != car.gear {
        // Passer au point mort ne demande pas d'attendre.
        car.shift = if gear == 0 { 0.0 } else { p.shift_time };
        car.gear = gear;
    }
}

/// Boîte automatique : choisit le rapport d'après la vitesse de la voiture (pas des roues :
/// un patinage ne fait pas passer la vitesse) et la pédale.
pub fn shift(p: &RealCarParams, car: &mut CarState, speed: f32, reverse: bool, dt: f32) {
    // Un conducteur pressé le reste quelques secondes : relâcher un instant ne fait pas
    // passer la vitesse.
    let rate = if car.gas > car.haste { 4.0 } else { 0.3 };
    car.haste += (car.gas - car.haste).clamp(-rate * dt, rate * dt);
    if car.shift > 0.0 {
        car.shift = elapse(p, car.shift, dt);
        return;
    }
    if is_starting(p, car) {
        car.gear = 0;
        return;
    }
    let old = car.gear;
    if reverse {
        car.gear = -1;
    } else if car.gear < 1 {
        car.gear = 1;
    } else {
        let rpm = |gear: i8| speed.max(0.0) / p.wheel_radius * total_ratio(p, gear).abs() * RPM;
        // Pied au plancher : jusqu'à la zone rouge ; conduite douce : tôt.
        let up = p.idle_rpm + (p.redline_rpm * 0.96 - p.idle_rpm) * (0.45 + 0.55 * car.haste);
        if car.gear < gear_count(p) && rpm(car.gear) > up {
            car.gear += 1;
        } else if car.gear > 1 && rpm(car.gear - 1) < 0.75 * up {
            car.gear -= 1;
        }
        // Un rapport démonté se saute ; sans aucun plus petit, le suivant fait l'affaire.
        let way = if car.gear < old { -1 } else { 1 };
        while car.health.is_missing(car.gear) {
            let next = car.gear + way;
            if !(1..=gear_count(p)).contains(&next) {
                car.gear = (1..=gear_count(p))
                    .find(|g| !car.health.is_missing(*g))
                    .unwrap_or(0);
                break;
            }
            car.gear = next;
        }
    }
    if car.gear != old {
        car.shift = p.shift_time;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_likely_engine_speed_stays_on_the_dial() {
        let p = RealCarParams::default();
        assert_eq!(likely_rpm(&p, 0.0), p.idle_rpm);
        for kmh in 1..=250 {
            let rpm = likely_rpm(&p, kmh as f32 / 3.6);
            assert!((p.idle_rpm..=p.redline_rpm).contains(&rpm), "{kmh} : {rpm}");
        }
        assert!(likely_rpm(&p, 5.0) > p.idle_rpm * 1.2);
    }

    #[test]
    fn the_torque_curve_goes_through_its_two_peaks() {
        let p = RealCarParams::default();
        assert!((full_torque(&p, p.torque_rpm) - p.torque_nm).abs() < 1e-2);
        let watts = full_torque(&p, p.power_rpm) * p.power_rpm / RPM;
        assert!((watts - p.power_kw * 1000.0).abs() < 10.0, "{watts}");
        for i in 0..70 {
            let rpm = 100.0 * i as f32;
            let t = full_torque(&p, rpm);
            assert!(t * rpm / RPM <= p.power_kw * 1010.0, "{rpm} : {t}");
        }
        assert_eq!(full_torque(&p, p.redline_rpm + 1.0), 0.0);
        let e = RealCarParams::preset("electrique").unwrap();
        assert_eq!(full_torque(&e, 0.0), e.torque_nm);
        assert!((full_torque(&e, 10_000.0) * 10_000.0 / RPM - e.power_kw * 1000.0).abs() < 5.0);
    }

    #[test]
    fn a_manual_gearbox_obeys_unless_it_would_break_the_engine() {
        let p = RealCarParams::default();
        let mut car = CarState::default();
        let mut ask = |asked: i8, forward: f32| {
            car.asked = asked;
            car.rpm = p.idle_rpm;
            for _ in 0..40 {
                shift_by_hand(&p, &mut car, forward, 0.05);
            }
            car.gear
        };
        assert_eq!(ask(3, 0.0), 3);
        assert_eq!(ask(NEUTRAL, 20.0), 0);
        assert_eq!(ask(1, 45.0), 0, "la première à 160 km/h est refusée");
        assert_eq!(ask(5, 45.0), 5);
        assert_eq!(ask(-1, 45.0), 5);
        assert_eq!(ask(-1, 0.0), -1);
        assert_eq!(ask(8, 0.0), gear_count(&p));
        assert_eq!(ask(ENGINE_CUT, 0.0), 0);
        assert_eq!(total_ratio(&p, 0), 0.0);
    }

    #[test]
    fn the_gearbox_goes_up_and_down() {
        let p = RealCarParams::default();
        let mut car = CarState {
            gas: 1.0,
            ..CarState::default()
        };
        let mut top = 0;
        for i in 0..1000 {
            shift(&p, &mut car, i as f32 * 0.05, false, 0.05);
            top = top.max(car.gear);
        }
        assert!(top >= 4, "{top}");
        car.gas = 0.0;
        for i in (0..1000).rev() {
            shift(&p, &mut car, i as f32 * 0.05, false, 0.05);
        }
        assert_eq!(car.gear, 1);
        for _ in 0..20 {
            shift(&p, &mut car, 0.0, true, 0.05);
        }
        assert_eq!(car.gear, -1);
        assert!(total_ratio(&p, -1) < 0.0);
    }
}
