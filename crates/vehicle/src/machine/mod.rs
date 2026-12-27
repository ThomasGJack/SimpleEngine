//! Véhicule assemblé (phase 166) : un corps rigide sur lequel chaque pièce applique sa force.
//!
//! Une même physique pour les motos, bateaux, avions, hélicoptères, sous-marins et
//! vaisseaux. Les voitures à quatre roues passent par [`crate::real`], plus détaillé.

mod aero;
pub mod bench;
pub mod hull;
mod land_bench;
pub mod light;
mod pilot;
pub mod reference;
pub mod replay;
pub mod sea_trials;
pub mod ship;
mod sim;
mod water;
pub mod wave;
pub mod yacht;

use std::sync::Arc;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::flight::{Air, Airframe, Balloon as HotAir, Jet, Parachute, Rotor as Blades};
use crate::land::Land;
use crate::land::tracks::Track;
use crate::params::VehicleKind;
use crate::physics::GRAVITY;
use crate::real::RealCarParams;
use crate::real::params::AIR_DENSITY;
use crate::workshop::{Design, MassReport, PartKind};

pub use crate::flight::Wing;
pub use aero::FLAPS_DOWN;
pub use ship::Ship;
pub use sim::{Flow, Loads, step};
pub use water::{Hull, Hydro, Waves, breach_area, breach_of, friction, planing};

/// Masse volumique de l'eau (kg/m³).
pub const WATER_DENSITY: f32 = 1000.0;

/// Véhicule fait de pièces, prêt pour la physique. Seul le plan s'enregistre et voyage : le
/// reste s'en déduit, à l'identique sur le serveur et chez le client.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "Design", into = "Design")]
pub struct Built {
    /// Plan.
    pub design: Design,
    /// Bilan des masses.
    pub masses: MassReport,
    /// Ce qui mérite d'être corrigé, en clair.
    pub warnings: Vec<String>,
    /// Comment il se pilote.
    pub family: VehicleKind,
    /// Dimensions hors tout (m).
    pub size: Vec3,
    /// Coin bas, gauche, avant (m).
    pub low: Vec3,
    /// Pièces, dans l'ordre de leurs états ([`crate::MachineState::health`]).
    pub fitted: Vec<Fitted>,
    /// Physique.
    pub core: Core,
    /// Deux-roues, remorques, train, bras (phase 167).
    pub land: Land,
}

/// Siège d'un véhicule de l'atelier : centre et dimensions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeatPart {
    /// Centre (m).
    pub at: Vec3,
    /// Largeur, hauteur, longueur (m).
    pub size: Vec3,
}

impl PartialEq for Built {
    fn eq(&self, other: &Self) -> bool {
        self.design == other.design
    }
}

impl TryFrom<Design> for Built {
    type Error = String;

    fn try_from(design: Design) -> Result<Self, String> {
        // Un plan reçu (scène, réseau) rend sa forme disponible au rendu.
        let _ = crate::workshop::model_path(&design);
        design.assemble()
    }
}

impl From<Built> for Design {
    fn from(built: Built) -> Self {
        built.design
    }
}

/// Une pièce montée.
#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    /// Nom.
    pub name: String,
    /// Sorte.
    pub kind: PartKind,
    /// Centre (m).
    pub at: Vec3,
}

/// Physique d'un véhicule assemblé.
#[derive(Debug, Clone, PartialEq)]
pub enum Core {
    /// Voiture à quatre roues (phase 118).
    Car(Box<RealCarParams>),
    /// Corps rigide et ses pièces.
    Machine(Box<Machine>),
}

/// Corps rigide et ses pièces ; positions par rapport au centre de gravité.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    /// Masse, réservoirs pleins (kg).
    pub mass: f32,
    /// Dont carburant (kg).
    pub fuel: f32,
    /// Centre de gravité dans le repère du véhicule (m).
    pub cg: Vec3,
    /// Inertie autour de X, Y, Z (kg·m²).
    pub inertia: Vec3,
    /// Produit d'inertie YZ (kg·m²).
    pub inertia_yz: f32,
    /// Coin bas de la structure, sans roues, ailes ni rotors.
    pub low: Vec3,
    /// Coin haut de la structure.
    pub high: Vec3,
    /// Aide au pilotage (0 à 1).
    pub assist: f32,
    /// Deux-roues : le pilote tient l'équilibre.
    pub balance: bool,
    /// Distance entre la première et la dernière roue (m).
    pub wheelbase: f32,
    /// Puissance des moteurs (W).
    pub power: f32,
    /// Moteurs : numéro de la pièce et puissance (W).
    pub engines: Vec<(u8, f32)>,
    /// Durée des réservoirs, moteurs à fond (s) ; 0 = sans limite.
    pub endurance: f32,
    /// Pièces actives : position, numéro de la pièce, effet.
    pub elements: Vec<(Vec3, u8, Element)>,
    /// Flottaison en eau calme, pour ce qui a une coque et ne coule pas.
    pub hydro: Option<Hydro>,
    /// Manœuvre d'un navire, pour une coque longue.
    pub ship: Option<Ship>,
}

/// Effet d'une pièce.
#[derive(Debug, Clone, PartialEq)]
pub enum Element {
    /// Traînée : Cx × surface selon X, Y, Z (m²).
    Drag {
        /// Surfaces équivalentes.
        area: Vec3,
        /// Distance des deux points où l'air appuie, devant et derrière le centre (m) :
        /// une caisse longue freine sa propre rotation.
        reach: f32,
    },
    /// Surface portante.
    Wing(Wing),
    /// Hélice.
    Propeller(Propeller),
    /// Rotor.
    Rotor(Rotor),
    /// Coque.
    Hull(Hull),
    /// Ballast.
    Ballast {
        /// Volume (m³).
        volume: f32,
        /// Durée de remplissage (s).
        fill_time: f32,
        /// Bouteilles d'air comprimé : fois où il peut se vider en surface, 0 sans limite.
        air: f32,
    },
    /// Voile.
    Sail(Sail),
    /// Propulseur.
    Thruster(Thruster),
    /// Roue.
    Wheel(Wheel),
    /// Toile de parachute.
    Canopy(Canopy),
    /// Enveloppe de montgolfière.
    Balloon(Balloon),
    /// Chenille.
    Track(Track),
    /// Avion entier mesuré en soufflerie.
    Airframe {
        /// Ses tables.
        tables: Arc<Airframe>,
        /// Son réacteur mesuré le pousse ; sinon, des propulseurs s'en chargent.
        engine: bool,
    },
}

/// Toile de parachute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Canopy {
    /// Surface et traînée.
    pub sail: Parachute,
    /// Finesse : 0 pour un parachute rond, 3 pour une aile.
    pub glide: f32,
}

/// Enveloppe de montgolfière.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Balloon {
    /// Volume et brûleur.
    pub hot: HotAir,
    /// Cx × surface selon X, Y, Z (m²).
    pub area: Vec3,
}

/// Voile : elle tourne autour de son mât pour prendre le vent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sail {
    /// Surface (m²).
    pub area: f32,
    /// Allongement.
    pub aspect: f32,
    /// Creux : portance sans incidence.
    pub camber: f32,
    /// Décrochage (rad).
    pub stall: f32,
}

/// Hélice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Propeller {
    /// Sens de la poussée.
    pub axis: Vec3,
    /// Rayon (m).
    pub radius: f32,
    /// Puissance reçue (W).
    pub power: f32,
    /// Rendement en croisière.
    pub efficiency: f32,
    /// Orientation maximale (rad).
    pub steer: f32,
    /// Poussée arrière (part de la poussée avant).
    pub reverse: f32,
}

impl Propeller {
    /// Poussée maximale (N) à la vitesse `speed` le long de l'axe, dans un fluide de masse
    /// volumique `rho` : théorie du disque actif, `P·η = T·(v + vᵢ)`.
    #[must_use]
    pub fn thrust(&self, power: f32, rho: f32, speed: f32) -> f32 {
        let thrust = disc_thrust(power * self.efficiency, rho, self.radius, speed.max(0.0));
        if rho < 0.5 * WATER_DENSITY {
            return thrust;
        }
        thrust.min(CAVITATION * std::f32::consts::PI * self.radius * self.radius)
    }

    /// Traînée de l'embase qui porte et oriente une hélice marine (Cx × S, m²).
    #[must_use]
    pub fn leg_area(&self) -> f32 {
        if self.steer > 0.0 {
            0.025 * std::f32::consts::PI * self.radius * self.radius
        } else {
            0.0
        }
    }

    /// Traînée de l'hélice arrêtée (Cx × S, m²) : ses pales, en travers.
    #[must_use]
    pub fn idle_area(&self) -> f32 {
        0.03 * std::f32::consts::PI * self.radius * self.radius
    }
}

/// Coefficient de traînée d'une coque dans l'air.
pub(super) const HULL_AIR_DRAG: f32 = 0.5;

/// Poussée la plus forte d'une hélice marine, par surface de disque (Pa) : au-delà, l'eau bout sur
/// ses pales (cavitation) et la puissance se perd en bulles.
const CAVITATION: f32 = 60_000.0;

/// Poussée d'un disque de rayon `radius` qui donne la puissance utile `power` au fluide :
/// `T = 2ρA(v + w)w` et `P = T(v + w)`, `w` étant la vitesse induite.
#[must_use]
pub fn disc_thrust(power: f32, rho: f32, radius: f32, speed: f32) -> f32 {
    if power <= 0.0 || rho <= 0.0 {
        return 0.0;
    }
    let disc = 2.0 * rho * std::f32::consts::PI * radius * radius;
    // w(v + w)² = P / (2ρA) : racine unique, Newton depuis le point fixe.
    let k = power / disc;
    let mut w = k.cbrt();
    for _ in 0..12 {
        let f = w * (speed + w) * (speed + w) - k;
        let d = (speed + w) * (speed + 3.0 * w);
        w = (w - f / d.max(1e-9)).max(0.0);
    }
    disc * (speed + w) * w
}

/// Rotor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rotor {
    /// Sens de la poussée.
    pub axis: Vec3,
    /// Rayon (m).
    pub radius: f32,
    /// Puissance reçue (W).
    pub power: f32,
    /// Figure de mérite.
    pub efficiency: f32,
    /// Inclinaison maximale du disque (rad).
    pub tilt: f32,
    /// Sens de rotation (−1 ou 1), 0 pour un rotor de queue.
    pub spin: f32,
    /// Pales : dimensions, régime et inertie.
    pub blades: Blades,
}

/// Vitesse du bout des pales d'un rotor porteur (m/s), courante sur les hélicoptères.
pub const BLADE_TIP_SPEED: f32 = 200.0;

/// Propulseur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thruster {
    /// Sens de la poussée.
    pub axis: Vec3,
    /// Poussée (N).
    pub thrust: f32,
    /// Orientation de la tuyère (rad).
    pub gimbal: f32,
    /// Réacteur d'avion : brûle l'air ambiant, sa poussée baisse avec l'altitude.
    pub breathes: bool,
}

impl Thruster {
    /// Poussée (N) à la commande `level`, à la vitesse `speed` (m/s).
    #[must_use]
    pub fn push(&self, level: f32, speed: f32, air: &Air) -> f32 {
        if self.breathes {
            Jet {
                thrust: self.thrust,
            }
            .thrust(level, speed.max(0.0), air)
        } else {
            self.thrust * level
        }
    }
}

/// Roue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    /// Rayon (m).
    pub radius: f32,
    /// Raideur (Hz).
    pub frequency: f32,
    /// Amortissement en compression.
    pub bump: f32,
    /// Amortissement en détente.
    pub rebound: f32,
    /// Débattement (m).
    pub travel: f32,
    /// Braquage (rad).
    pub steer: f32,
    /// Puissance reçue (W).
    pub power: f32,
    /// Freinage, en multiple du poids du véhicule.
    pub brake: f32,
    /// Antiblocage.
    pub abs: bool,
    /// Adhérence.
    pub grip: f32,
    /// Part de gomme hiver.
    pub winter: f32,
    /// Part du poids portée à l'arrêt.
    pub load: f32,
    /// Train qui rentre en vol.
    pub retracts: bool,
}

impl Built {
    /// Manœuvre de navire : `None` pour tout ce qui n'est pas un navire à hélice et gouvernail.
    #[must_use]
    pub fn ship(&self) -> Option<&ship::Ship> {
        match &self.core {
            Core::Machine(m) => m.ship.as_ref(),
            Core::Car(_) => None,
        }
    }

    /// Masse (kg), pour les chocs.
    #[must_use]
    pub fn mass(&self) -> f32 {
        match &self.core {
            Core::Car(p) => p.mass,
            Core::Machine(m) => m.mass,
        }
    }

    /// Centre de gravité (m, repère du véhicule).
    #[must_use]
    pub fn center(&self) -> Vec3 {
        self.masses.center
    }

    /// Largeur de la structure, sans ailes ni rotors (m).
    #[must_use]
    pub fn body_width(&self) -> f32 {
        match &self.core {
            Core::Car(p) => p.width,
            Core::Machine(m) => m.high.x - m.low.x,
        }
    }

    /// Bas et haut de la structure (m, repère du véhicule).
    #[must_use]
    pub fn body_height(&self) -> (f32, f32) {
        match &self.core {
            Core::Car(p) => (0.25 - p.ride_height, p.height - p.ride_height),
            Core::Machine(m) => (m.low.y + m.cg.y, m.high.y + m.cg.y),
        }
    }

    /// Hauteur (m) de l'origine au-dessus de l'eau, à flot.
    #[must_use]
    pub fn afloat(&self) -> Option<f32> {
        let Core::Machine(m) = &self.core else {
            return None;
        };
        if !matches!(self.family, VehicleKind::Boat | VehicleKind::Submarine) {
            return None;
        }
        m.hulls().next()?;
        // Une coque trop chargée se pose au ras de l'eau, puis coule.
        let level = m.hydro.as_ref().map_or(m.high.y, |h| h.level);
        Some(-(level + m.cg.y))
    }

    /// Une pièce s'use : 1 % de moins chaque fois qu'elle a servi un centième de sa durée de
    /// vie. `load` : part de la pleine charge pendant `dt` secondes.
    pub fn age(&self, state: &mut crate::state::MachineState, load: f32, dt: f32) {
        let before = state.run;
        state.run += load * dt * self.design.wear;
        for (part, health) in self.fitted.iter().zip(&mut state.health) {
            // Un centième de vie, en secondes.
            let step = part.kind.life_hours() * 36.0;
            let lost = (state.run / step).floor() - (before / step).floor();
            *health = health.saturating_sub(lost.clamp(0.0, 100.0) as u8);
        }
    }

    /// Pièces « seat », de l'avant vers l'arrière puis de gauche à droite.
    #[must_use]
    pub fn seat_parts(&self) -> Vec<SeatPart> {
        let mut seats: Vec<SeatPart> = self
            .design
            .parts
            .iter()
            .filter(|p| p.kind == PartKind::Seat)
            .flat_map(|p| {
                let (at, size) = (Vec3::from_array(p.position), Vec3::from_array(p.size));
                let other = p.mirror.then(|| Vec3::new(-at.x, at.y, at.z));
                (std::iter::once(at).chain(other)).map(move |at| SeatPart { at, size })
            })
            .collect();
        seats.sort_by(|a, b| a.at.z.total_cmp(&b.at.z).then(a.at.x.total_cmp(&b.at.x)));
        seats
    }

    /// Pieds du passager de la place `seat` : les pièces « seat » d'abord, le conducteur sur
    /// celle de gauche à l'avant.
    #[must_use]
    pub fn seat(&self, seat: usize) -> Vec3 {
        let part = self
            .seat_parts()
            .get(seat)
            .map(|p| p.at - Vec3::Y * (0.5 * p.size.y));
        let row = (seat / 2) as f32;
        let side = if seat.is_multiple_of(2) { -0.4 } else { 0.4 };
        part.unwrap_or(Vec3::new(side, self.body_height().0 + 0.1, 0.1 + row * 0.9))
    }

    /// Remet à neuf la pièce `part` (nom du plan, exemplaires symétriques compris), ou toutes.
    /// Renvoie les pièces réparées.
    ///
    /// # Errors
    /// Pièce inconnue : le message les liste.
    pub fn repair(
        &self,
        state: &mut crate::VehicleState,
        part: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let Some(name) = part else {
            state.machine.health = [100; crate::MAX_PARTS];
            state.machine.used = 0.0;
            state.machine.run = 0.0;
            state.machine.water = Default::default();
            state.machine.breach = Default::default();
            state.machine.air = 0.0;
            // Pneus, freins, tôle et plein d'une voiture ; la route, elle, reste mouillée.
            state.car = crate::CarState {
                wet: state.car.wet,
                snow: state.car.snow,
                ..crate::CarState::default()
            };
            return Ok(self.fitted.iter().map(|p| p.name.clone()).collect());
        };
        let kind = self.design.parts[self.design.part(name)?].kind;
        let mut done = Vec::new();
        for (fitted, health) in self.fitted.iter().zip(&mut state.machine.health) {
            let own = fitted.name == name
                || fitted
                    .name
                    .strip_prefix(name)
                    .is_some_and(|rest| rest == " (gauche)" || rest == " (droite)");
            if own {
                *health = 100;
                done.push(fitted.name.clone());
            }
        }
        match kind {
            PartKind::Wheel => {
                for i in 0..crate::real::state::WHEELS {
                    if self.wheel_belongs(i, name) {
                        state.car.tyre_wear[i] = 0.0;
                        state.car.rubber.renew(i);
                        state.car.burst &= !(1 << i);
                    }
                }
            }
            PartKind::Hull => {
                // Trous bouchés ; l'eau déjà entrée reste à pomper.
                state.machine.breach = Default::default();
            }
            PartKind::Ballast => state.machine.air = 0.0,
            PartKind::Tank => {
                state.machine.used = 0.0;
                state.car.fuel_used = 0.0;
            }
            PartKind::Engine | PartKind::Body => {
                let side = usize::from(
                    kind == PartKind::Engine
                        && self.design.parts[self.design.part(name)?].position[2] > 0.0,
                );
                if kind == PartKind::Body {
                    state.car.damage = [0.0; 4];
                } else {
                    state.car.damage[side] = 0.0;
                }
            }
            _ => {}
        }
        Ok(done)
    }

    /// Roue `index` d'une voiture (avant gauche, avant droite, arrière gauche, arrière
    /// droite) : fait-elle partie de la pièce `name` ?
    fn wheel_belongs(&self, index: usize, name: &str) -> bool {
        self.design.parts.iter().any(|p| {
            p.name == name
                && (p.position[2] < 0.0) == (index < 2)
                && (p.mirror || (p.position[0] > 0.0) == (index % 2 == 1))
        })
    }

    /// Vitesse de pointe approximative (m/s).
    #[must_use]
    pub fn top_speed(&self) -> f32 {
        let free = match &self.core {
            Core::Car(p) => p.top_speed(),
            Core::Machine(m) => m.top_speed(),
        };
        if self.land.limit > 0.0 {
            free.min(self.land.limit)
        } else {
            free
        }
    }

    /// Hauteur (m) de l'origine du véhicule au-dessus du sol, posé.
    #[must_use]
    pub fn rest(&self) -> f32 {
        match &self.core {
            Core::Car(p) => p.ride_height,
            Core::Machine(m) => m.rest(),
        }
    }

    /// Aile, hélice, rotor ou propulseur : il quitte le sol.
    #[must_use]
    pub fn flies(&self) -> bool {
        matches!(
            self.family,
            VehicleKind::Plane
                | VehicleKind::Helicopter
                | VehicleKind::Spaceship
                | VehicleKind::Aerostat
        )
    }

    /// Les pièces du côté du choc s'abîment. `change` : changement de vitesse subi, dans le
    /// repère du véhicule (m/s). Rien sous 2 m/s ; à 20 m/s, la pièce la plus exposée casse.
    pub fn strike(&self, health: &mut [u8], change: Vec3) {
        let hit = change.length();
        if hit <= 2.0 {
            return;
        }
        let amount = 100.0 * (hit - 2.0) / 18.0;
        // Poussé vers la droite, le véhicule a été touché à gauche.
        let from = -change / hit;
        let middle = self.low + self.size * 0.5;
        let reach = self.size.abs().dot(from.abs()) * 0.5;
        for (part, state) in self.fitted.iter().zip(health.iter_mut()) {
            // 1 au point touché, 0 à l'opposé ; le cube épargne l'autre bout.
            let near = 0.5 + 0.5 * ((part.at - middle).dot(from) / reach.max(0.1));
            let loss = amount * near.clamp(0.0, 1.0).powi(3);
            *state = (f32::from(*state) - loss).clamp(0.0, 100.0).round() as u8;
        }
    }

    /// Choc reçu : les pièces s'abîment ([`Self::strike`]) et une coque peut s'ouvrir.
    pub fn crash(&self, state: &mut crate::MachineState, change: Vec3) {
        self.strike(&mut state.health, change);
        let hit = change.length();
        if let Core::Machine(m) = &self.core
            && hit > 0.0
        {
            m.pierce(state, -change / hit, hit);
        }
    }

    /// Réglages de la voiture, affaiblis par l'état de ses pièces.
    #[must_use]
    pub fn worn_car(&self, p: &RealCarParams, health: &[u8]) -> RealCarParams {
        let mut p = *p;
        let state = |kind: PartKind, front: Option<bool>| {
            let mut sum = 0.0;
            let mut count = 0.0;
            for (part, h) in self.fitted.iter().zip(health) {
                if part.kind == kind && front.is_none_or(|f| f == (part.at.z < 0.0)) {
                    sum += f32::from(*h) / 100.0;
                    count += 1.0;
                }
            }
            if count > 0.0 { sum / count } else { 1.0 }
        };
        let engine = works(state(PartKind::Engine, None));
        p.power_kw *= engine.max(0.01);
        p.torque_nm *= engine.max(0.01);
        let (front, rear) = (
            p.brake_force * p.brake_bias * works(state(PartKind::Brake, Some(true))),
            p.brake_force * (1.0 - p.brake_bias) * works(state(PartKind::Brake, Some(false))),
        );
        p.brake_force = (front + rear).max(0.01);
        p.brake_bias = front / p.brake_force;
        let damper = state(PartKind::Suspension, None).max(0.1);
        p.damper_bump *= damper;
        p.damper_rebound *= damper;
        p.tyre_grip *= 0.4 + 0.6 * works(state(PartKind::Wheel, None));
        p
    }
}

/// Rendement d'une pièce selon son état : intacte jusqu'à 80 %, puis de moins en moins bonne,
/// en panne à zéro.
#[must_use]
pub fn works(state: f32) -> f32 {
    (state / 0.8).clamp(0.0, 1.0)
}

impl Machine {
    /// Hauteur (m) de l'origine au-dessus du sol, posé.
    #[must_use]
    pub fn rest(&self) -> f32 {
        let wheels = self
            .elements
            .iter()
            .filter_map(|(at, _, e)| match e {
                Element::Wheel(w) => Some(at.y - w.radius),
                Element::Track(t) => Some(at.y - t.radius),
                _ => None,
            })
            .fold(f32::MAX, f32::min);
        let lowest = if wheels == f32::MAX {
            self.low.y
        } else {
            wheels
        };
        -(lowest + self.cg.y)
    }

    fn wings(&self) -> impl Iterator<Item = (Vec3, &Wing)> {
        self.elements.iter().filter_map(|(at, _, e)| match e {
            // Les dérives et les safrans ne portent pas.
            Element::Wing(w) if w.normal.y.abs() > 0.5 => Some((*at, w)),
            _ => None,
        })
    }

    /// Panneaux de la voilure, sans l'empennage.
    pub(crate) fn lifting(&self) -> impl Iterator<Item = &Wing> {
        self.wings()
            .filter(|(at, w)| at.z.abs() < 0.35 * (self.high.z - self.low.z) && w.control < 0.3)
            .map(|(_, w)| w)
    }

    /// Avions mesurés en soufflerie.
    pub(super) fn airframes(&self) -> impl Iterator<Item = &Airframe> {
        self.elements.iter().filter_map(|(_, _, e)| match e {
            Element::Airframe { tables, .. } => Some(&**tables),
            _ => None,
        })
    }

    /// Vitesse de décrochage (m/s) en palier : `√(2mg / ρ Σ S·Czmax)`. Les gouvernes, qui
    /// tiennent l'équilibre, ne comptent pas.
    #[must_use]
    pub fn stall_speed(&self) -> Option<f32> {
        let lift: f32 = self
            .lifting()
            .map(|w| w.area * w.lift_max(0.0))
            .chain(self.airframes().map(|a| a.area * a.max_lift()))
            .sum();
        (lift > 0.0).then(|| (2.0 * self.mass * GRAVITY / (AIR_DENSITY * lift)).sqrt())
    }

    /// Poussée verticale disponible (N), en vol stationnaire au niveau de la mer.
    #[must_use]
    pub fn hover_thrust(&self) -> f32 {
        self.elements
            .iter()
            .map(|(_, _, e)| match e {
                Element::Rotor(r) if r.spin != 0.0 => {
                    disc_thrust(r.power * r.efficiency, AIR_DENSITY, r.radius, 0.0)
                }
                Element::Thruster(t) if t.axis.y > 0.5 => t.thrust,
                _ => 0.0,
            })
            .sum()
    }

    /// Poussée verticale en trop, en part du poids : négative, il ne décolle pas.
    #[must_use]
    pub fn hover_margin(&self) -> f32 {
        self.hover_thrust() / (self.mass * GRAVITY) - 1.0
    }

    /// Coins bas et haut de l'ensemble des coques, par rapport au centre de gravité.
    #[must_use]
    pub fn hull_bounds(&self) -> Option<(Vec3, Vec3)> {
        self.hulls()
            .map(|(at, _, h)| (at + h.form.low, at + h.form.high))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// Hélice ou propulseur le pousse ; sinon, c'est un planeur.
    #[must_use]
    pub fn pushed(&self) -> bool {
        self.elements
            .iter()
            .any(|(_, _, e)| matches!(e, Element::Propeller(_) | Element::Thruster(_)))
    }

    /// Raideur en tangage (N·m par radian) sous la pression `q` : portance de chaque aile
    /// fois son bras, l'empennage dans l'air déjà rabattu.
    pub(super) fn pitch_stiffness(&self, q: f32) -> f32 {
        let wing = self.main_wing().unwrap_or(0.0);
        let bend = self.lifting().next().map_or(0.0, |w| w.downwash(w.slope()));
        let whole: f32 = (self.elements.iter())
            .filter_map(|(at, _, e)| match e {
                Element::Airframe { tables, .. } => Some(tables.pitch_stiffness(*at) * q),
                _ => None,
            })
            .sum();
        let wings: f32 = (self.wings())
            .map(|(at, w)| {
                let free = if at.z > wing + 1.0 { 1.0 - bend } else { 1.0 };
                -q * w.area * w.slope() * free * at.z
            })
            .sum();
        whole + wings
    }

    /// Un réacteur d'avion le pousse.
    fn breathes(&self) -> bool {
        self.elements
            .iter()
            .any(|(_, _, e)| matches!(e, Element::Thruster(t) if t.breathes))
    }

    fn ballast(&self) -> f32 {
        self.elements
            .iter()
            .map(|(_, _, e)| match e {
                Element::Ballast { volume, .. } => *volume,
                _ => 0.0,
            })
            .sum()
    }

    /// Tirant d'eau (m) : la profondeur où le volume immergé pèse autant que le véhicule.
    /// `None` sans coque, ou s'il coule.
    #[must_use]
    pub fn draft(&self) -> Option<f32> {
        self.hydro.as_ref().map(|h| h.draft)
    }

    /// Traînée totale vers l'avant (Cx × S, m²) dans l'air.
    #[must_use]
    pub fn drag_area(&self) -> f32 {
        self.elements
            .iter()
            .map(|(_, _, e)| match e {
                Element::Drag { area, .. } => area.z,
                Element::Wing(w) => crate::flight::wing::WING_DRAG * w.area,
                Element::Hull(h) => HULL_AIR_DRAG * h.form.side().z,
                Element::Airframe { tables, .. } => tables.drag_area(),
                _ => 0.0,
            })
            .sum::<f32>()
            .max(1e-3)
    }

    /// Traînée des embases (Cx × S, m²).
    fn leg_area(&self) -> f32 {
        self.elements
            .iter()
            .map(|(_, _, e)| match e {
                Element::Propeller(p) => p.leg_area(),
                _ => 0.0,
            })
            .sum()
    }

    /// Longueur de la plus longue coque (m), et traînée de forme moyenne.
    pub(super) fn hull_shape(&self) -> (f32, f32) {
        let (mut drag, mut length, mut n) = (0.0f32, 0.1f32, 0.0f32);
        for (_, _, h) in self.hulls() {
            drag += h.drag;
            length = length.max(h.form.high.z - h.form.low.z);
            n += 1.0;
        }
        (length, drag / n.max(1.0))
    }

    /// Il porte une voile.
    #[must_use]
    pub fn has_sails(&self) -> bool {
        self.elements
            .iter()
            .any(|(_, _, e)| matches!(e, Element::Sail(_)))
    }

    /// Vitesse de pointe (m/s) : poussée = traînée.
    #[must_use]
    pub fn top_speed(&self) -> f32 {
        if self.power <= 0.0 && self.has_sails() {
            // Un voilier bute sur sa vague dès qu'elle a sa longueur : c² = g L / 2π.
            let length = self
                .hulls()
                .map(|(_, _, h)| h.form.high.z - h.form.low.z)
                .fold(1.0, f32::max);
            return (GRAVITY * length / std::f32::consts::TAU).sqrt();
        }
        let floats = self.hydro.as_ref();
        let push = |v: f32| -> f32 {
            self.elements
                .iter()
                .map(|(_, _, e)| match e {
                    Element::Propeller(p) => {
                        let rho = if floats.is_some() {
                            WATER_DENSITY
                        } else {
                            AIR_DENSITY
                        };
                        p.thrust(p.power, rho, v)
                    }
                    Element::Wheel(w) => w.power * 0.9 / v,
                    Element::Thruster(t) => t.push(1.0, v, &Air::standard(0.0)) * t.axis.z.abs(),
                    Element::Rotor(r) if r.spin != 0.0 => {
                        0.25 * disc_thrust(r.power * r.efficiency, AIR_DENSITY, r.radius, 0.0)
                    }
                    _ => 0.0,
                })
                .sum()
        };
        let shape = self.hull_shape();
        let hold = |v: f32| -> f32 {
            let air = 0.5 * AIR_DENSITY * self.drag_area() * v * v;
            let leg = 0.5 * WATER_DENSITY * v * v * floats.map_or(0.0, |_| self.leg_area());
            let water = leg + floats.map_or(0.0, |f| f.drag(v, shape, self.mass));
            // Portance = poids : traînée induite des ailes.
            let induced: f32 = self.stall_speed().map_or(0.0, |_| {
                let whole = (self.airframes()).fold((0.0, 0.1f32), |(s, a), t| {
                    (s + t.area, a.max(t.span * t.span / t.area))
                });
                let (area, aspect) = self.wings().fold(whole, |(s, a), (_, w)| {
                    (s + w.area, a.max(w.whole_aspect()))
                });
                let lift = self.mass * GRAVITY;
                lift * lift
                    / (0.5 * AIR_DENSITY * v * v * area * std::f32::consts::PI * 0.8 * aspect)
            });
            air + water + induced
        };
        let mut top = 1.0;
        // Un avion de chasse passe le mur du son.
        let last = if self.airframes().next().is_some() {
            1200
        } else {
            600
        };
        for i in 2..last {
            let v = i as f32 * 0.5;
            if push(v) >= hold(v) {
                top = v;
            }
        }
        top
    }

    /// Conseils avant le premier essai.
    pub(crate) fn advice(&self, family: VehicleKind) -> Vec<String> {
        let mut out = Vec::new();
        if self.hover_thrust() > 0.0
            && matches!(family, VehicleKind::Helicopter | VehicleKind::Spaceship)
            && self.hover_margin() < 0.1
        {
            out.push(format!(
                "poussée verticale : {:.0} % du poids, 110 % au moins pour décoller ; alléger, ou donner plus de puissance ou un plus grand rotor",
                100.0 * (self.hover_margin() + 1.0)
            ));
        }
        if family == VehicleKind::Plane {
            if self.pushed()
                && let Some(stall) = self.stall_speed()
                && stall > 0.8 * self.top_speed()
            {
                out.push(format!(
                    "il décroche sous {:.0} km/h et n'atteint que {:.0} km/h : agrandir les ailes, alléger ou donner plus de puissance",
                    stall * 3.6,
                    self.top_speed() * 3.6
                ));
            }
            if self.airframes().next().is_none()
                && !self.elements.iter().any(
                    |(at, _, e)| matches!(e, Element::Wing(w) if w.control > 0.0 && at.z > 0.0),
                )
            {
                out.push(
                    "aucune gouverne à l'arrière : ajouter un empennage (« wing » avec `control`)"
                        .into(),
                );
            }
        }
        if matches!(family, VehicleKind::Boat | VehicleKind::Submarine) {
            let carried = self.displacement() * WATER_DENSITY;
            if carried < self.mass {
                out.push(format!(
                    "il coule : la coque porte {carried:.0} kg et il en pèse {:.0} ; agrandir la coque",
                    self.mass
                ));
            } else if family == VehicleKind::Submarine
                && self.mass + self.ballast() * WATER_DENSITY < carried
            {
                out.push(format!(
                    "ballasts pleins, il flotte encore : il manque {:.2} m³ de ballast",
                    (carried - self.mass) / WATER_DENSITY - self.ballast()
                ));
            }
            if family == VehicleKind::Submarine
                && let Some(angle) = self.dive_trim()
                && angle.abs() > 3.0
            {
                out.push(format!(
                    "sous l'eau, il penche de {:.0}° vers l'{} : déplacer le lest vers l'{}, jusqu'à mettre le centre de gravité sous le centre de la coque",
                    angle.abs(),
                    if angle < 0.0 { "avant" } else { "arrière" },
                    if angle < 0.0 { "arrière" } else { "avant" }
                ));
            }
            if let Some(h) = self.hydro.as_ref() {
                let need = 0.03 * self.hull_bounds().map_or(0.0, |(l, h)| h.x - l.x);
                if h.metacentre <= 0.0 {
                    out.push(format!(
                        "il chavire tout seul : hauteur métacentrique de {:.2} m ; baisser les charges, élargir la coque ou ajouter du lest",
                        h.metacentre
                    ));
                } else if h.metacentre < need && family == VehicleKind::Boat {
                    out.push(format!(
                        "à peine stable : hauteur métacentrique de {:.2} m, {need:.2} m conseillés ; baisser les charges ou élargir la coque",
                        h.metacentre
                    ));
                }
                if h.freeboard < 0.05 && self.hulls().any(|(_, _, h)| h.open) {
                    out.push(format!(
                        "le bord n'est qu'à {:.0} cm de l'eau : elle embarquera à la première vague ; alléger, rehausser la coque ou la ponter (`deck` à 1)",
                        100.0 * h.freeboard
                    ));
                }
            }
        }
        out
    }
}
