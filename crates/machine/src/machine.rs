//! Une machine qui tourne : ses sources, ses freins, son huile, et ce qu'elle rend au monde.

use std::f64::consts::{PI, TAU};

use se_ecs::{
    EntityId, Follow, MachineMotion, MachineState, MachineTurn, PartKind, Push, ToolKind,
};

use crate::build::{Loose, Piece};
use crate::contact::Place;
use crate::laws::{self, AIR, G, WATER};
use crate::train::{Arm, Curve, Row, STILL, Tally, Train};

/// Une bielle ne fait pas plus de ce chemin (rad) par sous-pas.
const SWING: f64 = 0.35;
/// Sous-pas au plus dans un tick.
const MOST: f64 = 24.0;
/// Pas immobiles avant de s'endormir.
const CALM: u32 = 10;
/// Dents sautées avant que l'une casse.
const STRIPPED: f64 = 10.0;
/// Une mesure gardée tous les tant de ticks, et leur nombre.
const EVERY: u64 = 10;
/// Mesures gardées : une minute à 20 ticks par seconde.
const KEPT: usize = 120;
/// Coefficient de puissance d'ailes de moulin, et leur vitesse en bout pour un vent de 1 m/s.
const SAILS: (f64, f64) = (0.28, 2.2);

/// Ce que le monde apporte à une pièce.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Feed {
    /// Tension reçue par un moteur électrique, de 0 à 1.
    pub power: f64,
    /// Courant qui pousse les pales, ou vent dans l'axe des ailes (m/s).
    pub stream: f64,
    /// Hauteur de pale dans l'eau (m).
    pub depth: f64,
    /// Effort du dehors contre le sens positif (N, ou N·m pour une pièce qui tourne) ; pour un
    /// tambour, la tension de sa corde.
    pub load: f64,
    /// Masse (kg) ou inertie (kg·m²) emmenée ; pour un tambour, la masse au bout de la corde.
    pub mass: f64,
    /// Course permise par la corde ou l'objet mené (m ou rad).
    pub stops: Option<[f64; 2]>,
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            power: 1.0,
            stream: 0.0,
            depth: 0.0,
            load: 0.0,
            mass: 0.0,
            stops: None,
        }
    }
}

impl Feed {
    /// Écart trop petit pour réveiller une machine.
    fn close(&self, other: &Self) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs()).max(1e-6);
        near(self.power, other.power)
            && near(self.stream, other.stream)
            && near(self.depth, other.depth)
            && near(self.load, other.load)
            && near(self.mass, other.mass)
            && self.stops == other.stops
    }
}

/// Une pièce dans le calcul.
#[derive(Debug, Clone, Default)]
pub(crate) struct Unit {
    /// Nœuds : la pièce, ou la roue centrale, le porte-satellites et la couronne.
    pub nodes: [Option<usize>; 3],
    /// Places quand la tête du groupe est à zéro.
    pub starts: [f64; 3],
    /// Frottement de ses paliers.
    pub rub: f64,
    /// Elle est menée par des dents.
    pub teeth: bool,
    /// Pièce qui la mène.
    pub from: Option<usize>,
    /// Bielle ou came qui la pousse.
    pub vary: Option<usize>,
    pub store: f64,
    pub feed: Feed,
    /// Vitesse de travail : rad/s, ou m/s pour un outil qui va et vient.
    pub nominal: f64,
    /// Dents sautées.
    pub skipped: f64,
}

/// Bielle ou came.
#[derive(Debug, Clone)]
pub(crate) struct Vary {
    pub push: Push,
    /// Nœud du vilebrequin.
    pub crank: usize,
    /// Son angle quand la tête du groupe est à zéro.
    pub start: f64,
    /// Nœuds poussés.
    pub nodes: Vec<usize>,
}

/// Circuit d'huile.
#[derive(Debug, Clone, Default)]
pub(crate) struct Net {
    pub pump: usize,
    /// Distributeur (s'il y en a un) et vérin.
    pub lines: Vec<(Option<usize>, usize)>,
    pub celsius: f64,
    /// Pression (Pa) et débit passé par la soupape (m³/s) au dernier pas.
    pub pressure: f64,
    pub spilled: f64,
    pub row: usize,
    pub holds: Vec<usize>,
}

/// À quoi sert un lien borné.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum RowKind {
    Belt { a: usize, b: usize },
    Teeth { a: usize, b: usize, step: f64 },
    Planets { at: usize },
    Brake { at: usize },
    Ratchet { at: usize },
    Beat { at: usize },
    Stop { at: usize, high: bool },
    Oil { net: usize },
    Hold { at: usize },
    Valve { at: usize },
}

impl RowKind {
    /// Les deux pièces qu'il relie.
    pub fn ends(&self) -> Option<(usize, usize)> {
        match *self {
            Self::Belt { a, b } | Self::Teeth { a, b, .. } => Some((a, b)),
            Self::Planets { at } => Some((at, at)),
            _ => None,
        }
    }

    pub fn renumber(&mut self, of: impl Fn(usize) -> usize) {
        match self {
            Self::Belt { a, b } | Self::Teeth { a, b, .. } => (*a, *b) = (of(*a), of(*b)),
            Self::Planets { at } => *at = of(*at),
            _ => {}
        }
    }
}

/// Énergies depuis le départ (J).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Ledger {
    /// Fournie par les sources et les charges qui descendent.
    pub given: f64,
    /// Rendue aux outils et aux charges.
    pub useful: f64,
    /// Perdue en chaleur : dents, paliers, courroies, freins, huile.
    pub lost: f64,
    /// Gardée dans le mouvement.
    pub moving: f64,
}

impl Ledger {
    /// Part de l'énergie que les comptes ne retrouvent pas.
    #[must_use]
    pub fn missing(&self) -> f64 {
        (self.given - self.useful - self.lost - self.moving) / self.given.abs().max(1e-9)
    }
}

/// Ce qui vient d'arriver à une pièce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Ses dents sautent, ou se remettent en prise.
    Slips {
        /// Pièces qui se tenaient.
        pair: (EntityId, EntityId),
        /// `true` : elles lâchent.
        loose: bool,
    },
    /// Elle casse.
    Breaks(EntityId),
}

/// Une mesure gardée : effort et vitesse de chaque pièce.
pub(crate) type Sample = Vec<[f32; 2]>;

/// Pièces reliées, prêtes à tourner.
#[derive(Debug)]
pub struct Machine {
    pub(crate) pieces: Vec<Piece>,
    pub(crate) units: Vec<Unit>,
    pub(crate) train: Train,
    pub(crate) kinds: Vec<RowKind>,
    pub(crate) varies: Vec<Vary>,
    pub(crate) nets: Vec<Net>,
    /// Comptes depuis le départ.
    pub ledger: Ledger,
    /// Ce qui est arrivé au dernier tick.
    pub events: Vec<Event>,
    pub(crate) samples: std::collections::VecDeque<Sample>,
    ticks: u64,
    calm: u32,
    /// Puissances moyennes de la dernière seconde (W) : reçue, utile, perdue.
    pub watts: [f64; 3],
}

/// Droite de la source ou de l'outil à la vitesse `w`, et son frottement sec.
pub(crate) fn law(unit: &Unit, part: &PartKind, w: f64, h: f64) -> (Curve, f64) {
    let f = f64::from;
    let feed = &unit.feed;
    let turning = |rpm: f32| f(rpm) * TAU / 60.0;
    let none = (Curve::NONE, 0.0);
    let line = |push: f64, drag: f64| Curve {
        push,
        drag,
        ..Curve::NONE
    };
    match *part {
        PartKind::Motor { watts, rpm, on } => {
            let level = feed.power.clamp(0.0, 1.5).powi(2);
            if on == 0.0 || level < 1e-3 {
                return none;
            }
            // Moteur asynchrone : 5 % plus vite à vide, 2,5 fois son couple avant de caler.
            let (rated, speed) = (f(watts) / turning(rpm), turning(rpm));
            let slope = level * rated / (0.05 * speed);
            let most = 2.5 * level * rated;
            (
                Curve {
                    push: slope * 1.05 * speed * f(on),
                    drag: slope,
                    low: -most,
                    high: most,
                },
                0.0,
            )
        }
        PartKind::Engine {
            watts,
            rpm,
            throttle,
        } => {
            let (rated, speed) = (f(watts) / turning(rpm), turning(rpm));
            let x = (w / speed).clamp(0.0, 1.1);
            // Couple le plus fort aux 6/10 du régime de puissance.
            let most = f(throttle) * rated * 1.25 * (1.0 - 1.25 * (x - 0.6).powi(2));
            // Le régulateur coupe les gaz au-delà du régime ; le moteur retient d'un dixième.
            let slope = 1.1 * rated / (0.1 * speed);
            (
                Curve {
                    push: slope * 1.1 * speed,
                    drag: slope,
                    low: -0.1 * rated,
                    high: most.max(-0.1 * rated),
                },
                0.0,
            )
        }
        PartKind::Handle {
            radius,
            force,
            turn,
        } => {
            // Une main ne suit plus au-delà de deux tours par seconde.
            let most = f(force) * f(radius) * f(turn).abs();
            let side = f(turn).signum();
            let c = Curve {
                push: most * side,
                drag: most / (2.0 * TAU),
                low: if side > 0.0 { 0.0 } else { -most },
                high: if side > 0.0 { most } else { 0.0 },
            };
            (c, 0.0)
        }
        PartKind::WaterWheel {
            radius,
            width,
            flow,
        } => {
            let (r, b) = (f(radius), f(width));
            if let Some(q) = flow.map(f).filter(|q| *q > 0.0) {
                // Augets au quart du rayon, pleins au tiers sur la moitié chargée.
                let full = WATER * G * b * (0.25 * r).min(0.4) * PI * r / 3.0 * 0.64 * r;
                let power = laws::OVERSHOT * WATER * G * q * 2.0 * r;
                let v = (w * r / 3.0).clamp(0.0, 1.0);
                let fast = 1.0 - v.powi(4);
                let c = if w * full <= power {
                    line(full * fast, 4.0 * full * v.powi(3) * r / 3.0)
                } else {
                    let t = power / w;
                    let drag = t / w * fast + 4.0 * t * v.powi(3) * r / 3.0;
                    line(t * fast, drag)
                };
                let c = Curve {
                    push: c.push + c.drag * w,
                    low: 0.0,
                    ..c
                };
                return (c, 0.0);
            }
            // Dans le courant : traînée de la pale, qui avance moins vite que l'eau.
            let area = b * feed.depth.clamp(0.0, 0.5 * r);
            let gap = feed.stream - w * r;
            let push = WATER * area * gap * gap.abs() * r;
            let drag = 2.0 * WATER * area * gap.abs() * r * r;
            (line(push + drag * w, drag), 0.0)
        }
        PartKind::Windmill { radius, .. } => {
            let r = f(radius);
            let k = 0.5 * AIR * PI * r * r * r * SAILS.0 / SAILS.1;
            let v = feed.stream.abs();
            // Un vent de tempête : le meunier replie les toiles au-delà de 12 m/s.
            let v = v.min(12.0);
            (line(2.0 * k * v * v, k * v * r / SAILS.1), 0.0)
        }
        PartKind::Spring { torque, rate, .. } => {
            if unit.store <= 0.0 {
                return none;
            }
            let push = f(torque) + f(rate) * unit.store;
            (
                line(push + f(rate) / TAU * h * w * 0.5, f(rate) / TAU * h * 0.5),
                0.0,
            )
        }
        PartKind::Tool {
            kind, watts, load, ..
        } => {
            let n = unit.nominal.max(1e-6);
            let p = f(watts) * f(load);
            match kind {
                ToolKind::Saw | ToolKind::Millstone => (Curve::NONE, p / n),
                ToolKind::Generator => (line(0.0, p / (n * n)), 0.0),
                ToolKind::Fan => {
                    let c = p / (n * n * n);
                    (line(c * w * w.abs(), 2.0 * c * w.abs()), 0.0)
                }
            }
        }
        _ => none,
    }
}

/// `true` : cette pièce apporte de l'énergie.
pub(crate) fn is_source(part: &PartKind) -> bool {
    matches!(
        part,
        PartKind::Motor { .. }
            | PartKind::Engine { .. }
            | PartKind::Handle { .. }
            | PartKind::WaterWheel { .. }
            | PartKind::Windmill { .. }
            | PartKind::Spring { .. }
    )
}

/// Huile déplacée par radian (m³).
fn swept(displacement: f32) -> f64 {
    f64::from(displacement) * 1e-6 / TAU
}

impl Machine {
    pub(crate) fn new(
        pieces: Vec<Piece>,
        units: Vec<Unit>,
        train: Train,
        kinds: Vec<RowKind>,
        varies: Vec<Vary>,
        nets: Vec<Net>,
    ) -> Self {
        let mut m = Self {
            pieces,
            units,
            train,
            kinds,
            varies,
            nets,
            ledger: Ledger::default(),
            events: Vec::new(),
            samples: std::collections::VecDeque::new(),
            ticks: 0,
            calm: 0,
            watts: [0.0; 3],
        };
        let inf = f64::INFINITY;
        for i in 0..m.pieces.len() {
            m.units[i].store = m.pieces[i].state.store;
            if let PartKind::Spring { turns, .. } = m.pieces[i].spec.part
                && m.pieces[i].state == MachineState::default()
            {
                m.units[i].store = turns.into();
            }
            let Some(node) = m.units[i].nodes[0] else {
                continue;
            };
            let one = |low, high, side| {
                let mut row = Row::new(vec![Arm::new(node, 1.0)], low, high);
                row.rest_on(side);
                row
            };
            let slides = m.units[i].vary.is_some();
            let mut add = |row, kind| {
                m.train.rows.push(row);
                m.kinds.push(kind);
            };
            match m.pieces[i].spec.part {
                PartKind::Brake { .. } => add(one(0.0, 0.0, 0), RowKind::Brake { at: i }),
                PartKind::Ratchet { .. } => add(one(0.0, inf, -1), RowKind::Ratchet { at: i }),
                PartKind::Pump { .. } => add(one(0.0, inf, -1), RowKind::Valve { at: i }),
                PartKind::Escapement { .. } => add(one(-inf, 0.0, 1), RowKind::Beat { at: i }),
                PartKind::Cylinder { .. } => add(one(-inf, inf, 0), RowKind::Hold { at: i }),
                _ => {}
            }
            let stops = matches!(
                m.pieces[i].spec.part,
                PartKind::Rack { .. }
                    | PartKind::Slider { .. }
                    | PartKind::Cylinder { .. }
                    | PartKind::Drum { .. }
            ) || m.pieces[i].spec.moves.is_some();
            if stops && !slides {
                add(one(-inf, 0.0, 1), RowKind::Stop { at: i, high: true });
                add(one(0.0, inf, -1), RowKind::Stop { at: i, high: false });
            }
        }
        for (n, net) in m.nets.iter_mut().enumerate() {
            net.row = m.train.rows.len();
            m.train.rows.push(Row::new(Vec::new(), 0.0, 0.0));
            m.kinds.push(RowKind::Oil { net: n });
            net.holds = net
                .lines
                .iter()
                .filter_map(|(_, c)| {
                    m.kinds
                        .iter()
                        .position(|k| matches!(k, RowKind::Hold { at } if at == c))
                })
                .collect();
        }
        m.retune();
        m
    }

    /// Pièces de la machine.
    #[must_use]
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Celle qui porte le mouvement de toutes.
    #[must_use]
    pub fn lead(&self) -> EntityId {
        self.pieces[0].id
    }

    /// Rang d'une pièce.
    #[must_use]
    pub fn rank_of(&self, id: EntityId) -> Option<usize> {
        self.pieces.iter().position(|p| p.id == id)
    }

    /// Vitesses de travail, tirées des réglages.
    fn retune(&mut self) {
        for i in 0..self.pieces.len() {
            if let PartKind::Tool { rpm, .. } = self.pieces[i].spec.part {
                let u = &self.units[i];
                let per = f64::from(rpm) / 60.0;
                let mut stroke = u.vary.map(|v| match self.varies[v].push {
                    Push::Rod { radius, .. } => 4.0 * radius,
                    Push::Cam { lift } => 2.0 * lift,
                });
                if stroke.is_none()
                    && let Some(from) = u.from
                    && self.pieces[from].spec.part.slides()
                {
                    stroke = Some(2.0 * f64::from(self.pieces[from].spec.part.reach()));
                }
                self.units[i].nominal = per * stroke.unwrap_or(TAU);
            }
        }
    }

    /// La pièce `i` a changé de place avec sa machine.
    pub fn moved(&mut self, i: usize, place: Place) {
        self.pieces[i].place = Some(place);
    }

    /// Change un réglage qui ne touche pas au montage (commande, charge, vanne). `false` : il faut
    /// remonter la machine.
    pub fn tune(&mut self, i: usize, part: &PartKind) -> bool {
        let old = &self.pieces[i].spec.part;
        if old == part {
            return true;
        }
        if !same_build(old, part) {
            return false;
        }
        self.pieces[i].spec.part = part.clone();
        self.retune();
        self.calm = 0;
        true
    }

    /// Donne ce que le monde apporte à la pièce `i`.
    pub fn feed(&mut self, i: usize, feed: Feed) {
        if self.asleep() && !self.units[i].feed.close(&feed) {
            self.calm = 0;
        }
        self.units[i].feed = feed;
    }

    /// Ce que le monde lui apporte en ce moment.
    #[must_use]
    pub fn fed(&self, i: usize) -> Feed {
        self.units[i].feed
    }

    /// Immobile : elle ne coûte plus rien.
    #[must_use]
    pub fn asleep(&self) -> bool {
        self.calm > CALM
    }

    /// Réveille la machine.
    pub fn wake(&mut self) {
        self.calm = 0;
    }

    fn crank_angle(&self, v: &Vary) -> (f64, f64) {
        let n = &self.train.nodes[v.crank];
        let g = &self.train.groups[n.group];
        (v.start + n.ratio * g.angle, n.ratio * g.speed)
    }

    /// Angle (rad) ou place (m).
    #[must_use]
    pub fn place(&self, i: usize) -> f64 {
        let u = &self.units[i];
        if let Some(v) = u.vary.map(|v| &self.varies[v]) {
            return v.push.at(self.crank_angle(v).0).0;
        }
        self.port_place(i, 0)
    }

    fn port_place(&self, i: usize, port: usize) -> f64 {
        let u = &self.units[i];
        u.nodes[port].map_or(0.0, |n| {
            let n = &self.train.nodes[n];
            u.starts[port] + n.ratio * self.train.groups[n.group].angle
        })
    }

    /// Vitesse (rad/s ou m/s).
    #[must_use]
    pub fn speed(&self, i: usize) -> f64 {
        self.units[i].nodes[0].map_or(0.0, |n| self.train.speed(n))
    }

    /// Vitesse moyenne du dernier pas : celle qui a fait avancer sa place.
    #[must_use]
    pub fn mean_speed(&self, i: usize) -> f64 {
        self.units[i].nodes[0].map_or(0.0, |n| {
            let n = &self.train.nodes[n];
            n.ratio * self.train.groups[n.group].mean
        })
    }

    /// Effort reçu de la pièce qui la mène (N·m ou N) ; pour une source, celui qu'elle donne.
    #[must_use]
    pub fn effort(&self, i: usize) -> f64 {
        let Some(n) = self.units[i].nodes[0].map(|n| &self.train.nodes[n]) else {
            return 0.0;
        };
        if is_source(&self.pieces[i].spec.part) || n.parent.is_none() {
            n.effort[0]
        } else {
            // `through` est l'effort qui remonte ; ce qui descend vaut la même chose divisée par
            // les pertes, déjà comptées de l'autre côté.
            -n.through
        }
    }

    /// Effort que supporte son lien (N·m ou N).
    #[must_use]
    pub fn limit(&self, i: usize) -> f64 {
        self.units[i].nodes[0].map_or(f64::INFINITY, |n| self.train.nodes[n].limit)
    }

    /// Pression (bar), température (°C) et débit de la soupape (l/min) du circuit de la pompe ou
    /// du vérin `i`.
    #[must_use]
    pub fn oil(&self, i: usize) -> Option<[f64; 3]> {
        self.nets
            .iter()
            .find(|n| n.pump == i || n.lines.iter().any(|(v, c)| *c == i || *v == Some(i)))
            .map(|n| [n.pressure / 1e5, n.celsius, n.spilled * 60_000.0])
    }

    /// Force d'un vérin (N) au dernier pas, positive quand il pousse.
    #[must_use]
    pub fn thrust(&self, i: usize) -> f64 {
        (self.units[i].nodes[0]).map_or(0.0, |node| {
            let own: f64 = (self.train.rows.iter().zip(&self.kinds))
                .filter(|(r, k)| r.on && matches!(k, RowKind::Oil { .. } | RowKind::Hold { .. }))
                .flat_map(|(r, _)| r.arms.iter().map(move |a| (a, r.force)))
                .filter(|(a, _)| a.node == node)
                .map(|(a, force)| {
                    let loses = (a.arm * force > 0.0) && force.abs() > 0.0;
                    a.arm * force * if loses { a.yields } else { 1.0 }
                })
                .sum();
            own
        })
    }

    /// Avance d'un tick de `h` secondes.
    pub fn step(&mut self, h: f64) {
        self.events.clear();
        self.ticks += 1;
        if self.ticks % EVERY == 1 {
            self.sample();
        }
        if self.asleep() {
            self.watts = [0.0; 3];
            return;
        }
        let swing = (self.varies.iter())
            .map(|v| self.crank_angle(v).1.abs() * h / SWING)
            .fold(1.0, f64::max);
        let count = swing.min(MOST).ceil();
        let part = h / count;
        let mut sum = Tally::default();
        let mut useful = 0.0;
        for _ in 0..count as usize {
            self.swing(part);
            self.drive(part);
            let t = self.train.step(part);
            useful += self.settle(part);
            sum.given += t.given;
            sum.taken += t.taken;
            sum.lost += t.lost + t.stuck;
            sum.dry += t.dry;
            sum.moving += t.moving;
        }
        self.ledger.given += sum.given;
        self.ledger.useful += useful;
        self.ledger.lost += sum.lost + sum.dry + sum.taken - useful;
        self.ledger.moving += sum.moving;
        let blend = (h / 1.0).min(1.0);
        for (w, now) in self.watts.iter_mut().zip([
            sum.given / h,
            useful / h,
            (sum.lost + sum.dry + sum.taken - useful) / h,
        ]) {
            *w += (now - *w) * blend;
        }
        self.wear(h);
        let still =
            (self.train.groups.iter()).all(|g| g.speed.abs() <= STILL && g.mean.abs() <= STILL);
        self.calm = if still { self.calm + 1 } else { 0 };
    }

    /// Règle la vitesse des coulisseaux sur l'angle de leur vilebrequin. La machine garde son
    /// énergie : elle ralentit quand le coulisseau pèse plus.
    fn swing(&mut self, h: f64) {
        for v in 0..self.varies.len() {
            let (angle, speed) = self.crank_angle(&self.varies[v]);
            let v = &self.varies[v];
            let (_, slope) = v.push.at(angle + 0.5 * h * speed);
            let n = &self.train.nodes[v.crank];
            let (group, ratio) = (n.group, n.ratio);
            let next = ratio * if slope.abs() < 1e-9 { 1e-9 } else { slope };
            let before = self.train.inertia(group);
            for k in v.nodes.clone() {
                self.train.nodes[k].ratio = next;
            }
            let after = self.train.inertia(group);
            self.train.groups[group].speed *= (before / after).sqrt();
        }
    }

    /// Prépare sources, charges et liens pour un pas.
    fn drive(&mut self, h: f64) {
        for (u, p) in self.units.iter().zip(&self.pieces) {
            let Some(n) = u.nodes[0] else { continue };
            let w = self.train.speed(n);
            let (curve, dry) = law(u, &p.spec.part, w, h);
            let node = &mut self.train.nodes[n];
            (node.curve, node.dry) = (curve, dry + u.rub);
            node.pull = 0.0;
            if let PartKind::Drum {
                radius,
                lines,
                sheaves,
                sheave_loss,
                ..
            } = p.spec.part
            {
                let r = f64::from(radius);
                let [line, lost] =
                    laws::tackle(u.feed.load.max(0.0), lines, sheaves, sheave_loss.into());
                node.pull = -line * r;
                node.dry += lost * r;
            } else {
                node.pull = -u.feed.load;
            }
            // `mass` s'ajoute à l'inertie propre, relue une fois pour toutes au montage.
            node.extra = match p.spec.part {
                PartKind::Drum { radius, lines, .. } => {
                    u.feed.mass * (f64::from(radius) / f64::from(lines.max(1))).powi(2)
                }
                _ => u.feed.mass,
            };
        }
        for i in 0..self.kinds.len() {
            match self.kinds[i] {
                RowKind::Brake { at } => {
                    if let PartKind::Brake { torque, on, .. } = self.pieces[at].spec.part {
                        let row = &mut self.train.rows[i];
                        row.high = f64::from(torque * on);
                        row.low = -row.high;
                        row.on = row.high > 0.0;
                    }
                }
                RowKind::Ratchet { at } => {
                    self.train.rows[i].on = !matches!(
                        self.pieces[at].spec.part,
                        PartKind::Ratchet { lifted: true, .. }
                    );
                }
                RowKind::Beat { at } => self.beat(i, at, h),
                RowKind::Stop { at, high } => self.stop(i, at, high, h),
                RowKind::Oil { net } => self.oil_flow(i, net),
                _ => {}
            }
        }
    }

    /// Cadence d'un échappement : (rad/s) une demi-dent par battement du pendule.
    pub(crate) fn cadence(part: &PartKind) -> Option<(f64, f64)> {
        let PartKind::Escapement { teeth, pendulum } = *part else {
            return None;
        };
        let half = PI / f64::from(teeth);
        let beat = PI * (f64::from(pendulum) / G).sqrt();
        Some((half / beat, half))
    }

    fn beat(&mut self, row: usize, at: usize, h: f64) {
        let Some((rate, half)) = Self::cadence(&self.pieces[at].spec.part) else {
            return;
        };
        let Some(node) = self.units[at].nodes[0] else {
            return;
        };
        let group = self.train.nodes[node].group;
        // Le sens où le mécanisme pousse.
        let push: f64 = (self.train.nodes.iter())
            .filter(|n| n.group == group)
            .map(|n| n.ratio * (n.curve.at(0.0) + n.pull))
            .sum();
        let way = if push * self.train.nodes[node].ratio < 0.0 {
            -1.0
        } else {
            1.0
        };
        let place = way * self.place(at);
        // `skipped` : angle où le pendule était à zéro.
        let u = &mut self.units[at];
        if u.skipped == 0.0 {
            u.skipped = place - rate * u.store + 1e-300;
        }
        let late = u.skipped + rate * u.store - place;
        if late > half {
            // Plus assez de force : le pendule attend, l'horloge retarde.
            u.skipped -= late - half;
        }
        let r = &mut self.train.rows[row];
        r.arms[0].arm = way;
        r.aim = (rate + 0.5 * late.min(half) / h).max(0.0);
    }

    /// Butées d'une pièce qui coulisse, d'un tambour ou d'un objet mené.
    fn stop(&mut self, row: usize, at: usize, high: bool, h: f64) {
        let own = match self.pieces[at].spec.part {
            PartKind::Rack { .. } => {
                let half = f64::from(self.pieces[at].spec.part.reach());
                Some([-half, half])
            }
            PartKind::Slider { stroke, .. } | PartKind::Cylinder { stroke, .. } => {
                Some([0.0, f64::from(stroke)])
            }
            _ => None,
        };
        let limits = match (own, self.units[at].feed.stops) {
            (Some(a), Some(b)) => Some([a[0].max(b[0]), a[1].min(b[1])]),
            (a, b) => a.or(b),
        };
        let place = self.place(at);
        let speed = self.speed(at);
        let r = &mut self.train.rows[row];
        let Some([low, top]) = limits.filter(|_| h > 0.0) else {
            r.on = false;
            return;
        };
        let gap = if high { top - place } else { place - low };
        let toward = if high { speed } else { -speed };
        let aim = if gap < 0.0 {
            gap / h
        } else {
            (2.0 * gap / h - toward).max(0.0)
        };
        let was = r.on;
        r.on = gap < 0.02 * (top - low).abs() + 3.0 * speed.abs() * h;
        r.aim = if high { aim } else { -aim };
        if r.on && !was {
            r.rest_on(if high { 1 } else { -1 });
        }
    }

    fn oil_flow(&mut self, row: usize, net: usize) {
        let pump = self.nets[net].pump;
        let PartKind::Pump {
            displacement,
            max_bar,
        } = self.pieces[pump].spec.part
        else {
            return;
        };
        let relief = f64::from(max_bar) * 1e5;
        let warm = laws::OIL.0 / laws::viscosity(self.nets[net].celsius);
        let each = swept(displacement);
        // Une pompe neuve perd 5 % de son débit à pleine pression, à 1 500 tours par minute.
        let mut soft = 0.05 * each * 157.0 / relief * warm;
        let mut arms = std::mem::take(&mut self.train.rows[row].arms);
        arms.clear();
        let mut most = 0.0_f64;
        let lines = std::mem::take(&mut self.nets[net].lines);
        for ((valve, at), hold) in lines.iter().zip(&self.nets[net].holds) {
            let PartKind::Cylinder {
                bore, rod, leak, ..
            } = self.pieces[*at].spec.part
            else {
                continue;
            };
            let Some(node) = self.units[*at].nodes[0] else {
                continue;
            };
            let (open, check) = match valve.map(|v| &self.pieces[v].spec) {
                None => (1.0, true),
                Some(spec) => match spec.part {
                    _ if spec.broken => (0.0, false),
                    PartKind::Valve { open, check } => (f64::from(open), check),
                    _ => (0.0, true),
                },
            };
            let open = if self.pieces[*at].spec.broken {
                0.0
            } else {
                open
            };
            let area = laws::piston(bore.into(), rod.into(), open >= 0.0);
            let slip = f64::from(leak) * 1e-6 / 1e7 * warm;
            let shut = &mut self.train.rows[*hold];
            shut.on = open == 0.0;
            if open == 0.0 {
                // Fermé, l'huile enfermée tient la charge ; sans clapet, elle passe par le tiroir.
                let seep = slip + if check { 0.0 } else { 1e-6 / 1e7 * warm };
                shut.soft = seep / (area * area);
                (shut.low, shut.high) = (-4.0 * relief * area, 4.0 * relief * area);
                if self.pieces[*at].spec.broken {
                    (shut.low, shut.high) = (0.0, 0.0);
                }
            } else {
                soft += slip;
                most = most.max(open.abs());
                arms.push(Arm {
                    node,
                    arm: area * open.signum(),
                    yields: laws::SEAL,
                    // Une charge qui descend pousse l'huile sans aide.
                    costs: 1.0 / laws::SEAL,
                });
                // Un distributeur entrouvert étrangle l'huile : 5 bar à plein débit, grand ouvert.
                let v = self.train.speed(node);
                let flow = each * 157.0 / area;
                let squeeze = 5e5 * area / (flow * flow) * (1.0 / (open * open) - 1.0);
                self.train.nodes[node].curve = Curve {
                    drag: squeeze * v.abs(),
                    ..Curve::NONE
                };
            }
        }
        self.nets[net].lines = lines;
        let node = self.units[pump].nodes[0];
        let r = &mut self.train.rows[row];
        if let (Some(node), false) = (node, arms.is_empty()) {
            arms.push(Arm {
                node,
                arm: -each * most,
                // Une charge qui pousse sur l'huile ne fait pas tourner la pompe : la valve
                // d'équilibrage la retient, et l'huile chauffe.
                yields: 1e-6,
                costs: 1.0 / laws::PUMP,
            });
            (r.low, r.high, r.soft) = (-4.0 * relief, relief, soft);
            r.on = !self.pieces[pump].spec.broken;
        } else {
            r.on = false;
        }
        r.arms = arms;
    }

    /// Après un pas : ressorts, huile, dents qui sautent. Rend l'énergie prise par les outils.
    fn settle(&mut self, h: f64) -> f64 {
        let mut useful = 0.0;
        for i in 0..self.pieces.len() {
            let Some(n) = self.units[i].nodes[0] else {
                continue;
            };
            let node = &self.train.nodes[n];
            let mean = node.ratio * self.train.groups[node.group].mean;
            match self.pieces[i].spec.part {
                PartKind::Spring { turns, .. } => {
                    let left = self.units[i].store - mean * h / TAU;
                    self.units[i].store = left.clamp(0.0, 2.0 * f64::from(turns) + 1.0);
                }
                PartKind::Escapement { .. } => self.units[i].store += h,
                PartKind::Tool { .. } => {
                    let rub = self.units[i].rub * mean.signum();
                    useful += (node.effort[1] - rub - node.effort[0]) * mean * h;
                }
                _ => {}
            }
            // Un objet qu'on lève ou qu'on pousse est du travail rendu ; ce qui redescend a déjà
            // été compté parmi les sources.
            useful += (-node.pull * mean * h).max(0.0);
        }
        for net in &mut self.nets {
            let PartKind::Pump { displacement, .. } = self.pieces[net.pump].spec.part else {
                continue;
            };
            let r = &self.train.rows[net.row];
            net.pressure = if r.on { r.force.max(0.0) } else { 0.0 };
            net.spilled = if r.yields() > 0 {
                (-r.slip - r.soft * r.force).max(0.0)
            } else {
                0.0
            };
            let heat = r.lost
                + (net.holds.iter())
                    .map(|k| self.train.rows[*k].lost)
                    .sum::<f64>();
            // Réservoir de trois minutes de débit, un litre au moins ; il se refroidit à l'air.
            let tank = (f64::from(displacement) * 1e-6 * 4500.0).max(1e-3);
            let cool = 12.0 * 6.0 * tank.powf(2.0 / 3.0) * (net.celsius - 20.0) * h;
            net.celsius += (heat - cool) / (laws::OIL_BODY.0 * laws::OIL_BODY.1 * tank);
            self.units[net.pump].store = net.celsius;
        }
        useful
    }

    /// Dents qui sautent et pièces qui cassent.
    fn wear(&mut self, h: f64) {
        for (r, kind) in self.train.rows.iter().zip(&self.kinds) {
            let RowKind::Teeth { a, b, step } = *kind else {
                continue;
            };
            let pair = crate::build::key(self.pieces[a].id, self.pieces[b].id);
            let u = &mut self.units[b];
            if r.yields() != 0 {
                u.skipped += r.slip.abs() * h / step;
                if u.skipped > STRIPPED {
                    // La plus petite des deux travaille le plus.
                    let size = |i: usize| self.pieces[i].spec.part.pitch_radius();
                    let weak = if size(a) > 0.0 && size(a) < size(b) {
                        a
                    } else {
                        b
                    };
                    let weak = if self.pieces[weak].spec.unbreakable {
                        a + b - weak
                    } else {
                        weak
                    };
                    self.events.push(Event::Breaks(self.pieces[weak].id));
                }
            } else {
                self.events.push(Event::Slips { pair, loose: false });
            }
        }
        for i in 0..self.pieces.len() {
            let u = &self.units[i];
            let Some(node) = u.nodes[0].map(|n| &self.train.nodes[n]) else {
                continue;
            };
            if node.through.abs() <= node.limit {
                continue;
            }
            let Some(from) = u.from else { continue };
            if u.teeth {
                let pair = crate::build::key(self.pieces[i].id, self.pieces[from].id);
                self.events.push(Event::Slips { pair, loose: true });
            } else {
                // Chaîne ou arbre : c'est l'arbre qui casse, sinon la pièce menée.
                let shaft = |k: usize| matches!(self.pieces[k].spec.part, PartKind::Shaft { .. });
                let weak = if shaft(from) && !shaft(i) { from } else { i };
                self.events.push(Event::Breaks(self.pieces[weak].id));
            }
        }
    }

    fn sample(&mut self) {
        if self.samples.len() == KEPT {
            self.samples.pop_front();
        }
        let now = (0..self.pieces.len())
            .map(|i| {
                let own = self.units[i].nodes[0].map_or(0.0, |n| {
                    let n = &self.train.nodes[n];
                    n.effort[0] + n.pull - n.effort[1].abs()
                });
                [own as f32, self.speed(i) as f32]
            })
            .collect();
        self.samples.push_back(now);
    }

    /// Reprend les comptes et les mesures d'une machine remontée après un changement.
    pub fn inherit(&mut self, old: &Self) {
        if old.pieces.len() == self.pieces.len()
            && (old.pieces.iter().zip(&self.pieces)).all(|(a, b)| a.id == b.id)
        {
            self.samples.clone_from(&old.samples);
            self.ledger = old.ledger;
            self.watts = old.watts;
        }
        for i in 0..self.pieces.len() {
            if let Some(k) = old.rank_of(self.pieces[i].id) {
                self.units[i].feed = old.units[k].feed;
                if !matches!(self.pieces[i].spec.part, PartKind::Escapement { .. }) {
                    self.units[i].skipped = old.units[k].skipped;
                }
            }
        }
    }

    /// État à garder pour la pièce `i`.
    #[must_use]
    pub fn state(&self, i: usize) -> MachineState {
        MachineState {
            at: self.port_place(i, 0),
            speed: self.speed(i),
            store: self.units[i].store,
        }
    }

    /// Façon dont la pièce `i` suit le mouvement de la machine.
    #[must_use]
    pub fn turn(&self, i: usize) -> Option<MachineTurn> {
        let u = &self.units[i];
        let n = u.nodes[0].map(|n| &self.train.nodes[n]);
        let group = n.map_or(0, |n| n.group);
        let beat = self.pieces.iter().zip(&self.units).find_map(|(p, u)| {
            let n = &self.train.nodes[u.nodes[0]?];
            let (_, half) = Self::cadence(&p.spec.part).filter(|_| n.group == group)?;
            Some(half / n.ratio.abs())
        });
        let carrier = u.nodes[1].map(|k| {
            let n = &self.train.nodes[k];
            Follow {
                group: n.group as u32,
                ratio: n.ratio,
                start: u.starts[1],
            }
        });
        let mut turn = MachineTurn {
            lead: self.lead(),
            group: group as u32,
            ratio: n.map_or(0.0, |n| n.ratio),
            start: u.starts[0],
            push: None,
            carrier,
            beat,
            slides: self.pieces[i].spec.part.slides(),
        };
        if let Some(v) = u.vary.map(|v| &self.varies[v]) {
            let crank = &self.train.nodes[v.crank];
            turn.group = crank.group as u32;
            (turn.ratio, turn.start, turn.push) = (crank.ratio, v.start, Some(v.push));
            turn.slides = true;
        } else if let Some(from) = u.from {
            turn.slides |= matches!(self.pieces[i].spec.part, PartKind::Tool { .. })
                && self.pieces[from].spec.part.slides();
        }
        (n.is_some() || carrier.is_some()).then_some(turn)
    }

    /// Pour chaque rotation, la plus grande vitesse d'une pièce quand elle va à 1.
    pub(crate) fn reaches(&self) -> Vec<f64> {
        let mut out = vec![0.0_f64; self.train.groups.len()];
        for n in &self.train.nodes {
            out[n.group] = out[n.group].max(n.ratio.abs());
        }
        out
    }

    /// Mouvement de toutes les rotations.
    #[must_use]
    pub fn motion(&self, tick: u64) -> MachineMotion {
        MachineMotion {
            tick,
            turns: (self.train.groups.iter())
                .map(|g| [g.angle, g.speed])
                .collect(),
        }
    }

    /// Dents lâchées ou reprises et pièces cassées, à appliquer avant de remonter la machine.
    #[must_use]
    pub fn verdict(&self, loose: &mut Loose) -> Vec<EntityId> {
        let mut broken = Vec::new();
        for e in &self.events {
            match e {
                Event::Slips { pair, loose: true } => {
                    loose.insert(*pair);
                }
                Event::Slips { pair, loose: false } => {
                    loose.remove(pair);
                }
                Event::Breaks(id) => broken.push(*id),
            }
        }
        broken
    }
}

/// Même montage : seuls des réglages diffèrent.
fn same_build(a: &PartKind, b: &PartKind) -> bool {
    use PartKind as P;
    match (a, b) {
        (P::Motor { .. }, P::Motor { .. })
        | (P::Engine { .. }, P::Engine { .. })
        | (P::Handle { .. }, P::Handle { .. })
        | (P::Valve { .. }, P::Valve { .. })
        | (P::Brake { .. }, P::Brake { .. })
        | (P::Pump { .. }, P::Pump { .. })
        | (P::Ratchet { .. }, P::Ratchet { .. }) => crate::build::check(b).is_ok(),
        (
            P::WaterWheel { radius, width, .. },
            P::WaterWheel {
                radius: r,
                width: w,
                ..
            },
        ) => radius == r && width == w && crate::build::check(b).is_ok(),
        (
            P::Tool {
                kind,
                radius,
                rpm,
                watts,
                ..
            },
            P::Tool {
                kind: k,
                radius: r,
                rpm: n,
                watts: w,
                ..
            },
        ) => kind == k && radius == r && rpm == n && watts == w && crate::build::check(b).is_ok(),
        _ => false,
    }
}
