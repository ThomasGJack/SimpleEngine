//! Banc d'essai de tout véhicule assemblé : accélération, freinage, virage, soufflerie,
//! bassin, vol stationnaire. Mêmes entrées et même physique qu'en jeu ; chaque mesure est
//! comparée à la loi qu'elle doit suivre.

use std::sync::Arc;

use glam::{EulerRot, Quat, Vec2, Vec3};
use serde::Serialize;

use super::land_bench;
use super::sim::{Drive, Motion};
use super::{Built, Core, Element, Flow, Machine, WATER_DENSITY};
use crate::controls::{
    BUTTON_CONFIG, BUTTON_HANDBRAKE, BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP, drive_input,
};
use crate::flight::Air;
use crate::ground::{Ground, Lake, SimpleGround};
use crate::land::rail::Rail;
use crate::params::{VehicleKind, VehicleParams};
use crate::physics::{GRAVITY, initial_state, step};
use crate::real::bench::{Bench, Road};
use crate::real::params::AIR_DENSITY;
use crate::state::{FLAG_ENGINE_OFF, FLAG_GROUNDED, FLAG_STALL, FlightState, VehicleState};

/// Pas du banc (s) : celui du serveur.
pub(super) const TICK: f32 = 0.05;

/// Une mesure face à sa loi.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    /// Ce qui est mesuré.
    pub name: &'static str,
    /// Unité.
    pub unit: &'static str,
    /// Mesure.
    pub measured: f32,
    /// Valeur attendue.
    pub expected: f32,
    /// D'où vient la valeur attendue.
    pub law: &'static str,
    /// La mesure suit la loi.
    pub ok: bool,
}

/// Courbe à tracer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Curve {
    /// Nom.
    pub name: &'static str,
    /// Axe horizontal, avec l'unité.
    pub x: &'static str,
    /// Axe vertical, avec l'unité.
    pub y: &'static str,
    /// Points.
    pub points: Vec<[f32; 2]>,
}

/// Résultat du banc.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trial {
    /// Famille.
    pub family: VehicleKind,
    /// Masse, réservoirs pleins (kg).
    pub mass: f32,
    /// Centre de gravité (m).
    pub center: [f32; 3],
    /// Mesures.
    pub checks: Vec<Check>,
    /// Courbes.
    pub curves: Vec<Curve>,
    /// Conseils de l'atelier.
    pub advice: Vec<String>,
}

impl Trial {
    /// `true` si toutes les mesures suivent leur loi.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.ok)
    }

    /// Une ligne par mesure.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        self.checks
            .iter()
            .map(|c| {
                format!(
                    "{} {} : {:.2} {} ({} : {:.2})",
                    if c.ok { "✓" } else { "✗" },
                    c.name,
                    c.measured,
                    c.unit,
                    c.law,
                    c.expected
                )
            })
            .collect()
    }
}

/// Sol du banc, avec une voie ferrée droite pour les trains et du vent pour les voiliers.
#[derive(Clone)]
pub(super) struct Field {
    flat: SimpleGround,
    rails: Vec<Arc<Rail>>,
    wind: Vec3,
}

impl Ground for Field {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.flat.height(x, z)
    }

    fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        self.flat.water_level(x, z)
    }

    fn wind(&self, _: Vec3) -> Vec3 {
        self.wind
    }

    fn rails(&self) -> &[Arc<Rail>] {
        &self.rails
    }
}

pub(super) struct Rig {
    pub params: VehicleParams,
    pub ground: Field,
}

impl Rig {
    fn length(&self) -> f32 {
        match &self.params {
            VehicleParams::Built(b) => b.size.z,
            _ => 0.0,
        }
    }

    pub fn new(built: &Built) -> Self {
        let mut ground = SimpleGround::flat();
        if built.afloat().is_some() {
            ground.lakes.push(Lake {
                min: Vec2::splat(-50_000.0),
                max: Vec2::splat(50_000.0),
                level: 0.0,
                depth: 80.0,
            });
        }
        Self {
            params: VehicleParams::Built(Arc::new(built.clone())),
            ground: Field {
                flat: ground,
                rails: if built.land.train.is_some() {
                    land_bench::line()
                } else {
                    Vec::new()
                },
                wind: Vec3::ZERO,
            },
        }
    }

    /// Le même banc, sous un vent régulier.
    pub fn windy(mut self, wind: Vec3) -> Self {
        self.ground.wind = wind;
        self
    }

    /// Vitesse maximale du véhicule (m/s).
    pub fn top(&self) -> f32 {
        match &self.params {
            VehicleParams::Built(b) => b.top_speed(),
            _ => 0.0,
        }
    }

    pub fn start(&self, altitude: Option<f32>) -> VehicleState {
        let mut s = initial_state(&self.params, &self.ground, Vec2::ZERO, altitude, 0.0);
        // Posé : la suspension et la flottaison se calment avant la mesure.
        if altitude.is_none() {
            for _ in 0..60 {
                s = self.drive(&s, 0, 0, 0);
            }
        }
        s
    }

    pub fn drive(&self, s: &VehicleState, y: i8, x: i8, buttons: u8) -> VehicleState {
        step(
            &self.params,
            s,
            drive_input(y, x, buttons),
            &self.ground,
            TICK,
        )
    }

    /// Conduit `seconds` secondes ; `each` voit chaque état avec le temps écoulé.
    pub fn run(
        &self,
        mut s: VehicleState,
        seconds: f32,
        keys: (i8, i8, u8),
        mut each: impl FnMut(f32, &VehicleState),
    ) -> VehicleState {
        for i in 0..(seconds / TICK) as u32 {
            s = self.drive(&s, keys.0, keys.1, keys.2);
            each((i + 1) as f32 * TICK, &s);
        }
        s
    }
}

pub(super) struct Notes {
    checks: Vec<Check>,
    curves: Vec<Curve>,
}

impl Notes {
    /// Mesure acceptée entre `range.0` et `range.1` fois la valeur attendue.
    pub fn check(
        &mut self,
        (name, unit): (&'static str, &'static str),
        measured: f32,
        (law, expected): (&'static str, f32),
        range: (f32, f32),
    ) {
        let (a, b) = (expected * range.0, expected * range.1);
        self.checks.push(Check {
            name,
            unit,
            measured,
            expected,
            law,
            ok: measured.is_finite() && measured >= a.min(b) && measured <= a.max(b),
        });
    }

    pub fn curve(
        &mut self,
        name: &'static str,
        (x, y): (&'static str, &'static str),
        points: Vec<[f32; 2]>,
    ) {
        self.curves.push(Curve { name, x, y, points });
    }
}

/// Une valeur sur dix : une courbe reste lisible et légère.
pub(super) fn thin(points: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let step = (points.len() / 80).max(1);
    points.into_iter().step_by(step).collect()
}

/// Essaie `built` à la vitesse `kmh` ; 0 : une vitesse adaptée au véhicule.
#[must_use]
pub fn trial(built: &Built, kmh: f32) -> Trial {
    let mut notes = Notes {
        checks: Vec::new(),
        curves: Vec::new(),
    };
    let speed = if kmh > 0.0 {
        kmh / 3.6
    } else {
        (built.top_speed() * 0.6).min(100.0 / 3.6)
    };
    match &built.core {
        Core::Car(p) => {
            let rig = Rig::new(built);
            car(
                &mut notes,
                &rig,
                &Bench::new(**p, Road::default()),
                speed,
                built.land.trailers.is_empty(),
            );
            land_bench::towing(&mut notes, &rig, built, p);
        }
        Core::Machine(m) => {
            let mut flown = built.clone();
            if let Core::Machine(m) = &mut flown.core
                && built.flies()
            {
                // Le banc mesure l'appareil, pas son pilote : l'aide tient les commandes.
                m.assist = 1.0;
            }
            let rig = Rig::new(&flown);
            match built.family {
                VehicleKind::Boat => boat(&mut notes, &rig, m),
                VehicleKind::Submarine => {
                    boat(&mut notes, &rig, m);
                    dive(&mut notes, &rig, m);
                }
                VehicleKind::Plane => plane(&mut notes, &rig, m),
                VehicleKind::Helicopter | VehicleKind::Spaceship => hover(&mut notes, &rig, m),
                VehicleKind::Train => {
                    if let Some(t) = &built.land.train {
                        land_bench::train(&mut notes, &rig, t, kmh);
                    }
                }
                VehicleKind::Aerostat => aerostat(&mut notes, &rig, m),
                VehicleKind::Car | VehicleKind::Moto | VehicleKind::Horse => {
                    let crawls = m
                        .elements
                        .iter()
                        .any(|(_, _, e)| matches!(e, Element::Track(_)));
                    if let Some(p) = &built.land.bike {
                        sprint(&mut notes, &rig, rig.start(None), 90.0);
                        land_bench::bike(&mut notes, &rig, built, p);
                    } else if crawls {
                        land_bench::crawler(&mut notes, &rig, m);
                    } else {
                        road(&mut notes, &rig, m, speed);
                    }
                    land_bench::arm(&mut notes, &rig, built, m);
                }
            }
        }
    }
    Trial {
        family: built.family,
        mass: built.masses.mass,
        center: built.masses.center.into(),
        checks: notes.checks,
        curves: notes.curves,
        advice: built.warnings.clone(),
    }
}

fn car(notes: &mut Notes, rig: &Rig, bench: &Bench, speed: f32, alone: bool) {
    let kmh = speed * 3.6;
    let report = bench.report(kmh, 1);
    let run = bench.accelerate(kmh);
    let p = &bench.params;
    // Lancée un peu sous sa pointe, la dernière seconde ne prend pas dix minutes.
    let near = bench.rolling(p.top_speed() * 3.6 * 0.95);
    notes.check(
        ("durée de 0 à la vitesse d'essai", "s"),
        report.acceleration_s.unwrap_or(f32::NAN),
        ("énergie cinétique ÷ puissance, au mieux", {
            (0.5 * p.mass * speed * speed / (p.power_kw * 1000.0)).max(speed / (1.2 * GRAVITY))
        }),
        (0.95, 4.0),
    );
    notes.check(
        ("distance de freinage", "m"),
        report.stop_m.measured,
        ("v² ÷ 2 µ g", report.stop_m.law),
        (0.9, 1.4),
    );
    notes.check(
        ("accélération latérale en virage", "g"),
        report.corner_g.measured,
        ("adhérence des pneus", report.corner_g.law),
        (0.75, 1.1),
    );
    if alone {
        let fast = rig.run(near, 60.0, (1, 0, 0), |_, _| {});
        notes.check(
            ("vitesse maximale", "km/h"),
            fast.speed * 3.6,
            ("puissance = traînée + roulement", rig.top() * 3.6),
            (0.9, 1.1),
        );
    }
    let speeds = |c: &[[f32; 3]]| c.iter().map(|s| [s[0], s[2]]).collect();
    notes.curve(
        "accélération",
        ("temps (s)", "vitesse (km/h)"),
        thin(speeds(&run.curve)),
    );
    notes.curve(
        "freinage",
        ("distance (m)", "vitesse (km/h)"),
        thin(report.brake_curve.iter().map(|s| [s[1], s[2]]).collect()),
    );
}

/// Pleins gaz depuis l'arrêt : vitesse de pointe et courbe.
fn sprint(notes: &mut Notes, rig: &Rig, s: VehicleState, seconds: f32) -> VehicleState {
    let mut points = vec![[0.0, 0.0]];
    let end = rig.run(s, seconds, (1, 0, 0), |t, s| {
        points.push([t, s.speed * 3.6])
    });
    notes.check(
        ("vitesse maximale", "km/h"),
        end.velocity.length() * 3.6,
        ("poussée = traînée, ou vitesse bridée", rig.top() * 3.6),
        (0.8, 1.15),
    );
    notes.curve(
        "accélération",
        ("temps (s)", "vitesse (km/h)"),
        thin(points),
    );
    end
}

/// Virage à droite à la vitesse courante : rayon (m) et accélération (g).
fn corner(rig: &Rig, s: VehicleState, seconds: f32, keys: (i8, i8, u8)) -> (f32, f32) {
    let warm = rig.run(s, seconds, keys, |_, _| {});
    let mut turned = 0.0;
    let mut path = 0.0;
    let mut heading = warm.velocity.x.atan2(warm.velocity.z);
    let end = rig.run(warm, 2.0, keys, |_, s| {
        let now = s.velocity.x.atan2(s.velocity.z);
        turned += crate::physics::wrap_angle(now - heading).abs();
        heading = now;
        path += s.ground_speed() * TICK;
    });
    let radius = path / turned.max(1e-3);
    (radius, end.ground_speed().powi(2) / radius / GRAVITY)
}

fn road(notes: &mut Notes, rig: &Rig, m: &Machine, speed: f32) {
    let start = rig.start(None);
    sprint(notes, rig, start, 90.0);
    let speed = speed.min(rig.top() * 0.8);
    let mut s = start;
    let mut time = 0.0;
    while s.speed < speed && time < 60.0 {
        s = rig.drive(&s, 1, 0, 0);
        time += TICK;
    }
    notes.check(
        ("durée de 0 à la vitesse d'essai", "s"),
        if s.speed < speed { f32::NAN } else { time },
        (
            "énergie cinétique ÷ puissance, au mieux",
            (0.5 * m.mass * speed * speed / m.power.max(1.0)).max(speed / (1.2 * GRAVITY)),
        ),
        (0.95, 6.0),
    );
    let grip = m
        .elements
        .iter()
        .filter_map(|(_, _, e)| match e {
            Element::Wheel(w) => Some(w.grip * w.load),
            _ => None,
        })
        .sum::<f32>();
    // Un engin lent garde les gaz : sinon il s'arrête avant la fin de la mesure.
    let (_, lateral) = corner(rig, s, 3.0, (i8::from(speed < 12.0), 1, 0));
    notes.check(
        ("accélération latérale en virage", "g"),
        lateral,
        ("adhérence des pneus", grip),
        (0.35, 1.05),
    );
    let from = s;
    let mut points = vec![[0.0, s.speed * 3.6]];
    let mut metres = 0.0;
    for _ in 0..1200 {
        s = rig.drive(&s, -1, 0, BUTTON_HANDBRAKE);
        metres += s.speed.max(0.0) * TICK;
        points.push([metres, s.speed * 3.6]);
        if s.speed < 0.3 {
            break;
        }
    }
    notes.check(
        ("distance de freinage", "m"),
        metres,
        ("v² ÷ 2 µ g", from.speed.powi(2) / (2.0 * grip * GRAVITY)),
        (0.9, 3.0),
    );
    notes.curve("freinage", ("distance (m)", "vitesse (km/h)"), thin(points));
}

impl Machine {
    /// Forces des fluides sur la machine tenue immobile dans un courant.
    fn held(&self, rotation: Quat, at: Vec3, wind: Vec3, flow: Flow) -> (Vec3, Vec3) {
        let body = Motion {
            at,
            rotation,
            velocity: -wind,
            spin: Vec3::ZERO,
        };
        let drive = Drive::default();
        let flight = FlightState::default();
        let aero = self.aero(&body, flow, &drive, &[], flight, f32::NEG_INFINITY);
        let loads = self.fluid(&body, flow, &drive, &[], 1.0, &aero);
        (rotation * loads.force, rotation * loads.moment)
    }
}

fn boat(notes: &mut Notes, rig: &Rig, m: &Machine) {
    let s = rig.start(None);
    let above = (s.rotation() * m.cg).y + s.position.y;
    let wet = m.wet(s.rotation(), -above);
    notes.check(
        ("eau déplacée", "kg"),
        wet.volume * WATER_DENSITY,
        ("Archimède : masse du véhicule", m.mass),
        (0.98, 1.02),
    );
    // À l'assiette prise par la coque, l'enfoncement qui porte la masse.
    let level = m.waterline(s.rotation(), m.mass).unwrap_or(f32::NAN);
    let keel = m
        .hulls()
        .flat_map(|(at, _, h)| {
            h.form
                .points
                .iter()
                .map(move |p| (s.rotation() * (at + *p)).y)
        })
        .fold(f32::MAX, f32::min);
    notes.check(
        ("tirant d'eau", "m"),
        -above - keel,
        ("volume immergé = masse ÷ 1000", level - keel),
        (0.98, 1.02),
    );
    // Bassin : couple de rappel à chaque gîte, coque tenue à son tirant d'eau.
    let flow = Flow::calm(Some(0.0));
    let mut righting = Vec::new();
    let mut small = 0.0;
    for i in 0..=36 {
        // Le premier point sert de mesure : la formule ne vaut qu'aux petits angles.
        let degrees = if i == 1 { 1.0 } else { i as f32 * 5.0 };
        let turn = Quat::from_euler(EulerRot::YXZ, 0.0, 0.0, degrees.to_radians());
        // Le poids doit rester porté : la coque s'enfonce jusqu'à l'équilibre.
        let level = m.waterline(turn, m.mass).unwrap_or(0.0);
        let (_, moment) = m.held(turn, Vec3::Y * -level, Vec3::ZERO, flow);
        righting.push([degrees, -moment.z]);
        if i == 1 {
            small = -moment.z;
        }
    }
    let height = m.hydro.as_ref().map_or(0.0, |h| h.metacentre);
    notes.check(
        ("couple de redressement à 1° de gîte", "N·m"),
        small,
        (
            "masse × g × hauteur métacentrique × sin 1°",
            m.mass * GRAVITY * height * 1f32.to_radians().sin(),
        ),
        (0.95, 1.05),
    );
    let gauge = m.capsize_angle().unwrap_or(0.0);
    notes.check(
        ("gîte sans retour", "°"),
        gauge,
        ("40° au moins pour un petit bateau", 40.0),
        (1.0, 4.5),
    );
    notes.curve(
        "stabilité au bassin",
        ("gîte (°)", "couple de redressement (N·m)"),
        righting,
    );
    let shape = m.hull_shape();
    let resistance = (0..=20)
        .map(|i| {
            let v = m.top_speed() * 1.2 * i as f32 / 20.0;
            let drag = m
                .hydro
                .as_ref()
                .map_or(0.0, |h| h.drag(v.max(0.01), shape, m.mass));
            [v * 3.6, drag]
        })
        .collect();
    notes.curve(
        "résistance au bassin",
        ("vitesse (km/h)", "résistance (N)"),
        resistance,
    );
    let sails = m
        .elements
        .iter()
        .any(|(_, _, e)| matches!(e, Element::Sail(_)));
    let end = if sails && m.power <= 0.0 {
        regatta(notes, rig, m, s)
    } else {
        // Un navire prend son erre en quelques dizaines de longueurs.
        let long = 60.0 * rig.length() / rig.top().max(1.0);
        sprint(notes, rig, s, long.clamp(90.0, 3600.0))
    };
    // Un navire met plusieurs longueurs à entrer en giration.
    let warm = match &m.ship {
        Some(ship) => 6.0f32.max(6.0 * ship.size.x / rig.top().max(1.0)),
        None if sails => 1.0,
        None => 6.0,
    };
    let (radius, _) = corner(rig, end, warm, (1, 1, 0));
    let length = m.high.z - m.low.z;
    notes.check(
        ("rayon de virage", "m"),
        radius,
        ("une à quinze longueurs de coque", length * 5.0),
        (0.1, 4.0),
    );
}

/// Voilier : sa vitesse à chaque allure, dans un vent de 7 m/s. Renvoie l'état au travers.
fn regatta(notes: &mut Notes, rig: &Rig, m: &Machine, s: VehicleState) -> VehicleState {
    let windy = Rig {
        params: rig.params.clone(),
        ground: Field {
            flat: rig.ground.flat.clone(),
            rails: Vec::new(),
            wind: Vec3::Z * 7.0,
        },
    };
    let mut polar = Vec::new();
    let mut reach = s;
    for degrees in [30.0f32, 45.0, 60.0, 90.0, 120.0, 150.0, 180.0] {
        let course = degrees.to_radians();
        let mut now = s;
        now.yaw = course;
        for _ in 0..1000 {
            // Un barreur tient le cap.
            let error = crate::physics::wrap_angle(now.yaw - course);
            let helm = i8::from(error > 0.02) - i8::from(error < -0.02);
            now = windy.drive(&now, 1, helm, 0);
        }
        polar.push([degrees, now.speed * 3.6]);
        if degrees == 90.0 {
            reach = now;
        }
    }
    notes.check(
        ("vitesse vent de travers (7 m/s)", "km/h"),
        reach.speed * 3.6,
        ("vitesse de carène √(g L ÷ 2π)", m.top_speed() * 3.6),
        (0.5, 1.6),
    );
    notes.curve(
        "polaire des vitesses, vent de 7 m/s",
        ("angle au vent (°)", "vitesse (km/h)"),
        polar,
    );
    reach
}

fn dive(notes: &mut Notes, rig: &Rig, m: &Machine) {
    let s = rig.start(None);
    let mut depth = Vec::new();
    let down = rig.run(s, 60.0, (1, 0, BUTTON_THROTTLE_DOWN), |t, s| {
        depth.push([t, s.position.y]);
    });
    let hold = rig.run(down, 8.0, (1, 0, 0), |t, s| {
        depth.push([60.0 + t, s.position.y])
    });
    let kept = rig.run(hold, 20.0, (1, 0, 0), |t, s| {
        depth.push([68.0 + t, s.position.y])
    });
    notes.check(
        ("profondeur après une minute de plongée", "m"),
        -down.position.y,
        ("5 m au moins", 5.0),
        (1.0, 20.0),
    );
    notes.check(
        ("profondeur tenue pendant 20 s", "m"),
        -kept.position.y,
        ("profondeur au départ", -hold.position.y),
        (0.9, 1.1),
    );
    let need = (m.displacement() * WATER_DENSITY - m.mass) / WATER_DENSITY;
    notes.check(
        ("eau embarquée entre deux eaux", "m³"),
        kept.machine.ballast * m.ballast(),
        ("volume × 1000 − masse", need),
        (0.7, 1.3),
    );
    notes.curve("plongée", ("temps (s)", "hauteur (m)"), thin(depth));
}

fn plane(notes: &mut Notes, rig: &Rig, m: &Machine) {
    let flow = Flow::default();
    let v = m.stall_speed().unwrap_or(20.0) * 1.4;
    let (mut lift, mut drag, mut trim) = (Vec::new(), Vec::new(), Vec::new());
    let mut best = 0.0f32;
    for i in -10..=25 {
        let angle = (i as f32).to_radians();
        let turn = Quat::from_rotation_x(angle);
        let (force, moment) = m.held(turn, Vec3::ZERO, Vec3::Z * v, flow);
        best = best.max(force.y);
        lift.push([i as f32, force.y]);
        drag.push([i as f32, force.z]);
        trim.push([i as f32, moment.x]);
    }
    notes.check(
        ("vitesse de décrochage", "km/h"),
        // La portance suit v² : on en déduit la vitesse où elle vaut juste le poids.
        3.6 * v * (m.mass * GRAVITY / best.max(1.0)).sqrt(),
        (
            "√(2 m g ÷ ρ S Cz max)",
            m.stall_speed().unwrap_or(0.0) * 3.6,
        ),
        (0.9, 1.1),
    );
    // Stable : plus il cabre, plus l'empennage le ramène vers le bas.
    let slope = (trim[16][1] - trim[8][1]) / 8f32.to_radians();
    notes.check(
        ("stabilité en tangage", "N·m/rad"),
        slope,
        (
            "Σ portance par radian × bras : le nez revient",
            m.pitch_stiffness(0.5 * AIR_DENSITY * v * v),
        ),
        (0.6, 1.5),
    );
    notes.curve(
        "portance en soufflerie",
        ("incidence (°)", "portance (N)"),
        lift,
    );
    notes.curve(
        "traînée en soufflerie",
        ("incidence (°)", "traînée (N)"),
        drag,
    );
    notes.curve(
        "tangage en soufflerie",
        ("incidence (°)", "moment (N·m)"),
        trim,
    );

    // Instable exprès, un avion mesuré entier ne vole pas sans ses commandes de vol.
    if m.airframes().next().is_none() {
        stall_flight(notes, rig, m);
    }
    glide(notes, rig, m);
    if !m.pushed() {
        return;
    }
    let mut s = rig.start(None);
    let rotate = m.stall_speed().unwrap_or(20.0) * 1.1;
    let mut metres = 0.0;
    let mut climb = Vec::new();
    for _ in 0..1200 {
        let pull = i8::from(s.speed > rotate);
        s = rig.drive(&s, pull, 0, BUTTON_THROTTLE_UP);
        climb.push([-s.position.z, s.position.y]);
        if !s.has(FLAG_GROUNDED) && metres == 0.0 && s.position.y > m.rest() + 2.0 {
            metres = -s.position.z;
        }
        if s.position.y > 60.0 {
            break;
        }
    }
    let accel = m
        .elements
        .iter()
        .map(|(_, _, e)| match e {
            Element::Propeller(p) => p.thrust(p.power, AIR_DENSITY, 0.6 * rotate),
            Element::Thruster(t) => t.push(1.0, 0.6 * rotate, &Air::standard(0.0)) * t.axis.z.abs(),
            _ => 0.0,
        })
        .sum::<f32>()
        / m.mass;
    notes.check(
        ("distance de décollage", "m"),
        if metres > 0.0 { metres } else { f32::NAN },
        (
            "v² ÷ 2 a, a = poussée ÷ masse",
            rotate * rotate / (2.0 * accel.max(0.1)),
        ),
        (0.7, 3.0),
    );
    notes.curve("décollage", ("distance (m)", "altitude (m)"), thin(climb));
    // Lâché en l'air, plein gaz : il garde son altitude et atteint sa vitesse.
    let up = rig.start(Some(300.0));
    let up = rig.run(up, 3.0, (0, 0, BUTTON_THROTTLE_UP), |_, _| {});
    let from = up.position.y;
    let end = sprint_level(notes, rig, up);
    notes.check(
        ("altitude tenue pendant 90 s", "m"),
        end.position.y,
        ("altitude au départ", from),
        (0.9, 1.1),
    );
    let (_, lateral) = corner(rig, end, 4.0, (0, 1, 0));
    notes.check(
        ("accélération en virage", "g"),
        lateral,
        ("tan(46°), l'inclinaison demandée", 0.8f32.tan()),
        (0.6, 1.3),
    );
}

/// Sans aide ni moteur, le pilote tire pour rester à la même altitude : la plus petite vitesse
/// qui porte encore le poids, comme pour certifier un avion (`V ÷ √n`).
fn stall_flight(notes: &mut Notes, rig: &Rig, m: &Machine) {
    let VehicleParams::Built(built) = &rig.params else {
        return;
    };
    let mut raw = built.as_ref().clone();
    if let Core::Machine(free) = &mut raw.core {
        free.assist = 0.0;
    }
    let rig = Rig {
        params: VehicleParams::Built(Arc::new(raw)),
        ground: rig.ground.clone(),
    };
    let mut s = rig.start(Some(1000.0));
    s.flags |= FLAG_ENGINE_OFF;
    s.machine.flight.lever = 0;
    s.machine.flight.gear = 0.0;
    // Une touche ne connaît que −1, 0 et 1 : le pilote la presse par petits coups.
    let key = |error: f32| i8::from(error > 0.01) - i8::from(error < -0.01);
    let mut slowest = f32::MAX;
    let mut curve = Vec::new();
    for i in 0..1200 {
        let pull = (-s.velocity.y * 0.05).clamp(-0.1, 0.15) - s.machine.spin.x;
        let level = s.roll + 0.5 * s.machine.spin.z;
        let before = s.velocity;
        s = rig.drive(&s, key(pull), key(level), 0);
        let v = s.velocity;
        let up = (Vec3::Y - v * v.y / v.length_squared().max(0.1)).normalize_or(Vec3::Y);
        let load = ((v - before) / TICK + Vec3::Y * GRAVITY).dot(up) / GRAVITY;
        curve.push([i as f32 * TICK, v.length() * 3.6]);
        if i > 20 {
            slowest = slowest.min(v.length() / load.max(0.01).sqrt());
        }
        if s.has(FLAG_STALL) {
            break;
        }
    }
    let thin_air = (AIR_DENSITY / Air::standard(s.position.y).density).sqrt();
    notes.check(
        ("décrochage en vol, à 1 000 m", "km/h"),
        slowest * 3.6,
        (
            "√(2 m g ÷ ρ S Cz max)",
            m.stall_speed().unwrap_or(0.0) * thin_air * 3.6,
        ),
        (0.95, 1.05),
    );
    notes.curve(
        "décrochage en vol",
        ("temps (s)", "vitesse (km/h)"),
        thin(curve),
    );
}

/// Moteur coupé à 2 000 m : il descend selon sa finesse, sans arriver assez bas pour sortir
/// volets et train.
fn glide(notes: &mut Notes, rig: &Rig, m: &Machine) {
    let Some((speed, ratio)) = m.best_glide() else {
        return;
    };
    let mut s = rig.start(Some(2000.0));
    s.velocity = s.velocity.normalize_or(Vec3::NEG_Z) * speed;
    s.flags |= FLAG_ENGINE_OFF;
    let mut path = Vec::new();
    let calm = rig.run(s, 40.0, (0, 0, 0), |_, _| {});
    let end = rig.run(calm, 60.0, (0, 0, 0), |_, s| {
        path.push([(s.position - calm.position).length(), s.position.y]);
    });
    let gone = end.position - calm.position;
    notes.check(
        ("finesse moteur coupé", "m par mètre perdu"),
        Vec2::new(gone.x, gone.z).length() / -gone.y,
        ("½ √(π A e ÷ Cx₀)", ratio),
        (0.85, 1.1),
    );
    notes.curve("plané", ("distance (m)", "altitude (m)"), thin(path));
}

/// Panne de moteur en vol : l'air qui remonte fait tourner le rotor jusqu'au sol.
fn autorotation(notes: &mut Notes, rig: &Rig, m: &Machine) {
    let mut s = rig.start(Some(300.0));
    s.velocity = Vec3::ZERO;
    let mut s = rig.run(s, 3.0, (0, 0, 0), |_, _| {});
    s.flags |= FLAG_ENGINE_OFF;
    let mut path = Vec::new();
    let (mut steady, mut slowest, mut before) = (0.0f32, f32::MAX, s);
    for i in 0..2400 {
        before = s;
        s = rig.drive(&s, 0, 0, 0);
        path.push([i as f32 * TICK, s.position.y]);
        if s.position.y > 80.0 && s.position.y < 150.0 {
            steady = steady.max(s.sink);
            slowest = slowest.min(s.machine.flight.rotor);
        }
        if s.has(FLAG_GROUNDED) {
            break;
        }
    }
    notes.check(
        ("descente en autorotation", "m/s"),
        steady,
        ("√(2 m g ÷ ρ A × 1,2)", m.autorotation_sink()),
        (0.75, 1.3),
    );
    notes.check(
        ("régime du rotor sans moteur", "%"),
        slowest * 100.0,
        ("proche du régime nominal", 100.0),
        (0.8, 1.2),
    );
    notes.check(
        ("vitesse au toucher, moteur en panne", "m/s"),
        before.sink,
        ("3 m/s au plus : les pales rendent leur élan", 3.0),
        (0.0, 1.0),
    );
    notes.curve("autorotation", ("temps (s)", "altitude (m)"), thin(path));
}

fn sprint_level(notes: &mut Notes, rig: &Rig, s: VehicleState) -> VehicleState {
    let mut points = Vec::new();
    let end = rig.run(s, 90.0, (0, 0, 0), |t, s| points.push([t, s.speed * 3.6]));
    notes.check(
        ("vitesse maximale en palier", "km/h"),
        end.speed * 3.6,
        ("poussée = traînée, ou vitesse bridée", rig.top() * 3.6),
        (0.8, 1.15),
    );
    notes.curve(
        "vitesse en palier",
        ("temps (s)", "vitesse (km/h)"),
        thin(points),
    );
    end
}

fn hover(notes: &mut Notes, rig: &Rig, m: &Machine) {
    let flow = Flow::default();
    let full = Drive {
        lift: 1.0,
        ..Drive::default()
    };
    let body = Motion {
        at: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        velocity: Vec3::ZERO,
        spin: Vec3::ZERO,
    };
    let flight = FlightState::default();
    let aero = m.aero(&body, flow, &full, &[], flight, f32::NEG_INFINITY);
    let push = m.fluid(&body, flow, &full, &[], 1.0, &aero).force.y;
    notes.check(
        ("poussée verticale maximale", "N"),
        push,
        ("supérieure au poids", m.mass * GRAVITY),
        (1.05, 20.0),
    );
    let mut height = Vec::new();
    let s = rig.start(None);
    let up = rig.run(s, 8.0, (0, 0, BUTTON_THROTTLE_UP), |t, s| {
        height.push([t, s.position.y]);
    });
    let calm = rig.run(up, 4.0, (0, 0, 0), |t, s| {
        height.push([8.0 + t, s.position.y])
    });
    let kept = rig.run(calm, 10.0, (0, 0, 0), |t, s| {
        height.push([12.0 + t, s.position.y])
    });
    notes.check(
        ("altitude tenue pendant 10 s", "m"),
        kept.position.y,
        ("altitude au départ", calm.position.y),
        (0.9, 1.1),
    );
    let throttle = kept.throttle * m.hover_thrust();
    notes.check(
        ("poussée en vol stationnaire", "N"),
        throttle,
        ("égale au poids", m.mass * GRAVITY),
        (0.85, 1.15),
    );
    let mut points = Vec::new();
    let fast = rig.run(kept, 20.0, (1, 0, 0), |t, s| {
        points.push([t, s.ground_speed() * 3.6]);
    });
    notes.check(
        ("vitesse après 20 s vers l'avant", "km/h"),
        fast.ground_speed() * 3.6,
        ("10 km/h au moins", 10.0),
        (1.0, 1000.0),
    );
    notes.curve(
        "vol stationnaire",
        ("temps (s)", "altitude (m)"),
        thin(height),
    );
    notes.curve(
        "vitesse vers l'avant",
        ("temps (s)", "vitesse (km/h)"),
        thin(points),
    );
    // Des pales trop légères n'ont pas l'élan qu'il faut : un drone tombe.
    if m.rotor_energy() > 300.0 * m.mass {
        autorotation(notes, rig, m);
    }
    // Résistance de l'air vue par une soufflerie, de face.
    let mut drag = Vec::new();
    for i in 0..=20 {
        let v = 5.0 * i as f32;
        let (force, _) = m.held(Quat::IDENTITY, Vec3::ZERO, Vec3::Z * v, flow);
        drag.push([v * 3.6, force.z]);
    }
    notes.curve(
        "traînée en soufflerie",
        ("vitesse (km/h)", "traînée (N)"),
        drag,
    );
}

fn aerostat(notes: &mut Notes, rig: &Rig, m: &Machine) {
    let mut path = Vec::new();
    if let Some(canopy) = m.canopy() {
        // Saut de 1 500 m : chute, ouverture, descente sous la toile.
        let mut s = rig.start(Some(1500.0));
        s.velocity = Vec3::ZERO;
        let fall = rig.run(s, 10.0, (0, 0, 0), |t, s| path.push([t, s.position.y]));
        let open = rig.run(fall, 20.0, (0, 0, BUTTON_CONFIG), |t, s| {
            path.push([10.0 + t, s.position.y]);
        });
        let slow = (1.0 + canopy.glide * canopy.glide).powf(-0.75);
        notes.check(
            ("vitesse de descente sous la toile", "m/s"),
            open.sink,
            (
                "√(2 m g ÷ ρ S Cx), divisée par la finesse",
                canopy
                    .sail
                    .descent_speed(m.mass, Air::standard(1000.0).density)
                    * slow,
            ),
            (0.8, 1.2),
        );
        notes.check(
            ("vitesse de chute avant l'ouverture", "m/s"),
            fall.sink,
            ("plus de deux fois la descente", 2.0 * open.sink),
            (1.0, 40.0),
        );
    }
    if let Some((_, b)) = m.balloon() {
        let s = rig.start(None);
        let up = rig.run(s, 60.0, (0, 0, BUTTON_THROTTLE_UP), |t, s| {
            path.push([t, s.position.y]);
        });
        let calm = rig.run(up, 40.0, (0, 0, 0), |t, s| {
            path.push([60.0 + t, s.position.y]);
        });
        let kept = rig.run(calm, 30.0, (0, 0, 0), |t, s| {
            path.push([100.0 + t, s.position.y]);
        });
        notes.check(
            ("altitude tenue pendant 30 s", "m"),
            kept.position.y,
            ("altitude au départ", calm.position.y),
            (0.9, 1.1),
        );
        let air = Air::standard(kept.position.y);
        notes.check(
            ("température de l'air du ballon", "°C"),
            m.balloon_heat(b, &kept.machine.flight) - 273.15,
            (
                "Archimède : (ρ dehors − ρ dedans) × volume = masse",
                b.hot.temperature_for(m.mass, &air).unwrap_or(f32::NAN) - 273.15,
            ),
            (0.95, 1.05),
        );
    }
    notes.curve("vol", ("temps (s)", "altitude (m)"), thin(path));
}
