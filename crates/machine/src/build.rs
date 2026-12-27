//! Des pièces posées dans la scène au calcul : qui mène qui, dans quel sens et à quelle vitesse.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::f64::consts::{PI, TAU};

use glam::DVec3;
use se_ecs::{EntityId, LinkKind, MachinePart, MachineState, PartKind, Port, Push};

use crate::contact::{self, Contact, Place};
use crate::laws::{self, Stuff};
use crate::machine::{Machine, Net, RowKind, Unit, Vary};
use crate::train::{Arm, Group, Node, Row, Train};

/// Une pièce, telle que la scène la décrit.
#[derive(Debug, Clone)]
pub struct Piece {
    /// Entité.
    pub id: EntityId,
    /// Nom affiché.
    pub name: String,
    /// Genre, mesures et liens.
    pub spec: MachinePart,
    /// Matière.
    pub stuff: Stuff,
    /// Où elle est ; `None` : les liens seuls comptent.
    pub place: Option<Place>,
    /// Où en est son mouvement.
    pub state: MachineState,
}

impl Piece {
    /// Pièce d'acier sans place.
    #[must_use]
    pub fn new(id: u64, spec: MachinePart) -> Self {
        Self {
            id: EntityId(id),
            name: String::new(),
            stuff: laws::STEEL,
            place: None,
            state: MachineState::default(),
            spec,
        }
    }

    /// Nom et genre, pour un message.
    #[must_use]
    pub fn called(&self) -> String {
        let label = self.spec.part.label();
        if self.name.is_empty() {
            format!("{label} {}", self.id.0)
        } else {
            format!("« {} » ({label} {})", self.name, self.id.0)
        }
    }
}

/// Montage qui ne peut pas marcher.
#[derive(Debug, Clone, PartialEq)]
pub struct Fault {
    /// Pièces en cause.
    pub parts: Vec<EntityId>,
    /// Ce qui ne va pas, et le remède.
    pub text: String,
    /// Déplacement (monde, m) de la seconde pièce qui corrige.
    pub fix: Option<DVec3>,
}

/// Toutes les machines d'une scène.
#[derive(Debug, Default)]
pub struct Plant {
    /// Machines, chacune indépendante des autres.
    pub machines: Vec<Machine>,
    /// Montages à corriger.
    pub faults: Vec<Fault>,
}

/// Deux pièces dont les dents ont lâché prise.
pub type Loose = BTreeSet<(EntityId, EntityId)>;

type Slot = (usize, usize);

/// Lien sans jeu : la vitesse de `b` vaut `ratio` fois celle de `a`.
#[derive(Clone, Copy)]
struct Edge {
    a: Slot,
    b: Slot,
    ratio: f64,
    /// Place de `b` quand `a` est à zéro, et pas de ses dents ; sans elle, `b` garde sa place.
    phase: Option<(f64, f64)>,
    /// Parts transmises : `a` mène, puis `b` mène.
    pass: [f64; 2],
    /// Effort supporté, vu de `b`.
    limit: f64,
    /// Bielle ou came, et calage du vilebrequin.
    vary: Option<(Push, f64)>,
    /// Ces dents peuvent sauter.
    teeth: bool,
}

impl Edge {
    fn rigid(a: Slot, b: Slot, ratio: f64) -> Self {
        Self {
            a,
            b,
            ratio,
            phase: None,
            pass: [1.0; 2],
            limit: f64::INFINITY,
            vary: None,
            teeth: false,
        }
    }

    fn flipped(self) -> Self {
        let back = 1.0 / self.ratio;
        Self {
            a: self.b,
            b: self.a,
            ratio: back,
            phase: self
                .phase
                .map(|(start, step)| (-start * back, (step * back).abs())),
            pass: [self.pass[1], self.pass[0]],
            limit: self.limit * self.ratio.abs(),
            ..self
        }
    }
}

struct Soft {
    row: Row,
    kind: RowKind,
}

fn slot_of(port: Option<Port>) -> usize {
    match port {
        None | Some(Port::Sun) => 0,
        Some(Port::Carrier) => 1,
        Some(Port::Ring) => 2,
    }
}

/// Vérifie les mesures d'une pièce.
///
/// # Errors
/// Mesure impossible, avec ce qui est attendu.
pub fn check(part: &PartKind) -> Result<(), String> {
    let size = |name: &str, x: f32, low: f32, high: f32| {
        if x.is_finite() && (low..=high).contains(&x) {
            Ok(())
        } else {
            Err(format!("{name} = {x} : attendu entre {low} et {high}"))
        }
    };
    let teeth = |name: &str, n: u32, low: u32| {
        if (low..=2000).contains(&n) {
            Ok(())
        } else {
            Err(format!("{name} = {n} : attendu entre {low} et 2000"))
        }
    };
    match part {
        PartKind::Motor { watts, rpm, on } => {
            size("watts", *watts, 0.001, 1e9)?;
            size("rpm", *rpm, 0.01, 1e5)?;
            size("on", *on, -1.0, 1.0)
        }
        PartKind::Engine {
            watts,
            rpm,
            throttle,
        } => {
            size("watts", *watts, 0.001, 1e9)?;
            size("rpm", *rpm, 0.01, 1e5)?;
            size("throttle", *throttle, 0.0, 1.0)
        }
        PartKind::Handle {
            radius,
            force,
            turn,
        } => {
            size("radius", *radius, 0.01, 5.0)?;
            size("force", *force, 0.0, 5000.0)?;
            size("turn", *turn, -1.0, 1.0)
        }
        PartKind::WaterWheel {
            radius,
            width,
            flow,
        } => {
            size("radius", *radius, 0.05, 50.0)?;
            size("width", *width, 0.01, 50.0)?;
            size("flow", flow.unwrap_or(0.0), 0.0, 1000.0)
        }
        PartKind::Windmill { radius, blades } => {
            size("radius", *radius, 0.05, 200.0)?;
            teeth("blades", *blades, 1)
        }
        PartKind::Spring {
            torque,
            rate,
            turns,
        } => {
            size("torque", *torque, 0.0, 1e6)?;
            size("rate", *rate, 0.0, 1e6)?;
            size("turns", *turns, 0.0, 1e4)
        }
        PartKind::Gear {
            teeth: n,
            module,
            width,
            bevel,
            ..
        } => {
            teeth("teeth", *n, 6)?;
            size("module", *module, 1e-4, 1.0)?;
            size("width", *width, 1e-4, 10.0)?;
            size("bevel", *bevel, 0.0, 85.0)
        }
        PartKind::Worm {
            starts,
            module,
            radius,
        } => {
            teeth("starts", *starts, 1)?;
            size("module", *module, 1e-4, 1.0)?;
            size("radius", *radius, 1e-4, 10.0)
        }
        PartKind::Planetary {
            sun, ring, module, ..
        } => {
            teeth("sun", *sun, 6)?;
            teeth("ring", *ring, 18)?;
            size("module", *module, 1e-4, 1.0)?;
            if ring < &(sun + 12) || !(ring - sun).is_multiple_of(2) {
                return Err(format!(
                    "ring = {ring} : la couronne dépasse la roue centrale ({sun} dents) d'un nombre \
                     pair de dents, au moins 12 (deux satellites de 6)"
                ));
            }
            Ok(())
        }
        PartKind::Wheel { radius, width } | PartKind::Flywheel { radius, width } => {
            size("radius", *radius, 1e-3, 100.0)?;
            size("width", *width, 1e-4, 10.0)
        }
        PartKind::Sprocket { teeth: n, pitch } => {
            teeth("teeth", *n, 6)?;
            size("pitch", *pitch, 1e-3, 1.0)
        }
        PartKind::Rack { teeth: n, module } => {
            teeth("teeth", *n, 2)?;
            size("module", *module, 1e-4, 1.0)
        }
        PartKind::Screw { pitch, radius } => {
            size("pitch", *pitch, 1e-4, 5.0)?;
            size("radius", *radius, 1e-3, 5.0)
        }
        PartKind::Crank { radius, rod } => {
            size("radius", *radius, 1e-3, 20.0)?;
            size("rod", *rod, 1.05 * radius, 100.0)
        }
        PartKind::Cam { radius, lift } => {
            size("radius", *radius, 1e-3, 20.0)?;
            size("lift", *lift, 1e-4, 20.0)
        }
        PartKind::Slider { stroke, mass } => {
            size("stroke", *stroke, 1e-3, 1000.0)?;
            size("mass", *mass, 1e-3, 1e7)
        }
        PartKind::Ratchet { teeth: n, .. } => teeth("teeth", *n, 3),
        PartKind::Brake { radius, torque, on } => {
            size("radius", *radius, 1e-3, 20.0)?;
            size("torque", *torque, 0.0, 1e9)?;
            size("on", *on, 0.0, 1.0)
        }
        PartKind::Shaft { radius, length } => {
            size("radius", *radius, 1e-3, 10.0)?;
            size("length", *length, 1e-3, 1000.0)
        }
        PartKind::Escapement { teeth: n, pendulum } => {
            teeth("teeth", *n, 3)?;
            size("pendulum", *pendulum, 0.001, 100.0)
        }
        PartKind::Drum {
            radius,
            width,
            lines,
            sheaves,
            sheave_loss,
            ..
        } => {
            size("radius", *radius, 5e-3, 50.0)?;
            size("width", *width, 1e-3, 50.0)?;
            teeth("lines", *lines, 1)?;
            size("sheaves", *sheaves as f32, 0.0, 200.0)?;
            size("sheave_loss", *sheave_loss, 0.0, 0.5)
        }
        PartKind::Pump {
            displacement,
            max_bar,
        } => {
            size("displacement", *displacement, 1e-3, 1e5)?;
            size("max_bar", *max_bar, 1.0, 1000.0)
        }
        PartKind::Valve { open, .. } => size("open", *open, -1.0, 1.0),
        PartKind::Cylinder {
            bore,
            rod,
            stroke,
            leak,
        } => {
            size("bore", *bore, 1e-3, 5.0)?;
            size("rod", *rod, 0.0, 0.95 * bore)?;
            size("stroke", *stroke, 1e-3, 100.0)?;
            size("leak", *leak, 0.0, 1e5)
        }
        PartKind::Tool {
            radius,
            watts,
            rpm,
            load,
            ..
        } => {
            size("radius", *radius, 1e-3, 50.0)?;
            size("watts", *watts, 0.0, 1e9)?;
            size("rpm", *rpm, 0.01, 1e5)?;
            size("load", *load, 0.0, 100.0)
        }
    }
}

/// Inertie (kg·m² ou kg) et frottement propre (N·m ou N) d'une pièce.
fn weight(part: &PartKind, stuff: &Stuff) -> (f64, f64) {
    let rho = stuff.density;
    let disc = |r: f64, w: f64| {
        let m = rho * PI * r * r * w;
        (m, 0.5 * m * r * r)
    };
    let f = f64::from;
    let r = f(part.reach());
    let (mass, inertia) = match part {
        PartKind::Motor { watts, .. } => {
            let kw = f(*watts) / 1000.0;
            (8.0 * kw.powf(0.8), 0.004 * kw.powf(1.2))
        }
        PartKind::Engine { watts, .. } => {
            let kw = f(*watts) / 1000.0;
            (1.5 * kw, 0.003 * kw)
        }
        PartKind::Handle { radius, .. } => (1.0, f(*radius).powi(2)),
        PartKind::WaterWheel { radius, width, .. } => {
            let m = 0.12 * rho * PI * f(*radius).powi(2) * f(*width);
            (m, 0.7 * m * f(*radius).powi(2))
        }
        PartKind::Windmill { radius, blades } => {
            let m = 0.0035 * rho * f(*radius).powi(3) * f64::from(*blades);
            (m, m * f(*radius).powi(2) / 3.0)
        }
        PartKind::Spring { .. } => (0.1, 1e-5),
        PartKind::Gear {
            width, ring: true, ..
        } => {
            let inner = f(part.pitch_radius());
            let m = rho * PI * (r * r - inner * inner) * f(*width);
            (m, m * inner * r)
        }
        PartKind::Gear { width, .. } => disc(f(part.pitch_radius()), f(*width)),
        PartKind::Worm { radius, module, .. } => disc(f(*radius), 12.0 * f(*module)),
        PartKind::Planetary { module, sun, .. } => {
            disc(0.5 * f64::from(*sun) * f(*module), 8.0 * f(*module))
        }
        PartKind::Wheel { width, .. } | PartKind::Flywheel { width, .. } => disc(r, f(*width)),
        PartKind::Sprocket { pitch, .. } => disc(r, 0.5 * f(*pitch)),
        PartKind::Rack { module, .. } => {
            let m = rho * 2.0 * r * (4.0 * f(*module)) * (4.0 * f(*module));
            (m, m)
        }
        PartKind::Screw { radius, .. } => disc(f(*radius), 10.0 * f(*radius)),
        PartKind::Crank { radius, .. } => disc(1.2 * f(*radius), 0.3 * f(*radius)),
        PartKind::Cam { .. } => disc(r, 0.3 * r),
        PartKind::Slider { mass, .. } => (f(*mass), f(*mass)),
        PartKind::Ratchet { .. } | PartKind::Brake { .. } => disc(r, 0.1 * r),
        PartKind::Shaft { radius, length } => disc(f(*radius), f(*length)),
        PartKind::Escapement { .. } => disc(r, 0.05 * r),
        PartKind::Drum { radius, width, .. } => {
            let (m, j) = disc(f(*radius), f(*width));
            (0.3 * m, 0.5 * j)
        }
        PartKind::Pump { displacement, .. } => {
            (0.2 * f(*displacement), 1e-5 * f(*displacement) + 1e-5)
        }
        PartKind::Valve { .. } => (1.0, 1.0),
        PartKind::Cylinder {
            rod, stroke, bore, ..
        } => {
            let m =
                rho * f(*stroke) * 0.25 * PI * f(*rod).powi(2) + rho * 0.6 * f(*bore).powi(3) + 0.1;
            (m, m)
        }
        PartKind::Tool { kind, watts, .. } => match kind {
            se_ecs::ToolKind::Saw => disc(r, 0.004),
            se_ecs::ToolKind::Millstone => disc(r, 0.35 * r),
            se_ecs::ToolKind::Fan => disc(r, 0.003),
            se_ecs::ToolKind::Generator => {
                let kw = f(*watts) / 1000.0;
                (8.0 * kw.powf(0.8), 0.004 * kw.powf(1.2))
            }
        },
    };
    // Paliers graissés : 0,2 % du poids au rayon de l'arbre ; glissière graissée : 5 %.
    let rub = match part {
        PartKind::Slider { .. } | PartKind::Rack { .. } => 0.05 * mass * laws::G,
        PartKind::Cylinder { .. } | PartKind::Valve { .. } => 0.0,
        _ => 0.002 * mass * laws::G * (0.1 * r).min(0.1),
    };
    (inertia.max(1e-9), rub)
}

/// Deux arbres sont-ils dans le prolongement l'un de l'autre ? Rend leur sens.
fn same_axis(a: &Piece, b: &Piece) -> Result<f64, String> {
    let (Some(p), Some(q)) = (a.place, b.place) else {
        return Ok(1.0);
    };
    let dot = p.axis.dot(q.axis);
    if dot.abs() < 0.9995 {
        return Err(format!(
            "{} et {} sont sur un même arbre, mais leurs axes font {:.0}° entre eux : les aligner, \
             ou passer par deux engrenages coniques",
            a.called(),
            b.called(),
            dot.abs().min(1.0).acos().to_degrees()
        ));
    }
    let off = (q.at - p.at).reject_from(p.axis).length();
    let room = 0.05 * f64::from(a.spec.part.reach().max(b.spec.part.reach())) + 0.005;
    if off > room {
        return Err(format!(
            "{} et {} sont sur un même arbre, mais leurs centres sont décalés de {} : les remettre \
             face à face, ou les relier par une courroie ou une chaîne",
            a.called(),
            b.called(),
            length(off)
        ));
    }
    Ok(dot.signum())
}

/// Longueur lisible.
#[must_use]
pub fn length(m: f64) -> String {
    if m.abs() < 0.1 {
        format!("{:.1} mm", m * 1000.0)
    } else {
        format!("{m:.2} m")
    }
    .replace('.', ",")
}

/// Limite de la denture entre deux pièces, vue de `b`, et part transmise dans les deux sens.
fn denture(a: &Piece, b: &Piece) -> (f64, [f64; 2]) {
    let force = |p: &Piece| match p.spec.part {
        PartKind::Gear {
            teeth,
            module,
            width,
            ..
        } => laws::tooth(p.stuff.yields, width.into(), module.into(), teeth),
        PartKind::Rack { module, .. } => {
            laws::tooth(p.stuff.yields, 4.0 * f64::from(module), module.into(), 100)
        }
        _ => f64::INFINITY,
    };
    let most = if a.spec.unbreakable && b.spec.unbreakable {
        f64::INFINITY
    } else {
        force(a).min(force(b))
    };
    let arm = match b.spec.part {
        PartKind::Rack { .. } => 1.0,
        ref part => f64::from(part.pitch_radius()),
    };
    let pass = match (&a.spec.part, &b.spec.part) {
        (
            PartKind::Gear {
                teeth: x, ring: i, ..
            },
            PartKind::Gear {
                teeth: y, ring: j, ..
            },
        ) => [laws::mesh(*x, *y, *i || *j); 2],
        (PartKind::Gear { teeth, .. }, _) => [laws::mesh(*teeth, 2000, false); 2],
        (
            PartKind::Worm {
                starts,
                module,
                radius,
            },
            _,
        ) => laws::thread(
            (f64::from(*starts) * f64::from(*module) / (2.0 * f64::from(*radius))).atan(),
            laws::WORM_FRICTION,
        ),
        _ => [1.0; 2],
    };
    (most * arm, pass)
}

fn tooth_step(part: &PartKind) -> f64 {
    match part {
        PartKind::Gear { teeth, .. } => TAU / f64::from(*teeth),
        PartKind::Worm { starts, .. } => TAU / f64::from(*starts),
        PartKind::Rack { module, .. } => PI * f64::from(*module),
        _ => TAU,
    }
}

struct Maker<'a> {
    pieces: &'a [Piece],
    good: Vec<bool>,
    edges: Vec<Edge>,
    soft: Vec<Soft>,
    hoses: Vec<(usize, usize)>,
    faults: Vec<Fault>,
}

impl Maker<'_> {
    fn fault(&mut self, a: usize, b: usize, text: String, fix: Option<DVec3>) {
        self.faults.push(Fault {
            parts: vec![self.pieces[a].id, self.pieces[b].id],
            text,
            fix,
        });
    }

    /// Dents contre dents. `asked` : le lien est écrit, son échec se dit toujours.
    fn mesh(&mut self, a: usize, b: usize, asked: bool, loose: &Loose) {
        // Une vis passe toujours première, une crémaillère toujours seconde.
        let rank = |i: usize| match self.pieces[i].spec.part {
            PartKind::Worm { .. } => 0,
            PartKind::Gear { .. } => 1,
            _ => 2,
        };
        let (a, b) = if rank(a) <= rank(b) { (a, b) } else { (b, a) };
        let (p, q) = (&self.pieces[a], &self.pieces[b]);
        let (one, two) = (&p.spec.part, &q.spec.part);
        let found = match (p.place, q.place) {
            (Some(x), Some(y)) => contact::touch((one, &x), (two, &y)),
            _ if asked => unplaced(one, two),
            _ => None,
        };
        let names = || (p.called(), q.called());
        let Some(c) = found else {
            if asked {
                let (x, y) = names();
                let text = format!(
                    "{x} et {y} devraient s'engrener, mais leurs dents ne se rencontrent pas : \
                     rapprocher l'une de l'autre avec `machine_snap`, ou à la souris dans l'éditeur"
                );
                self.fault(a, b, text, None);
            }
            return;
        };
        if c.mismatch {
            let (x, y) = names();
            let m = |part: &PartKind| match part {
                PartKind::Gear { module, .. }
                | PartKind::Worm { module, .. }
                | PartKind::Rack { module, .. } => length(f64::from(*module)),
                _ => String::new(),
            };
            let text = format!(
                "{x} et {y} n'ont pas des dents de la même taille (module {} et {}) : donner le \
                 même module aux deux",
                m(one),
                m(two)
            );
            self.fault(a, b, text, None);
            return;
        }
        let module = match one {
            PartKind::Gear { module, .. } | PartKind::Worm { module, .. } => f64::from(*module),
            _ => 0.01,
        };
        if c.gap.abs() > contact::slack(module) {
            let (x, y) = names();
            let text = if c.gap > 0.0 {
                format!(
                    "{y} est trop loin de {x} : le rapprocher de {}",
                    length(c.gap)
                )
            } else {
                format!("{y} s'enfonce dans {x} : l'écarter de {}", length(-c.gap))
            };
            self.fault(a, b, text, Some(c.way * c.gap));
            return;
        }
        let (limit, pass) = denture(p, q);
        let edge = Edge {
            phase: Some((c.start, tooth_step(two))),
            pass,
            limit,
            teeth: true,
            ..Edge::rigid((a, 0), (b, 0), c.ratio)
        };
        if loose.contains(&key(p.id, q.id)) {
            self.soft.push(Soft {
                // Les dents retombent dans les creux suivants : elles poussent encore un peu.
                row: Row::new(
                    vec![Arm::new(0, -c.ratio), Arm::new(1, 1.0)],
                    -0.3 * limit,
                    0.3 * limit,
                ),
                kind: RowKind::Teeth {
                    a,
                    b,
                    step: tooth_step(two),
                },
            });
        } else {
            self.edges.push(edge);
        }
    }

    fn link(&mut self, a: usize, b: usize, link: &se_ecs::PartLink, loose: &Loose) {
        let (p, q) = (&self.pieces[a], &self.pieces[b]);
        let (one, two) = (&p.spec.part, &q.spec.part);
        let (from, to) = ((a, slot_of(link.port)), (b, slot_of(link.to_port)));
        for (piece, port) in [(p, link.port), (q, link.to_port)] {
            if let PartKind::Planetary { hold: Some(h), .. } = piece.spec.part
                && h == port.unwrap_or_default()
            {
                let text = format!(
                    "{} est lié par son membre tenu, qui ne tourne pas : choisir un autre membre \
                     (sun, carrier, ring)",
                    piece.called()
                );
                self.fault(a, b, text, None);
                return;
            }
        }
        let wrong = |expected: &str| {
            format!(
                "{} et {} ne peuvent pas être reliés par « {} » : {expected}",
                p.called(),
                q.called(),
                link.by.label()
            )
        };
        let flat = |part: &PartKind| {
            matches!(
                part,
                PartKind::Wheel { .. } | PartKind::Flywheel { .. } | PartKind::Drum { .. }
            )
        };
        match link.by {
            LinkKind::Mesh => self.mesh(a, b, true, loose),
            LinkKind::Shaft => {
                let slides = (one.slides(), two.slides());
                let tool = |part: &PartKind| matches!(part, PartKind::Tool { .. });
                if slides.0 != slides.1 && !tool(one) && !tool(two) {
                    let text =
                        wrong("l'un tourne et l'autre coulisse (bielle, came, vis ou crémaillère)");
                    self.fault(a, b, text, None);
                    return;
                }
                let way = if slides.0 || slides.1 {
                    Ok(1.0)
                } else {
                    same_axis(p, q)
                };
                match way {
                    Err(text) => self.fault(a, b, text, None),
                    Ok(way) => {
                        let twist = |x: &Piece| match x.spec.part {
                            PartKind::Shaft { radius, .. } if !x.spec.unbreakable => {
                                laws::shaft(x.stuff.yields, radius.into())
                            }
                            _ => f64::INFINITY,
                        };
                        self.edges.push(Edge {
                            limit: twist(p).min(twist(q)),
                            ..Edge::rigid(from, to, way)
                        });
                    }
                }
            }
            LinkKind::Belt | LinkKind::CrossedBelt => {
                if !flat(one) || !flat(two) {
                    let text = wrong("une courroie va d'une poulie (wheel) à une autre");
                    self.fault(a, b, text, None);
                    return;
                }
                let crossed = link.by == LinkKind::CrossedBelt;
                match self.strap(a, b, crossed) {
                    Err(text) => self.fault(a, b, text, None),
                    Ok((way, wrap)) => {
                        let (r, s) = (f64::from(one.reach()), f64::from(two.reach()));
                        let width = |part: &PartKind| match part {
                            PartKind::Wheel { width, .. }
                            | PartKind::Flywheel { width, .. }
                            | PartKind::Drum { width, .. } => f64::from(*width),
                            _ => 0.0,
                        };
                        let pull =
                            laws::belt(width(one).min(width(two)), wrap, laws::BELT_FRICTION);
                        let half = laws::BELT.sqrt();
                        self.soft.push(Soft {
                            row: Row::new(
                                vec![Arm::with(0, r * way, half), Arm::with(1, -s, half)],
                                -pull,
                                pull,
                            ),
                            kind: RowKind::Belt { a, b },
                        });
                    }
                }
            }
            LinkKind::Chain => {
                let (
                    PartKind::Sprocket { teeth: x, pitch },
                    PartKind::Sprocket {
                        teeth: y,
                        pitch: other,
                    },
                ) = (one, two)
                else {
                    let text = wrong("une chaîne va d'un pignon (sprocket) à un autre");
                    self.fault(a, b, text, None);
                    return;
                };
                if (pitch - other).abs() > 0.01 * pitch {
                    let text = format!(
                        "{} et {} n'ont pas le même pas de chaîne ({} et {})",
                        p.called(),
                        q.called(),
                        length((*pitch).into()),
                        length((*other).into())
                    );
                    self.fault(a, b, text, None);
                    return;
                }
                let ratio = f64::from(*x) / f64::from(*y);
                match self.strap(a, b, false) {
                    Err(text) => self.fault(a, b, text, None),
                    Ok((way, _)) => {
                        // Chaîne à rouleaux ISO 606 : 17,8 kN au pas de 12,7 mm, et la force suit
                        // la section.
                        let most = if p.spec.unbreakable && q.spec.unbreakable {
                            f64::INFINITY
                        } else {
                            17_800.0 * (f64::from(*pitch) / 0.0127).powi(2)
                        };
                        self.edges.push(Edge {
                            pass: [laws::CHAIN; 2],
                            limit: most * f64::from(two.pitch_radius()),
                            ..Edge::rigid(from, to, way * ratio)
                        });
                    }
                }
            }
            LinkKind::Rod | LinkKind::Cam => {
                let (turning, pushed) = if two.slides() { (a, b) } else { (b, a) };
                let (c, s) = (&self.pieces[turning], &self.pieces[pushed]);
                let push = match (link.by, &c.spec.part, &s.spec.part) {
                    (LinkKind::Rod, PartKind::Crank { radius, rod }, PartKind::Slider { .. }) => {
                        Push::Rod {
                            radius: (*radius).into(),
                            length: (*rod).into(),
                        }
                    }
                    (LinkKind::Cam, PartKind::Cam { lift, .. }, PartKind::Slider { .. }) => {
                        Push::Cam {
                            lift: (*lift).into(),
                        }
                    }
                    _ => {
                        let text = wrong(
                            "une bielle va d'un vilebrequin (crank) à un coulisseau (slider), une \
                             came (cam) pousse un coulisseau",
                        );
                        self.fault(a, b, text, None);
                        return;
                    }
                };
                let turn = match (c.place, s.place) {
                    (Some(c), Some(s)) => -c.bearing(c.at + s.along),
                    _ => 0.0,
                };
                self.edges.push(Edge {
                    vary: Some((push, turn)),
                    ..Edge::rigid((turning, 0), (pushed, 0), 1.0)
                });
            }
            LinkKind::Nut => {
                let (turning, pushed) = if two.slides() { (a, b) } else { (b, a) };
                let (PartKind::Screw { pitch, radius }, PartKind::Slider { .. }) = (
                    &self.pieces[turning].spec.part,
                    &self.pieces[pushed].spec.part,
                ) else {
                    let text = wrong("un écrou va d'une vis (screw) à un coulisseau (slider)");
                    self.fault(a, b, text, None);
                    return;
                };
                let (pitch, radius) = (f64::from(*pitch), f64::from(*radius));
                self.edges.push(Edge {
                    pass: laws::thread((pitch / (TAU * radius)).atan(), laws::SCREW_FRICTION),
                    ..Edge::rigid((turning, 0), (pushed, 0), pitch / TAU)
                });
            }
            LinkKind::Hose => {
                let oil = |part: &PartKind| match part {
                    PartKind::Pump { .. } => 1,
                    PartKind::Valve { .. } => 2,
                    PartKind::Cylinder { .. } => 3,
                    _ => 0,
                };
                let (x, y) = (oil(one), oil(two));
                if x == 0 || y == 0 || x == y {
                    let text = wrong("un tuyau va d'une pompe à un distributeur, puis à un vérin");
                    self.fault(a, b, text, None);
                    return;
                }
                self.hoses.push(if x < y { (a, b) } else { (b, a) });
            }
        }
    }

    /// Sens et plus petit enroulement d'une courroie ou d'une chaîne.
    fn strap(&self, a: usize, b: usize, crossed: bool) -> Result<(f64, f64), String> {
        let (p, q) = (&self.pieces[a], &self.pieces[b]);
        let turn = if crossed { -1.0 } else { 1.0 };
        let (Some(x), Some(y)) = (p.place, q.place) else {
            return Ok((turn, PI));
        };
        let dot = x.axis.dot(y.axis);
        if dot.abs() < 0.995 {
            return Err(format!(
                "{} et {} ne tournent pas dans le même plan : la courroie sauterait. Rendre leurs \
                 axes parallèles",
                p.called(),
                q.called()
            ));
        }
        let (r, s) = (
            f64::from(p.spec.part.reach()),
            f64::from(q.spec.part.reach()),
        );
        let far = (y.at - x.at).reject_from(x.axis).length();
        if far < r + s {
            return Err(format!(
                "{} et {} se touchent : les écarter d'au moins {}",
                p.called(),
                q.called(),
                length(r + s - far + 0.01)
            ));
        }
        let wrap = if crossed {
            PI + 2.0 * ((r + s) / far).min(1.0).asin()
        } else {
            PI - 2.0 * ((r - s).abs() / far).min(1.0).asin()
        };
        Ok((turn * dot.signum(), wrap))
    }
}

fn unplaced(a: &PartKind, b: &PartKind) -> Option<Contact> {
    let ratio = match (a, b) {
        (
            PartKind::Gear {
                teeth: x, ring: i, ..
            },
            PartKind::Gear {
                teeth: y, ring: j, ..
            },
        ) => f64::from(*x) / f64::from(*y) * if *i || *j { 1.0 } else { -1.0 },
        (PartKind::Worm { starts, .. }, PartKind::Gear { teeth, .. }) => {
            f64::from(*starts) / f64::from(*teeth)
        }
        (PartKind::Gear { .. }, PartKind::Rack { .. }) => f64::from(a.pitch_radius()),
        _ => return None,
    };
    Some(Contact {
        ratio,
        gap: 0.0,
        way: DVec3::ZERO,
        mismatch: false,
        start: 0.0,
    })
}

/// Deux pièces, dans l'ordre de leurs numéros.
#[must_use]
pub fn key(a: EntityId, b: EntityId) -> (EntityId, EntityId) {
    if a.0 <= b.0 { (a, b) } else { (b, a) }
}

fn root(up: &mut [usize], mut i: usize) -> usize {
    while up[i] != i {
        up[i] = up[up[i]];
        i = up[i];
    }
    i
}

/// Une source se met en tête : la puissance descend l'arbre dans son sens habituel.
fn rank(part: &PartKind) -> u8 {
    match part {
        PartKind::Motor { .. }
        | PartKind::Engine { .. }
        | PartKind::Handle { .. }
        | PartKind::WaterWheel { .. }
        | PartKind::Windmill { .. }
        | PartKind::Spring { .. } => 0,
        PartKind::Slider { .. } => 2,
        _ => 1,
    }
}

impl Plant {
    /// Monte les machines décrites par `pieces`. `loose` : dents qui ont lâché prise.
    #[must_use]
    pub fn build(pieces: Vec<Piece>, loose: &Loose) -> Self {
        let mut maker = Maker {
            pieces: &pieces,
            good: vec![true; pieces.len()],
            edges: Vec::new(),
            soft: Vec::new(),
            hoses: Vec::new(),
            faults: Vec::new(),
        };
        let index: HashMap<EntityId, usize> =
            pieces.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
        for (i, p) in pieces.iter().enumerate() {
            if let Err(e) = check(&p.spec.part) {
                maker.good[i] = false;
                maker.faults.push(Fault {
                    parts: vec![p.id],
                    text: format!("{} : {e}", p.called()),
                    fix: None,
                });
            }
        }
        let mut joined = BTreeSet::new();
        for (i, p) in pieces.iter().enumerate() {
            for link in &p.spec.links {
                let Some(j) = index.get(&link.to).copied() else {
                    maker.faults.push(Fault {
                        parts: vec![p.id],
                        text: format!(
                            "{} est lié à l'objet {}, qui n'est pas une pièce de machine",
                            p.called(),
                            link.to.0
                        ),
                        fix: None,
                    });
                    continue;
                };
                let whole = |k: usize| maker.good[k] && !pieces[k].spec.broken;
                // Le même lien écrit des deux côtés ne compte qu'une fois.
                if i == j
                    || !whole(i)
                    || !whole(j)
                    || !joined.insert((key(p.id, link.to), link.by as u8))
                {
                    continue;
                }
                maker.link(i, j, link, loose);
            }
        }
        maker.neighbours(&joined, loose);
        maker.planets();
        let Maker {
            good,
            edges,
            soft,
            hoses,
            mut faults,
            ..
        } = maker;
        let mut up: Vec<usize> = (0..pieces.len()).collect();
        let pairs = (edges.iter().map(|e| (e.a.0, e.b.0)))
            .chain(soft.iter().filter_map(|s| s.kind.ends()))
            .chain(hoses.iter().copied());
        for (a, b) in pairs {
            let (a, b) = (root(&mut up, a), root(&mut up, b));
            up[a.max(b)] = a.min(b);
        }
        let mut sets: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut home = vec![(0, 0); pieces.len()];
        for i in (0..pieces.len()).filter(|i| good[*i]) {
            let set = sets.entry(root(&mut up, i)).or_default();
            home[i] = (root(&mut up, i), set.len());
            set.push(i);
        }
        let mut parts: BTreeMap<usize, Parts> = sets
            .iter()
            .map(|(k, set)| {
                (
                    *k,
                    Parts {
                        pieces: set.iter().map(|i| pieces[*i].clone()).collect(),
                        ..Parts::default()
                    },
                )
            })
            .collect();
        for mut e in edges {
            let (set, a) = home[e.a.0];
            (e.a.0, e.b.0) = (a, home[e.b.0].1);
            if let Some(p) = parts.get_mut(&set) {
                p.edges.push(e);
            }
        }
        for mut s in soft {
            let Some((a, _)) = s.kind.ends() else {
                continue;
            };
            let set = home[a].0;
            s.kind.renumber(|i| home[i].1);
            if let Some(p) = parts.get_mut(&set) {
                p.soft.push(s);
            }
        }
        for (a, b) in hoses {
            if let Some(p) = parts.get_mut(&home[a].0) {
                p.hoses.push((home[a].1, home[b].1));
            }
        }
        let machines = parts
            .into_values()
            .map(|p| p.assemble(&mut faults))
            .collect();
        Self { machines, faults }
    }
}

impl Maker<'_> {
    /// Dentures qui se touchent sans qu'on l'ait écrit.
    fn neighbours(&mut self, joined: &BTreeSet<((EntityId, EntityId), u8)>, loose: &Loose) {
        // Trois modules de marge : assez pour dire « trop loin de 8 mm ».
        let mut spans: Vec<(f64, f64, usize)> = self
            .pieces
            .iter()
            .enumerate()
            .filter(|(i, p)| self.good[*i] && !p.spec.broken && contact::is_toothed(&p.spec.part))
            .filter_map(|(i, p)| {
                let r = 1.4 * f64::from(p.spec.part.reach());
                p.place.map(|q| (q.at.x - r, q.at.x + r, i))
            })
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        let mut near = Vec::new();
        for (n, (_, end, i)) in spans.iter().enumerate() {
            for (_, _, j) in spans[n + 1..].iter().take_while(|s| s.0 <= *end) {
                let (Some(p), Some(q)) = (self.pieces[*i].place, self.pieces[*j].place) else {
                    continue;
                };
                let far = 1.4
                    * f64::from(
                        self.pieces[*i].spec.part.reach() + self.pieces[*j].spec.part.reach(),
                    );
                let pair = key(self.pieces[*i].id, self.pieces[*j].id);
                if p.at.distance_squared(q.at) <= far * far
                    && !joined.contains(&(pair, LinkKind::Mesh as u8))
                    && !joined.contains(&(pair, LinkKind::Shaft as u8))
                {
                    near.push((*i.min(j), *i.max(j)));
                }
            }
        }
        near.sort_unstable();
        for (a, b) in near {
            self.mesh(a, b, false, loose);
        }
    }

    /// Dents internes des trains planétaires.
    fn planets(&mut self) {
        for (i, p) in self.pieces.iter().enumerate() {
            let PartKind::Planetary {
                sun, ring, hold, ..
            } = p.spec.part
            else {
                continue;
            };
            if !self.good[i] || p.spec.broken {
                continue;
            }
            let planet = (ring - sun) / 2;
            let pass = laws::mesh(sun, planet, false) * laws::mesh(planet, ring, true);
            let (s, r) = (f64::from(sun), f64::from(ring));
            let edge = |a, b, ratio| Edge {
                pass: [pass; 2],
                ..Edge::rigid((i, a), (i, b), ratio)
            };
            match hold {
                Some(Port::Ring) => self.edges.push(edge(0, 1, s / (s + r))),
                Some(Port::Carrier) => self.edges.push(edge(0, 2, -s / r)),
                Some(Port::Sun) => self.edges.push(edge(2, 1, r / (s + r))),
                None => self.soft.push(Soft {
                    row: Row::new(
                        vec![
                            Arm::with(0, s / (s + r), pass.sqrt()),
                            Arm::with(1, -1.0, pass.sqrt()),
                            Arm::with(2, r / (s + r), pass.sqrt()),
                        ],
                        f64::NEG_INFINITY,
                        f64::INFINITY,
                    ),
                    kind: RowKind::Planets { at: i },
                }),
            }
        }
    }
}

/// De quoi monter une machine.
#[derive(Default)]
struct Parts {
    pieces: Vec<Piece>,
    edges: Vec<Edge>,
    soft: Vec<Soft>,
    hoses: Vec<(usize, usize)>,
}

impl Parts {
    fn assemble(self, faults: &mut Vec<Fault>) -> Machine {
        let pieces = self.pieces;
        let mut next: BTreeMap<Slot, Vec<Edge>> = BTreeMap::new();
        for e in &self.edges {
            next.entry(e.a).or_default().push(*e);
            // Un coulisseau suit toujours sa bielle, jamais l'inverse.
            if e.vary.is_none() {
                next.entry(e.b).or_default().push(e.flipped());
            }
        }
        let pushed: BTreeSet<usize> = (self.edges.iter())
            .filter(|e| e.vary.is_some())
            .map(|e| e.b.0)
            .collect();
        let mut order: Vec<Slot> = (0..pieces.len())
            .flat_map(|i| {
                let ports = match pieces[i].spec.part {
                    PartKind::Planetary { hold, .. } => (0..3)
                        .filter(|p| hold.is_none_or(|h| slot_of(Some(h)) != *p))
                        .collect(),
                    _ => vec![0],
                };
                ports.into_iter().map(move |p| (i, p))
            })
            .collect();
        order.sort_by_key(|(i, p)| {
            let part = &pieces[*i].spec.part;
            (pushed.contains(i), rank(part), pieces[*i].id.0, *p)
        });
        let mut train = Train::default();
        let mut units: Vec<Unit> = pieces.iter().map(|_| Unit::default()).collect();
        let mut seen: BTreeMap<Slot, usize> = BTreeMap::new();
        let mut varies: Vec<Vary> = Vec::new();
        for first in order {
            if seen.contains_key(&first) {
                continue;
            }
            let group = train.groups.len();
            train.groups.push(Group {
                angle: pieces[first.0].state.at,
                ..Group::default()
            });
            let mut queue = VecDeque::from([(first, None::<(Edge, usize)>)]);
            seen.insert(first, train.nodes.len());
            let mut jam: Option<Fault> = None;
            while let Some((slot, from)) = queue.pop_front() {
                let me = train.nodes.len();
                seen.insert(slot, me);
                let piece = &pieces[slot.0];
                let (inertia, rub) = weight(&piece.spec.part, &piece.stuff);
                let mut node = Node::new(group, if slot.1 == 0 { inertia } else { 0.3 * inertia });
                node.dry = rub;
                let u = &mut units[slot.0];
                u.nodes[slot.1] = Some(me);
                u.rub = rub;
                let kept = if slot.1 == 0 { piece.state.at } else { 0.0 };
                let base = train.groups[group].angle;
                u.starts[slot.1] = 0.0;
                if let Some((e, parent)) = from {
                    let above = &train.nodes[parent];
                    let owner = e.a;
                    let start = units[owner.0].starts[owner.1];
                    node.parent = Some(parent);
                    node.ratio = above.ratio * e.ratio;
                    [node.down, node.up] = e.pass;
                    node.limit = e.limit;
                    let u = &mut units[slot.0];
                    u.teeth = e.teeth;
                    u.from = Some(owner.0);
                    u.vary = units_vary(&varies, parent);
                    if let Some((push, turn)) = e.vary {
                        u.vary = Some(varies.len());
                        varies.push(Vary {
                            push,
                            crank: parent,
                            start: start + turn,
                            nodes: Vec::new(),
                        });
                    }
                    if let Some(v) = u.vary {
                        varies[v].nodes.push(me);
                    }
                    let u = &mut units[slot.0];
                    u.starts[slot.1] = match e.phase {
                        Some((phase, step)) => {
                            let own = e.ratio * start + phase;
                            let now = own + node.ratio * base;
                            own + ((kept - now) / step).round() * step
                        }
                        None => kept - node.ratio * base,
                    };
                }
                let ratio = node.ratio;
                train.nodes.push(node);
                for e in next.get(&slot).into_iter().flatten() {
                    match seen.get(&e.b) {
                        None => {
                            seen.insert(e.b, usize::MAX);
                            queue.push_back((e.b, Some((*e, me))));
                        }
                        Some(&other) if other != usize::MAX => {
                            let parent = train.nodes[me].parent == Some(other);
                            let want = ratio * e.ratio;
                            let have = train.nodes[other].ratio;
                            if !parent && (want - have).abs() > 1e-6 * have.abs() {
                                jam = jam.or_else(|| Some(blocked(&pieces, e, want / have)));
                            }
                        }
                        Some(_) => {}
                    }
                }
            }
            // Un chemin de plus peut viser une pièce encore en attente : on revérifie à la fin.
            for e in &self.edges {
                let (Some(&a), Some(&b)) = (seen.get(&e.a), seen.get(&e.b)) else {
                    continue;
                };
                if a == usize::MAX || b == usize::MAX || train.nodes[a].group != group {
                    continue;
                }
                let (want, have) = (train.nodes[a].ratio * e.ratio, train.nodes[b].ratio);
                if e.vary.is_some() && train.nodes[b].parent != Some(a) {
                    jam = jam.or_else(|| {
                        Some(Fault {
                            parts: vec![pieces[e.a.0].id, pieces[e.b.0].id],
                            text: format!(
                                "{} est déjà mené par une autre pièce : une seule bielle, came ou \
                                 vis par coulisseau",
                                pieces[e.b.0].called()
                            ),
                            fix: None,
                        })
                    });
                } else if (want - have).abs() > 1e-6 * have.abs() {
                    jam = jam.or_else(|| Some(blocked(&pieces, e, want / have)));
                }
            }
            if let Some(fault) = jam {
                train.groups[group].jammed = true;
                faults.push(fault);
            }
        }
        // Vitesses : ce qui tournait garde son élan, réparti sur tout le groupe.
        let mut sums = vec![[0.0; 2]; train.groups.len()];
        for (u, p) in units.iter().zip(&pieces) {
            if let Some(n) = u.nodes[0].map(|n| &train.nodes[n])
                && u.vary.is_none()
            {
                sums[n.group][0] += n.inertia * n.ratio * p.state.speed;
                sums[n.group][1] += n.inertia * n.ratio * n.ratio;
            }
        }
        for (g, [push, mass]) in train.groups.iter_mut().zip(sums) {
            if mass > 0.0 && !g.jammed {
                g.speed = push / mass;
            }
        }
        let mut kinds = Vec::new();
        for Soft { mut row, kind } in self.soft {
            let slots: Vec<Slot> = match kind {
                RowKind::Planets { at } => vec![(at, 0), (at, 1), (at, 2)],
                _ => kind
                    .ends()
                    .map(|(a, b)| vec![(a, 0), (b, 0)])
                    .unwrap_or_default(),
            };
            for (arm, slot) in row.arms.iter_mut().zip(slots) {
                arm.node = seen.get(&slot).copied().unwrap_or(0);
            }
            train.rows.push(row);
            kinds.push(kind);
        }
        let nets = nets(&pieces, &self.hoses, faults);
        Machine::new(pieces, units, train, kinds, varies, nets)
    }
}

fn units_vary(varies: &[Vary], parent: usize) -> Option<usize> {
    varies.iter().position(|v| v.nodes.contains(&parent))
}

fn blocked(pieces: &[Piece], e: &Edge, off: f64) -> Fault {
    let (a, b) = (&pieces[e.a.0], &pieces[e.b.0]);
    let (x, y) = (a.called(), b.called());
    let text = if off < 0.0 && (off + 1.0).abs() < 1e-3 {
        format!(
            "{x} et {y} tournent dans le même sens et se bloquent : en retirer une de la boucle, \
             ou en ajouter une entre elles"
        )
    } else {
        let times = format!("{:.2}", off.abs().max(1.0 / off.abs())).replace('.', ",");
        format!(
            "{x} et {y} se bloquent : par un chemin, l'une devrait tourner {times} fois plus vite \
             que par l'autre. Retirer une pièce de la boucle, ou changer un nombre de dents"
        )
    };
    Fault {
        parts: vec![a.id, b.id],
        text,
        fix: None,
    }
}

/// Circuits d'huile : une pompe, ses distributeurs et leurs vérins.
fn nets(pieces: &[Piece], hoses: &[(usize, usize)], faults: &mut Vec<Fault>) -> Vec<Net> {
    let mut out = Vec::new();
    let mut fed = BTreeSet::new();
    for (i, p) in pieces.iter().enumerate() {
        if !matches!(p.spec.part, PartKind::Pump { .. }) || p.spec.broken {
            continue;
        }
        let mut lines = Vec::new();
        for (_, b) in hoses.iter().filter(|h| h.0 == i) {
            if matches!(pieces[*b].spec.part, PartKind::Cylinder { .. }) {
                lines.push((None, *b));
            } else {
                lines.extend(hoses.iter().filter(|h| h.0 == *b).map(|h| (Some(*b), h.1)));
            }
        }
        lines.retain(|(_, c)| fed.insert(*c));
        out.push(Net {
            pump: i,
            lines,
            celsius: if p.state.store > 0.0 {
                p.state.store
            } else {
                20.0
            },
            ..Net::default()
        });
    }
    for (_, c) in hoses {
        if matches!(pieces[*c].spec.part, PartKind::Cylinder { .. }) && !fed.contains(c) {
            faults.push(Fault {
                parts: vec![pieces[*c].id],
                text: format!(
                    "{} n'est relié à aucune pompe : ajouter une pompe et un tuyau jusqu'au \
                     distributeur",
                    pieces[*c].called()
                ),
                fix: None,
            });
        }
    }
    out
}
