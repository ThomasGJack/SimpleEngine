//! Tableau de bord d'une voiture : ce que montrent compteur et compte-tours. Les nombres
//! viennent de la conduite réaliste quand elle existe ; une voiture simple a un régime calculé
//! d'après sa vitesse.

use crate::params::{VehicleKind, VehicleParams};
use crate::state::VehicleState;

/// Ralenti et rupteur d'une voiture sans moteur simulé (tr/min).
const SIMPLE_IDLE: f32 = 800.0;
const SIMPLE_REDLINE: f32 = 6500.0;

/// Valeurs affichées.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dashboard {
    /// Vitesse au sol (km/h).
    pub speed: u32,
    /// Vitesse maximale du cadran (km/h), arrondie à la vingtaine du dessus.
    pub speed_max: u32,
    /// Régime (tr/min) ; 0 sans moteur à régime (bateau, cheval…).
    pub rpm: u32,
    /// Régime maximal du cadran (tr/min), arrondi au millier du dessus.
    pub rpm_max: u32,
    /// Début de la zone rouge (tr/min).
    pub rpm_red: u32,
    /// Rapport : « R », « N », « 1 », « 2 »… ; vide sans boîte de vitesses.
    pub gear: String,
}

/// Régime d'une voiture simple à `speed` (1 = moteur qui tourne doucement, sert aussi de hauteur
/// au son) : cinq vitesses qui se chevauchent.
#[must_use]
pub fn revs(speed: f32, top: f32) -> f32 {
    let (_, turn) = simple_gear(speed, top);
    0.85 + 1.75 * turn
}

/// Rapport (1 à 5) et part du régime (0 à 1) d'une voiture simple.
fn simple_gear(speed: f32, top: f32) -> (u8, f32) {
    let x = (speed.abs() / top.max(1.0)).clamp(0.0, 1.0) * 5.0;
    let gear = x.floor().min(4.0);
    let low = if gear == 0.0 { 0.0 } else { 0.42 };
    (gear as u8 + 1, low + (1.0 - low) * (x - gear))
}

impl Dashboard {
    /// Lit l'état `state` d'un véhicule de paramètres `params`.
    #[must_use]
    pub fn read(params: &VehicleParams, state: &VehicleState) -> Self {
        let top = params.top_speed();
        let speed = state.ground_speed();
        let mut out = Self {
            speed: (speed * 3.6).round() as u32,
            speed_max: ((top * 3.6 / 20.0).ceil() * 20.0).max(20.0) as u32,
            ..Self::default()
        };
        let engine = if let Some(car) = params.real_car() {
            let gear = match state.car.gear {
                i8::MIN..=-1 => "R".to_owned(),
                0 => "N".to_owned(),
                n => n.to_string(),
            };
            Some((state.car.rpm.max(car.idle_rpm), car.redline_rpm, gear))
        } else if matches!(params.kind(), VehicleKind::Car | VehicleKind::Moto) {
            let (gear, turn) = simple_gear(speed, top);
            let forward = state.rotation() * -glam::Vec3::Z;
            let backward = state.velocity.dot(forward) < -0.5;
            let rpm = SIMPLE_IDLE + (SIMPLE_REDLINE - SIMPLE_IDLE) * turn;
            let gear = if backward {
                "R".to_owned()
            } else {
                gear.to_string()
            };
            Some((rpm, SIMPLE_REDLINE, gear))
        } else {
            None
        };
        if let Some((rpm, redline, gear)) = engine {
            // À la dizaine : un nombre écrit à l'écran ne tremble pas.
            out.rpm = (rpm.max(0.0) / 10.0).round() as u32 * 10;
            out.rpm_max = (redline * 1.05 / 1000.0).ceil() as u32 * 1000;
            out.rpm_red = (redline * 0.92 / 100.0).round() as u32 * 100;
            out.gear = gear;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::real::RealCarParams;
    use glam::Vec3;

    #[test]
    fn a_real_car_shows_its_engine_and_gearbox() {
        let params = VehicleParams::RealCar(RealCarParams::default());
        let mut state = VehicleState::default();
        state.car.rpm = 4321.0;
        state.car.gear = 3;
        let board = Dashboard::read(&params, &state);
        assert_eq!((board.rpm, board.gear.as_str()), (4320, "3"));
        assert_eq!((board.rpm_max, board.rpm_red), (7000, 6000));
        state.car.gear = -1;
        assert_eq!(Dashboard::read(&params, &state).gear, "R");
    }

    #[test]
    fn a_simple_car_shifts_with_its_speed() {
        let params = VehicleParams::default_for(VehicleKind::Car);
        let top = params.top_speed();
        let at = |speed: f32| {
            let state = VehicleState {
                velocity: Vec3::new(0.0, 0.0, -speed),
                ..VehicleState::default()
            };
            Dashboard::read(&params, &state)
        };
        assert_eq!((at(0.0).rpm, at(0.0).gear.as_str()), (800, "1"));
        assert_eq!(at(top).gear, "5");
        assert!(at(top).rpm > at(top).rpm_red && at(top).speed <= at(top).speed_max);
        assert_eq!(at(-3.0).gear, "R");
        let horse = VehicleParams::default_for(VehicleKind::Horse);
        let board = Dashboard::read(&horse, &VehicleState::default());
        assert_eq!((board.rpm, board.gear.as_str()), (0, ""));
    }
}
