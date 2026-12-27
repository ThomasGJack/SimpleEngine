//! Essais à la mer d'un navire (phase 208), tels que l'Organisation maritime internationale les
//! définit (résolution MSC.137(76)) : giration, zigzag, arrêt. Même calcul qu'en jeu, en eau
//! calme et profonde.

use glam::{EulerRot, Quat, Vec3};

use super::aero::Aero;
use super::ship::Ship;
use super::sim::{Drive, Flow, Motion};
use super::{Built, Core, Element, Machine};
use crate::physics::GRAVITY;
use crate::state::FlightState;

/// Pas des essais (s) : un navire bouge lentement, et l'essai dure un quart d'heure.
const STEP: f32 = 0.05;
/// Longueur (m) d'où ce pas suffit : sur une maquette, tout va plus vite, comme la racine de
/// l'échelle.
const LONG: f32 = 60.0;
/// Vitesse de rotation d'un gouvernail (rad/s) : 2,32° par seconde, celle de la réglementation.
const RUDDER_RATE: f32 = 0.040_5;

/// Giration, barre toute.
#[derive(Debug, Clone, PartialEq)]
pub struct Turning {
    /// Chemin parcouru vers l'avant jusqu'à 90° de cap, en longueurs de navire.
    pub advance: f32,
    /// Écart latéral à 180° de cap, en longueurs.
    pub diameter: f32,
    /// Vitesse gardée une fois en giration, en part de celle d'approche.
    pub speed_left: f32,
    /// Gîte la plus forte (degrés).
    pub heel: f32,
    /// Trajectoire : écart et avance, en longueurs.
    pub path: Vec<[f32; 2]>,
}

/// Zigzag : la barre change de bord chaque fois que le cap a tourné d'autant.
#[derive(Debug, Clone, PartialEq)]
pub struct Zigzag {
    /// Dépassements de cap successifs (degrés).
    pub overshoots: Vec<f32>,
    /// Cap (degrés) au cours du temps (s).
    pub heading: Vec<[f32; 2]>,
}

/// Navire prêt pour ses essais.
pub struct Basin<'a> {
    machine: &'a Machine,
    ship: &'a Ship,
    /// Vitesse d'approche (m/s).
    pub speed: f32,
    /// Gaz qui tiennent cette vitesse (0 à 1).
    pub gas: f32,
    /// Vitesse de rotation du gouvernail (rad/s).
    pub rate: f32,
    level: f32,
    travel: f32,
    step: f32,
}

impl<'a> Basin<'a> {
    /// Essais à la vitesse `speed` (m/s), réduite si les machines ne la tiennent pas.
    ///
    /// # Errors
    /// Ce n'est pas un navire : trop court, sans gouvernail, ou il coule.
    pub fn new(built: &'a Built, speed: f32) -> Result<Self, String> {
        let Core::Machine(machine) = &built.core else {
            return Err("essais à la mer : une voiture n'a pas de coque".into());
        };
        let ship = machine.ship.as_ref().ok_or(
            "essais à la mer : il faut une seule coque, à flot, au moins 3,5 fois plus longue que large",
        )?;
        let travel = machine
            .elements
            .iter()
            .find_map(|(_, _, e)| match e {
                Element::Wing(w) if w.steers() => Some(w.travel),
                _ => None,
            })
            .ok_or("essais à la mer : ce navire n'a pas de gouvernail (pièce « wing » verticale, `control` à 1)")?;
        let level = machine.hydro.as_ref().map_or(0.0, |h| h.level);
        let mut basin = Self {
            machine,
            ship,
            speed,
            gas: 1.0,
            rate: RUDDER_RATE,
            level,
            travel,
            step: STEP * (ship.size.x / LONG).min(1.0).sqrt(),
        };
        while basin.push(basin.speed, 1.0) < 0.0 && basin.speed > 0.5 {
            basin.speed *= 0.98;
        }
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..24 {
            basin.gas = 0.5 * (low + high);
            if basin.push(basin.speed, basin.gas) < 0.0 {
                low = basin.gas;
            } else {
                high = basin.gas;
            }
        }
        Ok(basin)
    }

    /// Longueur du navire (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        self.ship.size.x
    }

    fn start(&self) -> Motion {
        Motion {
            at: Vec3::Y * -self.level,
            rotation: Quat::IDENTITY,
            velocity: Vec3::NEG_Z * self.speed,
            spin: Vec3::ZERO,
        }
    }

    /// Poussée qui reste (N) à cette vitesse, barre à zéro.
    fn push(&self, speed: f32, gas: f32) -> f32 {
        let body = Motion {
            velocity: Vec3::NEG_Z * speed,
            ..self.start()
        };
        -self.loads(&body, 0.0, gas).0.z
    }

    /// Efforts, poids compris, la barre à `rudder` (rad, positif à droite).
    fn loads(&self, body: &Motion, rudder: f32, gas: f32) -> (Vec3, Vec3) {
        let drive = Drive {
            turn: Vec3::NEG_Y * (rudder / self.travel),
            gas,
            ..Drive::default()
        };
        let aero = Aero::still(FlightState::default());
        let m = self.machine;
        let loads = m.fluid(body, Flow::calm(Some(0.0)), &drive, &[], 1.0, &aero);
        let down = body.rotation.inverse() * Vec3::NEG_Y;
        (loads.force + down * (m.mass * GRAVITY), loads.moment)
    }

    fn advance(&self, body: &mut Motion, rudder: f32, gas: f32) {
        // La stabilité en roulis et en pilonnement demande un pas plus fin que la route.
        const PARTS: u32 = 4;
        for _ in 0..PARTS {
            let (force, moment) = self.loads(body, rudder, gas);
            let loads = super::Loads {
                force,
                moment,
                shaft: 0.0,
            };
            self.machine
                .advance(body, &loads, self.machine.mass, self.step / PARTS as f32);
        }
    }

    /// Milieu du navire : c'est lui que la réglementation suit.
    fn middle(&self, body: &Motion) -> Vec3 {
        body.at + body.rotation * self.ship.middle
    }

    /// Giration, barre à `rudder` (rad, positif à droite).
    #[must_use]
    pub fn turning(&self, rudder: f32) -> Turning {
        let rudder = rudder.clamp(-self.travel, self.travel);
        let mut body = self.start();
        let from = self.middle(&body);
        let length = self.ship.size.x;
        let mut out = Turning {
            advance: f32::NAN,
            diameter: f32::NAN,
            speed_left: 1.0,
            heel: 0.0,
            path: vec![[0.0, 0.0]],
        };
        let (mut heading, mut before, mut held) = (0.0f32, 0.0f32, 0.0f32);
        let most = (60.0 * length / self.speed / self.step) as u32;
        for i in 0..most {
            held += (rudder - held).clamp(-self.rate * self.step, self.rate * self.step);
            self.advance(&mut body, held, self.gas);
            let (yaw, _, roll) = body.rotation.to_euler(EulerRot::YXZ);
            heading += crate::physics::wrap_angle(before - yaw);
            before = yaw;
            out.heel = out.heel.max(roll.abs().to_degrees());
            let gone = (self.middle(&body) - from) / length;
            if i % 100 == 99 {
                out.path.push([gone.x, -gone.z]);
            }
            let turned = heading.abs().to_degrees();
            if out.advance.is_nan() && turned >= 90.0 {
                out.advance = -gone.z;
            }
            if out.diameter.is_nan() && turned >= 180.0 {
                out.diameter = gone.x.abs();
            }
            if turned >= 540.0 {
                break;
            }
        }
        out.speed_left = body.velocity.length() / self.speed;
        out
    }

    /// Zigzag `angle`/`angle` (rad) : positif, la barre part d'abord à droite.
    #[must_use]
    pub fn zigzag(&self, angle: f32) -> Zigzag {
        let mut body = self.start();
        let mut out = Zigzag {
            overshoots: Vec::new(),
            heading: Vec::new(),
        };
        let (mut order, mut held, mut most, mut heading) = (angle, 0.0f32, 0.0f32, 0.0f32);
        let mut turns = 0;
        let mut before = 0.0f32;
        let last = (40.0 * self.ship.size.x / self.speed / self.step) as u32;
        for i in 0..last {
            held += (order - held).clamp(-self.rate * self.step, self.rate * self.step);
            self.advance(&mut body, held, self.gas);
            let (yaw, _, _) = body.rotation.to_euler(EulerRot::YXZ);
            heading += crate::physics::wrap_angle(before - yaw);
            before = yaw;
            if i % 100 == 0 {
                out.heading
                    .push([i as f32 * self.step, heading.to_degrees()]);
            }
            // Après un changement de barre, le cap file encore du même bord, puis revient.
            if turns > 0 {
                most = most.max(-heading * order.signum());
            }
            if heading * order.signum() >= angle.abs() {
                if turns > 0 {
                    out.overshoots.push((most - angle.abs()).to_degrees());
                }
                turns += 1;
                most = 0.0;
                order = -order;
                if turns > 3 {
                    break;
                }
            }
        }
        out
    }

    /// Arrêt d'urgence, machines en arrière toute : chemin parcouru, en longueurs.
    #[must_use]
    pub fn stopping(&self) -> f32 {
        let mut body = self.start();
        let mut way = 0.0;
        for _ in 0..(3600.0 / self.step) as u32 {
            self.advance(&mut body, 0.0, -1.0);
            let ahead = -(body.rotation.inverse() * body.velocity).z;
            if ahead <= 0.0 {
                break;
            }
            way += body.velocity.length() * self.step;
        }
        way / self.ship.size.x
    }
}
