//! Pièces d'une mécanique : le plan ([`super::plan`]) devient des formes placées dans la voiture.
//!
//! Le moteur et la boîte se dessinent dans leur propre repère : X va de la distribution vers la
//! boîte, Y monte, et le vilebrequin tourne de Y vers Z. [`Place`] les pose ensuite dans la
//! voiture, en long ou en travers. L'image au repos est celle de l'allumage du premier cylindre.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{Mat4, Quat, Vec2, Vec3};
use se_audio::motor::EngineLayout;

use super::plan::{BALL, BALLS, EnginePlan, GearPlan, SATELLITE_TEETH, SIDE_TEETH, VALVES};
use super::solid::{Cog, Finish, Solid, around, wrap};
use super::{Group, Piece, Works};
use crate::damage::Role;
use crate::mechanism::names::{Cams, Part};
use crate::mechanism::rig::Item;

/// Tours de roue.
const SIDES: usize = 28;
/// Maillons d'une chaîne de distribution, un sur deux.
pub(in crate::mechanism) const LINKS: usize = 44;

/// Où se posent les roues et de quoi est faite la voiture, dans le repère de son modèle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Centre de chaque roue : avant gauche, avant droite, arrière gauche, arrière droite.
    pub wheels: [Vec3; 4],
    /// Rayon d'une roue (m).
    pub radius: f32,
    /// Hauteur du sol, voiture au repos.
    pub floor: f32,
    /// Hauteur sous le capot fermé.
    pub hood: f32,
    /// Arrière de la voiture.
    pub rear: f32,
    /// Moteur en long, la boîte derrière.
    pub lengthwise: bool,
    /// Roues motrices avant, arrière.
    pub driven: [bool; 2],
}

/// Repère local d'un groupe : déplacement et rotation vers la voiture, et taille.
#[derive(Clone, Copy)]
struct Frame {
    turn: Quat,
    at: Vec3,
}

impl Frame {
    fn point(&self, p: Vec3) -> Vec3 {
        self.at + self.turn * p
    }
}

struct Maker {
    works: Works,
    frame: Frame,
}

/// Pièce à ajouter : ce qui change d'une pièce à l'autre.
struct Make {
    name: String,
    part: Part,
    group: Group,
    /// Origine et axe (repère local).
    pivot: Vec3,
    axis: Vec3,
    /// Demi-longueur le long de l'axe et rayon.
    reach: f32,
    radius: f32,
    /// Écart en vue éclatée (repère local).
    apart: Vec3,
    /// Rotation de la forme au repos.
    rest: Quat,
    /// Côté couvert par un demi-carter.
    half: Option<Vec3>,
    /// Cylindre dont la couleur du temps s'applique.
    cylinder: Option<usize>,
}

impl Make {
    fn new(name: impl Into<String>, part: Part, group: Group, pivot: Vec3) -> Self {
        Self {
            name: name.into(),
            part,
            group,
            pivot,
            axis: Vec3::NEG_X,
            reach: 0.01,
            radius: 0.02,
            apart: Vec3::ZERO,
            rest: Quat::IDENTITY,
            half: None,
            cylinder: None,
        }
    }
}

impl Maker {
    /// Ajoute une pièce ; `solid` est dessinée autour de son pivot.
    fn add(&mut self, m: Make, solid: Solid) {
        let shape = self
            .works
            .shapes
            .iter()
            .position(|s| *s == solid)
            .unwrap_or_else(|| {
                self.works.shapes.push(solid);
                self.works.shapes.len() - 1
            });
        self.again(m, shape);
    }

    /// Ajoute une pièce qui a la forme `shape`, déjà dessinée.
    fn again(&mut self, m: Make, shape: usize) {
        let pivot = self.frame.point(m.pivot);
        let item = Item {
            name: m.name.clone(),
            part: m.part,
            holder: Role::Body,
            pivot,
            axis: (self.frame.turn * m.axis).normalize_or(Vec3::Y),
            reach: (-m.reach, m.reach),
            radius: m.radius,
            center: pivot,
            rocks: m.name.starts_with("engine."),
            span: 0.0,
        };
        self.works.pieces.push(Piece {
            shape,
            rest: Mat4::from_rotation_translation(self.frame.turn * m.rest, pivot),
            apart: self.frame.turn * m.apart,
            group: m.group,
            half: m.half.map(|h| self.frame.turn * h),
            cylinder: m.cylinder,
        });
        self.works.rig.items.push(item);
    }
}

/// Rotation qui amène Y sur la direction `angle` du plan (Y, Z).
fn lean(angle: f32) -> Quat {
    Quat::from_rotation_x(angle)
}

/// Rotation qui amène X sur `to`.
fn along(to: Vec3) -> Quat {
    Quat::from_rotation_arc(Vec3::X, to.normalize_or(Vec3::X))
}

fn flat(p: Vec3) -> Vec2 {
    Vec2::new(p.y, p.z)
}

/// Ligne douce passant par `points`.
pub(super) fn smooth_path(points: &[Vec3], steps: usize) -> Vec<Vec3> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity((n - 1) * steps + 1);
    for i in 0..n - 1 {
        let p = |k: isize| points[(i as isize + k).clamp(0, n as isize - 1) as usize];
        let (a, b, c, d) = (p(-1), p(0), p(1), p(2));
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            out.push(
                (b * 2.0
                    + (c - a) * t
                    + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t2
                    + (b * 3.0 - a - c * 3.0 + d) * t3)
                    * 0.5,
            );
        }
    }
    out.extend(points.last());
    out
}

/// Tout ce qui se voit sous le capot et sous la caisse.
pub(super) fn build(engine: Option<&EnginePlan>, gears: &GearPlan, place: &Place) -> Works {
    let front = (place.wheels[0] + place.wheels[1]) * 0.5;
    let mut maker = Maker {
        works: Works::default(),
        frame: Frame {
            turn: Quat::IDENTITY,
            at: Vec3::ZERO,
        },
    };
    let size = engine.map_or(0.086, |e| e.bore);
    let length = engine.map_or(0.36, |e| e.slots() as f32 * e.bore * 1.14 + e.bore * 0.35);
    let train = Train::of(gears, length + 0.03, size);
    if place.lengthwise {
        let top = engine.map_or(0.2, height);
        let room = place.hood - 0.03 - top;
        let y = (front.y + 0.06).min(room).max(place.floor + 0.24);
        let ahead = (0.45 * length).clamp(0.14, 0.42);
        maker.frame = Frame {
            turn: Quat::from_rotation_y(-FRAC_PI_2),
            at: Vec3::new(0.0, y, front.z - ahead),
        };
    } else {
        // La couronne est sur l'axe des roues ; tout le reste se place d'après elle.
        let turn = Quat::from_rotation_y(PI);
        let crown = train.crown;
        let width = train.end;
        let x = (width * 0.5).min(0.46);
        let at = Vec3::new(x, front.y - (turn * crown).y, front.z - (turn * crown).z);
        maker.frame = Frame { turn, at };
    }
    if let Some(e) = engine {
        crank_and_pistons(&mut maker, e);
        valve_gear(&mut maker, e);
        casings(&mut maker, e, length);
        accessories(&mut maker, e, length);
    } else {
        electric(&mut maker, length);
    }
    gearbox(&mut maker, gears, &train, size, place.lengthwise);
    let motor = maker.frame;
    let output = motor.point(train.output_end);
    maker.frame = Frame {
        turn: Quat::IDENTITY,
        at: Vec3::ZERO,
    };
    if place.lengthwise {
        let rear = (place.wheels[2] + place.wheels[3]) * 0.5;
        if place.driven[1] || !place.driven[0] {
            axle(&mut maker, gears, place, rear, Some(output), 2);
        } else {
            axle(&mut maker, gears, place, front, None, 0);
        }
    } else {
        let crown = motor.point(train.crown);
        axle(&mut maker, gears, place, crown, None, 0);
    }
    bearings(&mut maker, place);
    if let Some(e) = engine {
        exhaust(&mut maker, e, motor, length, place);
    }
    maker.works.lengthwise = place.lengthwise;
    maker.works.finish()
}

/// Hauteur du moteur au-dessus du vilebrequin (m).
fn height(e: &EnginePlan) -> f32 {
    let top = deck(e) + 1.42 * e.bore;
    (e.banks.iter())
        .map(|a| top * a.cos() + 0.75 * e.bore * a.sin().abs())
        .fold(0.0, f32::max)
}

/// Plan de joint de la culasse, depuis le vilebrequin (m).
fn deck(e: &EnginePlan) -> f32 {
    e.stroke * 0.5 + e.rod + 0.37 * e.bore
}

/// Milieu du cylindre `i` le long du vilebrequin.
fn along_crank(e: &EnginePlan, i: usize) -> f32 {
    let c = &e.cylinders[i];
    let aside = if e.banks.len() > 1 { 0.13 } else { 0.0 };
    let side = if c.bank == 0 { -aside } else { aside };
    e.bore * (1.14 * (c.slot as f32 + 0.5) + side + 0.1)
}

fn crank_and_pistons(k: &mut Maker, e: &EnginePlan) {
    let (b, r) = (e.bore, e.stroke * 0.5);
    let end = e.slots() as f32 * b * 1.14 + b * 0.35;
    let mut crank = Solid::default();
    crank.drum(Finish::Steel, (-0.07, 0.06 * b), 0.17 * b, SIDES);
    for s in 0..=e.slots() {
        let x = b * (1.14 * s as f32 + 0.1);
        crank.drum(Finish::Steel, (x - 0.17 * b, x + 0.17 * b), 0.3 * b, SIDES);
    }
    crank.drum(Finish::Steel, (end - 0.2 * b, end + 0.015), 0.42 * b, SIDES);
    for (i, c) in e.cylinders.iter().enumerate() {
        let x = along_crank(e, i);
        let angle = e.banks[c.bank] - c.fire.to_radians();
        let pin = around(angle) * r;
        let wide = if e.banks.len() > 1 { 0.13 } else { 0.24 } * b;
        let mut throw = Solid::default();
        throw.drum(Finish::Steel, (-wide, wide), 0.27 * b, SIDES);
        throw.place(Quat::IDENTITY, Vec3::X * x + pin);
        crank.join(throw);
        // Flasque : elle porte le maneton, et son contrepoids à l'opposé.
        let web = wrap(&[
            (flat(pin), 0.33 * b),
            (flat(-pin * 0.55), 0.6 * b),
            (Vec2::ZERO, 0.36 * b),
        ]);
        let web: Vec<Vec2> = web.into_iter().step_by(4).collect();
        for x0 in [x - wide - 0.13 * b, x + wide] {
            crank.prism(Finish::Forged, &web, (x0, x0 + 0.13 * b));
        }
    }
    k.add(
        Make {
            reach: end,
            radius: r,
            apart: Vec3::NEG_Y * 0.32,
            ..Make::new("engine.crankshaft", Part::Crank, Group::Engine, Vec3::ZERO)
        },
        crank,
    );

    // Volant moteur : couronne de démarreur et nervures.
    let big = (1.6 * b).clamp(0.12, 0.21);
    let mut wheel = Solid::default();
    wheel.drum(Finish::Black, (0.0, 0.022), big * 0.93, 48);
    wheel.ring(
        Finish::Black,
        (0.02, 0.034),
        (big * 0.55, big * 0.9),
        48,
        None,
    );
    for i in 0..18 {
        let mut rib = Solid::default();
        rib.slab(
            Finish::Black,
            Vec3::new(0.02, big * 0.2, -0.004),
            Vec3::new(0.03, big * 0.56, 0.004),
        );
        rib.place(lean(TAU * i as f32 / 18.0), Vec3::ZERO);
        wheel.join(rib);
    }
    let teeth = (big * 2.0 / 0.0024).round() as u32;
    let starter = Cog {
        bore: big * 0.92,
        ..Cog::new(teeth, 0.0024, (0.003, 0.016))
    };
    wheel.gear(Finish::Steel, &starter);
    k.add(
        Make {
            reach: 0.03,
            radius: big,
            apart: Vec3::X * 0.22,
            ..Make::new(
                "engine.flywheel",
                Part::Crank,
                Group::Engine,
                Vec3::X * (end + 0.015),
            )
        },
        wheel,
    );

    // Piston : jupe, segments, calotte ; dessiné le long de X, posé vers sa rangée.
    let mut piston = Solid::default();
    let bore = 0.49 * b;
    let groove = |u: f32| {
        [
            (u - 0.012, bore),
            (u - 0.012, bore * 0.96),
            (u, bore * 0.96),
            (u, bore),
        ]
    };
    let mut line = vec![
        (-0.3 * b, 0.0),
        (-0.3 * b, bore * 0.9),
        (-0.27 * b, bore * 0.985),
    ];
    for u in [0.12, 0.2, 0.28] {
        line.extend(groove(u).map(|(u, r)| (u * b, r)));
    }
    line.extend([
        (0.35 * b, bore),
        (0.36 * b, bore * 0.97),
        (0.36 * b, bore * 0.7),
    ]);
    line.extend([(0.345 * b, bore * 0.6), (0.345 * b, 0.0)]);
    piston.turned(Finish::Cast, &line, 36, None);
    let mut pin = Solid::default();
    pin.drum(Finish::Steel, (-0.42 * b, 0.42 * b), 0.12 * b, 16);
    // L'axe du piston est parallèle au vilebrequin, donc à −Y une fois la forme couchée sur X.
    pin.place(Quat::from_rotation_arc(Vec3::X, Vec3::Y), Vec3::ZERO);
    piston.join(pin);

    let mut rod = Solid::default();
    let wide = if e.banks.len() > 1 { 0.11 } else { 0.13 } * b;
    rod.ring(
        Finish::Forged,
        (-wide, wide),
        (0.28 * b, 0.4 * b),
        SIDES,
        None,
    );
    for z in [-0.4 * b, 0.4 * b] {
        rod.slab(
            Finish::Steel,
            Vec3::new(-0.06 * b, -0.17 * b, z - 0.05 * b),
            Vec3::new(0.06 * b, 0.17 * b, z + 0.05 * b),
        );
    }
    let mut head = Solid::default();
    head.ring(
        Finish::Forged,
        (-wide, wide),
        (0.13 * b, 0.21 * b),
        20,
        None,
    );
    head.place(Quat::IDENTITY, Vec3::Y * e.rod);
    rod.join(head);
    // Corps en I : deux ailes et une âme.
    let (y0, y1) = (0.36 * b, e.rod - 0.17 * b);
    for (x, z, w) in [(0.0, 0.0, 0.17), (-0.09, 0.0, 0.0), (0.09, 0.0, 0.0)] {
        let (hx, hz) = if w > 0.0 {
            (0.035 * b, w * b)
        } else {
            (0.03 * b, 0.19 * b)
        };
        rod.slab(
            Finish::Forged,
            Vec3::new(x * b - hx, y0, z - hz),
            Vec3::new(x * b + hx, y1, z + hz),
        );
    }
    for (i, c) in e.cylinders.iter().enumerate() {
        let x = Vec3::X * along_crank(e, i);
        let bank = around(e.banks[c.bank]);
        let own = f64::from(-c.fire);
        let wrist = x + bank * e.piston_height(own);
        let foot = x + around(e.banks[c.bank] - c.fire.to_radians()) * r;
        k.add(
            Make {
                axis: bank,
                reach: 0.35 * b,
                radius: 0.5 * b,
                rest: along(bank),
                apart: bank * 0.16,
                cylinder: Some(i),
                ..Make::new(
                    format!("engine.piston_{}", i + 1),
                    Part::Piston(i as u8),
                    Group::Engine,
                    wrist,
                )
            },
            piston.clone(),
        );
        let to = (wrist - foot).normalize_or(Vec3::Y);
        k.add(
            Make {
                reach: 0.13 * b,
                radius: 0.4 * b,
                rest: lean(to.z.atan2(to.y)),
                apart: bank * 0.05,
                ..Make::new(
                    format!("engine.rod_{}", i + 1),
                    Part::Rod(i as u8),
                    Group::Engine,
                    foot,
                )
            },
            rod.clone(),
        );
    }
}

/// Côté de l'échappement d'une rangée : −1 ou 1 le long de Z.
fn exhaust_side(e: &EnginePlan, bank: usize) -> f32 {
    if e.banks.len() > 1 && bank == 1 {
        1.0
    } else {
        -1.0
    }
}

fn cams_suffix(bank: usize) -> &'static str {
    if bank == 0 { "" } else { "_2" }
}

fn valve_gear(k: &mut Maker, e: &EnginePlan) {
    let b = e.bore;
    let end = e.slots() as f32 * b * 1.14 + b * 0.2;
    let sprocket = 0.2 * b;
    for (bank, angle) in e.banks.iter().enumerate() {
        let turn = lean(*angle);
        let up = around(*angle);
        let front = -0.03 - 0.014 * bank as f32;
        let mut loops = vec![(Vec2::ZERO, sprocket)];
        for (cams, exhaust) in [(Cams::Intake, false), (Cams::Exhaust, true)] {
            let side = exhaust_side(e, bank) * if exhaust { 1.0 } else { -1.0 };
            let center = turn * Vec3::new(0.0, deck(e) + 1.02 * b, side * 0.43 * b);
            let foot = turn * Vec3::new(0.0, deck(e), side * 0.21 * b);
            let axis = (foot - center).normalize_or(-up);
            let mut cam = Solid::default();
            cam.drum(Finish::Steel, (front - 0.012, end), 0.13 * b, 20);
            let mut wheel = Solid::default();
            let teeth = 42;
            wheel.gear(
                Finish::Forged,
                &Cog {
                    bore: 0.12 * b,
                    ..Cog::new(
                        teeth,
                        4.0 * sprocket / teeth as f32,
                        (front - 0.005, front + 0.005),
                    )
                },
            );
            cam.join(wheel);
            let (word, open) = if exhaust {
                ("ex", VALVES[1])
            } else {
                ("in", VALVES[0])
            };
            let peak = (open.0 + open.1) * 0.5;
            let lift = if exhaust { 9.0 / 86.0 } else { 9.5 / 86.0 };
            for (i, c) in e
                .cylinders
                .iter()
                .enumerate()
                .filter(|(_, c)| c.bank == bank)
            {
                // Le nez regarde la soupape quand elle est la plus ouverte.
                let down = axis.z.atan2(axis.y);
                let nose = down - (c.fire + peak).to_radians() * 0.5;
                let lobe = wrap(&[
                    (Vec2::ZERO, 0.17 * b),
                    (flat(around(nose)) * (0.1 + lift) * b, 0.07 * b),
                ]);
                let lobe: Vec<Vec2> = lobe.into_iter().step_by(3).collect();
                for x in [-0.21, 0.21] {
                    let x = along_crank(e, i) + x * b;
                    cam.prism(Finish::Steel, &lobe, (x - 0.07 * b, x + 0.07 * b));
                }
                // Deux soupapes, leur coupelle et leur ressort.
                let mut pair = Solid::default();
                let long = foot.distance(center) - 0.17 * b;
                let head = if exhaust { 28.5 / 172.0 } else { 33.0 / 172.0 } * b;
                for x in [-0.21, 0.21] {
                    let mut one = Solid::default();
                    one.turned(
                        Finish::Steel,
                        &[
                            (0.0, 0.0),
                            (0.0, 0.15 * b),
                            (0.05 * b, 0.15 * b),
                            (0.06 * b, 0.035 * b),
                            (long - 0.12 * b, 0.035 * b),
                            (long - 0.03 * b, head),
                            (long, head),
                            (long, 0.0),
                        ],
                        18,
                        None,
                    );
                    one.place(
                        Quat::from_rotation_arc(Vec3::X, Vec3::NEG_Y),
                        Vec3::X * x * b,
                    );
                    pair.join(one);
                }
                let top = Vec3::X * along_crank(e, i) + center + axis * 0.17 * b;
                k.add(
                    Make {
                        axis,
                        reach: long,
                        rest: Quat::from_rotation_arc(Vec3::NEG_Y, axis),
                        apart: up * 0.3,
                        ..Make::new(
                            format!("engine.valve_{word}_{}", i + 1),
                            Part::Valve(cams, i as u8),
                            Group::Engine,
                            top,
                        )
                    },
                    pair,
                );
            }
            loops.push((flat(center), sprocket * 2.0));
            k.add(
                Make {
                    reach: end,
                    radius: 0.17 * b,
                    apart: up * 0.42,
                    ..Make::new(
                        format!("engine.camshaft_{word}{}", cams_suffix(bank)),
                        Part::Camshaft(cams),
                        Group::Engine,
                        center,
                    )
                },
                cam,
            );
        }
        // Chaîne de distribution : des maillons qui suivent leur trajet.
        let path = wrap(&loops);
        let mut link = Solid::default();
        link.drum(Finish::Steel, (-0.005, 0.005), 0.0032, 8);
        for x in [-0.0055, 0.0045] {
            link.slab(
                Finish::Black,
                Vec3::new(x, -0.009, -0.004),
                Vec3::new(x + 0.001, 0.009, 0.004),
            );
        }
        let index = k.works.rig.chains.len();
        k.works.rig.chains.push(super::Chain::new(
            path.iter()
                .map(|p| k.frame.point(Vec3::new(front, p.x, p.y)))
                .collect(),
            sprocket,
            k.frame.turn,
        ));
        for n in 0..LINKS {
            k.add(
                Make {
                    apart: Vec3::NEG_X * 0.14,
                    ..Make::new(
                        "engine.timing_chain",
                        Part::Chain(index as u8, n as u8),
                        Group::Engine,
                        Vec3::X * front,
                    )
                },
                link.clone(),
            );
        }
        let mut small = Solid::default();
        small.gear(
            Finish::Forged,
            &Cog {
                bore: 0.1 * b,
                ..Cog::new(21, 2.0 * sprocket / 21.0, (-0.005, 0.005))
            },
        );
        k.add(
            Make {
                apart: Vec3::NEG_Y * 0.32,
                ..Make::new(
                    format!("engine.sprocket_{}", bank + 1),
                    Part::Crank,
                    Group::Engine,
                    Vec3::X * front,
                )
            },
            small,
        );
    }
}

/// Moitié d'un bloc et de sa culasse : plan de coupe sur l'axe des cylindres, demi-alésages
/// ouverts dans la face coupée.
fn half_block(e: &EnginePlan, bank: usize, side: f32, (x0, x1): (f32, f32)) -> [Solid; 3] {
    let b = e.bore;
    let (u0, u1, w) = (0.9 * b, deck(e), 0.68 * b * side);
    let r = 0.5 * b;
    let out = Vec3::Z * side;
    let p = |x: f32, u: f32, w: f32| Vec3::new(x, u, w);
    let mut block = Solid::default();
    let holes: Vec<f32> = (e.cylinders.iter().enumerate())
        .filter(|(_, c)| c.bank == bank)
        .map(|(i, _)| along_crank(e, i))
        .collect();
    block.face(
        Finish::Cast,
        [p(x0, u0, w), p(x1, u0, w), p(x1, u1, w), p(x0, u1, w)],
        out,
    );
    // Nervures de fonderie.
    for &x in &holes {
        let rib = [x - 0.03 * b, x + 0.03 * b];
        let (a, c) = (w.min(w + 0.05 * b * side), w.max(w + 0.05 * b * side));
        block.slab(
            Finish::Cast,
            Vec3::new(rib[0], u0, a),
            Vec3::new(rib[1], u1 - 0.1 * b, c),
        );
    }
    for (x, way) in [(x0, Vec3::NEG_X), (x1, Vec3::X)] {
        block.face(
            Finish::Cast,
            [p(x, u0, 0.0), p(x, u0, w), p(x, u1, w), p(x, u1, 0.0)],
            way,
        );
    }
    let mut from = x0;
    for x in holes.iter().copied().chain([f32::INFINITY]) {
        let to = (x - r).min(x1);
        block.face(
            Finish::Cut,
            [
                p(from, u0, 0.0),
                p(to, u0, 0.0),
                p(to, u1, 0.0),
                p(from, u1, 0.0),
            ],
            -out,
        );
        for (u, way) in [(u0, Vec3::NEG_Y), (u1, Vec3::Y)] {
            block.face(
                Finish::Cast,
                [p(from, u, 0.0), p(to, u, 0.0), p(to, u, w), p(from, u, w)],
                way,
            );
        }
        if x.is_infinite() {
            break;
        }
        const ARC: usize = 14;
        for k in 0..ARC {
            let at = |k: usize| {
                let (s, c) = (PI * k as f32 / ARC as f32).sin_cos();
                (x - r * c, r * s * side)
            };
            let ((xa, wa), (xb, wb)) = (at(k), at(k + 1));
            let inward = p(x, 0.0, 0.0) - p((xa + xb) * 0.5, 0.0, (wa + wb) * 0.5);
            block.face(
                Finish::Steel,
                [p(xa, u0, wa), p(xb, u0, wb), p(xb, u1, wb), p(xa, u1, wa)],
                inward,
            );
            for (u, way) in [(u0, Vec3::NEG_Y), (u1, Vec3::Y)] {
                block.face(
                    Finish::Cast,
                    [p(xa, u, wa), p(xb, u, wb), p(xb, u, w), p(xa, u, w)],
                    way,
                );
            }
        }
        from = x + r;
    }

    // Culasse, creusée d'une chambre au-dessus de chaque cylindre, et de ses conduits.
    let mut head = Solid::default();
    let top = u1 + 0.75 * b;
    let wide = 0.78 * b * side;
    let mut box_face = |c: [Vec3; 4], way: Vec3, f: Finish| head.face(f, c, way);
    box_face(
        [
            p(x0, u1, wide),
            p(x1, u1, wide),
            p(x1, top, wide),
            p(x0, top, wide),
        ],
        out,
        Finish::Cast,
    );
    box_face(
        [
            p(x0, top, 0.0),
            p(x1, top, 0.0),
            p(x1, top, wide),
            p(x0, top, wide),
        ],
        Vec3::Y,
        Finish::Cast,
    );
    box_face(
        [
            p(x0, u1, 0.0),
            p(x1, u1, 0.0),
            p(x1, u1, wide),
            p(x0, u1, wide),
        ],
        Vec3::NEG_Y,
        Finish::Cast,
    );
    for (x, way) in [(x0, Vec3::NEG_X), (x1, Vec3::X)] {
        box_face(
            [
                p(x, u1, 0.0),
                p(x, u1, wide),
                p(x, top, wide),
                p(x, top, 0.0),
            ],
            way,
            Finish::Cast,
        );
    }
    let mut from = x0;
    for x in holes.iter().copied().chain([f32::INFINITY]) {
        let to = (x - 0.42 * b).min(x1);
        box_face(
            [
                p(from, u1, 0.0),
                p(to, u1, 0.0),
                p(to, top, 0.0),
                p(from, top, 0.0),
            ],
            -out,
            Finish::Cut,
        );
        if x.is_infinite() {
            break;
        }
        // Toit de la chambre et puits de bougie, au fond clair.
        let (l, h) = (x - 0.42 * b, x + 0.42 * b);
        let roof = u1 + 0.2 * b;
        box_face(
            [
                p(l, u1, 0.0),
                p(h, u1, 0.0),
                p(x + 0.07 * b, roof, 0.0),
                p(x - 0.07 * b, roof, 0.0),
            ],
            -out,
            Finish::Steel,
        );
        for (a, c) in [(l, x - 0.07 * b), (h, x + 0.07 * b)] {
            box_face(
                [
                    p(a, u1, 0.0),
                    p(c, roof, 0.0),
                    p(c, top, 0.0),
                    p(a, top, 0.0),
                ],
                -out,
                Finish::Cut,
            );
        }
        box_face(
            [
                p(x - 0.07 * b, roof, 0.0),
                p(x + 0.07 * b, roof, 0.0),
                p(x + 0.07 * b, top, 0.0),
                p(x - 0.07 * b, top, 0.0),
            ],
            -out,
            Finish::Black,
        );
        from = h;
    }

    // Couvre-culasse : coque rouge au-dessus des arbres à cames.
    let mut cover = Solid::default();
    let mut line: Vec<Vec2> = (0..=10)
        .map(|k| {
            let (s, c) = (FRAC_PI_2 * k as f32 / 10.0).sin_cos();
            Vec2::new(
                top + 0.33 * b + 0.3 * b * c.max(0.0).powf(0.45),
                0.78 * b * s.powf(0.45) * side,
            )
        })
        .chain([Vec2::new(top, wide)])
        .collect();
    if side < 0.0 {
        line.reverse();
    }
    cover.shell(Finish::Red, &line, 0.06 * b, (x0, x1));
    let mut rib = |x: f32| {
        let (a, c) = (0.1 * b * side, 0.62 * b * side);
        cover.slab(
            Finish::Red,
            Vec3::new(x - 0.03 * b, top + 0.6 * b, a.min(c)),
            Vec3::new(x + 0.03 * b, top + 0.66 * b, a.max(c)),
        );
    };
    for i in 0..5 {
        rib(x0 + (x1 - x0) * (i as f32 + 0.5) / 5.0);
    }
    [block, head, cover]
}

fn casings(k: &mut Maker, e: &EnginePlan, length: f32) {
    let b = e.bore;
    let (x0, x1) = (-0.012, length - 0.02 * b);
    for (bank, angle) in e.banks.iter().enumerate() {
        let up = around(*angle);
        for (side, word) in [(1.0, "l"), (-1.0, "r")] {
            let out = lean(*angle) * Vec3::Z * side;
            let names = ["block", "head", "rocker"];
            let spread = [0.0, 0.26, 0.6];
            for ((solid, name), far) in (half_block(e, bank, side, (x0, x1)).into_iter())
                .zip(names)
                .zip(spread)
            {
                k.add(
                    Make {
                        axis: Vec3::Y,
                        rest: lean(*angle),
                        radius: b,
                        apart: up * far,
                        half: Some(out),
                        ..Make::new(
                            format!("engine.{name}_{}{word}", bank + 1),
                            Part::Casing,
                            Group::Engine,
                            Vec3::ZERO,
                        )
                    },
                    solid,
                );
            }
        }
    }
    // Carter du vilebrequin, puis carter d'huile.
    let edge = (0.68_f32).atan2(0.9);
    let widest = e.banks.iter().fold(0.0, |m: f32, a| m.max(*a));
    let (start, bottom) = (widest + edge, (widest + edge + 0.25).max(1.75));
    let radius = 1.128 * b;
    let arc = |from: f32, to: f32, r: f32, side: f32| -> Vec<Vec2> {
        let mut line: Vec<Vec2> = (0..=12)
            .map(|i| flat(around((from + (to - from) * i as f32 / 12.0) * side)) * r)
            .collect();
        if side < 0.0 {
            line.reverse();
        }
        line
    };
    for (side, word) in [(1.0, "l"), (-1.0, "r")] {
        let half = |name: String, apart: Vec3| Make {
            axis: Vec3::Y,
            radius: b,
            apart,
            half: Some(Vec3::Z * side),
            ..Make::new(name, Part::Casing, Group::Engine, Vec3::ZERO)
        };
        let mut case = Solid::default();
        case.shell(
            Finish::Cast,
            &arc(start, bottom, radius, side),
            0.05 * b,
            (x0, x1),
        );
        if e.banks.len() > 1 && widest > edge {
            case.shell(
                Finish::Cast,
                &arc(0.0, widest - edge, radius, side),
                0.05 * b,
                (x0, x1),
            );
        }
        k.add(half(format!("engine.case_{word}"), Vec3::ZERO), case);
        let mut sump = Solid::default();
        let mut line = arc(bottom, PI, radius, side);
        // Plus profond à l'arrière : la crépine y trouve toujours de l'huile.
        for p in &mut line {
            p.x -= 0.25 * b * (p.x / -radius).clamp(0.0, 1.0);
        }
        sump.shell(Finish::Black, &line, 0.04 * b, (x0, x1));
        k.add(
            half(format!("engine.sump_{word}"), Vec3::NEG_Y * 0.52),
            sump,
        );
    }
}

fn accessories(k: &mut Maker, e: &EnginePlan, length: f32) {
    let b = e.bore;
    let s = b / 0.086;
    let x = -0.066 - 0.014 * (e.banks.len() - 1) as f32;
    let spread = Vec3::NEG_X * 0.3;
    let level = if e.layout == EngineLayout::EnLigne {
        1.0
    } else {
        0.55
    };
    // Nom, place (y, z), rayon de la poulie, longueur du corps, matière.
    let list = [
        (
            "alternator",
            Vec2::new(0.2 * level, 0.17),
            0.03,
            0.13,
            Finish::Cast,
        ),
        ("water", Vec2::new(0.13, 0.0), 0.05, 0.03, Finish::Cast),
        ("ac", Vec2::new(-0.02, 0.2), 0.055, 0.12, Finish::Black),
    ];
    let blower = e.blower.then(|| {
        let at = plenum(e);
        let nose = 0.1 * length + 0.05;
        ("blower", flat(at) / s, 0.034, nose / s, Finish::Cast)
    });
    let main = 0.072 * s;
    let mut loops = vec![(Vec2::ZERO, main)];
    let groove = |r: f32, hub: Finish| {
        let mut p = Solid::default();
        let w = 0.011;
        let mut line = vec![(-w, r * 0.6), (-w, r)];
        for i in 0..5 {
            let x = -w + 0.004 + i as f32 * 0.0034;
            line.extend([(x, r - 0.0025), (x + 0.0017, r)]);
        }
        line.extend([(w, r), (w, r * 0.6), (-w, r * 0.6)]);
        p.turned(Finish::Steel, &line, 36, None);
        // Rayons : ils montrent que la poulie tourne.
        for i in 0..5 {
            let mut spoke = Solid::default();
            spoke.slab(
                hub,
                Vec3::new(-0.004, 0.0, -r * 0.13),
                Vec3::new(0.004, r * 0.64, r * 0.13),
            );
            spoke.place(lean(TAU * i as f32 / 5.0), Vec3::ZERO);
            p.join(spoke);
        }
        p.drum(Finish::Steel, (-0.009, 0.006), r * 0.24, 16);
        p
    };
    k.add(
        Make {
            radius: main,
            apart: spread,
            ..Make::new(
                "engine.pulley_crank",
                Part::CrankPulley,
                Group::Engine,
                Vec3::X * x,
            )
        },
        groove(main, Finish::Black),
    );
    let mut bodies = Solid::default();
    for (name, at, r, long, finish) in list.into_iter().chain(blower) {
        let (at, r) = (at * s, r * s);
        loops.push((at, r));
        let center = Vec3::new(x, at.x, at.y);
        k.add(
            Make {
                radius: r,
                apart: spread,
                ..Make::new(
                    format!("engine.pulley_{name}"),
                    Part::Pulley,
                    Group::Engine,
                    center,
                )
            },
            groove(r, Finish::Black),
        );
        let mut body = Solid::default();
        body.drum(finish, (0.022, 0.022 + long * s), r * 1.35, SIDES);
        body.drum(Finish::Steel, (0.0, 0.03), r * 0.3, 12);
        body.place(Quat::IDENTITY, center);
        bodies.join(body);
    }
    // Filtre à huile, démarreur.
    let mut filter = Solid::default();
    filter.drum(Finish::Blue, (0.0, 0.1), 0.038, SIDES);
    filter.drum(Finish::Black, (-0.012, 0.0), 0.03, SIDES);
    let low = -exhaust_side(e, 0);
    filter.place(
        along(Vec3::new(0.0, -0.35, low)),
        Vec3::new(0.45 * length, 0.1 * b, low * 1.12 * b),
    );
    bodies.join(filter);
    let mut starter = Solid::default();
    starter.drum(Finish::Black, (-0.17, -0.02), 0.036, SIDES);
    starter.drum(Finish::Steel, (-0.02, 0.0), 0.022, 16);
    let far = (1.6 * b).clamp(0.12, 0.21) + 0.016;
    let at = around(2.0 * low) * far;
    starter.place(Quat::IDENTITY, Vec3::X * length + at);
    bodies.join(starter);
    k.add(
        Make {
            apart: spread * 0.55,
            ..Make::new("engine.accessories", Part::Block, Group::Engine, Vec3::ZERO)
        },
        bodies,
    );
    let mut belt = Solid::default();
    belt.band(Finish::Rubber, &wrap(&loops), 0.004, (x - 0.009, x + 0.009));
    k.add(
        Make {
            apart: spread * 1.25,
            ..Make::new("engine.belt", Part::Belt, Group::Engine, Vec3::ZERO)
        },
        belt,
    );
    intake(k, e, length);
    if e.turbo {
        turbo(k, e, length);
    }
    // Ventilateur du radiateur, devant.
    let mut fan = Solid::default();
    fan.drum(Finish::Black, (-0.02, 0.02), 0.04, 20);
    for i in 0..7 {
        let mut blade = Solid::default();
        blade.slab(
            Finish::Black,
            Vec3::new(-0.0025, 0.03, -0.028),
            Vec3::new(0.0025, 0.165, 0.028),
        );
        blade.place(Quat::from_rotation_y(0.55), Vec3::ZERO);
        blade.place(lean(TAU * i as f32 / 7.0), Vec3::ZERO);
        fan.join(blade);
    }
    fan.ring(Finish::Black, (-0.012, 0.012), (0.162, 0.17), 40, None);
    let lengthwise = k.frame.turn.dot(Quat::from_rotation_y(-FRAC_PI_2)).abs() > 0.9;
    let (at, turn) = if lengthwise {
        (Vec3::new(x - 0.07, 0.1, 0.0), Quat::IDENTITY)
    } else {
        (
            Vec3::new(0.5 * length, 0.08, 0.3),
            Quat::from_rotation_y(FRAC_PI_2),
        )
    };
    k.add(
        Make {
            axis: turn * Vec3::NEG_X,
            rest: turn,
            radius: 0.17,
            apart: turn * Vec3::NEG_X * if lengthwise { 0.45 } else { -0.3 },
            ..Make::new("engine.fan", Part::Fan, Group::Engine, at)
        },
        fan,
    );
}

/// Boîte à air, ou compresseur qui la remplace : dans le creux du V, ou à côté du bloc.
fn plenum(e: &EnginePlan) -> Vec3 {
    let b = e.bore;
    let vee = e.banks.len() > 1 && e.layout != EngineLayout::APlat;
    if e.banks.len() > 1 {
        Vec3::Y * (deck(e) * e.banks[1].cos() + if vee { 0.95 } else { 1.6 } * b)
    } else {
        Vec3::new(0.0, deck(e) + 0.05 * b, 2.35 * b)
    }
}

/// Compresseur à deux rotors : un carter en huit, nervuré, que la courroie entraîne.
fn supercharger(k: &mut Maker, e: &EnginePlan, length: f32) {
    let r = 0.36 * e.bore;
    let (x0, x1) = (0.1 * length, (length - 0.05).max(0.2 * length + 0.05));
    let mut housing = Solid::default();
    let barrel = |x: (f32, f32), r: f32, finish: Finish| {
        let mut out = Solid::default();
        for side in [-1.0, 1.0] {
            let mut one = Solid::default();
            one.drum(finish, x, r, SIDES);
            one.place(Quat::IDENTITY, Vec3::Z * side * 0.72 * r);
            out.join(one);
        }
        out
    };
    housing.join(barrel((x0, x1), r, Finish::Cast));
    // Nervures, puis brides aux deux bouts.
    let ribs = ((x1 - x0) / 0.03).clamp(3.0, 14.0) as usize;
    for i in 1..ribs {
        let x = x0 + (x1 - x0) * i as f32 / ribs as f32;
        housing.join(barrel((x - 0.003, x + 0.003), r * 1.08, Finish::Cast));
    }
    for x in [x0, x1] {
        housing.join(barrel((x - 0.006, x + 0.006), r * 1.14, Finish::Steel));
    }
    // Bouche d'air, à l'arrière.
    housing.drum(Finish::Black, (x1, x1 + 0.03), 0.6 * r, 20);
    k.add(
        Make {
            apart: Vec3::Y * 0.85,
            radius: r,
            ..Make::new("engine.supercharger", Part::Block, Group::Engine, plenum(e))
        },
        housing,
    );
}

fn intake(k: &mut Maker, e: &EnginePlan, length: f32) {
    let b = e.bore;
    let mut pipes = Solid::default();
    let center = plenum(e);
    for (i, c) in e.cylinders.iter().enumerate() {
        let side = -exhaust_side(e, c.bank);
        let turn = lean(e.banks[c.bank]);
        let x = Vec3::X * along_crank(e, i);
        let port = x + turn * Vec3::new(0.0, deck(e) + 0.4 * b, side * 0.74 * b);
        let out = x + turn * Vec3::new(0.0, deck(e) + 0.5 * b, side * 1.05 * b);
        let end = x + center;
        let path = smooth_path(
            &[port, out, out.lerp(end, 0.55) + Vec3::Y * 0.12 * b, end],
            5,
        );
        pipes.tube(Finish::Black, &path, 0.23 * b, 14);
    }
    if e.blower {
        supercharger(k, e, length);
    } else {
        let mut box_ = Solid::default();
        box_.drum(Finish::Cast, (0.0, length - 0.05), 0.42 * b, SIDES);
        box_.drum(Finish::Black, (-0.05, 0.0), 0.3 * b, 20);
        box_.place(Quat::IDENTITY, center + Vec3::X * 0.02);
        pipes.join(box_);
    }
    k.add(
        Make {
            apart: if e.banks.len() > 1 {
                Vec3::Y * 0.7
            } else {
                Vec3::Z * 0.32
            },
            ..Make::new("engine.intake", Part::Block, Group::Engine, Vec3::ZERO)
        },
        pipes,
    );
}

fn turbo(k: &mut Maker, e: &EnginePlan, length: f32) {
    let b = e.bore;
    let side = exhaust_side(e, 0);
    let at = Vec3::new(0.55 * length, deck(e) - 0.35 * b, side * 1.75 * b);
    let mut housing = Solid::default();
    for (x, finish) in [(-0.045, Finish::Cast), (0.045, Finish::Forged)] {
        let path: Vec<Vec3> = (0..=22)
            .map(|i| {
                let a = i as f32 / 22.0 * TAU * 0.92;
                around(a) * (0.042 + 0.01 * i as f32 / 22.0) + Vec3::X * x
            })
            .collect();
        let radii: Vec<f32> = (0..=22).map(|i| 0.009 + 0.013 * i as f32 / 22.0).collect();
        housing.hose(finish, &path, &radii, 12);
        housing.ring(finish, (x - 0.016, x + 0.016), (0.03, 0.043), SIDES, None);
    }
    housing.drum(Finish::Cast, (-0.03, 0.03), 0.026, 20);
    k.add(
        Make {
            apart: Vec3::Z * side * 0.4,
            ..Make::new("engine.turbo", Part::Block, Group::Engine, at)
        },
        housing,
    );
    let mut wheel = Solid::default();
    wheel.drum(Finish::Steel, (-0.07, 0.07), 0.006, 12);
    for (x, way) in [(-0.055, 1.0), (0.055, -1.0)] {
        for i in 0..11 {
            let mut blade = Solid::default();
            blade.slab(
                Finish::Steel,
                Vec3::new(x - 0.008, 0.006, -0.0007),
                Vec3::new(x + 0.008, 0.026, 0.0007),
            );
            blade.place(Quat::from_rotation_y(0.4 * way), Vec3::ZERO);
            blade.place(lean(TAU * i as f32 / 11.0), Vec3::ZERO);
            wheel.join(blade);
        }
    }
    k.add(
        Make {
            apart: Vec3::Z * side * 0.55,
            ..Make::new("engine.turbo_shaft", Part::Turbo, Group::Engine, at)
        },
        wheel,
    );
}

/// Moteur électrique : rotor à aimants, bobinages, carcasse nervurée.
fn electric(k: &mut Maker, length: f32) {
    let r = 0.075;
    let mut rotor = Solid::default();
    rotor.drum(Finish::Steel, (-0.03, length + 0.02), 0.018, 20);
    rotor.drum(Finish::Forged, (0.05, length - 0.05), r, 40);
    for i in 0..8 {
        let mut magnet = Solid::default();
        magnet.slab(
            Finish::Gold,
            Vec3::new(0.055, r - 0.004, -0.02),
            Vec3::new(length - 0.055, r + 0.002, 0.02),
        );
        magnet.place(lean(TAU * i as f32 / 8.0), Vec3::ZERO);
        rotor.join(magnet);
    }
    k.add(
        Make {
            reach: length,
            radius: r,
            apart: Vec3::NEG_X * 0.35,
            ..Make::new("engine.crankshaft", Part::Crank, Group::Engine, Vec3::ZERO)
        },
        rotor,
    );
    let mut coils = Solid::default();
    for i in 0..24 {
        let mut coil = Solid::default();
        coil.slab(
            Finish::Copper,
            Vec3::new(0.03, r + 0.008, -0.008),
            Vec3::new(length - 0.03, r + 0.032, 0.008),
        );
        coil.place(lean(TAU * i as f32 / 24.0), Vec3::ZERO);
        coils.join(coil);
    }
    k.add(
        Make {
            apart: Vec3::ZERO,
            ..Make::new("engine.stator", Part::Block, Group::Engine, Vec3::ZERO)
        },
        coils,
    );
    for (side, word) in [(1.0, "l"), (-1.0, "r")] {
        let mut line: Vec<Vec2> = (0..=20)
            .map(|i| {
                flat(around(PI * i as f32 / 20.0 * side)) * (r + 0.05 + 0.004 * (i % 2) as f32)
            })
            .collect();
        if side < 0.0 {
            line.reverse();
        }
        let mut case = Solid::default();
        case.shell(Finish::Cast, &line, 0.012, (0.0, length));
        k.add(
            Make {
                axis: Vec3::Y,
                half: Some(Vec3::Z * side),
                apart: Vec3::Z * side * 0.25,
                ..Make::new(
                    format!("engine.case_{word}"),
                    Part::Casing,
                    Group::Engine,
                    Vec3::ZERO,
                )
            },
            case,
        );
    }
}

/// Places des arbres et des pignons d'une boîte, dans le repère du moteur.
struct Train {
    /// Module (m) et écart entre les arbres.
    module: f32,
    gap: f32,
    /// Arbre des pignons fous, arbre d'en face, axe du renvoi.
    main: Vec3,
    low: Vec3,
    idler: Vec3,
    /// Milieu de chaque rapport le long de X, puis de la marche arrière.
    at: Vec<f32>,
    /// Crabots : rapport le plus petit, milieu.
    dogs: Vec<(usize, f32)>,
    /// Couple d'entrée.
    input: f32,
    start: f32,
    end: f32,
    /// Bout de l'arbre de sortie.
    output_end: Vec3,
    /// Centre de la couronne d'une traction.
    crown: Vec3,
    /// Module du pont d'une traction.
    last: f32,
}

/// Largeur d'un pignon et course d'un crabot (m).
const WIDE: f32 = 0.02;
const STEP: f32 = 0.042;

impl Train {
    fn of(g: &GearPlan, start: f32, bore: f32) -> Self {
        let gap = 0.078 * (bore / 0.086).clamp(0.85, 1.5);
        let module = 2.0 * gap / g.sum as f32;
        let mut x = start + 0.105;
        let input = x;
        if g.input.is_some() {
            x += STEP;
        }
        let n = g.gears.len();
        let mut at = vec![0.0; n + 1];
        let mut dogs = Vec::new();
        // La prise directe touche le couple d'entrée.
        let direct = g.gears.iter().position(Option::is_none);
        let mut pairs: Vec<usize> = (0..n.div_ceil(2)).rev().collect();
        if let Some(d) = direct {
            pairs.sort_by_key(|p| *p != d / 2);
        }
        for p in pairs {
            let (low, high) = (2 * p, 2 * p + 1);
            // Le grand rapport d'abord, sauf si la prise directe est le petit.
            let mut order = [high, low];
            if direct == Some(low) {
                order = [low, high];
            }
            let first = if direct == Some(order[0]) { input } else { x };
            if order[0] < n {
                at[order[0]] = first;
                if direct != Some(order[0]) {
                    x += STEP;
                }
            }
            dogs.push((
                low,
                if direct == Some(order[0]) {
                    x - 0.012
                } else {
                    x
                },
            ));
            if direct == Some(order[0]) {
                x += STEP - 0.012;
            } else {
                x += STEP;
            }
            if order[1] < n {
                at[order[1]] = x;
                x += STEP * 0.78;
            }
        }
        // Marche arrière et son crabot au bout.
        x += 0.01;
        at[n] = x;
        dogs.push((8, x + STEP));
        let end = x + STEP * 2.0;
        let (main, low) = if g.input.is_some() {
            (Vec3::ZERO, Vec3::NEG_Y * gap)
        } else {
            // Deux arbres : la sortie est derrière et plus bas, vers l'essieu.
            (Vec3::new(0.0, -0.55, -0.835) * gap, Vec3::ZERO)
        };
        let half = |t: u32| t as f32 * module * 0.5;
        let (rl, rh, ri) = (half(g.reverse.low), half(g.reverse.high), half(g.idler));
        // Le renvoi touche les deux pignons : troisième sommet d'un triangle.
        let (a, b) = (rl + ri, rh + ri);
        let along = ((a * a - b * b) / gap + gap) * 0.5;
        let up = (a * a - along * along).max(0.0).sqrt();
        let d = (main - low) / gap;
        let idler = low + d * along + d.cross(Vec3::X) * up;
        let last = 0.0030 * (gap / 0.078);
        let reach = (g.last.low + g.last.high) as f32 * last * 0.5;
        let crown_x = start + 0.05;
        let crown = Vec3::X * crown_x + main + Vec3::new(0.0, -0.32, -0.947) * reach;
        Self {
            module,
            gap,
            main,
            low,
            idler,
            at,
            dogs,
            input,
            start,
            end,
            output_end: Vec3::X * (end + 0.03) + main,
            crown,
            last,
        }
    }
}

/// Phase d'une denture dont un creux regarde la direction `toward` (rad), et de celle d'en face,
/// dont une dent la regarde.
fn mesh_phases(teeth: u32, toward: f32) -> (f32, f32) {
    (toward + PI / teeth as f32, toward + PI)
}

#[allow(clippy::too_many_lines)]
fn gearbox(k: &mut Maker, g: &GearPlan, t: &Train, bore: f32, lengthwise: bool) {
    let m = t.module;
    let n = g.gears.len();
    let angle = |from: Vec3, to: Vec3| {
        let d = to - from;
        d.z.atan2(d.y)
    };
    // Du pignon fou vers son pignon d'en face.
    let toward = angle(t.main, t.low);
    let spread = |i: usize| Vec3::X * (0.05 * i as f32);
    let shaft = 0.2 * t.gap;
    let twist = 0.16;
    let three = g.input.is_some();

    let mut input = Solid::default();
    let nose = t.start - 0.01;
    let tail = if three { t.input + 0.018 } else { t.end };
    input.drum(Finish::Steel, (nose, tail), shaft, 24);
    // Disque d'embrayage.
    let disc = (1.25 * bore).clamp(0.09, 0.16);
    let mut clutch = Solid::default();
    clutch.ring(Finish::Gold, (0.0, 0.008), (disc * 0.62, disc), 40, None);
    clutch.ring(
        Finish::Steel,
        (0.002, 0.006),
        (shaft, disc * 0.64),
        30,
        None,
    );
    for i in 0..4 {
        let mut spring = Solid::default();
        spring.slab(
            Finish::Blue,
            Vec3::new(-0.002, disc * 0.36, -0.018),
            Vec3::new(0.011, disc * 0.52, 0.018),
        );
        spring.place(lean(TAU * i as f32 / 4.0), Vec3::ZERO);
        clutch.join(spring);
    }
    clutch.place(Quat::IDENTITY, Vec3::X * (t.start + 0.028));
    input.join(clutch);
    let mut counter = Solid::default();
    if let Some(pair) = g.input {
        let (a, b) = mesh_phases(pair.low, toward);
        let cog = Cog {
            phase: a,
            twist,
            bore: shaft * 0.9,
            ..Cog::new(pair.low, m, (t.input - WIDE * 0.5, t.input + WIDE * 0.5))
        };
        input.gear(Finish::Steel, &cog);
        let low = Cog {
            phase: b,
            twist: -twist,
            bore: shaft * 0.9,
            ..Cog::new(pair.high, m, (t.input - WIDE * 0.5, t.input + WIDE * 0.5))
        };
        counter.gear(Finish::Steel, &low);
        counter.drum(Finish::Steel, (t.input - 0.03, t.at[n] + 0.03), shaft, 24);
    }
    k.add(
        Make {
            reach: 0.2,
            radius: shaft,
            apart: Vec3::NEG_X * 0.03,
            ..Make::new("engine.shaft_in", Part::ShaftIn, Group::Gearbox, Vec3::ZERO)
        },
        input,
    );

    let name = |i: usize| {
        if i == n {
            "engine.gear_r".to_owned()
        } else {
            format!("engine.gear_{}", i + 1)
        }
    };
    let ring = 0.36 * t.gap;
    for i in 0..=n {
        let x = t.at[i];
        let part = Part::Gear(if i == n { 8 } else { i as u8 });
        let pair = if i == n { Some(g.reverse) } else { g.gears[i] };
        let own = if i == n { -1 } else { i as i8 + 1 };
        let broken = g.chipped != 0 && g.chipped == own;
        let mut gear = Solid::default();
        // Denture d'accouplement, du côté du crabot.
        let dog = t
            .dogs
            .iter()
            .find(|d| if i == n { d.0 == 8 } else { d.0 == i / 2 * 2 });
        let side = dog.map_or(1.0, |d| (d.1 - x).signum());
        let (near, far) = (side * WIDE * 0.5, side * (WIDE * 0.5 + 0.006));
        let claws = Cog {
            bore: shaft * 1.05,
            ..Cog::new(30, 2.0 * ring / 31.0, (near.min(far), near.max(far)))
        };
        gear.gear(Finish::Gold, &claws);
        if let Some(p) = pair {
            let (a, b, way) = if i == n {
                let to = angle(t.main, t.idler);
                (
                    mesh_phases(p.high, to).0,
                    mesh_phases(g.idler, angle(t.idler, t.low)).1,
                    1.0,
                )
            } else {
                let (a, b) = mesh_phases(p.high, toward);
                (a, b, -1.0)
            };
            let cog = Cog {
                phase: a,
                twist: -twist * way,
                bore: shaft * 1.05,
                broken: broken.then_some((2, 4)),
                ..Cog::new(p.high, m, (-WIDE * 0.5, WIDE * 0.5))
            };
            gear.gear(Finish::Steel, &cog);
            let low = Cog {
                phase: b,
                twist: twist * way,
                bore: shaft * 0.9,
                ..Cog::new(p.low, m, (x - WIDE * 0.5, x + WIDE * 0.5))
            };
            counter.gear(Finish::Steel, &low);
        }
        let pivot = Vec3::X * x + t.main;
        k.add(
            Make {
                reach: WIDE * 0.5 + 0.006,
                radius: pair.map_or(ring, |p| p.high as f32 * m * 0.5),
                apart: Vec3::Y * 0.12 + spread(i),
                ..Make::new(name(i), part, Group::Gearbox, pivot)
            },
            gear,
        );
    }
    if three {
        k.add(
            Make {
                reach: 0.2,
                radius: shaft,
                apart: Vec3::NEG_Y * 0.16,
                ..Make::new(
                    "engine.shaft_counter",
                    Part::ShaftCounter,
                    Group::Gearbox,
                    t.low,
                )
            },
            counter,
        );
    } else if let Some(i) = k
        .works
        .rig
        .items
        .iter()
        .position(|i| i.name == "engine.shaft_in")
    {
        // Boîte à deux arbres : les pignons fixes sont sur l'arbre d'entrée.
        let shape = k.works.pieces[i].shape;
        k.works.shapes[shape].join(counter);
    }

    let mut idler = Solid::default();
    let phase = mesh_phases(g.reverse.high, angle(t.main, t.idler)).1;
    idler.gear(
        Finish::Steel,
        &Cog {
            phase,
            twist: twist * 0.9,
            bore: shaft * 0.6,
            ..Cog::new(g.idler, m, (-WIDE * 0.5, WIDE * 0.5))
        },
    );
    idler.drum(Finish::Steel, (-0.03, 0.03), shaft * 0.6, 16);
    k.add(
        Make {
            reach: 0.03,
            apart: t.idler.normalize_or(Vec3::Z) * 0.2,
            ..Make::new(
                "engine.idler",
                Part::Idler,
                Group::Gearbox,
                Vec3::X * t.at[n] + t.idler,
            )
        },
        idler,
    );

    let mut output = Solid::default();
    let from = if three {
        t.input + 0.022
    } else {
        t.start + 0.02
    };
    output.drum(Finish::Steel, (from, t.end + 0.03), shaft * 0.98, 24);
    if !lengthwise {
        // Pignon d'attaque, contre la couronne.
        let x = t.crown.x;
        let to = angle(t.main, t.crown);
        let (a, _) = mesh_phases(g.last.low, to);
        output.gear(
            Finish::Steel,
            &Cog {
                phase: a,
                bore: shaft * 0.9,
                ..Cog::new(g.last.low, t.last, (x - 0.017, x + 0.017))
            },
        );
    }
    k.add(
        Make {
            reach: 0.2,
            radius: shaft,
            apart: Vec3::X * 0.08,
            ..Make::new("engine.shaft_out", Part::ShaftOut, Group::Gearbox, t.main)
        },
        output,
    );

    // Crabots, fourchettes et leurs axes.
    let rail_y = 0.86 * t.gap;
    for (row, (low, x)) in t.dogs.iter().enumerate() {
        let mut dog = Solid::default();
        dog.gear(
            Finish::Gold,
            &Cog {
                bore: shaft,
                ..Cog::new(30, 2.0 * ring / 31.0, (-0.0075, 0.0075))
            },
        );
        dog.ring(
            Finish::Gold,
            (-0.0075, -0.0035),
            (ring * 0.9, ring * 1.14),
            40,
            None,
        );
        dog.ring(
            Finish::Gold,
            (0.0035, 0.0075),
            (ring * 0.9, ring * 1.14),
            40,
            None,
        );
        let word = if *low == 8 {
            "r".to_owned()
        } else {
            format!("{}{}", low + 1, low + 2)
        };
        let pivot = Vec3::X * *x + t.main;
        k.add(
            Make {
                reach: 0.0075,
                radius: ring,
                apart: Vec3::Y * 0.12 + Vec3::X * 0.02 * row as f32,
                ..Make::new(
                    format!("engine.dog_{word}"),
                    Part::Dog(*low as u8),
                    Group::Gearbox,
                    pivot,
                )
            },
            dog,
        );
        let mut fork = Solid::default();
        let z = (row as f32 - (t.dogs.len() - 1) as f32 * 0.5) * 0.026;
        fork.ring(
            Finish::Scarlet,
            (-0.0033, 0.0033),
            (ring * 0.99, ring * 1.3),
            24,
            Some((-1.45, 1.45)),
        );
        fork.slab(
            Finish::Scarlet,
            Vec3::new(-0.004, ring * 1.2, z.min(0.0) - 0.008),
            Vec3::new(0.004, rail_y + 0.004, z.max(0.0) + 0.008),
        );
        let mut collar = Solid::default();
        collar.drum(Finish::Scarlet, (-0.013, 0.013), 0.0105, 16);
        collar.place(Quat::IDENTITY, Vec3::new(0.0, rail_y, z));
        fork.join(collar);
        k.add(
            Make {
                reach: 0.0075,
                radius: ring,
                apart: Vec3::Y * 0.27 + Vec3::X * 0.02 * row as f32,
                ..Make::new(
                    format!("engine.fork_{word}"),
                    Part::Fork(*low as u8),
                    Group::Gearbox,
                    pivot,
                )
            },
            fork,
        );
    }
    let mut rails = Solid::default();
    for row in 0..t.dogs.len() {
        let z = (row as f32 - (t.dogs.len() - 1) as f32 * 0.5) * 0.026;
        let mut rail = Solid::default();
        rail.drum(Finish::Steel, (t.input - 0.02, t.end + 0.01), 0.0062, 14);
        rail.place(Quat::IDENTITY, t.main + Vec3::new(0.0, rail_y, z));
        rails.join(rail);
    }
    k.add(
        Make {
            apart: Vec3::Y * 0.27,
            ..Make::new("engine.rails", Part::Block, Group::Gearbox, Vec3::ZERO)
        },
        rails,
    );
    if lengthwise {
        let mut lever = Solid::default();
        lever.ball(Finish::Gold, Vec3::ZERO, 0.016, 20);
        lever.tube(
            Finish::Steel,
            &[Vec3::NEG_Y * 0.03, Vec3::Y * 0.21],
            0.0055,
            14,
        );
        lever.ball(Finish::Black, Vec3::Y * 0.225, 0.024, 24);
        k.add(
            Make {
                axis: Vec3::Y,
                apart: Vec3::Y * 0.42,
                ..Make::new(
                    "engine.lever",
                    Part::GearLever,
                    Group::Gearbox,
                    t.main + Vec3::new(t.end - 0.03, rail_y + 0.04, 0.0),
                )
            },
            lever,
        );
    }

    // Carter en deux moitiés, et cloche d'embrayage.
    let wide = |r: f32| r * m * g.sum as f32 * 0.5;
    let hull = wrap(&[
        (flat(t.main), wide(0.8) + 0.012),
        (flat(t.low), wide(0.76) + 0.012),
        (flat(t.main + Vec3::Y * rail_y), 0.05),
    ]);
    let bell = (1.6 * bore).clamp(0.12, 0.21) + 0.018;
    for side in [1.0, -1.0] {
        let mut line: Vec<Vec2> = hull.iter().copied().filter(|p| p.y * side >= 0.0).collect();
        // Du haut vers le bas pour la moitié gauche, l'inverse pour l'autre.
        line.sort_by(|a, b| {
            let turn = |p: &Vec2| (p.y * side).atan2(p.x + t.gap * 0.3);
            turn(a).total_cmp(&turn(b))
        });
        let mut line: Vec<Vec2> = line.into_iter().step_by(3).collect();
        if side < 0.0 {
            line.reverse();
        }
        let mut case = Solid::default();
        case.shell(Finish::Cast, &line, 0.006, (t.input - 0.035, t.end));
        let mut round: Vec<Vec2> = (0..=20)
            .map(|i| flat(around(PI * i as f32 / 20.0 * side)) * bell)
            .collect();
        if side < 0.0 {
            round.reverse();
        }
        case.shell(
            Finish::Cast,
            &round,
            0.007,
            (t.start - 0.02, t.input - 0.035),
        );
        k.add(
            Make {
                axis: Vec3::Y,
                half: Some(Vec3::Z * side),
                apart: Vec3::Z * side * 0.3,
                ..Make::new(
                    if side > 0.0 {
                        "engine.gearbox_l"
                    } else {
                        "engine.gearbox_r"
                    },
                    Part::Casing,
                    Group::Gearbox,
                    Vec3::ZERO,
                )
            },
            case,
        );
    }
}

/// Pont : couronne, satellites, planétaires et arbres jusqu'aux roues `first` et `first + 1`.
/// Repère de la voiture.
fn axle(
    k: &mut Maker,
    g: &GearPlan,
    place: &Place,
    center: Vec3,
    shaft: Option<Vec3>,
    first: usize,
) {
    // Pont arrière : il suit la caisse. Traction : il est dans le carter de la boîte.
    let own = if first == 2 || place.lengthwise {
        "chassis"
    } else {
        "engine"
    };
    let module = if own == "chassis" { 0.0036 } else { 0.0030 };
    let r = g.last.high as f32 * module * 0.5;
    let mut crown = Solid::default();
    let conic = own == "chassis";
    // Une couronne conique regarde le pignon d'attaque.
    let face = (0.012, 0.034);
    let phase = PI / g.last.high as f32;
    crown.gear(
        Finish::Forged,
        &Cog {
            phase,
            twist: if conic { 0.12 } else { 0.0 },
            taper: if conic { 0.2 } else { 0.0 },
            bore: 0.6 * r,
            ..Cog::new(
                g.last.high,
                module,
                if conic { face } else { (-0.016, 0.016) },
            )
        },
    );
    crown.ring(
        Finish::Forged,
        if conic { (0.0, 0.014) } else { (-0.008, 0.008) },
        (0.022, 0.75 * r),
        40,
        None,
    );
    // Cage ouverte : deux flasques, et l'axe des satellites.
    let (inner, sat) = (0.026, 0.024);
    let cage = 0.05;
    for x in [-cage, cage - 0.006] {
        crown.ring(Finish::Forged, (x, x + 0.006), (0.02, 0.052), 32, None);
    }
    for a in [FRAC_PI_2, -FRAC_PI_2] {
        let mut arm = Solid::default();
        arm.slab(
            Finish::Forged,
            Vec3::new(-cage, 0.046, -0.012),
            Vec3::new(cage, 0.055, 0.012),
        );
        arm.place(lean(a), Vec3::ZERO);
        crown.join(arm);
    }
    let mut pin = Solid::default();
    pin.drum(Finish::Steel, (-0.052, 0.052), 0.0065, 14);
    pin.place(Quat::from_rotation_arc(Vec3::X, Vec3::Y), Vec3::ZERO);
    crown.join(pin);
    let group = Group::Differential;
    let name = |n: &str| format!("{own}.{n}");
    k.add(
        Make {
            axis: Vec3::X,
            reach: 0.05,
            radius: r,
            ..Make::new(name("differential"), Part::Differential, group, center)
        },
        crown,
    );
    let small = 2.0 * sat / SATELLITE_TEETH as f32;
    for (i, way) in [1.0, -1.0].into_iter().enumerate() {
        let mut gear = Solid::default();
        gear.gear(
            Finish::Gold,
            &Cog {
                taper: 0.38,
                bore: 0.0066,
                ..Cog::new(SATELLITE_TEETH, small, (-0.008, 0.008))
            },
        );
        // Le petit bout regarde le centre.
        k.add(
            Make {
                axis: Vec3::Y * way,
                reach: 0.008,
                radius: sat,
                rest: Quat::from_rotation_arc(Vec3::X, Vec3::Y * -way),
                apart: Vec3::Y * way * 0.12,
                ..Make::new(
                    name(&format!("satellite_{}", i + 1)),
                    Part::Satellite(i as u8),
                    group,
                    center + Vec3::Y * way * 0.034,
                )
            },
            gear,
        );
    }
    let side_module = 2.0 * 0.034 / SIDE_TEETH as f32;
    for (i, x) in [-1.0, 1.0].into_iter().enumerate() {
        let wheel = first + i;
        let finish = if i == 0 {
            Finish::Blue
        } else {
            Finish::Scarlet
        };
        let mut gear = Solid::default();
        gear.gear(
            Finish::Gold,
            &Cog {
                phase: PI / SIDE_TEETH as f32,
                taper: 0.3,
                bore: 0.01,
                ..Cog::new(SIDE_TEETH, side_module, (-0.008, 0.008))
            },
        );
        gear.drum(finish, (-0.04, -0.008), 0.015, 20);
        k.add(
            Make {
                axis: Vec3::X,
                reach: 0.008,
                radius: 0.034,
                rest: Quat::from_rotation_arc(Vec3::X, Vec3::NEG_X * x),
                apart: Vec3::X * x * 0.1,
                ..Make::new(
                    name(if i == 0 { "side_gear_l" } else { "side_gear_r" }),
                    Part::SideGear(wheel as u8),
                    group,
                    center + Vec3::X * x * (inner + 0.001),
                )
            },
            gear,
        );
        // Arbre jusqu'au moyeu, avec ses deux joints.
        let from = center + Vec3::X * x * 0.066;
        let to = place.wheels[wheel] - Vec3::X * x * 0.12;
        let long = from.distance(to).max(0.05);
        let mut bar = Solid::default();
        bar.drum(finish, (0.02, long - 0.02), 0.0135, 18);
        for (at, end) in [(0.0, 1.0), (long, -1.0)] {
            let (a, c) = (at, at + end * 0.06);
            bar.drum(Finish::Black, (a.min(c), a.max(c)), 0.03, 20);
        }
        // Repère peint : on voit l'arbre tourner.
        bar.slab(
            Finish::Steel,
            Vec3::new(0.08, 0.011, -0.003),
            Vec3::new((long - 0.08).max(0.09), 0.0148, 0.003),
        );
        let axis = (to - from).normalize_or(Vec3::X * x);
        k.add(
            Make {
                axis,
                reach: long,
                radius: 0.0135,
                rest: along(axis),
                apart: Vec3::X * x * 0.16,
                ..Make::new(
                    format!("chassis.halfshaft_{}", ["fl", "fr", "rl", "rr"][wheel]),
                    Part::Driveshaft(wheel as u8),
                    group,
                    from,
                )
            },
            bar,
        );
    }
    let Some(output) = shaft else {
        return;
    };
    // Pignon d'attaque au bout de l'arbre de transmission, sous l'axe de la couronne.
    let pinion = g.last.low as f32 * module * 0.5;
    let drop = Vec3::NEG_Y * 0.028;
    let head = center + drop + Vec3::new(0.012 + pinion * 0.9, 0.0, -0.86 * r);
    let mut gear = Solid::default();
    gear.gear(
        Finish::Steel,
        &Cog {
            taper: -0.24,
            twist: 0.35,
            bore: 0.0,
            ..Cog::new(g.last.low, module * 0.88, (-0.018, 0.018))
        },
    );
    gear.drum(Finish::Steel, (-0.11, -0.018), 0.014, 20);
    let into = Vec3::Z;
    k.add(
        Make {
            axis: -into,
            reach: 0.02,
            radius: pinion,
            rest: along(into),
            apart: Vec3::NEG_Z * 0.12,
            ..Make::new("chassis.pinion_drive", Part::Propshaft, group, head)
        },
        gear,
    );
    let to = head - into * 0.11;
    let way = (to - output).normalize_or(into);
    let long = output.distance(to);
    let mut bar = Solid::default();
    bar.drum(Finish::Forged, (0.03, long - 0.03), 0.031, 28);
    for x in [0.0, long] {
        let mut yoke = Solid::default();
        yoke.slab(
            Finish::Steel,
            Vec3::new(x - 0.035, -0.026, -0.011),
            Vec3::new(x + 0.035, 0.026, 0.011),
        );
        yoke.slab(
            Finish::Steel,
            Vec3::new(x - 0.02, -0.011, -0.03),
            Vec3::new(x + 0.02, 0.011, 0.03),
        );
        bar.join(yoke);
    }
    bar.slab(
        Finish::Gold,
        Vec3::new(0.1, 0.027, -0.005),
        Vec3::new((long - 0.1).max(0.12), 0.0325, 0.005),
    );
    k.add(
        Make {
            axis: -way,
            reach: long,
            radius: 0.031,
            rest: along(way),
            apart: Vec3::NEG_Y * 0.12,
            ..Make::new("chassis.propshaft_drive", Part::Propshaft, group, output)
        },
        bar,
    );
    // Carter de pont, en deux moitiés.
    for (side, word) in [(1.0, "u"), (-1.0, "d")] {
        let mut line: Vec<Vec2> = (0..=16)
            .map(|i| flat(around(PI * i as f32 / 16.0)) * (r + 0.014))
            .collect();
        line.dedup();
        let mut case = Solid::default();
        case.shell(Finish::Cast, &line, 0.007, (-0.066, 0.066));
        case.place(
            lean(if side > 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 }),
            Vec3::ZERO,
        );
        k.add(
            Make {
                axis: Vec3::Y,
                half: Some(Vec3::Y * side),
                apart: Vec3::Y * side * 0.26,
                ..Make::new(
                    if word == "u" {
                        "chassis.axle_case_u"
                    } else {
                        "chassis.axle_case_d"
                    },
                    Part::Casing,
                    group,
                    center,
                )
            },
            case,
        );
    }
}

fn bearings(k: &mut Maker, place: &Place) {
    const PITCH: f32 = 0.036;
    let ball = PITCH * BALL as f32;
    let (x0, x1) = (-0.011, 0.011);
    let mut outer = Solid::default();
    // Bague ouverte d'un quart : on voit les billes.
    let open = Some((0.35 * PI, 1.85 * PI));
    outer.ring(
        Finish::Blue,
        (x0, x1),
        (PITCH + ball * 0.85, PITCH + ball + 0.008),
        40,
        open,
    );
    let mut inner = Solid::default();
    inner.ring(
        Finish::Steel,
        (x0, x1),
        (PITCH - ball - 0.008, PITCH - ball * 0.85),
        40,
        None,
    );
    inner.slab(
        Finish::Scarlet,
        Vec3::new(x1 - 0.0005, PITCH - ball - 0.006, -0.0025),
        Vec3::new(x1 + 0.0008, PITCH - ball * 0.95, 0.0025),
    );
    let mut cage = Solid::default();
    for x in [x0 + 0.001, x1 - 0.003] {
        cage.ring(
            Finish::Gold,
            (x, x + 0.002),
            (PITCH - ball * 0.4, PITCH + ball * 0.4),
            40,
            None,
        );
    }
    for i in 0..BALLS {
        let mut bar = Solid::default();
        bar.slab(
            Finish::Gold,
            Vec3::new(x0 + 0.002, PITCH - 0.0018, -0.0014),
            Vec3::new(x1 - 0.002, PITCH + 0.0018, 0.0014),
        );
        bar.place(lean(TAU * (i as f32 + 0.5) / BALLS as f32), Vec3::ZERO);
        cage.join(bar);
    }
    let mut round = Solid::default();
    round.ball(Finish::Steel, Vec3::ZERO, ball, 16);
    for (w, word) in ["fl", "fr", "rl", "rr"].into_iter().enumerate() {
        let out = place.wheels[w].x.signum();
        let at = place.wheels[w] - Vec3::X * out * 0.075;
        let apart = Vec3::X * out * 0.42;
        let list = [
            ("outer", Part::OuterRace(w as u8), &outer),
            ("inner", Part::InnerRace(w as u8), &inner),
            ("cage", Part::Cage(w as u8), &cage),
        ];
        for (what, part, solid) in list {
            k.add(
                Make {
                    axis: Vec3::X,
                    reach: 0.011,
                    radius: PITCH,
                    apart,
                    ..Make::new(
                        format!("chassis.bearing_{what}_{word}"),
                        part,
                        Group::Bearings,
                        at,
                    )
                },
                solid.clone(),
            );
        }
        for i in 0..BALLS {
            k.add(
                Make {
                    axis: Vec3::X,
                    reach: ball,
                    radius: ball,
                    apart,
                    ..Make::new(
                        format!("chassis.bearing_ball_{word}"),
                        Part::Ball(w as u8, i as u8),
                        Group::Bearings,
                        at + around(TAU * i as f32 / BALLS as f32) * PITCH,
                    )
                },
                round.clone(),
            );
        }
    }
}

/// Silencieux ou catalyseur le plus gros qui tient sous la caisse (rayon, m).
const WIDEST_CAN: f32 = 0.13;
/// Place de chaque ligne quand il y en a deux (m, de part et d'autre du milieu).
const TWIN: f32 = 0.3;

/// Collecteurs, puis une ou deux lignes : catalyseur, résonateur, silencieux et sorties, à leurs
/// vraies tailles. Les trajets servent aux bouffées de gaz.
fn exhaust(k: &mut Maker, e: &EnginePlan, motor: Frame, length: f32, place: &Place) {
    let b = e.bore;
    let parts = e.exhaust;
    let mut joints = Vec::new();
    let mut manifold = Solid::default();
    let mut paths = Vec::new();
    for bank in 0..e.banks.len() {
        let side = exhaust_side(e, bank);
        let low = if e.layout == EngineLayout::APlat {
            -1.5
        } else {
            -0.7
        };
        joints.push(motor.point(Vec3::new(length + 0.03, low * b, side * 1.75 * b)));
    }
    let runner = (parts.header_mm * 5e-4).clamp(0.12 * b, 0.3 * b);
    for (i, c) in e.cylinders.iter().enumerate() {
        let side = exhaust_side(e, c.bank);
        let turn = lean(e.banks[c.bank]);
        let x = Vec3::X * along_crank(e, i);
        let port = x + turn * Vec3::new(0.0, deck(e) + 0.3 * b, side * 0.6 * b);
        let out = x + turn * Vec3::new(0.0, deck(e) + 0.18 * b, side * 1.45 * b);
        let down =
            x + Vec3::X * 0.35 * b + turn * Vec3::new(0.0, deck(e) - 0.7 * b, side * 1.9 * b);
        let end = joints[c.bank];
        let near = motor.point(down).lerp(end, 0.6);
        let path = smooth_path(
            &[
                motor.point(port),
                motor.point(out),
                motor.point(down),
                near,
                end,
            ],
            6,
        );
        manifold.tube(Finish::Pipe, &path, runner, 14);
        paths.push(path);
    }
    k.add(
        Make {
            apart: motor.turn * Vec3::Z * exhaust_side(e, 0) * 0.3,
            ..Make::new("engine.manifold", Part::Block, Group::Exhaust, Vec3::ZERO)
        },
        manifold,
    );
    let pipe = (parts.pipe_mm * 5e-4).clamp(0.012, 0.06);
    let twin = parts.outlets == 2 && joints.len() == 2;
    // Lignes sous la caisse, au ras du plancher, jusqu'à l'arrière.
    let lines: Vec<Line> = if twin {
        let outer = |j: Vec3, other: Vec3| if j.x >= other.x { TWIN } else { -TWIN };
        vec![
            Line::new(joints[0], outer(joints[0], joints[1]), pipe, place),
            Line::new(joints[1], -outer(joints[0], joints[1]), pipe, place),
        ]
    } else {
        let x = if place.lengthwise {
            TWIN * joints[0].x.signum()
        } else {
            0.1
        };
        vec![Line::new(joints[0], x, pipe, place)]
    };
    for (i, line) in lines.iter().enumerate() {
        let mut tube = Solid::default();
        tube.tube(Finish::Pipe, &line.path, pipe, 16);
        k.works.gas.mains.push(line.path.clone());
        if !twin && let Some(second) = joints.get(1) {
            let entry = line.path[14];
            let path = smooth_path(
                &[*second, second.lerp(entry, 0.5) + Vec3::NEG_Y * 0.05, entry],
                8,
            );
            tube.tube(Finish::Pipe, &path, pipe * 0.9, 14);
            let whole = path.iter().chain(&line.path[15..]).copied().collect();
            k.works.gas.mains.push(whole);
        }
        // Une seule ligne et deux sorties : elle se partage au silencieux.
        let split = parts.outlets == 2 && !twin;
        line.tips(&mut tube, parts.outlet_mm * 5e-4, split);
        let word = |name: &str| match i {
            0 => format!("chassis.{name}"),
            _ => format!("chassis.{name}_2"),
        };
        for (name, litres, long, at) in [
            ("catalyst", parts.catalyst_l, 0.22, 0.14),
            ("resonator", parts.resonator_l, 0.3, 0.48),
        ] {
            line.can(k, word(name), litres, long, line.start + at * line.total);
        }
        let long = parts.muffler_length.clamp(0.15, 0.6);
        let behind = place.rear - 0.13 - 0.5 * long;
        line.can(k, word("silencer"), parts.muffler_l, long, behind);
        // Dessinée dans le repère de la voiture, ramenée autour de son pivot.
        tube.place(Quat::IDENTITY, -line.path[0]);
        k.add(
            Make {
                apart: Vec3::NEG_Y * 0.18,
                ..Make::new(
                    word("exhaust_line"),
                    Part::Exhaust,
                    Group::Exhaust,
                    line.path[0],
                )
            },
            tube,
        );
    }
    k.works.gas.ports = paths;
    k.works.gas.banks = e.cylinders.iter().map(|c| c.bank).collect();
    k.works.gas.pipe = pipe;
}

/// Une ligne d'échappement, du collecteur à la sortie.
struct Line {
    path: Vec<Vec3>,
    pipe: f32,
    start: f32,
    total: f32,
}

impl Line {
    fn new(joint: Vec3, x: f32, pipe: f32, place: &Place) -> Self {
        let y = place.floor + 0.2 + pipe;
        let rear = place.wheels[2].z;
        let start = joint.z + 0.18;
        let path = smooth_path(
            &[
                joint,
                joint.lerp(Vec3::new(x, y, start), 0.6) + Vec3::NEG_Y * 0.02,
                Vec3::new(x, y, start + 0.05),
                Vec3::new(x, y, start + (rear - start) * 0.5),
                Vec3::new(x, y, rear - 0.38),
                Vec3::new(x, y + 0.1, rear),
                Vec3::new(x, y + 0.03, rear + 0.3),
                Vec3::new(x, y + 0.02, place.rear + 0.02),
            ],
            8,
        );
        Self {
            path,
            pipe,
            start,
            total: place.rear - start,
        }
    }

    /// Point de la ligne à la profondeur `z`.
    fn at(&self, z: f32) -> Vec3 {
        (self.path.iter())
            .min_by(|a, b| (a.z - z).abs().total_cmp(&(b.z - z).abs()))
            .copied()
            .unwrap_or_default()
    }

    /// Pièce de `litres`, longue de `long`, autour du tuyau. Rien si elle n'est pas montée.
    fn can(&self, k: &mut Maker, name: String, litres: f32, long: f32, z: f32) {
        if litres <= 0.0 {
            return;
        }
        let radius = (litres * 1e-3 / (PI * long)).sqrt();
        let r = radius.clamp(self.pipe * 1.15, WIDEST_CAN);
        // Trop grosse pour tenir sous la caisse : plus longue, au même volume.
        let long = (long * (radius / r).powi(2)).clamp(0.12, 0.8);
        let half = 0.5 * long;
        let mut s = Solid::default();
        s.turned(
            Finish::Pipe,
            &[
                (-half - 0.05, self.pipe),
                (-half, r),
                (half, r),
                (half + 0.05, self.pipe),
            ],
            28,
            None,
        );
        k.add(
            Make {
                axis: Vec3::NEG_Z,
                reach: half,
                radius: r,
                rest: along(Vec3::Z),
                apart: Vec3::NEG_Y * 0.18,
                ..Make::new(name, Part::Exhaust, Group::Exhaust, self.at(z))
            },
            s,
        );
    }

    /// Embouts : un, ou deux côte à côte quand la ligne se partage.
    fn tips(&self, tube: &mut Solid, outlet: f32, split: bool) {
        let Some(end) = self.path.last().copied() else {
            return;
        };
        let r = outlet.clamp(0.01, 0.07);
        let sides: &[f32] = if split { &[-1.0, 1.0] } else { &[0.0] };
        for side in sides {
            let aside = Vec3::X * *side * (r * 1.5).max(self.pipe * 1.2);
            let from = end - Vec3::Z * 0.14;
            if split {
                let path = smooth_path(&[from - Vec3::Z * 0.06, from + aside, end + aside], 5);
                tube.tube(Finish::Pipe, &path, self.pipe.min(r), 14);
            }
            let mut tip = Solid::default();
            tip.ring(Finish::Steel, (-0.1, 0.0), (r, r * 1.22), SIDES, None);
            tip.place(along(Vec3::Z), end + aside);
            tube.join(tip);
        }
    }
}
