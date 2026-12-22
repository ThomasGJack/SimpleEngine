//! Vent sur les véhicules (phase 158) : loi de la traînée sur la surface de face et de côté.
//!
//! Le vent moyen du lieu est utilisé, abris et sources locales compris, sans les rafales : le
//! conducteur prédit son véhicule en avance sur le serveur, et une rafale lue à deux instants
//! différents ferait trembler l'image à chaque correction.

use glam::Vec3;

use crate::ground::Ground;
use crate::machine::Core;
use crate::params::VehicleParams;
use crate::physics::heading;
use crate::state::{FLAG_GROUNDED, VehicleState};

/// Moitié de la masse volumique de l'air (kg/m³).
const HALF_AIR: f32 = 0.6;
/// Adhérence d'un pneu, d'un sabot ou d'un train d'atterrissage (part du poids).
const GRIP: f32 = 0.7;
/// Sous cette vitesse (m/s), sans commande, freins et vitesse engagée tiennent le véhicule.
const PARKED: f32 = 0.5;

/// Traînée par kilogramme (1/m) de face et de côté : `½ ρ C A / m`.
fn exposure(params: &VehicleParams) -> (f32, f32) {
    let per = |drag_front: f32, drag_side: f32, mass: f32| {
        (HALF_AIR * drag_front / mass, HALF_AIR * drag_side / mass)
    };
    match params {
        // Caisse de 1,45 m de haut ; 165 kg par m² au sol, comme une berline.
        VehicleParams::Car(p) => per(
            0.32 * 1.25 * p.width,
            1.0 * 1.1 * p.length,
            165.0 * p.length * p.width,
        ),
        // La voiture réaliste sent déjà le vent pièce par pièce : reste sa part « arcade ».
        VehicleParams::RealCar(p) => {
            let (front, side) = per(p.drag_area, 0.85 * p.length * p.height, p.mass);
            let arcade = p.arcade.clamp(0.0, 1.0);
            (front * arcade, side * arcade)
        }
        VehicleParams::Built(b) => match &b.core {
            Core::Car(p) => exposure(&VehicleParams::RealCar(**p)),
            // Chaque pièce sent déjà le vent.
            Core::Machine(_) => (0.0, 0.0),
        },
        // Avec son conducteur.
        VehicleParams::Moto(p) => per(0.6 * p.width, 1.0 * 0.75 * p.length, 280.0),
        // Franc-bord d'un mètre ; la masse est celle de l'eau déplacée.
        VehicleParams::Boat(p) => per(
            0.8 * p.width,
            1.0 * p.length,
            500.0 * p.length * p.width * p.draft,
        ),
        VehicleParams::Horse(p) => per(0.9 * 0.6, 1.0 * 1.0 * p.length, 550.0),
        VehicleParams::Plane(p) => per(0.5, 0.8 * p.length, 1000.0),
    }
}

/// Ajoute à `next` l'effet du vent pendant `dt`, après le pas de conduite.
pub(crate) fn blow(
    params: &VehicleParams,
    next: &mut VehicleState,
    driven: bool,
    ground: &dyn Ground,
    dt: f32,
) {
    let wind = ground.wind(next.position + Vec3::Y);
    if wind.length_squared() < 0.01 || !wind.is_finite() {
        return;
    }
    let grounded = next.flags & FLAG_GROUNDED != 0;
    if matches!(params, VehicleParams::Plane(_)) && !grounded {
        // Un avion vole dans une masse d'air qui avance : sa vitesse propre ne change pas, sa
        // route au sol dérive.
        next.position += wind * dt;
        return;
    }
    let (front, side) = exposure(params);
    let (forward, right) = heading(next.yaw);
    // La conduite compte déjà la résistance de l'air immobile : seul l'écart s'ajoute.
    let relative = wind - next.velocity;
    let push = |axis: Vec3, k: f32| {
        k * (relative.length() * relative.dot(axis)
            + next.velocity.length() * next.velocity.dot(axis))
    };
    let (mut along, mut across) = (push(forward, front), push(right, side));
    if grounded && !matches!(params, VehicleParams::Boat(_)) {
        let held = GRIP * crate::physics::GRAVITY;
        let slack = |a: f32| (a.abs() - held).max(0.0).copysign(a);
        across = slack(across);
        if !driven && next.velocity.length() < PARKED {
            along = slack(along);
        }
    }
    next.velocity += (forward * along + right * across) * dt;
}
