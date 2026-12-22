//! Vol d'un véhicule assemblé (phase 169) : ce que les pièces volantes demandent en plus des
//! forces de l'instant. Régime des rotors, volets, train, givre, parachute, air chaud.
//!
//! Les lois sont dans [`crate::flight`] ; ici, elles sont branchées sur les pièces.

use glam::Vec3;

use super::sim::{Drive, Flow, Loads, Motion, SUBSTEP};
use super::{Balloon, Canopy, Element, Machine, Rotor, WATER_DENSITY, disc_thrust};
use crate::flight::foil::FoilSetting;
use crate::flight::{Air, RotorAir, RotorState, WingAir, foil};
use crate::physics::GRAVITY;
use crate::state::FlightState;

/// Braquage des volets entièrement sortis (rad).
pub const FLAPS_DOWN: f32 = 0.6;
/// Temps de sortie des volets et du train (s).
const DEPLOY_TIME: f32 = 5.0;
/// Temps (s) pour givrer entièrement une aile dans une pluie verglaçante.
const ICE_TIME: f32 = 240.0;
/// Rotors porteurs suivis un par un ; les suivants reprennent les valeurs du dernier.
const ROTORS: usize = 8;
/// Raideur du régulateur de régime (par seconde).
const GOVERNOR: f32 = 3.0;
/// Part du poids à tenir en plus quand le rotor tourne trop vite, par point de régime.
const RPM_HOLD: f32 = 6.0;
/// Régime où le rotor porte juste le poids, en autorotation (part du régime nominal).
const RPM_LOW: f32 = 0.93;

/// Air d'un rotor au début du pas.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct RotorTick {
    inflow: f32,
    air: RotorAir,
}

/// Situation aérienne pendant un pas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Aero {
    pub flight: FlightState,
    /// Hauteur du sol (m, monde).
    pub ground: f32,
    /// Déflexion de l'air derrière la voilure (rad).
    pub downwash: f32,
    /// Position de la voilure (m vers l'arrière).
    pub wing_z: f32,
    /// Part décrochée de la voilure.
    pub stalled: f32,
    rotors: [RotorTick; ROTORS],
}

impl Aero {
    /// Loin du sol, sans mémoire de l'air.
    pub fn still(flight: FlightState) -> Self {
        Self {
            flight,
            ground: f32::NEG_INFINITY,
            downwash: 0.0,
            wing_z: 0.0,
            stalled: 0.0,
            rotors: [RotorTick::default(); ROTORS],
        }
    }

    /// Air reçu par un panneau d'aile.
    pub fn wing_air(&self, at: Vec3, velocity: Vec3, body: &Motion, rho: f32) -> WingAir {
        WingAir {
            velocity,
            spin: body.spin,
            density: rho,
            control: 0.0,
            flaps: self.flight.flaps * FLAPS_DOWN,
            ice: self.flight.ice,
            height: (body.at + body.rotation * at).y - self.ground,
            downwash: if at.z > self.wing_z + 1.0 {
                self.downwash
            } else {
                0.0
            },
        }
    }
}

/// Vitesse d'un rotor dans l'air : le long de son axe et dans son plan.
fn rotor_air(r: &Rotor, v: Vec3, rho: f32, height: f32) -> RotorAir {
    let climb = v.dot(r.axis);
    RotorAir {
        climb,
        edge: (v - r.axis * climb).length(),
        density: rho,
        height,
    }
}

impl Rotor {
    /// Poussée la plus forte (N), au régime nominal, moteur en marche.
    pub(super) fn most(&self, rho: f32) -> f32 {
        disc_thrust(self.power * self.efficiency, rho, self.radius, 0.0)
    }
}

impl Machine {
    /// Lit l'air autour de la machine au début d'un pas.
    pub(super) fn aero(
        &self,
        body: &Motion,
        flow: Flow,
        d: &Drive,
        health: &[u8],
        flight: FlightState,
        ground: f32,
    ) -> Aero {
        let mut out = Aero::still(flight);
        out.ground = ground;
        let local = body.rotation.inverse() * (body.velocity - flow.wind);
        let rho = flow.air(body.at.y).density;
        // Voilure : la plus grande surface qui porte.
        let (mut lift, mut stalled, mut area) = (0.0, 0.0, 0.0);
        if let Some(main) = self.main_wing() {
            for (at, w) in self.wings().filter(|(at, _)| (at.z - main).abs() < 0.5) {
                let load = w.load(at, &out.wing_air(at, local, body, rho));
                lift += w.downwash(load.lift) * w.area;
                stalled += load.stalled * w.area;
                area += w.area;
            }
            out.wing_z = main;
        }
        if area > 0.0 {
            // Près du sol, l'air ne peut pas être rabattu.
            let free = foil::ground_effect(body.at.y - ground, area.sqrt() * 2.5);
            out.downwash = lift / area * free;
            out.stalled = stalled / area;
        }
        let mut index = 0;
        for (at, part, e) in &self.elements {
            let Element::Rotor(r) = e else { continue };
            if r.spin == 0.0 {
                continue;
            }
            let v = local + body.spin.cross(*at);
            let height = (body.at + body.rotation * *at).y - ground;
            let air = rotor_air(r, v, rho, height.max(0.1));
            let thrust = r.most(rho) * self.health(health, *part) * d.lift;
            let tick = RotorTick {
                inflow: r.blades.inflow_for(thrust, &air),
                air,
            };
            if let Some(slot) = out.rotors.get_mut(index) {
                *slot = tick;
            }
            index += 1;
        }
        out
    }

    /// Position vers l'arrière de la voilure principale (m).
    pub(super) fn main_wing(&self) -> Option<f32> {
        self.wings()
            .filter(|(_, w)| w.control < 0.3)
            .max_by(|a, b| a.1.area.total_cmp(&b.1.area))
            .map(|(at, _)| at.z)
    }

    /// Poussée et couple d'un rotor porteur ; `lift` : part de sa poussée la plus forte.
    /// Renvoie le couple qui freine ses pales (N·m).
    pub(super) fn rotor(
        &self,
        r: &Rotor,
        (at, index): (Vec3, usize),
        (v, rho): (Vec3, f32),
        (lift, k): (f32, f32),
        aero: &Aero,
        out: &mut Loads,
    ) -> (f32, f32) {
        let tick = aero.rotors[index.min(ROTORS - 1)];
        let iced = 1.0 - 0.3 * aero.flight.ice;
        let speed = r.blades.speed * aero.flight.rotor;
        let wanted = r.most(rho) * k * lift.clamp(0.0, 1.0);
        let pitch = r
            .blades
            .pitch_for(wanted, speed.max(1.0), tick.inflow, &tick.air);
        let air = rotor_air(r, v, rho, tick.air.height);
        let state = RotorState {
            speed,
            inflow: tick.inflow,
        };
        // Butées du pas collectif.
        let load = r.blades.load(&state, pitch.clamp(-0.1, 0.6), &air);
        let thrust = load.thrust * iced;
        out.push(at, r.axis * thrust);
        let flat = v - r.axis * v.dot(r.axis);
        // Traînée de profil, et disque couché en arrière par la translation.
        let back = load.drag / flat.length().max(1.0) + thrust.max(0.0) * 0.0025;
        out.push(at, -flat * back);
        out.shaft += load.torque * speed;
        (thrust.max(0.0), load.torque)
    }

    /// Énergie des rotors au régime nominal, fois deux (J) : `Σ J Ω²`.
    pub(super) fn rotor_energy(&self) -> f32 {
        self.elements
            .iter()
            .map(|(_, _, e)| match e {
                Element::Rotor(r) if r.spin != 0.0 => r.blades.inertia * r.blades.speed.powi(2),
                _ => 0.0,
            })
            .sum()
    }

    /// Puissance que les moteurs peuvent donner aux rotors (W).
    pub(super) fn rotor_power(&self) -> f32 {
        self.elements
            .iter()
            .map(|(_, _, e)| match e {
                Element::Rotor(r) => r.power,
                _ => 0.0,
            })
            .sum()
    }

    /// Part de la puissance que donnent les moteurs, selon leur état.
    pub(super) fn engine_health(&self, health: &[u8]) -> f32 {
        let (mut sum, mut all) = (0.0, 0.0);
        for (part, power) in &self.engines {
            sum += self.health(health, *part) * power;
            all += power;
        }
        if all > 0.0 { sum / all } else { 1.0 }
    }

    /// Volets et givre compris : vitesse de décrochage en palier (m/s).
    #[must_use]
    pub fn stall_speed_with(&self, flaps: f32, ice: f32) -> Option<f32> {
        let clean = self.stall_speed()?;
        let sum = |flaps: f32| -> f32 {
            self.lifting()
                .map(|w| w.area * w.lift_max(flaps * FLAPS_DOWN))
                .sum()
        };
        let iced = FoilSetting {
            ice,
            ..FoilSetting::default()
        };
        let plain = crate::flight::Foil::default();
        let lost = plain.max_lift_with(&iced) / plain.max_lift;
        Some(clean * (sum(0.0) / (sum(flaps) * lost).max(1e-3)).sqrt())
    }

    /// Meilleur plané, moteur coupé : vitesse (m/s) et finesse (mètres parcourus par mètre
    /// perdu), d'après la polaire `Cx = Cx₀ + Cz² / (π A e)`.
    #[must_use]
    pub fn best_glide(&self) -> Option<(f32, f32)> {
        let (area, aspect) = self.lifting().fold((0.0, 0.1f32), |(s, a), w| {
            (s + w.area, a.max(w.whole_aspect()))
        });
        if area <= 0.0 {
            return None;
        }
        let k = std::f32::consts::PI * aspect * 0.8;
        let cd0 = (self.drag_area() + self.idle_drag()) / area;
        let lift = (cd0 * k).sqrt();
        let speed = (2.0 * self.mass * GRAVITY / (1.225 * area * lift)).sqrt();
        Some((speed, lift / (2.0 * cd0)))
    }

    /// Traînée des hélices arrêtées (Cx × S, m²).
    fn idle_drag(&self) -> f32 {
        self.elements
            .iter()
            .map(|(_, _, e)| match e {
                Element::Propeller(p) => p.idle_area(),
                _ => 0.0,
            })
            .sum()
    }

    pub(super) fn balloon(&self) -> Option<(Vec3, &Balloon)> {
        self.elements.iter().find_map(|(at, _, e)| match e {
            Element::Balloon(b) => Some((*at, b)),
            _ => None,
        })
    }

    pub(super) fn canopy(&self) -> Option<&Canopy> {
        self.elements.iter().find_map(|(_, _, e)| match e {
            Element::Canopy(c) => Some(c),
            _ => None,
        })
    }

    /// Température de l'air du ballon (K).
    pub(super) fn balloon_heat(&self, b: &Balloon, flight: &FlightState) -> f32 {
        // Au repos, l'enveloppe est déjà chaude : elle porte juste le ballon au niveau de la
        // mer, comme après le gonflage.
        let neutral = b
            .hot
            .temperature_for(self.mass, &Air::standard(0.0))
            .unwrap_or(b.hot.limit);
        neutral + flight.heat
    }

    /// Chauffe ou ventile ; `climb` : vitesse verticale voulue (m/s) avec l'aide, commande
    /// directe de −1 à 1 sans elle.
    pub(super) fn heat(
        &self,
        flight: &mut FlightState,
        body: &Motion,
        air: &Air,
        climb: f32,
        powered: bool,
        dt: f32,
    ) {
        let Some((_, b)) = self.balloon() else { return };
        let inside = self.balloon_heat(b, flight);
        let command = if self.assist >= 0.3 {
            let mass = self.mass + b.hot.carried_air(inside, air);
            let rise = body.velocity.y;
            let drag = 0.5 * air.density * b.area.y * rise * rise.abs();
            let pull = (b.hot.lift(inside, air) - self.mass * GRAVITY - drag) / mass;
            // Le ballon répond lentement : on corrige sur la vitesse qu'il aura.
            ((climb - rise) * 0.8 - pull * 12.0).clamp(-1.0, 1.0)
        } else {
            climb.clamp(-1.0, 1.0)
        };
        let burn = if powered { command.max(0.0) } else { 0.0 };
        let next = b.hot.heated(inside, burn, (-command).max(0.0), air, dt);
        flight.heat += next - inside;
    }

    /// Volets, train, parachute et givre après `dt` secondes.
    pub(super) fn configure(
        &self,
        flight: &mut FlightState,
        now: &Configuration,
        air: &Air,
        dt: f32,
    ) {
        let (flaps, gear) = if self.assist < 0.3 {
            // Une seule manette : lisse, décollage, atterrissage.
            match flight.lever {
                0 => (0.0, 0.0),
                1 => (0.5, 1.0),
                _ => (1.0, 1.0),
            }
        } else if now.on_ground {
            (0.5, 1.0)
        } else {
            let slow = now.speed / now.stall.max(1.0);
            // En hauteur, un avion lent plane mieux sans volets.
            let flaps = if now.height > 150.0 {
                0.0
            } else if slow < 1.35 && now.rise < 0.5 {
                1.0
            } else if slow < 1.6 {
                0.5
            } else {
                0.0
            };
            let gear = if now.height > 6.0 && now.rise > 0.5 {
                0.0
            } else if now.height < 80.0 && now.rise < -0.3 {
                1.0
            } else {
                flight.gear.round()
            };
            (flaps, gear)
        };
        let gear = if now.on_ground { 1.0 } else { gear };
        let step = dt / DEPLOY_TIME;
        flight.flaps += (flaps - flight.flaps).clamp(-step, step);
        flight.gear += (gear - flight.gear).clamp(-step, step);
        if let Some(canopy) = self.canopy() {
            let falling = -now.rise;
            // L'aide ouvre à temps, comme le déclencheur de sécurité d'un parachutiste.
            if self.assist >= 0.3 && falling > 20.0 && now.height < 250.0 {
                flight.lever = 2;
            }
            if now.on_ground || flight.lever < 2 {
                flight.canopy = 0.0;
                if now.on_ground {
                    flight.lever = 1;
                }
            } else {
                flight.canopy = canopy
                    .sail
                    .opened(flight.canopy, now.speed.max(falling), dt);
            }
        }
        let freezing = air.temperature < 273.15;
        if freezing {
            flight.ice = (flight.ice + now.icing * dt / ICE_TIME).min(1.0);
        } else {
            flight.ice = (flight.ice - (air.temperature - 273.15) * dt / 600.0).max(0.0);
        }
    }

    /// Vitesse de descente en autorotation à la verticale (m/s) : le rotor freine comme un
    /// parachute de même disque, `√(2 m g ÷ 1,2 ρ A)`. 0 sans rotor porteur.
    #[must_use]
    pub fn autorotation_sink(&self) -> f32 {
        let disc: f32 = self
            .elements
            .iter()
            .map(|(_, _, e)| match e {
                Element::Rotor(r) if r.spin != 0.0 => r.blades.disc(),
                _ => 0.0,
            })
            .sum();
        if disc > 0.0 {
            (2.0 * self.mass * GRAVITY / (super::AIR_DENSITY * disc * 1.2)).sqrt()
        } else {
            0.0
        }
    }

    /// Part de la portance verticale que le rotor peut donner sans perdre son régime. En panne,
    /// l'aide laisse tourner les pales dans l'air qui monte, puis dépense leur élan près du sol.
    pub(super) fn rotor_limit(
        &self,
        flight: &FlightState,
        hold: f32,
        height: f32,
        sink: f32,
        powered: bool,
    ) -> f32 {
        if self.rotor_energy() <= 0.0 {
            return 1.0;
        }
        let ratio = flight.rotor;
        let spare = hold * (1.0 + RPM_HOLD * (ratio - RPM_LOW));
        if powered {
            let free = ((ratio - 0.95) / 0.03).clamp(0.0, 1.0);
            return (spare + (1.0 - spare) * free).clamp(0.0, 1.0);
        }
        // Arrondi : freinage constant jusqu'au sol, commencé quand il demande 0,3 g. Le rotor qui ralentit porte moins (en carré du régime) : le pas compense.
        let brake = sink * sink / (2.0 * (height - 0.2).max(0.2)) / GRAVITY;
        if sink > 0.5 && brake > 0.3 {
            let slowing = (ratio * ratio).max(0.3);
            return (hold * (1.0 + 1.6 * brake) / slowing).clamp(0.0, 1.0);
        }
        spare.clamp(0.0, 1.0)
    }
}

/// Ce que l'aide regarde pour régler volets, train et parachute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Configuration {
    pub on_ground: bool,
    /// Vitesse dans l'air (m/s).
    pub speed: f32,
    /// Vitesse de décrochage, volets rentrés (m/s).
    pub stall: f32,
    /// Vitesse verticale (m/s).
    pub rise: f32,
    /// Hauteur sous le véhicule (m).
    pub height: f32,
    /// Humidité givrante (0 à 1).
    pub icing: f32,
}

/// Régime du rotor après `h` secondes : le moteur fournit ce que les pales prennent, dans la
/// limite de sa puissance `available` (W) ; l'écart accélère ou ralentit le rotor.
pub(super) fn spin_rotor(ratio: f32, energy: f32, load: f32, available: f32, h: f32) -> f32 {
    if energy <= 0.0 {
        return ratio;
    }
    let wanted = load + energy * ratio.max(0.05) * (1.0 - ratio) * GOVERNOR;
    let engine = wanted.clamp(0.0, available);
    (ratio + (engine - load) / (energy * ratio.max(0.05)) * h).clamp(0.0, 1.3)
}

/// Toile d'un parachute : freine, et avance si elle a de la finesse.
pub(super) fn sail(
    c: &Canopy,
    at: Vec3,
    v: Vec3,
    (open, brake): (f32, f32),
    rho: f32,
    mass: f32,
    out: &mut Loads,
) {
    let speed = v.length();
    if open <= 0.0 || speed < 0.01 {
        return;
    }
    let ahead = v / speed;
    let drag = c.sail.force(open, speed, rho) * (1.0 + 0.4 * brake);
    let across = (Vec3::NEG_Z - ahead * Vec3::NEG_Z.dot(ahead)).normalize_or_zero();
    let force = -ahead * drag + across * (drag * c.glide * (1.0 - 0.6 * brake));
    out.push(at, force.clamp_length_max(gentle(mass, speed)));
}

/// Air chaud d'une montgolfière et résistance de son enveloppe.
pub(super) fn envelope(
    b: &Balloon,
    at: Vec3,
    v: Vec3,
    up: Vec3,
    inside: f32,
    air: &Air,
    out: &mut Loads,
) {
    out.push(at, up * b.hot.lift(inside, air));
    out.push(at, -v * v.abs() * b.area * (0.5 * air.density));
}

/// Vitesse la plus forte (m/s) qu'une force ne peut annuler d'un coup, pour rester stable.
pub(super) fn gentle(mass: f32, speed: f32) -> f32 {
    0.4 * mass * speed / SUBSTEP
}

/// Densité au-delà de laquelle le fluide est de l'eau.
pub(super) const LIQUID: f32 = 0.1 * WATER_DENSITY;
