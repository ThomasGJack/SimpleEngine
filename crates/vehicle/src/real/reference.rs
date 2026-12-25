//! La voiture de référence (phase 182) : les mêmes essais que la vidéo, mesurés roue par roue et
//! comparés à ses valeurs (`docs/reference-corps-voiture`, fiche 17).
//!
//! Chaque essai conduit la voiture comme au clavier, au pas du serveur. Seul le dos-d'âne est
//! relevé plus finement : le choc d'une roue dure moins longtemps qu'un tick.

use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};
use serde::Serialize;

use super::corner::{WheelReading, readings};
use super::params::RealCarParams;
use super::sim::{step, step_exact};
use super::state::WHEELS;
use crate::controls::drive_input;
use crate::ground::Ground;
use crate::params::VehicleParams;
use crate::physics::{GRAVITY, initial_state};
use crate::state::VehicleState;

/// Pas du serveur (s).
const TICK: f32 = 0.05;
/// Pas du relevé d'un choc (s).
const SHOCK: f32 = 0.005;

/// Bosse en cosinus posée en travers de la route : longueur et hauteur (m). La vidéo ne les
/// affiche pas ; avec [`BUMP_KMH`], ce sont celles qui rendent ses charges.
pub const BUMP: [f32; 2] = [0.8, 0.11];
/// Vitesse de passage des obstacles (km/h) : sur la vidéo, l'essieu arrière atteint la bosse
/// 0,64 s après l'avant.
pub const BUMP_KMH: f32 = 14.5;
/// Distance (m) entre le départ d'un essai et le milieu de la bosse.
const BUMP_AT: f32 = 6.0;

/// Essais de la vidéo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trial {
    /// Pleins gaz depuis l'arrêt, jusqu'au passage de la quatrième.
    Accelerate,
    /// Freinage à fond jusqu'à l'arrêt, puis la caisse se stabilise.
    Brake,
    /// Roues braquées à fond, au pas.
    Steer,
    /// Virage à gauche puis à droite, à 54 km/h.
    Corner,
    /// Dos-d'âne sous les deux roues de chaque essieu.
    Bump,
    /// Le même sous les roues droites seulement.
    OneWheel,
}

impl Trial {
    /// Tous les essais, dans l'ordre de la vidéo.
    pub const ALL: [Self; 6] = [
        Self::Accelerate,
        Self::Brake,
        Self::Steer,
        Self::Corner,
        Self::Bump,
        Self::OneWheel,
    ];

    /// Nom stable (outils, scènes).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Accelerate => "accelerate",
            Self::Brake => "brake",
            Self::Steer => "steer",
            Self::Corner => "corner",
            Self::Bump => "bump",
            Self::OneWheel => "one_wheel",
        }
    }

    /// Essai de ce nom.
    ///
    /// # Errors
    /// Message qui liste les essais.
    pub fn named(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|t| t.name() == name)
            .ok_or_else(|| {
                format!(
                    "essai « {name} » inconnu ; essais : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Hauteur (m) de l'obstacle de l'essai, à `ahead` mètres du départ et `right` à droite.
    #[must_use]
    pub fn height(self, ahead: f32, right: f32) -> f32 {
        let [length, height] = BUMP;
        let along = (ahead - BUMP_AT) / length;
        let there = match self {
            Self::Bump => true,
            Self::OneWheel => right > 0.0,
            _ => false,
        };
        if there && along.abs() < 0.5 {
            height * 0.5 * (1.0 + (TAU * along).cos())
        } else {
            0.0
        }
    }
}

struct Course(Trial);

impl Ground for Course {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.0.height(-z, x)
    }

    fn water_level(&self, _: f32, _: f32) -> Option<f32> {
        None
    }
}

/// Un instant d'un essai.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Moment {
    /// Temps (s) et vitesse (km/h).
    pub time: f32,
    pub kmh: f32,
    /// Accélération en long et en travers, en g (mesurée depuis l'instant d'avant).
    pub long_g: f32,
    pub side_g: f32,
    /// Régime (tr/min) et rapport ; `cut` : la boîte change de rapport.
    pub rpm: f32,
    pub gear: i8,
    pub cut: bool,
    /// Assiette (degrés) : positif quand le nez monte, quand la voiture penche à droite.
    pub pitch: f32,
    pub roll: f32,
    /// Vitesse de lacet (degrés/s).
    pub yaw_rate: f32,
    /// Les roues : avant gauche, avant droite, arrière gauche, arrière droite.
    pub wheels: [WheelReading; WHEELS],
    #[serde(skip)]
    state: VehicleState,
}

/// Conducteur d'un essai.
struct Run<'a> {
    p: &'a RealCarParams,
    ground: Course,
    state: VehicleState,
    time: f32,
    dt: f32,
    exact: bool,
    moments: Vec<Moment>,
}

impl<'a> Run<'a> {
    fn new(p: &'a RealCarParams, trial: Trial, exact: bool) -> Self {
        let ground = Course(trial);
        let car = VehicleParams::RealCar(*p);
        let mut state = initial_state(&car, &ground, Vec2::ZERO, None, 0.0);
        state.car.tyre_temp = [p.tyre_best_temp; WHEELS];
        state.car.rpm = p.idle_rpm;
        Self {
            p,
            ground,
            state,
            time: 0.0,
            dt: TICK,
            exact,
            moments: Vec::new(),
        }
    }

    /// Lancée tout droit à `kmh`, dans le rapport d'une conduite normale.
    fn rolling(mut self, kmh: f32) -> Self {
        let v = kmh / 3.6;
        self.state.velocity = Vec3::new(0.0, 0.0, -v);
        self.state.speed = v;
        self.state.car.wheel_speed = [v / self.p.wheel_radius; WHEELS];
        self.state.car.gear = super::engine::likely_gear(self.p, v);
        self
    }

    fn drive(&mut self, throttle: i8, steer: i8) -> Moment {
        let input = drive_input(throttle, steer, 0);
        let old = self.state;
        let next = if self.exact {
            step_exact(self.p, &old, input, &self.ground, self.dt)
        } else {
            step(self.p, &old, input, &self.ground, self.dt)
        };
        self.time += self.dt;
        let (sin, cos) = (old.yaw + next.yaw_rate * 0.5 * self.dt).sin_cos();
        let push = (next.velocity - old.velocity) / (self.dt * GRAVITY);
        let moment = Moment {
            time: self.time,
            kmh: next.speed * 3.6,
            long_g: -push.x * sin - push.z * cos,
            side_g: push.x * cos - push.z * sin,
            rpm: next.car.rpm,
            gear: next.car.gear,
            cut: next.car.shift > 0.0,
            pitch: next.pitch.to_degrees(),
            roll: -next.roll.to_degrees(),
            yaw_rate: next.yaw_rate.to_degrees(),
            wheels: readings(self.p, &next, &self.ground, self.dt),
            state: next,
        };
        self.state = next;
        self.moments.push(moment);
        moment
    }

    /// Garde la vitesse par petites touches de gaz.
    fn cruise(&mut self, kmh: f32, steer: i8, seconds: f32) {
        let end = self.time + seconds;
        while self.time < end - 1e-4 {
            let throttle = i8::from(self.state.speed * 3.6 < kmh);
            self.drive(throttle, steer);
        }
    }
}

/// Conduit un essai et rend ses instants. `exact` : tout au plus fin.
#[must_use]
pub fn drive(p: &RealCarParams, trial: Trial, exact: bool) -> Vec<Moment> {
    let mut run = Run::new(p, trial, exact);
    match trial {
        Trial::Accelerate => {
            while run.time < 40.0 && run.state.car.gear < 4 {
                run.drive(1, 0);
            }
            for _ in 0..20 {
                run.drive(1, 0);
            }
        }
        Trial::Brake => {
            run = run.rolling(100.0);
            while run.time < 20.0 && run.state.speed > 0.3 {
                run.drive(-1, 0);
            }
            for _ in 0..40 {
                run.drive(0, 0);
            }
        }
        Trial::Steer => {
            for _ in 0..12 {
                run.drive(0, 1);
            }
            run.cruise(7.0, 1, 14.0);
        }
        Trial::Corner => {
            run = run.rolling(54.0);
            run.cruise(54.0, 0, 0.5);
            run.cruise(54.0, -1, 2.5);
            run.cruise(54.0, 1, 3.0);
        }
        Trial::Bump | Trial::OneWheel => {
            run = run.rolling(BUMP_KMH);
            run.dt = SHOCK;
            run.cruise(BUMP_KMH, 0, 4.0);
        }
    }
    run.moments
}

/// Une mesure face à la valeur de référence.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    /// Essai d'où elle vient.
    pub trial: &'static str,
    /// Ce qui est mesuré.
    pub what: String,
    pub unit: &'static str,
    pub measured: f32,
    /// Valeur de la référence, et la plus petite et la plus grande admises (`high` absent : la
    /// référence ne donne qu'un minimum).
    pub expected: f32,
    pub low: f32,
    pub high: Option<f32>,
    /// La mesure est entre les deux.
    pub ok: bool,
}

/// Tableau de comparaison d'une voiture avec la référence.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Comparison {
    /// Toutes les lignes tiennent.
    pub ok: bool,
    pub lines: Vec<Line>,
}

impl Comparison {
    fn near(
        &mut self,
        trial: Trial,
        what: impl Into<String>,
        unit: &'static str,
        measured: f32,
        (expected, tolerance): (f32, f32),
    ) {
        self.lines.push(Line {
            trial: trial.name(),
            what: what.into(),
            unit,
            measured,
            expected,
            low: expected - tolerance,
            high: Some(expected + tolerance),
            ok: (measured - expected).abs() <= tolerance,
        });
    }

    /// Un sommet lu sur des images espacées : le vrai peut être plus haut, pas plus bas.
    fn at_least(&mut self, trial: Trial, what: &str, measured: f32, (expected, low): (f32, f32)) {
        self.lines.push(Line {
            trial: trial.name(),
            what: what.to_owned(),
            unit: "N",
            measured,
            expected,
            low,
            high: None,
            ok: measured >= low,
        });
    }

    fn part(
        &mut self,
        trial: Trial,
        what: impl Into<String>,
        unit: &'static str,
        measured: f32,
        expected: f32,
        part: f32,
    ) {
        self.near(
            trial,
            what,
            unit,
            measured,
            (expected, expected.abs() * part),
        );
    }
}

fn mean(of: &[Moment], read: impl Fn(&Moment) -> f32) -> f32 {
    of.iter().map(read).sum::<f32>() / of.len().max(1) as f32
}

/// Moyenne d'une grandeur sur les deux roues d'un essieu.
fn axle(rear: bool, read: impl Fn(&WheelReading) -> f32) -> impl Fn(&Moment) -> f32 {
    let i = if rear { 2 } else { 0 };
    move |m| 0.5 * (read(&m.wheels[i]) + read(&m.wheels[i + 1]))
}

/// Tous les essais face à la vidéo. `exact` : calcul au plus fin, pour juger les pas variables.
#[must_use]
pub fn compare(p: &RealCarParams, exact: bool) -> Comparison {
    let mut c = Comparison::default();
    rest(p, exact, &mut c);
    accelerate(p, exact, &mut c);
    brake(p, exact, &mut c);
    steer(p, exact, &mut c);
    corner(p, exact, &mut c);
    bump(p, exact, &mut c);
    roll(p, exact, &mut c);
    c.ok = c.lines.iter().all(|l| l.ok);
    c
}

fn rest(p: &RealCarParams, exact: bool, c: &mut Comparison) {
    let mut run = Run::new(p, Trial::Accelerate, exact);
    for _ in 0..40 {
        run.drive(0, 0);
    }
    let still = &run.moments[39..];
    let t = Trial::Accelerate;
    let load = |w: &WheelReading| w.load;
    c.part(
        t,
        "charge avant à l'arrêt",
        "N",
        mean(still, axle(false, load)),
        3300.0,
        0.03,
    );
    c.part(
        t,
        "charge arrière à l'arrêt",
        "N",
        mean(still, axle(true, load)),
        2850.0,
        0.03,
    );
}

fn accelerate(p: &RealCarParams, exact: bool, c: &mut Comparison) {
    let t = Trial::Accelerate;
    let run = drive(p, t, exact);
    let ordinal = ["1re", "2e", "3e"];
    for (gear, g) in [(1, 0.52), (2, 0.31), (3, 0.20)] {
        // Embrayage fermé, caisse posée : 0,4 s après la reprise du couple.
        let pulled: Vec<Moment> = run
            .iter()
            .filter(|m| m.gear == gear && m.state.car.shift == 0.0)
            .copied()
            .collect();
        let settled = &pulled[8.min(pulled.len())..];
        let best = settled
            .windows(3)
            .map(|w| mean(w, |m| m.long_g))
            .fold(0.0, f32::max);
        let name = ordinal[gear as usize - 1];
        c.part(t, format!("accélération en {name}"), "g", best, g, 0.1);
        if gear == 1 {
            c.near(
                t,
                "tangage en 1re",
                "°",
                mean(settled, |m| m.pitch),
                (1.5, 0.3),
            );
            let load = |w: &WheelReading| w.load;
            let [front, rear] = [false, true].map(|r| mean(settled, axle(r, load)));
            c.part(t, "charge avant en 1re", "N", front, 2750.0, 0.15);
            c.part(t, "charge arrière en 1re", "N", rear, 3400.0, 0.15);
        }
    }
    for (gear, kmh, rpm) in [(1, 32.0, 3550.0), (2, 51.0, 3250.0), (3, 59.0, 2600.0)] {
        let mut run = Run::new(p, t, exact).rolling(kmh);
        run.state.car.gear = gear;
        run.state.car.asked = gear;
        let m = run.drive(0, 0);
        // Ramené à la vitesse demandée : le frein moteur a déjà ralenti la voiture.
        let measured = m.rpm * kmh / m.kmh;
        let name = ordinal[gear as usize - 1];
        c.part(
            t,
            format!("régime en {name} à {kmh} km/h"),
            "tr/min",
            measured,
            rpm,
            0.05,
        );
    }
    // Instant où une vitesse est atteinte, entre deux ticks.
    let reached = |kmh: f32| {
        let k = run.iter().position(|m| m.kmh >= kmh)?;
        let before = if k > 0 { run[k - 1].kmh } else { 0.0 };
        Some(run[k].time - TICK * (run[k].kmh - kmh) / (run[k].kmh - before))
    };
    // La fiche prend pour premier mouvement 0,26 km/h.
    if let (Some(from), Some(to)) = (reached(0.26), reached(100.0)) {
        c.near(t, "0 à 100 km/h", "s", to - from, (8.0, 0.3));
    }
    let shifts = [
        (1, 57.0, 6385.0, 3724.0),
        (2, 97.0, 6338.0, 4251.0),
        (3, 141.0, 6319.0, 4495.0),
    ];
    for (gear, kmh, before, after) in shifts {
        let Some(k) = run
            .iter()
            .position(|m| m.gear == gear + 1)
            .filter(|k| *k > 0)
        else {
            continue;
        };
        let back = run[k..]
            .iter()
            .position(|m| !m.cut)
            .map_or(run.len() - 1, |n| k + n);
        // Régime une fois l'embrayage refermé.
        let shut = run[back..]
            .iter()
            .position(|m| m.state.car.shift == 0.0)
            .unwrap_or(0)
            + back;
        let name = format!("passage de {gear} à {}", gear + 1);
        c.part(
            t,
            format!("{name}, vitesse"),
            "km/h",
            run[k - 1].kmh,
            kmh,
            0.03,
        );
        let seconds = (back - k) as f32 * TICK;
        c.near(
            t,
            format!("{name}, sans couple"),
            "s",
            seconds,
            (0.47, 0.05),
        );
        c.part(
            t,
            format!("{name}, régime avant"),
            "tr/min",
            run[k - 1].rpm,
            before,
            0.05,
        );
        c.part(
            t,
            format!("{name}, régime après"),
            "tr/min",
            run[shut].rpm,
            after,
            0.05,
        );
    }
}

fn brake(p: &RealCarParams, exact: bool, c: &mut Comparison) {
    let t = Trial::Brake;
    let run = drive(p, t, exact);
    // De 80 à 20 km/h : pédale au plancher, caisse posée, air négligeable à la fin.
    let held: Vec<Moment> = run
        .iter()
        .filter(|m| (20.0..80.0).contains(&m.kmh))
        .copied()
        .collect();
    let load = |w: &WheelReading| w.load;
    c.part(t, "freinage", "g", -mean(&held, |m| m.long_g), 1.0, 0.05);
    c.near(t, "plongée", "°", -mean(&held, |m| m.pitch), (2.7, 0.4));
    c.part(
        t,
        "charge avant au freinage",
        "N",
        mean(&held, axle(false, load)),
        4300.0,
        0.15,
    );
    c.part(
        t,
        "charge arrière au freinage",
        "N",
        mean(&held, axle(true, load)),
        1800.0,
        0.15,
    );
    // Rebonds : fois où le nez, relâché, dépasse sa place de plus d'un dixième de degré.
    let still = run.iter().position(|m| m.kmh < 1.0).unwrap_or(0);
    let (mut count, mut side) = (0.0, -1.0);
    for m in &run[still..] {
        if m.pitch.abs() > 0.1 && m.pitch.signum() != side {
            side = m.pitch.signum();
            count += 1.0;
        }
    }
    c.near(t, "rebonds à l'arrêt", "", count, (1.0, 0.0));
}

fn steer(p: &RealCarParams, exact: bool, c: &mut Comparison) {
    let t = Trial::Steer;
    let run = drive(p, t, exact);
    let Some(last) = run.last() else { return };
    // Virage à droite : la roue intérieure est la droite.
    let [outer, inner] = [0, 1].map(|i| last.wheels[i].steer.abs());
    c.near(t, "roue intérieure", "°", inner.to_degrees(), (34.4, 0.5));
    c.near(t, "roue extérieure", "°", outer.to_degrees(), (26.2, 0.5));
    // Les axes des roues avant coupent celui de l'essieu arrière au même point.
    let half = 0.5 * p.track;
    let [far, near] = [
        p.wheelbase / outer.tan() - half,
        p.wheelbase / inner.tan() + half,
    ];
    c.near(
        t,
        "écart entre les centres des roues",
        "m",
        (far - near).abs(),
        (0.0, 0.1),
    );
    // Rayon réellement parcouru par le milieu de l'essieu arrière.
    let half = run.len() / 2;
    let rear = |m: &Moment| {
        let s = &m.state;
        let (sin, cos) = s.yaw.sin_cos();
        Vec2::new(
            s.position.x + sin * 0.5 * p.wheelbase,
            s.position.z + cos * 0.5 * p.wheelbase,
        )
    };
    let (mut way, mut turned) = (0.0, 0.0);
    for w in run[half..].windows(2) {
        way += rear(&w[0]).distance(rear(&w[1]));
        turned += 0.5 * (w[0].state.yaw_rate + w[1].state.yaw_rate).abs() * TICK;
    }
    c.near(t, "rayon", "m", way / turned.max(1e-3), (4.5, 0.1));
}

fn corner(p: &RealCarParams, exact: bool, c: &mut Comparison) {
    let t = Trial::Corner;
    let run = drive(p, t, exact);
    // Virage à gauche : la dernière seconde, appui établi.
    let left = &run[40..60];
    let load = |i: usize| mean(left, |m| m.wheels[i].load);
    c.near(
        t,
        "accélération en virage",
        "g",
        mean(left, |m| m.side_g.abs()),
        (0.81, 0.04),
    );
    c.near(t, "roulis", "°", mean(left, |m| m.roll), (4.3, 0.5));
    let slip = |w: &WheelReading| w.slip_angle.abs().to_degrees();
    c.near(
        t,
        "dérive avant",
        "°",
        mean(left, axle(false, slip)),
        (5.4, 1.0),
    );
    c.near(
        t,
        "dérive arrière",
        "°",
        mean(left, axle(true, slip)),
        (5.4, 1.0),
    );
    c.near(t, "lacet", "°/s", mean(left, |m| m.yaw_rate), (30.5, 2.0));
    for (i, name, expected) in [
        (0, "avant intérieure", 2000.0),
        (1, "avant extérieure", 4600.0),
        (2, "arrière intérieure", 1700.0),
        (3, "arrière extérieure", 3950.0),
    ] {
        c.part(
            t,
            format!("charge {name} en virage"),
            "N",
            load(i),
            expected,
            0.15,
        );
    }
}

fn bump(p: &RealCarParams, exact: bool, c: &mut Comparison) {
    let extreme = |run: &[Moment], i: usize| {
        let loads = run.iter().map(|m| m.wheels[i].load);
        (
            loads.clone().fold(0.0, f32::max),
            loads.fold(f32::MAX, f32::min),
        )
    };
    let t = Trial::Bump;
    let run = drive(p, t, exact);
    let (front, _) = extreme(&run, 0);
    let (_, rear) = extreme(&run, 2);
    // Le critère : plus de deux fois la charge à l'arrêt.
    c.at_least(t, "charge avant la plus forte", front, (7300.0, 6600.0));
    c.near(t, "charge arrière la plus faible", "N", rear, (0.0, 1.0));
    let t = Trial::OneWheel;
    let run = drive(p, t, exact);
    let (right, _) = extreme(&run, 1);
    c.at_least(
        t,
        "charge avant droite la plus forte",
        right,
        (5650.0, 4800.0),
    );
}

fn roll(p: &RealCarParams, exact: bool, c: &mut Comparison) {
    let mut run = Run::new(p, Trial::Accelerate, exact).rolling(50.0);
    run.cruise(50.0, 0, 1.0);
    let (from, mut turns) = (run.state.position, 0.0);
    for _ in 0..40 {
        // Roue avant : ni moteur ni frein, elle roule sans glisser.
        let m = run.drive(0, 0);
        turns += m.wheels[0].spin * TICK / TAU;
    }
    let way = (run.state.position - from).length();
    let expected = 2.0 * PI * 0.32;
    c.part(
        Trial::Accelerate,
        "distance par tour de roue",
        "m",
        way / turns,
        expected,
        0.01,
    );
}
