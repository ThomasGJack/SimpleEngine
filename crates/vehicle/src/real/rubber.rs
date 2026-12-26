//! Pneu mesuré (phase 207) : chaleur en surface et au cœur, usure bande par bande, méplats et
//! hernies, d'après des mesures publiées.
//!
//! Ne sert qu'aux voitures dont [`RealCarParams::tyre_measured`] vaut 1. Sources, valeurs prises
//! telles quelles et valeurs choisies faute de mesure : `docs/decisions.md`, « Pneus mesurés ».

use std::f32::consts::{PI, TAU};

use serde::{Deserialize, Serialize};

use super::params::RealCarParams;
use super::state::{AIR_TEMPERATURE, WHEELS};
use super::tyre::hot_pressure;
use crate::physics::GRAVITY;

/// Bandes d'un pneu : côté caisse, centre, côté extérieur.
pub const BANDS: usize = 3;
/// Profondeur (m) comptée par une unité de [`Rubber::lost`] : un pas de 50 ms use quelques
/// milliardièmes de millimètre, qu'un `f32` proche de sa fin de vie arrondirait à zéro.
const UNIT: f64 = 2.5e-12;
/// Sculptures d'un pneu neuf, témoin légal, et profondeur où la toile apparaît (m).
pub const NEW_DEPTH: f32 = 8.0e-3;
pub const LEGAL_DEPTH: f32 = 1.6e-3;
const CORDS: f32 = 9.5e-3;

/// Taille de [`Rubber::encode`] (octets).
pub const RUBBER_BYTES: usize = 4 * (1 + WHEELS * (2 + BANDS + 1)) + WHEELS;

/// Ce qu'un pneu mesuré retient, en plus de la température de sa surface
/// ([`super::CarState::tyre_temp`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rubber {
    /// Air autour de la voiture (°C), donné par la météo du serveur.
    pub ambient: f32,
    /// Température de la carcasse, puis de l'air enfermé (°C).
    pub core: [f32; WHEELS],
    pub air: [f32; WHEELS],
    /// Gomme perdue par bande, en unités de 2,5 billionièmes de mètre ([`Self::lost_mm`]).
    pub lost: [[u32; BANDS]; WHEELS],
    /// Creux du méplat laissé par une roue bloquée, dans la même unité.
    pub flat: [u32; WHEELS],
    /// Hernie du flanc (0 aucune, 255 : prête à éclater).
    pub bulge: [u8; WHEELS],
}

impl Default for Rubber {
    fn default() -> Self {
        Self {
            ambient: AIR_TEMPERATURE,
            core: [AIR_TEMPERATURE; WHEELS],
            air: [AIR_TEMPERATURE; WHEELS],
            lost: [[0; BANDS]; WHEELS],
            flat: [0; WHEELS],
            bulge: [0; WHEELS],
        }
    }
}

fn metres(units: u32) -> f32 {
    (f64::from(units) * UNIT) as f32
}

fn units(metres: f64) -> u32 {
    // La conversion borne d'elle-même : négatif donne 0, trop grand le maximum.
    (metres / UNIT).round() as u32
}

impl Rubber {
    /// Rien ne distingue ces pneus de pneus neufs et froids.
    #[must_use]
    pub fn is_new(&self) -> bool {
        *self == Self::default()
    }

    /// Gomme perdue par chaque bande (mm) : côté caisse, centre, côté extérieur.
    #[must_use]
    pub fn lost_mm(&self, wheel: usize) -> [f32; BANDS] {
        self.lost[wheel].map(|u| metres(u) * 1000.0)
    }

    /// Creux du méplat (mm).
    #[must_use]
    pub fn flat_mm(&self, wheel: usize) -> f32 {
        metres(self.flat[wheel]) * 1000.0
    }

    /// Usure de la bande la plus usée : 0 neuf, 1 au témoin légal.
    #[must_use]
    pub fn wear(&self, wheel: usize) -> f32 {
        let most = self.lost[wheel].into_iter().max().map_or(0.0, metres);
        (most / (NEW_DEPTH - LEGAL_DEPTH)).min(1.0)
    }

    /// Usé jusqu'à la toile, sur une bande ou au fond d'un méplat.
    #[must_use]
    pub fn shows_cords(&self, wheel: usize) -> bool {
        let most = self.lost[wheel].into_iter().max().map_or(0.0, metres);
        most + metres(self.flat[wheel]) >= CORDS
    }

    /// Use les bandes de `share` (0 à 1) d'un pneu entier : 1 l'amène au témoin légal.
    pub fn set_wear(&mut self, wheel: usize, bands: [f32; BANDS]) {
        self.lost[wheel] =
            bands.map(|b| units(f64::from(b.clamp(0.0, 1.4) * (NEW_DEPTH - LEGAL_DEPTH))));
    }

    /// Marque le pneu : hernie (0 à 1) et méplat (mm).
    pub fn hurt(&mut self, wheel: usize, bulge: Option<f32>, flat_mm: Option<f32>) {
        if let Some(b) = bulge {
            // Une hernie pleine éclate au tour suivant : la dernière marche reste au moteur.
            self.bulge[wheel] = (b.clamp(0.0, 1.0) * 254.0).round() as u8;
        }
        if let Some(mm) = flat_mm {
            self.flat[wheel] = units(f64::from(mm.clamp(0.0, 10.0)) * 1e-3);
        }
    }

    /// Monte un pneu neuf et froid.
    pub fn renew(&mut self, wheel: usize) {
        self.core[wheel] = self.ambient;
        self.air[wheel] = self.ambient;
        self.lost[wheel] = [0; BANDS];
        self.flat[wheel] = 0;
        self.bulge[wheel] = 0;
    }

    /// Le pneu ne tient plus sur la jante, déchiqueté : plus rien que du métal au sol.
    pub fn shred(&mut self, wheel: usize) {
        self.lost[wheel] = [u32::MAX; BANDS];
    }

    /// Il n'en reste que la jante.
    #[must_use]
    pub fn on_rim(&self, wheel: usize) -> bool {
        self.lost[wheel] == [u32::MAX; BANDS]
    }

    /// Secousse que sent le conducteur : écart au rond (mm) et tours par seconde.
    #[must_use]
    pub fn shake(&self, wheel: usize, spin: f32) -> (f32, f32) {
        let bulge = BULGE_HEIGHT * f32::from(self.bulge[wheel]) / 255.0;
        (self.flat_mm(wheel).max(bulge), spin.abs() / TAU)
    }

    /// Ajoute l'encodage exact à `out`.
    pub fn encode(&self, out: &mut Vec<u8>) {
        let floats = std::iter::once(self.ambient)
            .chain(self.core)
            .chain(self.air);
        for f in floats {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for u in self.lost.iter().flatten().chain(&self.flat) {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&self.bulge);
    }

    /// Relit [`Self::encode`]. `None` si la taille ne correspond pas.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != RUBBER_BYTES {
            return None;
        }
        let (words, bulge) = bytes.as_chunks::<4>().0.split_at(RUBBER_BYTES / 4 - 1);
        let mut it = words.iter().copied();
        let mut word = || it.next().unwrap_or_default();
        let ambient = f32::from_le_bytes(word());
        let mut four = || std::array::from_fn(|_| f32::from_le_bytes(word()));
        let (core, air) = (four(), four());
        Some(Self {
            ambient,
            core,
            air,
            lost: std::array::from_fn(|_| std::array::from_fn(|_| u32::from_le_bytes(word()))),
            flat: std::array::from_fn(|_| u32::from_le_bytes(word())),
            bulge: *bulge.first()?,
        })
    }
}

/// Ce qu'un pneu subit pendant un pas.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Effort {
    /// Énergie perdue en glissement, puis à déformer le pneu (J).
    pub slip: f32,
    pub flex: f32,
    /// Part de [`Self::slip`] perdue roue bloquée (J).
    pub locked: f32,
    /// Appui moyen vers le bord extérieur (−1 côté caisse, 1 côté extérieur).
    pub tilt: f32,
    /// Plus grande charge du pas, et charge au repos (N).
    pub peak: f32,
    pub rest: f32,
    /// Vitesse (m/s) et eau (0 à 1).
    pub speed: f32,
    pub wet: f32,
}

// ----- Adhérence et raideur -----

/// Adhérence selon la température de la gomme (Sensors 2022, 22, 6380, équation 8, 205/65 R15) :
/// `µ = µmax + 1 − cosh((T − 88 °C) / 50 °C)`, µmax = 1,1.
const BEST: f32 = 88.0;
const SPREAD: f32 = 50.0;
const MOST: f32 = 1.1;
/// Adhérence d'un pneu ordinaire sur bitume sec, haut de la fourchette publiée (0,8 à 0,9, Wong) :
/// la formule n'est pas prolongée en dessous. Son essai, sur tapis roulant, part de 0,7 à froid :
/// aucune voiture en bon état ne freine aussi mal sur une vraie route.
const COLD: f32 = 0.9;

/// Adhérence d'une gomme à `skin` °C, relative à la meilleure.
#[must_use]
pub fn warmth(skin: f32) -> f32 {
    let law = MOST + 1.0 - ((skin - BEST) / SPREAD).clamp(-3.0, 3.0).cosh();
    law.max(COLD) / MOST
}

/// Raideur de dérive (N/rad) d'un 205/65 R15 sous `load` newtons, mêmes essais, équation 7 :
/// `52 000 sin(2,7 atan(0,000 11 F))`.
fn stiffness_205(load: f32) -> f32 {
    // Même courbe à 0,4 % près, sans trigonométrie : ce calcul revient à chaque pas de roue. Au-delà
    // de ses 6 000 N d'essai, elle finirait par plonger : arrêtée après son sommet.
    let x = (1.1e-4 * load).min(0.847);
    let y = x * x;
    52_000.0 * x * (2.696_34 + y * (-4.016_69 + y * (3.709_74 - 1.651_85 * y)))
}

/// Charge maximale (N) de ce pneu, indice 94.
pub(super) const CAPACITY_205: f32 = 670.0 * GRAVITY;
/// Une voiture demande à ses pneus les plus chargés cette part de leur maximum.
const USED_CAPACITY: f32 = 0.6;

/// Charge maximale d'un pneu (N) : donnée, sinon déduite du poids de la voiture.
#[must_use]
pub fn capacity(p: &RealCarParams) -> f32 {
    if p.tyre_max_load > 0.0 {
        return p.tyre_max_load;
    }
    let most = p.front_weight.max(1.0 - p.front_weight);
    0.5 * most * p.mass * GRAVITY / USED_CAPACITY
}

/// Raideur de dérive (N/rad) d'un pneu qui porte au plus `capacity`, sous `load` newtons.
#[must_use]
pub fn cornering_stiffness(load: f32, capacity: f32) -> f32 {
    let scale = capacity / CAPACITY_205;
    stiffness_205(load / scale) * scale
}

/// Résistance au roulement à `core` °C, relative à celle d'un pneu à la température de l'essai
/// normalisé : −1,7 % par degré (KTH 2024), et 2,3 fois plus à 10 °C qu'à 60 °C (Wong).
#[must_use]
pub fn rolling_warmth(core: f32) -> f32 {
    (-0.0167 * (core - TESTED_CORE)).clamp(-2.0, 2.0).exp()
}

/// Température (°C) du cœur pendant l'essai normalisé de roulement (ISO 28580), en régime.
const TESTED_CORE: f32 = 44.0;

// ----- Chaleur -----

/// Pneu de référence : 205/55 R16.
const RADIUS: f32 = 0.316;
/// Capacités thermiques (J/K) : un demi-millimètre de gomme en surface, la carcasse, l'air.
const SKIN_HEAT: f32 = 330.0;
const CORE_HEAT: f32 = 13_600.0;
const AIR_HEAT: f32 = 86.0;
/// Échanges (W/K) : cœur vers surface, cœur vers air enfermé, air enfermé vers jante.
const THROUGH: f32 = 20.0;
const INSIDE: f32 = 7.0;
const RIM: f32 = 1.5;
/// Échanges avec le dehors à l'arrêt (W/K) et par m/s : surface (air et route), puis flancs.
const SKIN_OUT: (f32, f32) = (8.0, 2.16);
const SIDE_OUT: (f32, f32) = (6.0, 0.72);
/// Part de la chaleur du glissement qui reste dans le pneu ; la route prend l'autre.
const KEPT: f32 = 0.5;
/// Au-delà, la gomme fond et part en fumée avec sa chaleur ; plus rien ne reste à la seconde (°C).
/// Choix, sans mesure en face.
const MELTS: (f32, f32) = (150.0, 260.0);

/// Températures (°C) d'un pneu : surface, cœur, air enfermé.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Warmth {
    pub skin: f32,
    pub core: f32,
    pub air: f32,
}

impl Warmth {
    /// Tout le pneu à la même température.
    #[must_use]
    pub fn even(temperature: f32) -> Self {
        Self {
            skin: temperature,
            core: temperature,
            air: temperature,
        }
    }

    /// Chaleur reçue et perdue en `dt` secondes par un pneu de `radius` m, dehors à `outside` °C.
    #[must_use]
    pub fn after(self, radius: f32, e: &Effort, outside: f32, dt: f32) -> Self {
        let size = radius / RADIUS;
        let (area, bulk) = (size * size, size * size * size);
        let wind = |(still, moving): (f32, f32)| (still + moving * e.speed) * area;
        let out = wind(SKIN_OUT) * (1.0 + 2.0 * e.wet);
        let side = wind(SIDE_OUT);
        let (through, inside, rim) = (THROUGH * area, INSIDE * area, RIM * area);
        // Chaque nœud est résolu avec sa propre perte au pas d'après : stable même pour une voiture
        // garée, relue toutes les deux secondes.
        let settle = |from: f32, heat: f32, joules: f32, links: [(f32, f32); 3]| {
            let lost: f32 = links.iter().map(|l| l.0).sum();
            let got: f32 = links.iter().map(|l| l.0 * l.1).sum();
            ((from * heat + joules + got * dt) / (heat + lost * dt)).clamp(-60.0, 400.0)
        };
        let skin = settle(
            self.skin,
            SKIN_HEAT * area,
            KEPT * e.slip * ((MELTS.1 - self.skin) / (MELTS.1 - MELTS.0)).clamp(0.0, 1.0),
            [(out, outside), (through, self.core), (0.0, 0.0)],
        );
        let core = settle(
            self.core,
            CORE_HEAT * bulk,
            e.flex,
            [(side, outside), (through, skin), (inside, self.air)],
        );
        let air = settle(
            self.air,
            AIR_HEAT * bulk,
            0.0,
            [(inside, core), (rim, outside), (0.0, 0.0)],
        );
        Self { skin, core, air }
    }
}

/// Chaleur (W) que perd un pneu vers l'air, la route et la jante.
#[cfg(test)]
pub(super) fn thermal_loss(w: &Warmth, radius: f32, e: &Effort, outside: f32) -> f32 {
    let area = (radius / RADIUS).powi(2);
    let wind = |(still, moving): (f32, f32)| (still + moving * e.speed) * area;
    wind(SKIN_OUT) * (1.0 + 2.0 * e.wet) * (w.skin - outside)
        + wind(SIDE_OUT) * (w.core - outside)
        + RIM * area * (w.air - outside)
}

// ----- Usure -----

/// Gomme perdue (kg) par joule de glissement, à 20 °C : réglée sur le pneu de référence européen,
/// 50 mg/km par tonne (Vehicles 2025, 7, 91), et sur rien d'autre.
const LOSS: f32 = 4.93e-9;
/// Effet de la température de l'air, par degré, de 9 à 29 °C (Lubricants 2024, 12, 338).
const LOSS_PER_DEGREE: f32 = 0.027;
/// Masse volumique de la gomme (kg/m³), part de la largeur qui touche, part de creux.
const RUBBER_DENSITY: f32 = 1150.0;
const CONTACT_WIDTH: f32 = 0.75;
const VOID: f32 = 0.348;
/// Une roue bloquée arrache des morceaux de gomme fondue : usure par joule multipliée d'autant.
/// Choix, sans mesure en face.
const TORN: f32 = 10.0;

/// Largeur (m) d'un pneu de rayon `radius` : 205 mm pour 0,316 m.
#[must_use]
pub fn section_width(radius: f32) -> f32 {
    0.65 * radius
}

/// Masse de gomme (kg) par mètre de profondeur, sur tout le tour.
#[must_use]
pub fn tread_mass(radius: f32) -> f32 {
    let width = CONTACT_WIDTH * section_width(radius);
    RUBBER_DENSITY * width * (1.0 - VOID) * TAU * radius
}

/// Gomme perdue (kg) pour `slip` joules de glissement, dehors à `outside` °C.
#[must_use]
pub fn lost_mass(p: &RealCarParams, slip: f32, skin: f32, outside: f32) -> f32 {
    let season = 1.0 + LOSS_PER_DEGREE * (outside.clamp(9.0, 29.0) - 20.0);
    let over = ((skin - BEST) / SPREAD).max(0.0);
    // Une gomme de tendreté 0,4, celle d'une berline, est celle des mesures.
    let rubber = (0.5 + p.tyre_softness) / 0.9;
    slip * LOSS * season * (1.0 + over * over) * rubber * p.tyre_wear_rate
}

/// Part de l'usure prise par chaque bande, de moyenne 1. `inflated` : pression rapportée à la
/// bonne ; `tilt` : appui vers le bord extérieur. Le sens est connu, les pentes sont un choix.
#[must_use]
pub fn band_shares(inflated: f32, tilt: f32) -> [f32; BANDS] {
    let round = (inflated - 1.0).clamp(-0.6, 0.6);
    let edge = 1.0 - 0.5 * round;
    let tilt = tilt.clamp(-0.8, 0.8);
    [edge * (1.0 - tilt), 1.0 + round, edge * (1.0 + tilt)]
}

/// Longueur (m) de l'empreinte au sol : la pression porte la charge.
#[must_use]
pub fn footprint(load: f32, pressure: f32, radius: f32) -> f32 {
    let width = CONTACT_WIDTH * section_width(radius);
    (load / (pressure.max(0.3) * 1e5 * width)).clamp(0.02, radius)
}

// ----- Fin de vie -----

/// Écart au rond (mm) d'une hernie prête à éclater.
const BULGE_HEIGHT: f32 = 12.0;
/// Flanc (part du rayon) écrasé contre la jante : au-delà, un trottoir ou un trou coupe des fils.
const SIDEWALL: f32 = 0.27;

/// Charge, en multiple de celle au repos, à partir de laquelle un appui est un choc.
const SHOCK: f32 = 2.0;

/// Charge (N) qui pince le flanc entre la jante et l'obstacle, à `pressure` bars.
#[must_use]
pub fn pinch_load(pressure: f32, radius: f32) -> f32 {
    super::tyre::vertical_stiffness(pressure) * SIDEWALL * radius
}

/// Ce qui a tué le pneu pendant un pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Rien : il roule encore.
    None,
    Burst,
}

impl Rubber {
    /// Fait vieillir la roue `wheel` d'un pas. `skin` : température de sa surface ; `air_left` :
    /// part d'air restante. Rend la nouvelle température de surface, et si le pneu éclate.
    pub fn age(
        &mut self,
        p: &RealCarParams,
        wheel: usize,
        (skin, air_left, burst): (f32, f32, bool),
        e: &Effort,
        dt: f32,
    ) -> (f32, End) {
        let radius = p.wheel_radius;
        let before = Warmth {
            skin,
            core: self.core[wheel],
            air: self.air[wheel],
        };
        let now = before.after(radius, e, self.ambient, dt);
        self.core[wheel] = now.core;
        self.air[wheel] = now.air;
        if burst {
            // Un pneu à plat broie sa carcasse : il finit en lambeaux.
            if now.core > super::tyre::BURST_TEMPERATURE {
                self.shred(wheel);
            }
            return (now.skin, End::None);
        }
        let pressure = hot_pressure(p.tyre_pressure, air_left, now.air);
        let around = tread_mass(radius);
        if e.locked > 0.0 {
            let mass = lost_mass(p, e.locked, now.skin, self.ambient) * TORN;
            let share = 2.0 * PI * radius / footprint(e.rest, pressure, radius);
            self.flat[wheel] =
                self.flat[wheel].saturating_add(units(f64::from(mass / around * share)));
        }
        let mass = lost_mass(p, e.slip - e.locked, now.skin, self.ambient);
        let shares = band_shares(pressure / (p.tyre_best_pressure * 1.1).max(0.1), e.tilt);
        let total: f32 = shares.iter().sum();
        for (lost, share) in self.lost[wheel].iter_mut().zip(shares) {
            let depth = mass / around * share * BANDS as f32 / total;
            *lost = lost
                .saturating_add(units(f64::from(depth)))
                .min(u32::MAX - 1);
        }
        // Il faut un choc : un pneu mou qui porte seulement la voiture n'a pas de fil coupé.
        let pinch = e.peak / pinch_load(pressure, radius).max(SHOCK * e.rest);
        if pinch > 1.0 {
            let hurt = (200.0 * (pinch - 1.0) + 40.0).min(255.0) as u8;
            self.bulge[wheel] = self.bulge[wheel].saturating_add(hurt);
        }
        // Une hernie n'a plus tous ses fils : elle cède plus tôt à la chaleur.
        let weak = f32::from(self.bulge[wheel]) / 255.0;
        let ends = now.core > super::tyre::BURST_TEMPERATURE - 90.0 * weak
            || self.bulge[wheel] == u8::MAX
            || self.shows_cords(wheel);
        (now.skin, if ends { End::Burst } else { End::None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_is_exact() {
        let mut r = Rubber {
            ambient: 7.5,
            core: [40.0, 41.0, 42.0, 43.0],
            air: [30.0, 31.0, 32.0, 33.0],
            flat: [1, 2, 3, 4],
            bulge: [0, 9, 0, 255],
            ..Rubber::default()
        };
        r.set_wear(2, [0.1, 0.5, 0.9]);
        let mut bytes = Vec::new();
        r.encode(&mut bytes);
        assert_eq!(bytes.len(), RUBBER_BYTES);
        assert_eq!(Rubber::decode(&bytes), Some(r));
        assert_eq!(Rubber::decode(&bytes[1..]), None);
        assert!((r.wear(2) - 0.9).abs() < 1e-5);
    }

    #[test]
    fn slow_wear_is_never_rounded_away() {
        let p = RealCarParams::default();
        let e = Effort {
            slip: 4.0,
            speed: 20.0,
            rest: 3500.0,
            ..Effort::default()
        };
        // Presque au bout de sa vie : un pas de plus compte autant qu'au premier jour.
        let step = |worn: f32| {
            let mut r = Rubber::default();
            r.set_wear(0, [worn; 3]);
            let before = r.lost[0][1];
            r.age(&p, 0, (20.0, 1.0, false), &e, 0.05);
            r.lost[0][1] - before
        };
        assert!(step(0.0) > 10, "{}", step(0.0));
        assert_eq!(step(0.0), step(0.99));
    }

    #[test]
    fn pressure_and_camber_choose_the_band() {
        let [inner, middle, outer] = band_shares(1.4, 0.0);
        assert!(middle > 1.2 * inner && inner == outer);
        let [inner, middle, _] = band_shares(0.6, 0.0);
        assert!(inner > 1.2 * middle);
        let [inner, _, outer] = band_shares(1.0, 0.4);
        assert!(outer > 1.5 * inner);
        for (i, t) in [(0.5, 0.3), (1.0, 0.0), (1.6, -0.8)] {
            let sum: f32 = band_shares(i, t).iter().sum();
            assert!((sum - 3.0).abs() < 1e-5, "{sum}");
        }
    }

    #[test]
    fn a_long_step_never_overshoots() {
        let e = Effort {
            speed: 40.0,
            wet: 1.0,
            ..Effort::default()
        };
        let hot = Warmth::even(120.0);
        let far = hot.after(0.32, &e, 10.0, 600.0);
        for t in [far.skin, far.core, far.air] {
            assert!((10.0..120.0).contains(&t), "{far:?}");
        }
    }

    #[test]
    fn a_pothole_raises_a_bulge_then_bursts_it() {
        let p = RealCarParams::default();
        let hit = Effort {
            peak: 1.2 * pinch_load(p.tyre_pressure, p.wheel_radius),
            rest: 3500.0,
            speed: 15.0,
            ..Effort::default()
        };
        let mut r = Rubber::default();
        assert_eq!(r.age(&p, 1, (20.0, 1.0, false), &hit, 0.05).1, End::None);
        assert!(r.bulge[1] > 0 && r.shake(1, 40.0).0 > 1.0);
        let ends = (0..4).any(|_| r.age(&p, 1, (20.0, 1.0, false), &hit, 0.05).1 == End::Burst);
        assert!(ends, "{r:?}");
    }

    #[test]
    fn a_parked_car_on_a_flat_tyre_gets_no_bulge() {
        let p = RealCarParams::default();
        let parked = Effort {
            peak: 3600.0,
            rest: 3500.0,
            ..Effort::default()
        };
        let mut r = Rubber::default();
        for _ in 0..20 {
            assert_eq!(r.age(&p, 0, (20.0, 0.0, false), &parked, 0.05).1, End::None);
        }
        assert_eq!(r.bulge[0], 0);
    }
}
