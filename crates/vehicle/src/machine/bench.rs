//! Banc d'essai de tout véhicule assemblé : accélération, freinage, virage, soufflerie,
//! bassin, vol stationnaire. Mêmes entrées et même physique qu'en jeu ; chaque mesure est
//! comparée à la loi qu'elle doit suivre.

use std::sync::Arc;

use glam::{EulerRot, Quat, Vec2, Vec3};
use serde::Serialize;

use super::land_bench;
use super::sim::{Drive, Motion};
use super::{Built, Core, Element, Flow, Machine, WATER_DENSITY};
use crate::controls::{BUTTON_HANDBRAKE, BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP, drive_input};
use crate::ground::{Ground, Lake, SimpleGround};
use crate::land::rail::Rail;
use crate::params::{VehicleKind, VehicleParams};
use crate::physics::{GRAVITY, initial_state, step};
use crate::real::bench::{Bench, Road};
use crate::real::params::AIR_DENSITY;
use crate::state::{FLAG_GROUNDED, VehicleState};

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
            let rig = Rig::new(built);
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
        let loads = self.fluid(&body, flow, &Drive::default(), &[], 1.0);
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
    let height = m.hydro.map_or(0.0, |h| h.metacentre);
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
    let mut resistance = Vec::new();
    for i in 0..=20 {
        let v = m.top_speed() * 1.2 * i as f32 / 20.0;
        let at = s.position + s.rotation() * m.cg;
        let (force, _) = m.held(s.rotation(), at, Vec3::Z * v, flow);
        resistance.push([v * 3.6, force.z]);
    }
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
        sprint(notes, rig, s, 90.0)
    };
    let warm = if sails { 1.0 } else { 6.0 };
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
    let flow = Flow::calm(None);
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
        (0.75, 1.15),
    );
    // Stable : plus il cabre, plus l'empennage le ramène vers le bas.
    let slope = (trim[16][1] - trim[8][1]) / 8f32.to_radians();
    notes.check(
        ("stabilité en tangage", "N·m/rad"),
        slope,
        (
            "négative : le nez revient",
            -0.5 * AIR_DENSITY * v * v * 4.0,
        ),
        (0.02, 60.0),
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
            Element::Thruster(t) => t.thrust * t.axis.z.abs(),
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
    let flow = Flow::calm(None);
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
    let push = m.fluid(&body, flow, &full, &[], 1.0).force.y;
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
