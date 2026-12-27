//! Pilote : traduit clavier ou manette en vitesses de rotation et en poussées voulues.

use glam::{EulerRot, Quat, Vec3};
use se_net::MoveInput;

use super::Machine;
use crate::controls::{
    BUTTON_HANDBRAKE, BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP, BUTTON_YAW_LEFT, BUTTON_YAW_RIGHT,
};
use crate::params::VehicleKind;
use crate::physics::GRAVITY;

/// Ce que le pilote demande.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Orders {
    /// Vitesse de rotation voulue (rad/s, repère du véhicule).
    pub turn: Vec3,
    /// Manche et palonnier bruts (−1 à 1), sans aide.
    pub stick: Vec3,
    /// Poussée vers l'avant (−1 à 1).
    pub gas: f32,
    /// Hisser (positif) ou affaler les voiles (−1 à 1).
    pub sheet: f32,
    /// Vitesse verticale voulue (m/s).
    pub climb: f32,
    /// Freins (0 à 1).
    pub brake: f32,
    /// Braquage des roues (−1 à 1, positif à gauche).
    pub steer: f32,
}

/// Situation vue par le pilote.
#[derive(Debug, Clone, Copy)]
pub(super) struct View {
    pub rotation: Quat,
    /// Vitesse dans le monde et dans le repère du véhicule (m/s).
    pub velocity: Vec3,
    pub local: Vec3,
    /// Commande de gaz mémorisée (0 à 1).
    pub throttle: f32,
    pub on_ground: bool,
    /// Hauteur au-dessus du sol (m).
    pub height: f32,
    /// Vitesse de décrochage, volets et givre compris (m/s).
    pub stall: f32,
    /// Vitesse du meilleur plané (m/s).
    pub glide: f32,
    /// Part de la puissance que donnent les moteurs.
    pub power: f32,
}

/// Vitesse d'avancement en autorotation, en part de la descente à la verticale, et hauteur de
/// l'arrondi (m par m²/s²). Mesurés de 0,8 à 6 tonnes : toucher sous 3 m/s.
const AUTOROTATION_SPEED: f32 = 1.4;
const FLARE_HEIGHT: f32 = 0.03;

/// Marge de vitesse que l'aide garde sur le décrochage en virage.
const TURN_MARGIN: f32 = 1.2;

/// Nez levé au décollage (rad) : environ 9°.
const TAKE_OFF_PITCH: f32 = 0.15;
/// Incidence que l'aide ne dépasse pas en vol (rad) : une aile courante décroche vers 15°.
const MOST_ATTACK: f32 = 0.2;

fn button(input: MoveInput, plus: u8, minus: u8) -> f32 {
    f32::from(i8::from(input.pressed(plus)) - i8::from(input.pressed(minus)))
}

/// Vitesse de rotation du véhicule qui donne ces variations d'angles.
fn rates(q: Quat, yaw: f32, pitch: f32, roll: f32) -> Vec3 {
    let (_, _, bank) = q.to_euler(EulerRot::YXZ);
    q.inverse() * Vec3::Y * yaw + Quat::from_rotation_z(-bank) * Vec3::X * pitch + Vec3::Z * roll
}

pub(super) fn orders(family: VehicleKind, m: &Machine, view: &View, input: MoveInput) -> Orders {
    let (x, y) = (f32::from(input.x), f32::from(input.y));
    let up = button(input, BUTTON_THROTTLE_UP, BUTTON_THROTTLE_DOWN);
    let rudder = button(input, BUTTON_YAW_LEFT, BUTTON_YAW_RIGHT);
    let (_, pitch, bank) = view.rotation.to_euler(EulerRot::YXZ);
    let ahead = -view.local.z;
    // Rappel vers une assiette, en radians par seconde.
    let hold = |target: f32, now: f32, limit: f32| ((target - now) * 2.5).clamp(-limit, limit);
    let mut o = Orders {
        stick: Vec3::new(y, rudder, -x),
        ..Orders::default()
    };
    match family {
        VehicleKind::Plane => {
            let speed = ahead.max(0.6 * view.stall).max(3.0);
            o.gas = view.throttle;
            o.stick.y = rudder;
            // Sans action sur le manche, l'aide garde l'altitude, puis l'inclinaison nulle.
            let level = (-view.velocity.y * 1.5 / speed).clamp(-0.25, 0.25);
            let slow = ahead < 1.15 * view.stall;
            // Près du décrochage, l'aide retient le manche et le palonnier, qui ferait partir
            // une aile.
            let slack = ((ahead / view.stall.max(1.0) - 1.15) / 0.5).clamp(0.0, 1.0);
            let pitch_rate = if view.on_ground && ahead < 1.05 * view.stall {
                hold(0.0, pitch, 0.3)
            } else if view.on_ground && y > 0.0 {
                // Au décollage, le nez se lève sans attendre, et reste sous l'angle où l'aile
                // décroche.
                hold(TAKE_OFF_PITCH, pitch, 0.3)
            } else if y > 0.0 && !slow {
                if pitch < 0.2 {
                    level + (0.35 - level) * slack
                } else {
                    hold(0.25, pitch, 0.3)
                }
            } else if y < 0.0 {
                if pitch > -0.5 {
                    -0.45
                } else {
                    hold(-0.5, pitch, 0.3)
                }
            } else if view.power * view.throttle < 0.05 && view.glide > 0.0 {
                // Sans moteur, il garde la vitesse du meilleur plané.
                let nose = (ahead - view.glide.max(1.2 * view.stall)) * 0.03 - 0.06;
                hold(nose.clamp(-0.4, 0.25), pitch, 0.3)
            } else if slow {
                hold(-0.05, pitch, 0.3)
            } else {
                level
            };
            // En descente, l'air arrive par-dessous : lever le nez ferait décrocher l'aile même
            // au-dessus de sa vitesse de décrochage.
            let attack = (-view.local.y).atan2(ahead.max(1.0));
            // L'aide n'incline pas plus que l'aile ne peut porter à cette vitesse : en virage,
            // elle porte le poids divisé par le cosinus de l'inclinaison.
            let upright = view.stall * bank.cos().max(0.25).sqrt();
            let load = (ahead / (TURN_MARGIN * upright).max(1.0)).powi(2);
            let most = (1.0 / load.max(1.0)).acos();
            let lean = if view.on_ground {
                0.0
            } else {
                -x * most.min(0.8)
            };
            let roll_rate = hold(lean, bank, 1.2);
            let turn = if view.on_ground {
                0.0
            } else {
                GRAVITY * bank.tan().clamp(-2.0, 2.0) / speed
            } + rudder * 0.4 * if view.on_ground { 1.0 } else { slack };
            o.turn = rates(view.rotation, turn, pitch_rate, roll_rate);
            if !view.on_ground {
                // Virage coordonné : le nez reste dans l'axe de l'air reçu. La dérive seule le
                // ramène ; en virage incliné, la profondeur lèverait le nez.
                o.turn.y -= 1.5 * view.local.x / speed;
                o.turn.x = o.turn.x.min((MOST_ATTACK - attack) * 2.5);
            }
            o.steer = if x != 0.0 { -x } else { rudder };
            o.brake = if view.on_ground && y < 0.0 && view.throttle < 0.05 {
                1.0
            } else {
                0.0
            };
        }
        VehicleKind::Helicopter => {
            o.climb = up * 4.0;
            // À grande vitesse, il tourne moins vite : l'inclinaison doit suffire.
            let turn = (-x * 0.9 + rudder * 0.6) * (8.0 / ahead.abs().max(8.0));
            // Vers l'avant, le nez baisse ; lâché, il freine jusqu'au vol stationnaire.
            // Deux secondes avant le sol, il se cabre pour freiner : plus haut s'il va plus vite.
            let cruise = AUTOROTATION_SPEED * m.autorotation_sink();
            let flare = (-2.0 * view.velocity.y).max(FLARE_HEIGHT * cruise * cruise);
            let nose = if y == 0.0 && view.power < 0.05 && view.height > flare {
                // En panne, l'aide prend de la vitesse : le rotor perd moins et la garde pour
                // l'arrondi.
                ((ahead - cruise) * 0.03).clamp(-0.28, 0.2)
            } else if y == 0.0 {
                // Près du sol, à plat : la queue ne doit pas toucher.
                let most = (0.02 + 0.03 * view.height.max(0.0)).min(0.25);
                (ahead * 0.06).clamp(-most, most)
            } else {
                -0.28 * y
            };
            let lean = (view.local.x * 0.15).clamp(-0.2, 0.2)
                + (ahead * turn / GRAVITY).atan().clamp(-0.5, 0.5);
            o.gas = y;
            o.turn = rates(
                view.rotation,
                turn,
                hold(nose, pitch, 0.8),
                hold(lean, bank, 1.0),
            );
        }
        VehicleKind::Spaceship => {
            o.climb = up * 5.0;
            // Lâché, il se freine avec ses rétrofusées.
            o.gas = if y == 0.0 && m.assist >= 0.3 {
                (-ahead * 0.2).clamp(-1.0, 0.3)
            } else {
                y
            };
            let turn = (-x * 0.8 + rudder * 0.6) * (8.0 / ahead.abs().max(8.0));
            let lean = (view.local.x * 0.1).clamp(-0.25, 0.25)
                + (ahead * turn / GRAVITY).atan().clamp(-0.6, 0.6);
            let nose = if y == 0.0 {
                (ahead * 0.06).clamp(-0.2, 0.2)
            } else {
                -0.08 * y
            };
            o.turn = rates(
                view.rotation,
                turn,
                hold(nose, pitch, 0.8),
                hold(lean, bank, 1.0),
            );
        }
        VehicleKind::Aerostat => {
            o.climb = if m.assist >= 0.3 { up * 3.0 } else { up };
            // Commandes d'un parachute : tirer en arrière freine.
            o.gas = y;
            o.turn = Vec3::Y * ((rudder - x) * 0.7);
            o.stick = Vec3::Y * (rudder - x);
        }
        VehicleKind::Submarine => {
            o.gas = y;
            o.climb = up;
            let nose = if ahead > 1.0 {
                (up * 1.2 / ahead).clamp(-0.35, 0.35)
            } else {
                0.0
            };
            o.turn = rates(
                view.rotation,
                -x * 0.35,
                hold(nose, pitch, 0.3),
                hold(0.0, bank, 0.3),
            );
        }
        VehicleKind::Boat => {
            o.gas = y;
            // Sans moteur, les gaz hissent les voiles ; sinon les touches de montée.
            o.sheet = if m.power > 0.0 { up } else { y };
            // Pas plus de 0,8 g de côté : plus vite, le virage s'élargit au lieu de renverser.
            let quick = (0.15 + 0.06 * ahead.abs())
                .min(0.7)
                .min(8.0 / ahead.abs().max(1.0));
            o.turn = Vec3::Y * (-x * quick * if ahead < -0.5 { -1.0 } else { 1.0 });
            o.stick = Vec3::new(0.0, -x, 0.0);
        }
        VehicleKind::Car | VehicleKind::Moto | VehicleKind::Horse | VehicleKind::Train => {
            o.steer = -x;
            // En marche arrière : au pas pour une moto.
            let slowest = if m.balance { 1.5 } else { 8.0 };
            if y > 0.0 {
                (o.gas, o.brake) = if ahead < -0.5 { (0.0, 1.0) } else { (1.0, 0.0) };
            } else if y < 0.0 {
                (o.gas, o.brake) = if ahead > 0.5 {
                    (0.0, 1.0)
                } else if ahead < -slowest {
                    (0.0, 0.0)
                } else {
                    (-0.3, 0.0)
                };
            }
            if input.pressed(BUTTON_HANDBRAKE) {
                o.brake = 1.0;
                o.gas = 0.0;
            }
            if m.balance {
                o.turn = Vec3::ZERO;
            }
        }
    }
    // À l'arrêt sans gaz, le véhicule tient sur ses freins.
    if o.gas == 0.0 && view.local.length() < 0.8 {
        o.brake = o.brake.max(0.4);
    }
    o
}
