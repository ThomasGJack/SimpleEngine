//! Ponts suspendus : dimensions calculées pour la charge prévue, forme d'équilibre, et ce que le
//! pont porte avant de casser.
//!
//! Un pont est une seule chaîne de points : à chaque suspente, un point sur chaque câble porteur et
//! un sur chaque bord du tablier. Le même calcul que les cordes donne alors la flèche sous une
//! voiture, le balancement et la torsion.

use glam::DVec3;
use se_ecs::{RopeKind, SuspensionBridge};
use serde::Serialize;

use crate::matter::RopeMatter;
use crate::web::{Bend, Chain, Hold, Law, Node, Pin, Segment, Web};

/// Pesanteur du calcul des dimensions (m/s²).
const G: f64 = 9.81;
/// Part de la rupture utilisée sous la charge prévue : câbles porteurs, puis suspentes.
const SAFE: [f64; 2] = [0.4, 0.3];
/// Hauteur (m) du câble au-dessus du tablier au milieu du pont.
const CLEAR: f64 = 1.2;
/// Acier de charpente : masse volumique (kg/m³), raideur (Pa).
const STEEL: [f64; 2] = [7850.0, 210e9];
/// Bois : les mêmes.
const WOOD: [f64; 2] = [600.0, 11e9];
/// Une attache de culée (N/m).
const ABUTMENT: f64 = 5e7;

/// Points par travée : câble gauche, tablier gauche, tablier droit, câble droit.
pub(crate) const ROW: usize = 4;

/// Rangs des lois dans la chaîne.
const CABLE: u16 = 0;
const HANGER: u16 = 1;
const FRAME: u16 = 2;

/// Pont dimensionné.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    /// Portée et largeur (m).
    pub span: f64,
    /// Largeur du tablier (m).
    pub width: f64,
    /// Flèche des câbles porteurs (m).
    pub sag: f64,
    /// Nombre de travées, et leur longueur (m).
    pub bays: usize,
    /// Longueur d'une travée (m).
    pub bay: f64,
    /// Haut des pylônes au-dessus du tablier (m).
    pub tower: f64,
    /// Diamètre des câbles porteurs et des suspentes (m).
    pub cable: f64,
    /// Diamètre des suspentes (m).
    pub hanger: f64,
    /// Masse du tablier et charge prévue (kg/m).
    pub deck_mass: f64,
    /// Charge prévue (kg/m).
    pub load: f64,
    /// Épaisseur du tablier (m).
    pub thickness: f64,
    /// Raideur du tablier en flexion (N·m²).
    pub stiffness: f64,
    /// Tension d'un câble porteur à vide, et ce qui le casse (N).
    pub tension: f64,
    /// Tension qui casse un câble porteur (N).
    pub strength: f64,
}

fn within(name: &str, x: f32, low: f32, high: f32) -> Result<f64, String> {
    if x.is_finite() && (low..=high).contains(&x) {
        Ok(f64::from(x))
    } else {
        Err(format!("{name} = {x} : attendu entre {low} et {high}"))
    }
}

/// Dimensions d'un pont.
///
/// # Errors
/// Réglage impossible, avec les valeurs permises.
pub fn plan(b: &SuspensionBridge) -> Result<Plan, String> {
    let span = within("span", b.span, 4.0, 2000.0)?;
    let width = within("width", b.width, 0.6, 40.0)?;
    let sag = b.sag.unwrap_or(b.span * 0.1);
    let sag = within("sag", sag, b.span * 0.02, b.span * 0.4)?;
    let usual = if b.planks { 45.0 } else { 350.0 } * b.width;
    let deck_mass = within("deck_mass", b.deck_mass.unwrap_or(usual), 1.0, 200_000.0)?;
    // Foule serrée sur une passerelle ; files de véhicules sur un pont routier (kg/m²).
    let usual = if b.planks { 300.0 } else { 400.0 } * b.width;
    let load = within("load", b.load.unwrap_or(usual), 0.0, 1_000_000.0)?;
    let spacing = b
        .spacing
        .unwrap_or((b.span / 20.0).clamp(if b.planks { 1.5 } else { 3.0 }, 12.0));
    let spacing = within("spacing", spacing, 0.5, b.span * 0.5)?;
    let bays = (span / spacing).round().clamp(4.0, 60.0) as usize;
    let bay = span / bays as f64;
    // Chaque câble porte la moitié du pont.
    let slope = (1.0 + 16.0 * (sag / span).powi(2)).sqrt();
    let pull = |per_meter: f64| 0.5 * per_meter * G * span * span / (8.0 * sag) * slope;
    let unit = RopeKind::SteelCable.law(1.0, None)?;
    let sized = |force: f64, safe: f64, least: f64| {
        let d = (force / (safe * unit.strength)).sqrt().max(least);
        // Au millimètre au-dessus, comme au catalogue.
        (d * 1000.0).ceil() / 1000.0
    };
    let cable = match b.cable {
        Some(d) => within("cable", d, 0.004, 1.0)?,
        None => {
            let own = |d: f64| 2.0 * unit.mass * d * d;
            let first = sized(pull(deck_mass + load), SAFE[0], 0.006);
            sized(pull(deck_mass + load + own(first)), SAFE[0], 0.006)
        }
    };
    let hanger = sized(0.5 * (deck_mass + load) * G * bay, SAFE[1], 0.006);
    let deep = (span / 150.0).clamp(if b.planks { 0.08 } else { 0.3 }, 2.5);
    let [density, young] = if b.planks { WOOD } else { STEEL };
    // Un tiers de la masse fait poutre, en deux semelles écartées de la hauteur du tablier.
    let section = deck_mass / 3.0 / density;
    Ok(Plan {
        span,
        width,
        sag,
        bays,
        bay,
        tower: sag + CLEAR,
        cable,
        hanger,
        deck_mass,
        load,
        thickness: deep,
        stiffness: young * section * (0.5 * deep) * (0.5 * deep),
        tension: pull(deck_mass + 2.0 * unit.mass * cable * cable),
        strength: unit.strength * cable * cable,
    })
}

/// Pont prêt à être calculé : sa chaîne et ses attaches.
#[derive(Debug, Clone)]
pub struct Span {
    /// Dimensions.
    pub plan: Plan,
    /// Points et brins, en équilibre à vide.
    pub chain: Chain,
    /// Attaches aux pylônes et aux culées.
    pins: Vec<Pin>,
    /// Masse à vide de chaque point du tablier (kg).
    dead: Vec<f64>,
    /// Sens du pont (unité), et travers.
    axes: [DVec3; 2],
    origin: DVec3,
}

/// Charge posée sur le tablier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Load {
    /// Distance au milieu, le long du pont (m).
    pub along: f64,
    /// Écart à l'axe (m).
    pub aside: f64,
    /// Masse portée (kg).
    pub mass: f64,
}

impl Span {
    /// Pont `plan`, le milieu de son tablier en `origin`, le long de `along`.
    ///
    /// # Errors
    /// Câbles d'une matière inconnue.
    pub fn new(plan: Plan, origin: DVec3, along: DVec3) -> Result<Self, String> {
        let along = (along - DVec3::Y * along.y).normalize_or(DVec3::X);
        let across = along.cross(DVec3::Y);
        let mut cable = RopeKind::SteelCable.law(plan.cable, None)?;
        let mut hanger = RopeKind::SteelCable.law(plan.hanger, None)?;
        // Le balancement du pont s'amortit d'un bloc (`Span::blow`).
        (cable.loss, hanger.loss) = (0.0, 0.0);
        let area = plan.deck_mass / STEEL[0];
        let frame = Law {
            mass: 0.0,
            stretch: 0.3 * STEEL[1] * area,
            strength: f64::MAX,
            most: f64::MAX,
            rigid: true,
            sheath: None,
            loss: 0.0,
            ..cable
        };
        let n = plan.bays;
        let half = 0.5 * plan.width;
        // Polygone d'équilibre : la pente du câble change de P/H à chaque suspente.
        let dead = 0.5 * plan.deck_mass * plan.bay;
        let mut drop = vec![0.0; n + 1];
        let mut heavy = vec![0.0; n + 1];
        let mut flat = 1.0;
        for _ in 0..12 {
            let at = |i: usize| plan.tower - drop[i];
            for (i, w) in heavy.iter_mut().enumerate().take(n).skip(1) {
                let sides = [i - 1, i + 1].map(|k| 0.5 * (drop[k] - drop[i]).hypot(plan.bay));
                *w = (dead + cable.mass * (sides[0] + sides[1]) + hanger.mass * at(i)) * G;
            }
            // Poutre sur deux appuis chargée par ces poids : son moment donne la forme du câble.
            let end: f64 = (1..n).map(|i| heavy[i] * (n - i) as f64 / n as f64).sum();
            let (mut shear, mut moment) = (end, 0.0);
            let mut moments = vec![0.0; n + 1];
            for i in 1..=n {
                moment += shear * plan.bay;
                moments[i] = moment;
                shear -= heavy[i];
            }
            let most = moments.iter().copied().fold(0.0, f64::max);
            flat = most / plan.sag;
            for (d, m) in drop.iter_mut().zip(&moments) {
                *d = (m / flat).max(0.0);
            }
        }
        let place = |x: f64, y: f64, z: f64| origin + along * x + DVec3::Y * y + across * z;
        let mut chain = Chain::default();
        chain.laws = vec![cable, hanger, frame];
        for (i, d) in drop.iter().enumerate() {
            let x = i as f64 * plan.bay - 0.5 * plan.span;
            let top = plan.tower - d;
            for (y, z) in [(top, -half), (0.0, -half), (0.0, half), (top, half)] {
                chain.nodes.push(Node::new(place(x, y, z)));
            }
        }
        let id = |i: usize, k: usize| (ROW * i + k) as u32;
        let mut link = |a: u32, b: u32, law: u16, tension: f64| {
            let [p, q] = [a, b].map(|n| chain.nodes[n as usize].at);
            let l = &chain.laws[usize::from(law)];
            chain.segments.push(Segment {
                ends: [a, b],
                law,
                rest: p.distance(q) / (1.0 + tension / l.stretch),
                whole: 1.0,
                tension,
                arc: 1.0,
                taut: true,
            });
        };
        for i in 0..=n {
            if i > 0 {
                let pull = flat * ((drop[i] - drop[i - 1]) / plan.bay).hypot(1.0);
                link(id(i - 1, 0), id(i, 0), CABLE, pull);
                link(id(i - 1, 3), id(i, 3), CABLE, pull);
                link(id(i - 1, 1), id(i, 1), FRAME, 0.0);
                link(id(i - 1, 2), id(i, 2), FRAME, 0.0);
                link(id(i - 1, 1), id(i, 2), FRAME, 0.0);
                link(id(i - 1, 2), id(i, 1), FRAME, 0.0);
            }
            link(id(i, 1), id(i, 2), FRAME, 0.0);
            if i > 0 && i < n {
                let hang = (dead + 0.5 * hanger.mass * (plan.tower - drop[i])) * G;
                link(id(i, 0), id(i, 1), HANGER, hang);
                link(id(i, 3), id(i, 2), HANGER, hang);
            }
        }
        for i in 1..n {
            for k in [1, 2] {
                chain.bends.push(Bend {
                    nodes: [id(i - 1, k), id(i, k), id(i + 1, k)],
                    stiffness: 0.5 * plan.stiffness,
                    lengths: [plan.bay; 2],
                    rest: DVec3::ZERO,
                });
            }
        }
        let weights = |i: usize| if i == 0 || i == n { 0.5 * dead } else { dead };
        let mut pins = Vec::new();
        for i in [0, n] {
            for k in 0..ROW {
                let at = chain.nodes[ROW * i + k].at;
                pins.push(Pin {
                    ends: [Hold::Node(0, id(i, k)), Hold::World(at, DVec3::ZERO)],
                    firmness: if k == 0 || k == 3 { 1e11 } else { ABUTMENT },
                    force: DVec3::ZERO,
                });
            }
        }
        let mut span = Self {
            dead: (0..=n).map(weights).collect(),
            plan,
            chain,
            pins,
            axes: [along, across],
            origin,
        };
        span.carry(&[]);
        Ok(span)
    }

    /// Pose les charges sur les points du tablier : chacune se partage entre les quatre coins de
    /// son panneau.
    pub fn carry(&mut self, loads: &[Load]) {
        let down = self.fallen();
        for (i, dead) in self.dead.iter().enumerate() {
            for k in [1, 2] {
                self.chain.nodes[ROW * i + k].extra = if down { 0.0 } else { *dead };
            }
        }
        if !down {
            for l in loads {
                let x = (l.along + 0.5 * self.plan.span) / self.plan.bay;
                let i = (x.max(0.0) as usize).min(self.plan.bays - 1);
                let t = (x - i as f64).clamp(0.0, 1.0);
                let s = (l.aside / self.plan.width + 0.5).clamp(0.0, 1.0);
                for (row, a) in [(i, 1.0 - t), (i + 1, t)] {
                    for (k, b) in [(1, 1.0 - s), (2, s)] {
                        self.chain.nodes[ROW * row + k].extra += l.mass * a * b;
                    }
                }
            }
        }
        self.chain.renew();
    }

    /// Avance de `h` secondes. Rend `true` si un câble ou une suspente vient de lâcher.
    pub fn step(&mut self, web: &mut Web, h: f64, solids: &[crate::solid::Solid]) -> bool {
        web.clear();
        web.gravity = -DVec3::Y * G;
        web.chains.push(std::mem::take(&mut self.chain));
        web.pins.clone_from(&self.pins);
        if self.fallen_chain(&web.chains[0]) {
            // Le tablier est parti : il ne reste que les attaches des câbles.
            web.pins.retain(
                |p| matches!(p.ends[0], Hold::Node(_, n) if matches!(n as usize % ROW, 0 | 3)),
            );
            web.chains[0].watch(solids, &[], (h, 0.0), [None; 2]);
        }
        let effort = web.step(h, solids, 0.0);
        self.chain = web.chains.pop().unwrap_or_default();
        // Un pas resté loin de l'équilibre donne une forme possible, mais pas des efforts justes.
        effort.rough == 0 && self.chain.wear().is_some()
    }

    fn fallen_chain(&self, chain: &Chain) -> bool {
        chain.segments.first().is_some_and(Segment::cut)
    }

    /// Le tablier est-il tombé ?
    #[must_use]
    pub fn fallen(&self) -> bool {
        self.fallen_chain(&self.chain)
    }

    /// Le tablier tient-il encore ? Un câble porteur coupé, ou trois suspentes de suite d'un même
    /// côté, et il tombe.
    #[must_use]
    pub fn gives_way(&self) -> bool {
        let mut missing = [0, 0];
        for s in &self.chain.segments {
            match s.law {
                CABLE if s.cut() => return true,
                HANGER => {
                    let side = usize::from(s.ends[0] as usize % ROW == 3);
                    missing[side] = if s.cut() { missing[side] + 1 } else { 0 };
                    if missing[side] >= 3 {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// Le tablier se sépare des câbles.
    pub fn drop_deck(&mut self) {
        for s in self.chain.segments.iter_mut().filter(|s| s.law == FRAME) {
            s.whole = 0.0;
        }
        self.chain.bends.clear();
        for n in &mut self.chain.nodes {
            n.fresh = true;
        }
        self.carry(&[]);
    }

    /// Amortissement et vent, pour le pas qui vient. `wind` : vitesse de l'air aux points du
    /// tablier, une par rangée.
    pub fn blow(&mut self, wind: impl Fn(usize) -> DVec3) {
        // Un pont suspendu perd un centième de l'amortissement critique, une passerelle le double.
        let swing = std::f64::consts::PI * (G / (8.0 * self.plan.sag)).sqrt() * 2.0;
        let fade = if self.plan.thickness < 0.3 {
            0.04
        } else {
            0.02
        } * swing;
        let [along, across] = self.axes;
        let deck = 0.5 * self.plan.bay;
        for (i, n) in self.chain.nodes.iter_mut().enumerate() {
            let slow = 0.004 / (n.velocity.length() + 0.004) * 0.5;
            n.load = -n.velocity * (n.mass * (fade + slow));
            let air = wind(i / ROW) - n.velocity;
            let air = air - along * along.dot(air);
            if air == DVec3::ZERO {
                continue;
            }
            let push = 0.5 * 1.204 * air.length() * deck;
            n.load += if matches!(i % ROW, 1 | 2) {
                // Le tablier : traînée de sa tranche, et portance d'une plaque peu inclinée.
                let drag = air * (1.3 * self.plan.thickness * push);
                let side = across.dot(air).abs();
                drag + DVec3::Y * (4.0 * 0.5 * self.plan.width * air.y * side * 0.5 * 1.204 * deck)
            } else {
                air * (1.1 * self.plan.cable * 2.0 * push)
            };
        }
    }

    /// Forme d'équilibre sous les charges posées, sans balancement.
    pub fn rest(&mut self, web: &mut Web) {
        for _ in 0..40 {
            for n in &mut self.chain.nodes {
                (n.velocity, n.fresh, n.load) = (DVec3::ZERO, true, DVec3::ZERO);
            }
            let before: Vec<DVec3> = self.chain.nodes.iter().map(|n| n.at).collect();
            web.clear();
            web.gravity = -DVec3::Y * G;
            web.chains.push(std::mem::take(&mut self.chain));
            web.pins.clone_from(&self.pins);
            web.step(1.0, &[], 0.0);
            self.chain = web.chains.pop().unwrap_or_default();
            let moved = (self.chain.nodes.iter().zip(&before))
                .fold(0.0, |m: f64, (n, b)| m.max(n.at.distance(*b)));
            if moved < 1e-4 {
                break;
            }
        }
    }

    /// Part de la rupture atteinte par le câble ou la suspente le plus chargé (1 : il casse).
    #[must_use]
    pub fn strain(&self) -> f64 {
        self.chain
            .segments
            .iter()
            .filter(|s| s.law != FRAME && !s.cut())
            .map(|s| s.tension / (self.chain.laws[usize::from(s.law)].strength * s.whole))
            .fold(0.0, f64::max)
    }

    /// Descente du point le plus bas du tablier (m).
    #[must_use]
    pub fn dip(&self) -> f64 {
        let deck = self.chain.nodes.iter().enumerate();
        deck.filter(|(i, _)| matches!(i % ROW, 1 | 2))
            .fold(0.0, |m, (_, n)| m.max(self.origin.y - n.at.y))
    }

    /// Place d'un point du monde sur le pont : le long, en travers, et sa hauteur au-dessus du
    /// tablier à cet endroit.
    #[must_use]
    pub fn locate(&self, p: DVec3) -> Option<[f64; 3]> {
        let away = p - self.origin;
        let [along, across] = self.axes.map(|a| a.dot(away));
        let x = (along + 0.5 * self.plan.span) / self.plan.bay;
        if !(0.0..=self.plan.bays as f64).contains(&x) || across.abs() > 0.5 * self.plan.width + 0.3
        {
            return None;
        }
        let i = (x as usize).min(self.plan.bays - 1);
        let t = x - i as f64;
        let y = |i: usize| {
            let [a, b] = [1, 2].map(|k| self.chain.nodes[ROW * i + k].at.y);
            a.lerp(b, (across / self.plan.width + 0.5).clamp(0.0, 1.0))
        };
        Some([
            along,
            across,
            p.y - (y(i) * (1.0 - t) + y(i + 1) * t) - 0.5 * self.plan.thickness,
        ])
    }
}

trait Lerp {
    fn lerp(self, b: Self, t: Self) -> Self;
}

impl Lerp for f64 {
    fn lerp(self, b: Self, t: Self) -> Self {
        self + (b - self) * t
    }
}

/// Ce que porte un pont.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Capacity {
    /// Voitures qui tiennent sur le tablier, en files serrées.
    pub room: usize,
    /// Voitures, serrées à partir du milieu, avec lesquelles il casse ; absent : il n'en tient pas
    /// assez pour le casser.
    pub breaks_at: Option<usize>,
    /// Part de la rupture atteinte à vide, puis plein de voitures (ou juste avant de casser).
    pub strain: [f64; 2],
    /// Descente du tablier dans ce dernier cas (m).
    pub dip: f64,
    /// Masse par voiture (kg) qui le casserait, plein.
    pub heaviest: f64,
}

/// Gabarit d'une voiture : longueur avec l'écart à la suivante, largeur de file (m).
pub const CAR: [f64; 2] = [6.0, 3.0];

/// Places des voitures sur un pont, du milieu vers les bouts.
#[must_use]
pub fn queue(plan: &Plan) -> Vec<[f64; 2]> {
    let lanes = if plan.width < 2.0 {
        0
    } else {
        ((plan.width + 0.2) / CAR[1]).floor().max(1.0) as usize
    };
    let mut out = Vec::new();
    let rows = ((plan.span - CAR[0]) / CAR[0]).floor().max(0.0) as i32 + 1;
    for r in 0..rows {
        let step = f64::from((r + 1) / 2) * if r % 2 == 1 { 1.0 } else { -1.0 };
        for l in 0..lanes {
            let aside = (l as f64 - 0.5 * (lanes as f64 - 1.0)) * plan.width / lanes as f64;
            out.push([step * CAR[0], aside]);
        }
    }
    out.retain(|p| p[0].abs() + 0.5 * CAR[0] - 1.0 <= 0.5 * plan.span);
    out
}

/// Combien de voitures de `mass` kg le pont porte-t-il avant de casser ?
///
/// # Errors
/// Dimensions impossibles.
pub fn capacity(bridge: &SuspensionBridge, mass: f64) -> Result<Capacity, String> {
    let empty = Span::new(plan(bridge)?, DVec3::ZERO, DVec3::X)?;
    let places = queue(&empty.plan);
    let mut web = Web::default();
    let mut test = |count: usize, mass: f64| {
        let mut span = empty.clone();
        // Chaque voiture pose ses deux essieux.
        let loads: Vec<Load> = places[..count]
            .iter()
            .flat_map(|[along, aside]| {
                [-1.3, 1.3].map(|x| Load {
                    along: along + x,
                    aside: *aside,
                    mass: 0.5 * mass,
                })
            })
            .collect();
        span.carry(&loads);
        span.rest(&mut web);
        (span.strain(), span.dip())
    };
    let (vacant, _) = test(0, mass);
    let room = places.len();
    let (full, mut dip) = test(room, mass);
    let mut strain = [vacant, full];
    let mut breaks_at = None;
    if full >= 0.99 && !bridge.unbreakable {
        let (mut holds, mut breaks) = (0, room);
        while breaks - holds > 1 {
            let middle = usize::midpoint(holds, breaks);
            let (s, d) = test(middle, mass);
            if s >= 0.99 {
                breaks = middle;
            } else {
                (holds, strain[1], dip) = (middle, s, d);
            }
        }
        if holds == 0 {
            (strain[1], dip) = test(0, mass);
        }
        breaks_at = Some(breaks);
    }
    let (mut low, mut high) = (0.0, 1e6);
    if room > 0 {
        for _ in 0..24 {
            let m = 0.5 * (low + high);
            if test(room, m).0 >= 0.99 {
                high = m;
            } else {
                low = m;
            }
        }
    }
    Ok(Capacity {
        room,
        breaks_at,
        strain,
        dip,
        heaviest: low,
    })
}
