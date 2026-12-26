//! Banc de pneu (phase 207) : un pneu seul, dont on impose la charge, la dérive, le glissement, le
//! carrossage, la vitesse, le sol et l'eau ; puis les quatre pneus d'une voiture conduite comme
//! dans les campagnes d'usure publiées.

use serde::Serialize;

use super::params::RealCarParams;
use super::rubber::{BANDS, Effort, Warmth, band_shares, capacity, lost_mass, tread_mass};
use super::state::{AIR_TEMPERATURE, CarState};
use super::tyre::{Tyre, TyreForce, UnderWheel, hot_pressure};
use crate::physics::GRAVITY;
use crate::real::params::AIR_DENSITY;
use crate::surface::Surface;

/// Ce qu'on impose au pneu.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Setting {
    /// Charge (N).
    pub load: f32,
    /// Dérive et carrossage (degrés).
    pub slip_angle: f32,
    pub camber: f32,
    /// Glissement (0 roule, −1 bloqué).
    pub slip: f32,
    /// Vitesse (km/h).
    pub kmh: f32,
    pub surface: Surface,
    /// Hauteur d'eau (mm).
    pub water: f32,
    /// Pression à froid (bar).
    pub pressure: f32,
    /// Températures du pneu, et de l'air dehors (°C).
    pub warmth: Warmth,
    pub outside: f32,
    /// Usure (0 neuf, 1 au témoin légal) et pneu à plat (0 à 1).
    pub wear: f32,
    pub flat: f32,
}

impl Setting {
    /// Pneu de `p` tiède, à sa charge au repos, sur une route sèche.
    #[must_use]
    pub fn of(p: &RealCarParams) -> Self {
        Self {
            load: 0.25 * p.mass * GRAVITY,
            slip_angle: 0.0,
            camber: 0.0,
            slip: 0.0,
            kmh: 60.0,
            surface: Surface::Asphalt,
            water: 0.0,
            pressure: p.tyre_pressure,
            warmth: Warmth::even(AIR_TEMPERATURE),
            outside: AIR_TEMPERATURE,
            wear: 0.0,
            flat: 0.0,
        }
    }

    /// Le pneu dans cet état.
    #[must_use]
    pub fn tyre(&self, p: &RealCarParams) -> Tyre {
        let under = UnderWheel {
            wet: (self.water / se_sky::FILM).clamp(0.0, 1.0),
            depth: Some(self.water),
        };
        let mut p = *p;
        p.tyre_pressure = self.pressure;
        let nominal = 0.25 * p.mass * GRAVITY;
        let on = self.surface.grip(under.wet, 0.0, p.tyre_winter);
        let mut car = CarState::default();
        car.tyre_temp[0] = self.warmth.skin;
        car.rubber.core[0] = self.warmth.core;
        car.rubber.air[0] = self.warmth.air;
        car.rubber.set_wear(0, [self.wear; BANDS]);
        let speed = self.kmh / 3.6;
        let flat = self.flat;
        if p.has_measured_tyres() {
            Tyre::measured(&p, on, under, speed, (&car, 0), (1.0, flat), nominal)
        } else {
            let skin = self.warmth.skin;
            Tyre::new(&p, on, under, speed, skin, self.wear, (1.0, flat), nominal)
        }
    }

    /// Efforts mesurés par le banc.
    #[must_use]
    pub fn force(&self, p: &RealCarParams) -> TyreForce {
        let angle = self.slip_angle.to_radians().tan();
        let lean = self.camber.to_radians();
        self.tyre(p).force(self.slip, angle, self.load, lean)
    }

    /// Raideur de dérive (N/rad) sous cette charge.
    #[must_use]
    pub fn cornering_stiffness(&self, p: &RealCarParams) -> f32 {
        const SMALL: f32 = 1e-3;
        self.tyre(p).force(0.0, SMALL, self.load, 0.0).lat.abs() / SMALL
    }
}

/// Un instant d'un essai où le pneu chauffe.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Heating {
    pub seconds: f32,
    pub warmth: Warmth,
    /// Pression au manomètre (bar), adhérence utilisée, résistance au roulement.
    pub pressure: f32,
    pub grip: f32,
    pub rolling: f32,
}

/// Fait tourner le pneu réglé `at` pendant `seconds` secondes ; un point toutes les `every`.
#[must_use]
pub fn heat_up(p: &RealCarParams, at: &Setting, seconds: f32, every: f32) -> Vec<Heating> {
    const STEP: f32 = 0.05;
    let speed = at.kmh / 3.6;
    let mut now = *at;
    let mut out = Vec::new();
    let mut next = 0.0;
    for k in 0..=(seconds / STEP).round() as u32 {
        let time = k as f32 * STEP;
        let tyre = now.tyre(p);
        let f = now.force(p);
        if time + 1e-3 >= next {
            next += every;
            out.push(Heating {
                seconds: time,
                warmth: now.warmth,
                pressure: hot_pressure(at.pressure, 1.0, now.warmth.air),
                grip: f.long.hypot(f.lat) / at.load,
                rolling: tyre.flex,
            });
        }
        let across = f.lat.abs() * speed * at.slip_angle.to_radians().sin().abs();
        let e = Effort {
            slip: ((f.long * at.slip).abs() * speed + across) * STEP,
            flex: tyre.flex * at.load * speed * STEP,
            speed,
            wet: (at.water / se_sky::FILM).clamp(0.0, 1.0),
            ..Effort::default()
        };
        now.warmth = now.warmth.after(p.wheel_radius, &e, at.outside, STEP);
    }
    out
}

/// Pneu et essai de roulement normalisé (ISO 28580) : 80 % de la charge maximale, 80 km/h, air à
/// 25 °C, pneu de classe A (6,5 N/kN). Rend l'état du pneu en régime.
#[must_use]
pub fn rolling_test(p: &RealCarParams) -> Heating {
    let mut class_a = *p;
    class_a.tyre_measured = 1.0;
    class_a.rolling_resistance = 6.5e-3;
    let at = Setting {
        load: 0.8 * capacity(p),
        kmh: 80.0,
        outside: 25.0,
        warmth: Warmth::even(25.0),
        ..Setting::of(p)
    };
    let run = heat_up(&class_a, &at, 3600.0, 3600.0);
    run.last().copied().unwrap_or(Heating {
        seconds: 0.0,
        warmth: at.warmth,
        pressure: at.pressure,
        grip: 0.0,
        rolling: 0.0,
    })
}

/// Vitesse (km/h) où le pneu gonflé à `pressure` bars a perdu la moitié de ce que l'eau peut lui
/// prendre, sur une route inondée : lue sur ses efforts, pas sur la loi.
#[must_use]
pub fn floats_at(p: &RealCarParams, pressure: f32) -> f32 {
    let at = Setting {
        water: 10.0,
        // Usé : ses sculptures n'évacuent plus rien.
        wear: 1.0,
        pressure,
        ..Setting::of(p)
    };
    let mu = |kmh: f32| Setting { kmh, ..at }.tyre(p).mu;
    let half = 0.5 * (mu(20.0) + mu(300.0));
    let (mut low, mut high) = (20.0f32, 300.0f32);
    for _ in 0..30 {
        let middle = 0.5 * (low + high);
        if mu(middle) > half {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

// ----- Usure sur la route -----

/// Conduite mesurée pendant une campagne d'usure.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Drive {
    /// Vitesse moyenne (km/h) et température de l'air (°C).
    pub kmh: f32,
    pub outside: f32,
    /// Écarts types de l'accélération, en long puis en travers (m/s²).
    pub along: f32,
    pub across: f32,
}

/// Usure relevée pour une conduite.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WearReport {
    /// Gomme perdue par la voiture (mg/km).
    pub mg_km: f32,
    /// Part perdue par l'essieu avant.
    pub front: f32,
    /// Profondeur perdue en 10 000 km par un pneu avant, puis arrière (mm).
    pub depth_mm: [f32; 2],
    /// La même, bande par bande, pour un pneu avant : côté caisse, centre, côté extérieur.
    pub bands_mm: [f32; BANDS],
    /// Températures d'un pneu avant.
    pub warmth: Warmth,
}

/// Milieux de sept tranches égales de la loi normale : une conduite ordinaire, sans tirage.
const NORMAL: [f32; 7] = [-1.576, -0.791, -0.366, 0.0, 0.366, 0.791, 1.576];

/// Glissements d'un pneu qui doit donner `long` et `lat` newtons sous `load`, et la chaleur que
/// cela coûte par mètre (J).
fn slip_for(tyre: &Tyre, (long, lat): (f32, f32), load: f32) -> f32 {
    let asked = long.hypot(lat);
    let part = (asked / (tyre.grip_at(load) * load)).min(1.0);
    if part <= 0.0 {
        return 0.0;
    }
    // Inverse de `1,5 σ − 0,5 σ³`.
    let sigma = 2.0 * (part.asin() / 3.0).sin();
    let ratio = sigma * long / asked * tyre.ratio_at(load);
    let angle = sigma * lat / asked * tyre.angle_at(load);
    (long * ratio).abs() + (lat * angle).abs()
}

/// Usure des pneus de `p` pour la conduite `drive`, en régime.
#[must_use]
pub fn wear_of(p: &RealCarParams, drive: &Drive) -> WearReport {
    let speed = drive.kmh / 3.6;
    let base = Setting {
        kmh: drive.kmh,
        outside: drive.outside,
        warmth: Warmth::even(drive.outside),
        ..Setting::of(p)
    };
    let scale = |values: [f32; 7], spread: f32| {
        let own = (values.iter().map(|v| v * v).sum::<f32>() / 7.0).sqrt();
        values.map(|v| v * spread / own)
    };
    let (alongs, acrosses) = (scale(NORMAL, drive.along), scale(NORMAL, drive.across));
    let weight = p.mass * GRAVITY;
    let shares = [p.front_weight, 1.0 - p.front_weight];
    let mut warmth = [base.warmth; 2];
    let mut slips = [0.0f32; 2];
    let mut tilts = [0.0f32; 2];
    // La chaleur change l'adhérence et le roulement, qui changent la chaleur : deux passes de trop.
    for _ in 0..4 {
        let drag = 0.5 * AIR_DENSITY * p.drag_area * speed * speed;
        for axle in 0..2 {
            let rest = 0.5 * weight * shares[axle];
            let tyre = Setting {
                warmth: warmth[axle],
                ..base
            }
            .tyre(p);
            let roll = weight * tyre.flex;
            let (mut slip, mut tilt) = (0.0, 0.0);
            for along in alongs {
                let push = p.mass * along + drag + roll;
                let part = if push > 0.0 {
                    [p.front_drive, 1.0 - p.front_drive][axle]
                } else {
                    [p.brake_bias, 1.0 - p.brake_bias][axle]
                };
                let end = if axle == 0 { -1.0 } else { 1.0 };
                let shift = 0.5 * end * p.mass * along * p.cg_height / p.wheelbase;
                for across in acrosses {
                    // Report de charge du virage, partagé entre les essieux selon leur poids ; ce
                    // pneu est tantôt dehors, tantôt dedans.
                    let lean = p.mass * across * p.cg_height / p.track * shares[axle];
                    let load = (rest + shift + lean).max(50.0);
                    let lat = p.mass * across * shares[axle] * load / (2.0 * rest);
                    let toe = [p.toe_front, p.toe_rear][axle].to_radians();
                    let pinch = 1.5 * tyre.grip_at(load) * load / tyre.angle_at(load) * toe;
                    let used = slip_for(&tyre, (0.5 * push * part, lat + pinch), load);
                    slip += used / 49.0;
                    tilt += used / 49.0 * 0.5 * (lat + pinch) / load;
                }
            }
            slips[axle] = slip;
            let camber = [p.camber_front, p.camber_rear][axle].to_radians();
            tilts[axle] = tilt / slip.max(1e-9) - 4.0 * camber;
            // Une demi-heure à cette allure, sur ce que garde le pneu.
            let e = Effort {
                slip: slip * speed * 5.0,
                flex: tyre.flex * rest * speed * 5.0,
                speed,
                ..Effort::default()
            };
            warmth[axle] = (0..720).fold(warmth[axle], |w, _| {
                w.after(p.wheel_radius, &e, drive.outside, 5.0)
            });
        }
    }
    let around = tread_mass(p.wheel_radius);
    // Par pneu, pour un kilomètre (kg).
    let mass: [f32; 2] = std::array::from_fn(|axle| {
        lost_mass(p, slips[axle] * 1000.0, warmth[axle].skin, drive.outside)
    });
    let total = 2.0 * (mass[0] + mass[1]);
    let depth = mass.map(|m| m / around * 1.0e4 * 1000.0);
    let pressure = hot_pressure(p.tyre_pressure, 1.0, warmth[0].air);
    let bands = band_shares(pressure / (p.tyre_best_pressure * 1.1).max(0.1), tilts[0]);
    let sum: f32 = bands.iter().sum();
    WearReport {
        mg_km: total * 1.0e6,
        front: 2.0 * mass[0] / total.max(1e-12),
        depth_mm: depth,
        bands_mm: bands.map(|b| depth[0] * b * BANDS as f32 / sum),
        warmth: warmth[0],
    }
}

/// Une route de la campagne européenne de 2024 en Espagne et en Chine (Lubricants 2024, 12, 338).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MeasuredRoute {
    pub name: &'static str,
    pub drive: Drive,
    /// Usure mesurée (mg/km), calculée des pesées et de la distance.
    pub measured: f32,
}

const fn route(name: &'static str, drive: [f32; 4], measured: f32) -> MeasuredRoute {
    let [kmh, outside, along, across] = drive;
    MeasuredRoute {
        name,
        drive: Drive {
            kmh,
            outside,
            along,
            across,
        },
        measured,
    }
}

/// Les six routes : trois en Espagne, trois en Chine.
pub const ROUTES: [MeasuredRoute; 6] = [
    route("espagne/ville", [32.8, 24.4, 0.70, 0.72], 123.0),
    route("espagne/campagne", [65.4, 22.1, 0.65, 1.02], 80.0),
    route("espagne/autoroute", [105.4, 26.6, 0.41, 0.54], 22.0),
    route("chine/ville", [41.7, 14.0, 0.92, 0.72], 64.0),
    route("chine/campagne", [53.8, 13.0, 0.74, 0.79], 37.0),
    route("chine/autoroute", [98.0, 16.0, 0.56, 0.61], 34.0),
];

/// Voiture de cette campagne : 1 650 kg à bord compris, traction, pneus 225/60 R18 100V à 2,4 bar.
#[must_use]
pub fn campaign_car() -> RealCarParams {
    RealCarParams {
        mass: 1650.0,
        front_weight: 0.58,
        wheelbase: 2.7,
        wheel_radius: 0.3636,
        tyre_measured: 1.0,
        tyre_max_load: 800.0 * GRAVITY,
        ..RealCarParams::default()
    }
}

/// Voiture et conduite de l'essai européen du pneu de référence (Vehicles 2025, 7, 91) : 67 % de la
/// charge maximale, 56/44, 2,5 bar. C'est l'essai qui règle l'usure par joule.
#[must_use]
pub fn reference_test() -> (RealCarParams, Drive) {
    let load = 615.0 * GRAVITY;
    let p = RealCarParams {
        mass: 4.0 * 0.67 * 615.0,
        front_weight: 0.56,
        wheel_radius: 0.3175,
        tyre_pressure: 2.5,
        tyre_best_pressure: 2.5,
        tyre_measured: 1.0,
        tyre_max_load: load,
        ..RealCarParams::default()
    };
    let drive = Drive {
        kmh: 75.0,
        outside: 20.0,
        along: 0.45,
        across: 0.93,
    };
    (p, drive)
}

// ----- Courbes -----

/// Ce qu'un essai fait varier, le reste gardant le réglage demandé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sweep {
    /// Raideur de dérive selon la charge.
    Load,
    /// Effort en travers selon la dérive.
    Angle,
    /// Effort en long selon le glissement.
    Slip,
    /// Effort en travers selon le carrossage.
    Camber,
    /// Adhérence selon la vitesse, l'eau, la pression, la température de la gomme.
    Speed,
    Water,
    Temperature,
    /// Vitesse où le pneu flotte selon sa pression.
    Pressure,
}

/// Courbe d'un essai, et celle de la mesure publiée quand elle existe.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TyreCurve {
    /// Grandeurs, avec leur unité.
    pub x: &'static str,
    pub y: &'static str,
    pub points: Vec<[f32; 2]>,
    pub expected: Vec<[f32; 2]>,
    pub source: &'static str,
}

impl Sweep {
    /// Noms acceptés par [`Self::parse`].
    pub const ALL: [(&'static str, Self); 8] = [
        ("angle", Self::Angle),
        ("slip", Self::Slip),
        ("load", Self::Load),
        ("camber", Self::Camber),
        ("speed", Self::Speed),
        ("water", Self::Water),
        ("temperature", Self::Temperature),
        ("pressure", Self::Pressure),
    ];

    /// Essai de ce nom.
    ///
    /// # Errors
    /// Le nom est inconnu : la liste des essais est rendue.
    pub fn parse(name: &str) -> Result<Self, String> {
        let found = Self::ALL.iter().find(|(n, _)| *n == name.trim());
        found.map(|(_, s)| *s).ok_or_else(|| {
            let names = Self::ALL.map(|(n, _)| n).join(", ");
            format!("essai « {name} » inconnu ; choix : {names}")
        })
    }

    /// Courbe de cet essai pour le pneu de `p` réglé `at`.
    #[must_use]
    pub fn run(self, p: &RealCarParams, at: &Setting) -> TyreCurve {
        const POINTS: u32 = 40;
        let along = |low: f32, high: f32| {
            (0..=POINTS).map(move |k| low + (high - low) * k as f32 / POINTS as f32)
        };
        let plot = |low: f32, high: f32, read: &dyn Fn(f32) -> f32| {
            along(low, high).map(|x| [x, read(x)]).collect::<Vec<_>>()
        };
        let grip = |s: Setting| s.tyre(p).grip_at(s.load);
        let load = at.load.max(1.0);
        let (x, y, points, expected, source) = match self {
            Self::Angle => {
                let read = |a| {
                    Setting {
                        slip_angle: a,
                        ..*at
                    }
                    .force(p)
                    .lat
                    .abs()
                        / load
                };
                (
                    "dérive (degrés)",
                    "effort en travers (part de la charge)",
                    plot(0.0, 15.0, &read),
                    vec![],
                    "",
                )
            }
            Self::Slip => {
                let read = |s: f32| {
                    Setting {
                        slip: -s / 100.0,
                        ..*at
                    }
                    .force(p)
                    .long
                    .abs()
                        / load
                };
                (
                    "glissement au freinage (%)",
                    "effort en long (part de la charge)",
                    plot(0.0, 100.0, &read),
                    vec![],
                    "",
                )
            }
            Self::Load => {
                let top = 6000.0 * capacity(p) / super::rubber::CAPACITY_205;
                let read = |load| Setting { load, ..*at }.cornering_stiffness(p);
                let law = |load| super::rubber::cornering_stiffness(load, capacity(p));
                (
                    "charge (N)",
                    "raideur de dérive (N/rad)",
                    plot(500.0, top, &read),
                    plot(500.0, top, &law),
                    "205/65 R15 ramené à la charge maximale de ce pneu : Sensors 2022, 22, 6380, équation 7",
                )
            }
            Self::Camber => {
                let read = |camber| Setting { camber, ..*at }.force(p).lat.abs() / load;
                (
                    "carrossage (degrés)",
                    "effort en travers (part de la charge)",
                    plot(0.0, 15.0, &read),
                    vec![],
                    "",
                )
            }
            Self::Speed => {
                let read = |kmh| grip(Setting { kmh, ..*at });
                (
                    "vitesse (km/h)",
                    "adhérence",
                    plot(10.0, 160.0, &read),
                    vec![],
                    "",
                )
            }
            Self::Water => {
                let read = |water| grip(Setting { water, ..*at });
                ("eau (mm)", "adhérence", plot(0.0, 10.0, &read), vec![], "")
            }
            Self::Temperature => {
                let read = |skin| {
                    let warmth = Warmth { skin, ..at.warmth };
                    grip(Setting { warmth, ..*at })
                };
                // La mesure donne une forme : son sommet est posé sur celui du pneu essayé.
                let best = read(88.0);
                let law = |t: f32| best * (2.1 - ((t - 88.0) / 50.0).cosh()) / 1.1;
                (
                    "surface de la gomme (°C)",
                    "adhérence",
                    plot(10.0, 130.0, &read),
                    along(58.0, 118.0).map(|t| [t, law(t)]).collect(),
                    "205/65 R15, 4 000 N, 60 km/h : Sensors 2022, 22, 6380, équation 8",
                )
            }
            Self::Pressure => (
                "pression (bar)",
                "vitesse où le pneu flotte (km/h)",
                (0..=20u8)
                    .map(|k| 1.0 + 0.15 * f32::from(k))
                    .map(|bar| [bar, floats_at(p, bar)])
                    .collect(),
                plot(1.0, 4.0, &|bar| 63.4 * bar.sqrt()),
                "relation de Horne, route inondée",
            ),
        };
        TyreCurve {
            x,
            y,
            points,
            expected,
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::real::rubber::thermal_loss;

    fn measured() -> RealCarParams {
        RealCarParams {
            tyre_measured: 1.0,
            ..RealCarParams::default()
        }
    }

    fn close(value: f32, expected: f32, share: f32, what: &str) {
        let gap = (value - expected).abs() / expected;
        assert!(gap <= share, "{what} : {value} pour {expected}");
    }

    #[test]
    fn wear_on_the_road_matches_two_published_campaigns() {
        let (p, drive) = reference_test();
        let w = wear_of(&p, &drive);
        close(
            w.mg_km / (p.mass / 1000.0),
            50.0,
            0.02,
            "pneu de référence, mg/km/t",
        );
        assert!((0.8..=1.4).contains(&w.depth_mm[0]), "{w:?}");
        close(w.depth_mm[1], 0.64, 0.1, "arrière, mm");
        // L'autre campagne ne règle rien : elle juge.
        let car = campaign_car();
        let mut mean = 0.0;
        for r in ROUTES {
            let w = wear_of(&car, &r.drive);
            assert!((22.0..=123.0).contains(&w.mg_km), "{} : {w:?}", r.name);
            let outside = 20.0;
            mean += wear_of(&car, &Drive { outside, ..r.drive }).mg_km / 6.0;
        }
        close(mean, 60.0, 0.25, "moyenne à 20 °C, mg/km");
    }

    #[test]
    fn horne_is_read_on_the_forces() {
        let p = measured();
        for bar in [1.4, 1.8, 2.3, 3.0, 3.5] {
            close(floats_at(&p, bar), 63.4 * bar.sqrt(), 0.05, "flottement");
        }
    }

    #[test]
    fn the_drum_test_settles_at_the_measured_temperatures() {
        let run = rolling_test(&measured());
        assert!((run.warmth.skin - 30.0).abs() < 3.0, "{run:?}");
        assert!((run.warmth.core - 44.0).abs() < 3.0, "{run:?}");
        // La pression monte comme sur la route : quelques dixièmes de bar.
        assert!(run.pressure > 2.5 && run.pressure < 2.8, "{run:?}");
    }

    #[test]
    fn heat_equals_the_work_of_slip_and_flex() {
        let p = measured();
        let at = Setting {
            slip_angle: 4.0,
            kmh: 60.0,
            ..Setting::of(&p)
        };
        let (speed, dt) = (at.kmh / 3.6, 0.05);
        let e = Effort {
            slip: 90.0,
            flex: 25.0,
            speed,
            ..Effort::default()
        };
        let (mut w, mut out) = (at.warmth, 0.0f64);
        let steps = 12_000;
        for _ in 0..steps {
            w = w.after(p.wheel_radius, &e, at.outside, dt);
            out += f64::from(thermal_loss(&w, p.wheel_radius, &e, at.outside) * dt);
        }
        let size = p.wheel_radius / 0.316;
        let kept = 330.0 * size * size * (w.skin - at.outside)
            + 13_600.0 * size.powi(3) * (w.core - at.outside)
            + 86.0 * size.powi(3) * (w.air - at.outside);
        // La route garde l'autre moitié de la chaleur du glissement.
        let work = steps as f32 * (0.5 * e.slip + e.flex);
        close(out as f32 + kept, work, 0.05, "chaleur, J");
    }

    #[test]
    fn a_sliding_tyre_warms_up_and_grips_better() {
        let p = measured();
        let at = Setting {
            load: 4000.0,
            slip_angle: 8.0,
            ..Setting::of(&p)
        };
        let run = heat_up(&p, &at, 20.0, 1.0);
        let (first, last) = (run[0], run[run.len() - 1]);
        // Du bitume ordinaire (0,9) au sommet mesuré (1,1), que la gomme atteint presque.
        close(last.grip / first.grip, 1.08 / 0.9, 0.05, "hausse");
        for h in run.iter().filter(|h| h.warmth.skin > 60.0) {
            let law = (2.1 - ((h.warmth.skin - 88.0) / 50.0).cosh()) / 1.1;
            close(h.grip / last.grip, law, 0.05, "adhérence à chaud");
        }
        assert!(last.warmth.skin > last.warmth.core + 30.0);
    }

    #[test]
    fn every_curve_is_finite_and_follows_its_reference() {
        let p = measured();
        let warm = Setting {
            warmth: Warmth::even(60.0),
            slip_angle: 4.0,
            ..Setting::of(&p)
        };
        for (name, sweep) in Sweep::ALL {
            assert_eq!(Sweep::parse(name), Ok(sweep));
            let c = sweep.run(&p, &warm);
            assert!(c.points.iter().flatten().all(|v| v.is_finite()), "{name}");
            assert_eq!(c.expected.is_empty(), c.source.is_empty());
            for (a, b) in c.points.iter().zip(&c.expected) {
                if (a[0] - b[0]).abs() < 1e-3 {
                    close(a[1], b[1], 0.05, name);
                }
            }
        }
        assert!(Sweep::parse("vent").is_err_and(|e| e.contains("camber")));
    }
}
