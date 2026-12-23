//! Réseau d'une scène : appareils et câbles reliés, avancés d'un pas à la fois.
//!
//! Chaque appareil a deux bornes, ou quatre s'il laisse passer le courant ; chaque câble est une
//! résistance entre deux bornes. Les parties sans lien entre elles (îlots) sont résolues à part,
//! et un îlot où plus rien ne change n'est plus calculé du tout.

use std::collections::HashMap;
use std::sync::Arc;

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_ecs::{BulbKind, Cable, Device, Electric, ElectricState, Fault, Pole, Power};
use se_matter::{Conductor, STEFAN_BOLTZMANN};

use crate::laws::{self, CONTACT, EARTH, Guard, MotorLaw, OPEN};
use crate::solver::{Branch, Groups, Network};

/// Température (K) à laquelle la gaine d'un câble en PVC fond et laisse les fils se toucher.
pub const SHEATH_MELTS: f64 = 433.15;
/// Température (K) à laquelle la gaine prend feu (PVC, `se_matter`).
pub const SHEATH_BURNS: f64 = 668.0;
/// Épaisseur (m) de la gaine d'un fil.
const SHEATH: f64 = 0.8e-3;
/// Chaleur massique (J/(kg.K)) et densité (kg/m³) du PVC souple.
const PVC: (f64, f64) = (1000.0, 1200.0);
/// Conductivité thermique (W/(m.K)) du PVC souple.
const PVC_CONDUCTS: f64 = 0.17;
/// Résistance (Ω) entre deux fils qui se touchent.
const SHORT: f64 = 0.02;
/// Écart de température (K) qui fait recalculer la résistance d'un câble.
const DRIFT: f64 = 1.0;
/// Écart relatif de tension en dessous duquel rien n'est recalculé : cent fois plus fin que ce
/// qu'affiche un multimètre.
const SAME: f64 = 1e-5;
/// Convection de l'air calme autour d'un câble (W/(m².K)).
const STILL_AIR: f64 = 8.0;

/// Place d'une borne dans [`Unit::nodes`].
const PLUS: usize = 0;
const MINUS: usize = 1;
const OUT: usize = 2;
const MINUS_OUT: usize = 3;

/// Appareil, ou objet conducteur relié à un câble (`electric` absent).
#[derive(Debug, Clone)]
pub struct Unit {
    pub entity: Entity,
    pub id: u64,
    pub electric: Option<Electric>,
    pub state: ElectricState,
    pub position: Vec3,
    /// Conductance (S) de l'eau entre ses deux bornes.
    pub soaked: f64,
    /// Conductance (S) entre sa borne `+` et la terre : isolant, eau ou quelqu'un.
    pub leak: f64,
    pub fault: Option<Fault>,
    /// Dernière mesure publiée.
    pub power: Power,
    /// État écrit dans l'ECS au dernier passage.
    pub saved: ElectricState,
    nodes: [usize; 4],
    island: usize,
    first: usize,
    running: bool,
    /// Ses branches ne correspondent plus à son état.
    stale: bool,
    /// Il évolue (batterie, moteur, échauffement) ou sa tension vient de changer.
    active: bool,
    /// À mesurer de nouveau.
    fresh: bool,
    /// Le composant `Electric` a changé (fusible fondu…) et doit être écrit.
    pub touched: bool,
}

/// Câble relié.
#[derive(Debug, Clone)]
pub struct Wire {
    pub entity: Entity,
    pub id: u64,
    pub cable: Cable,
    pub metal: Arc<Conductor>,
    pub length: f64,
    pub state: ElectricState,
    /// Conductance (S) entre son fil et la terre, à son second bout.
    pub leak: f64,
    pub power: Power,
    pub saved: ElectricState,
    pub touched: bool,
    /// Échauffement utilisé pour sa résistance.
    priced: f64,
    /// Voir [`Unit`].
    stale: bool,
    active: bool,
    fresh: bool,
    /// Puissance perdue (W), signée par le sens du courant : maintenant, et quand sa chaleur
    /// s'est stabilisée.
    watts: f64,
    settled: f64,
    thermal: WireHeat,
    from: [usize; 2],
    to: [usize; 2],
    pub units: [usize; 2],
    island: usize,
    /// Son rang dans l'îlot.
    rank: usize,
    first: usize,
}

/// Chaleur d'un mètre de câble : le métal chauffe d'abord, sa gaine ensuite. Un court-circuit
/// bref ne chauffe donc que le métal, comme dans la norme CEI 60364.
#[derive(Debug, Clone, Copy)]
struct WireHeat {
    /// Énergie pour chauffer le métal, puis la gaine, d'un kelvin (J/(m.K)).
    core: f64,
    sheath: f64,
    /// Chaleur qui passe du métal au milieu de la gaine (W/(m.K)).
    link: f64,
    /// Surface d'un mètre (m²/m).
    surface: f64,
}

impl WireHeat {
    fn new(cable: &Cable, metal: &Conductor) -> Self {
        use std::f64::consts::PI;
        let section = f64::from(cable.section) * 1e-6;
        // Là où des brins ont cassé, il reste moins de métal à chauffer dans la même gaine.
        let metal_left = section * f64::from(cable.whole());
        let core = (section * 4.0 / PI).sqrt();
        let outer = core + 2.0 * SHEATH;
        let wires = f64::from(cable.wires);
        let sheath = PI / 4.0 * (outer * outer - core * core);
        let thermal = &metal.thermal;
        Self {
            core: wires * metal_left * thermal.density * thermal.specific_heat.value,
            sheath: wires * sheath * PVC.0 * PVC.1,
            link: wires * 2.0 * PI * PVC_CONDUCTS / ((core + outer) / (2.0 * core)).ln(),
            surface: PI * outer * (1.0 + 0.6 * (wires - 1.0)),
        }
    }

    /// Échauffements du métal et de la gaine après `dt` secondes avec `watts` par mètre.
    fn after(&self, [core, sheath]: [f64; 2], watts: f64, dt: f64) -> [f64; 2] {
        // Convection et rayonnement (gaine noire à l'infrarouge, émissivité 0,9), linéarisés.
        let hot = 293.15 + sheath;
        let radiation = 0.9 * STEFAN_BOLTZMANN * (hot * hot + 293.15 * 293.15) * (hot + 293.15);
        let loss = self.surface * (STILL_AIR + radiation);
        // Implicite : stable quel que soit le pas, exact en régime établi.
        let (a, b, g) = (self.core / dt, self.sheath / dt, self.link);
        let (right, next) = (a * core + watts, b * sheath);
        let det = (a + g) * (b + g + loss) - g * g;
        [
            (right * (b + g + loss) + g * next) / det,
            ((a + g) * next + g * right) / det,
        ]
    }
}

#[derive(Debug, Clone, Default)]
struct Island {
    network: Network,
    units: Vec<usize>,
    wires: Vec<usize>,
    /// Bornes de chaque appareil et de chaque câble, serrées : toutes sont relues à chaque
    /// calcul, le reste seulement quand elles ont changé.
    terminals: Vec<Terminals>,
    lines: Vec<Line>,
    /// Appareils dont le courant dépend du reste du circuit.
    bridges: Vec<usize>,
    /// Protections, seules à pouvoir couper.
    guards: Vec<usize>,
    /// À remettre dans le réseau avant de résoudre.
    stale_units: Vec<usize>,
    stale_wires: Vec<usize>,
    /// Ce qui évolue encore, seul avancé à chaque pas.
    active_units: Vec<usize>,
    active_wires: Vec<usize>,
    /// À mesurer de nouveau.
    fresh_units: Vec<usize>,
    fresh_wires: Vec<usize>,
    /// À résoudre.
    dirty: bool,
    /// Quelque chose y évolue encore (batterie, moteur, chaleur).
    busy: bool,
}

/// Bornes d'un appareil et dernière tension qui a compté.
#[derive(Debug, Clone, Copy)]
struct Terminals {
    plus: u32,
    minus: u32,
    volts: f64,
}

/// Fils d'un câble : bornes, conductances et dernière puissance perdue qui a compté.
#[derive(Debug, Clone, Copy)]
struct Line {
    from: [u32; 2],
    to: [u32; 2],
    conductance: [f64; 2],
    watts: f64,
}

impl Line {
    /// Puissance perdue (W), signée par le sens du courant dans le premier fil.
    fn lost(&self, volts: &[f64]) -> f64 {
        let drop = |n: usize| volts[self.from[n] as usize] - volts[self.to[n] as usize];
        let (go, back) = (drop(0), drop(1));
        (self.conductance[0] * go * go + self.conductance[1] * back * back).copysign(go)
    }
}

impl Island {
    /// Les branches de l'appareil `u` ont changé.
    fn renew(&mut self, u: usize, unit: &mut Unit) {
        self.dirty = true;
        if !std::mem::replace(&mut unit.stale, true) {
            self.stale_units.push(u);
        }
        self.stir(u, unit);
    }

    /// L'appareil `u` doit être avancé et mesuré.
    fn stir(&mut self, u: usize, unit: &mut Unit) {
        if !std::mem::replace(&mut unit.active, true) {
            self.active_units.push(u);
        }
        self.show(u, unit);
    }

    fn show(&mut self, u: usize, unit: &mut Unit) {
        if !std::mem::replace(&mut unit.fresh, true) {
            self.fresh_units.push(u);
        }
    }

    /// Les branches du câble `w` ont changé.
    fn renew_wire(&mut self, w: usize, wire: &mut Wire) {
        self.dirty = true;
        if !std::mem::replace(&mut wire.stale, true) {
            self.stale_wires.push(w);
        }
        self.stir_wire(w, wire);
        self.show_wire(w, wire);
    }

    fn stir_wire(&mut self, w: usize, wire: &mut Wire) {
        if !std::mem::replace(&mut wire.active, true) {
            self.active_wires.push(w);
        }
    }

    fn show_wire(&mut self, w: usize, wire: &mut Wire) {
        if !std::mem::replace(&mut wire.fresh, true) {
            self.fresh_wires.push(w);
        }
    }
}

/// `true` : `a` et `b` diffèrent de plus d'une part `share` d'eux-mêmes, ou l'un est inconnu.
fn apart(a: f64, b: f64, share: f64) -> bool {
    let gap = (a - b).abs();
    gap.is_nan() || gap > share * a.abs().max(b.abs()) + 1e-12
}

/// Ce qui vient d'arriver pendant un pas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Un appareil s'est coupé ou a grillé.
    Fault(usize, Fault),
    /// La gaine d'un câble a fondu : ses fils se touchent.
    Melted(usize),
    /// La gaine d'un câble a pris feu.
    Burning(usize),
    /// Un câble a fondu.
    Cut(usize),
}

/// Tous les circuits d'une scène.
#[derive(Debug, Clone, Default)]
pub struct Circuit {
    pub units: Vec<Unit>,
    pub wires: Vec<Wire>,
    pub by_id: HashMap<u64, usize>,
    islands: Vec<Island>,
    /// Électroaimants.
    pub coils: Vec<usize>,
    /// De l'eau ou quelqu'un touche un conducteur.
    pub leaking: bool,
    scratch: Vec<Branch>,
}

/// Câble à relier.
pub struct NewWire {
    pub entity: Entity,
    pub id: u64,
    pub cable: Cable,
    pub metal: Arc<Conductor>,
    pub length: f64,
    pub state: ElectricState,
}

impl Unit {
    /// Appareil pas encore relié.
    #[must_use]
    pub fn new(
        entity: Entity,
        id: u64,
        electric: Option<Electric>,
        state: ElectricState,
        position: Vec3,
    ) -> Self {
        Self {
            entity,
            id,
            electric,
            state,
            position,
            soaked: 0.0,
            leak: OPEN,
            fault: None,
            power: Power::default(),
            saved: state,
            nodes: [0; 4],
            island: 0,
            first: 0,
            running: true,
            stale: false,
            active: false,
            fresh: false,
            touched: false,
        }
    }

    /// Branches de l'appareil, toujours en même nombre et entre les mêmes bornes.
    fn branches(&self, out: &mut Vec<Branch>) {
        let [plus, minus, output, minus_out] = self.nodes;
        let earth = |ohms: f64| Branch::resistor(minus, 0, ohms);
        let open = 1.0 / OPEN;
        let volts = self.state.volts;
        let burnt = self.electric.is_none_or(|e| e.burnt);
        match self.electric.map(|e| e.device) {
            None => {}
            Some(Device::Battery {
                volts,
                watt_hours,
                ohms,
                rechargeable,
                ..
            }) => {
                let inner = ohms.map_or_else(
                    || laws::battery_ohms(volts, watt_hours, rechargeable),
                    f64::from,
                );
                let empty = self.state.charge <= 0.0 && !rechargeable;
                out.push(Branch::source(
                    plus,
                    minus,
                    laws::battery_volts(volts, self.state.charge),
                    if burnt || empty { open } else { inner },
                ));
                out.push(earth(open));
            }
            Some(Device::Generator {
                volts,
                watts,
                on,
                earthed,
            }) => {
                let inner = laws::generator_ohms(volts, watts);
                out.push(Branch::source(
                    plus,
                    minus,
                    f64::from(volts),
                    if on && !burnt { inner } else { open },
                ));
                out.push(earth(if earthed { EARTH } else { open }));
            }
            Some(Device::Motor {
                volts: rated,
                watts,
                rpm,
                load,
                blocked,
            }) => {
                let law = MotorLaw::new(rated, watts, rpm, load, blocked);
                out.push(Branch::source(
                    plus,
                    minus,
                    law.constant * self.state.speed,
                    if burnt { open } else { law.ohms },
                ));
            }
            Some(Device::Socket) => {}
            Some(
                device @ (Device::Switch { .. } | Device::Fuse { .. } | Device::Breaker { .. }),
            ) => {
                let closed = !burnt
                    && !matches!(
                        device,
                        Device::Switch { closed: false } | Device::Breaker { closed: false, .. }
                    );
                let through = |closed: bool| if closed { CONTACT } else { open };
                out.push(Branch::resistor(plus, output, through(closed)));
                // Un disjoncteur coupe aussi le neutre.
                let neutral = closed || !matches!(device, Device::Breaker { .. });
                out.push(Branch::resistor(minus, minus_out, through(neutral)));
            }
            Some(Device::Transformer {
                primary,
                secondary,
                watts,
            }) => {
                let ohms = 0.04 * f64::from(primary).powi(2) / f64::from(watts);
                out.push(Branch::transformer(
                    [plus, minus],
                    [output, minus_out],
                    f64::from(primary) / f64::from(secondary),
                    if burnt { open } else { ohms },
                ));
                out.push(Branch::resistor(minus_out, 0, open));
            }
            Some(device) => {
                let g = if burnt {
                    OPEN
                } else {
                    laws::load_conductance(&device, volts, self.running)
                };
                out.push(Branch::resistor(plus, minus, 1.0 / (g + self.soaked)));
            }
        }
        out.push(Branch::resistor(plus, 0, 1.0 / self.leak.max(OPEN)));
    }

    /// `true` : son courant dépend du reste du circuit, pas seulement de sa tension.
    fn bridges(&self) -> bool {
        self.electric.is_none_or(|e| {
            e.device.has_output()
                || matches!(e.device, Device::Battery { .. } | Device::Generator { .. })
        })
    }

    /// `true` : sa résistance dépend de sa tension.
    fn bends(&self) -> bool {
        self.electric.is_some_and(|e| {
            !e.burnt && matches!(e.device, Device::Lamp { .. } | Device::Appliance { .. })
        })
    }
}

impl Wire {
    fn kelvin(&self) -> f64 {
        293.15 + self.priced
    }

    /// Résistance (Ω) d'un fil : en tout, et par mètre de son endroit le plus chaud.
    fn ohms(&self) -> (f64, f64) {
        let section = f64::from(self.cable.section);
        let whole = f64::from(self.cable.whole());
        if whole >= 1.0 {
            let ohms = self.metal.wire(self.length, section, self.kelvin());
            return (ohms, ohms / self.length);
        }
        let worn = f64::from(Cable::WORN).min(self.length);
        let thin = self.metal.wire(worn, section * whole, self.kelvin());
        // Le reste, plus gros, chauffe moins : en proportion de ce qu'il perd par mètre.
        let rest = (self.metal).wire(self.length - worn, section, 293.15 + self.priced * whole);
        (thin + rest, thin / worn)
    }

    /// Fils `+` et neutre, contact entre les deux au bout, fuite à la terre.
    fn branches(&self, out: &mut Vec<Branch>) {
        let ohms = if self.cable.cut {
            1.0 / OPEN
        } else {
            self.ohms().0
        };
        out.push(Branch::resistor(self.from[0], self.to[0], ohms));
        if self.cable.wires > 1 {
            out.push(Branch::resistor(self.from[1], self.to[1], ohms));
            out.push(Branch::resistor(
                self.to[0],
                self.to[1],
                if self.shorted() { SHORT } else { 1.0 / OPEN },
            ));
        }
        out.push(Branch::resistor(self.to[0], 0, 1.0 / self.leak.max(OPEN)));
    }

    /// Ses deux fils se touchent : gaine fondue.
    #[must_use]
    pub fn shorted(&self) -> bool {
        !self.cable.insulated && !self.cable.cut && self.cable.wires > 1 && self.state.trip > 0.0
    }
}

impl Circuit {
    /// Relie des appareils par des câbles. Un câble vers un appareil absent est ignoré et rendu
    /// avec l'identifiant qui manque.
    #[must_use]
    pub fn new(units: Vec<Unit>, wires: Vec<NewWire>) -> (Self, Vec<(u64, u64)>) {
        let mut circuit = Self {
            by_id: units.iter().enumerate().map(|(i, u)| (u.id, i)).collect(),
            units,
            ..Self::default()
        };
        let mut missing = Vec::new();
        for w in wires {
            let ends = [w.cable.from, w.cable.to].map(|p| {
                let found = circuit.by_id.get(&p.id).copied();
                if found.is_none() {
                    missing.push((w.id, p.id));
                }
                found
            });
            let [Some(a), Some(b)] = ends else { continue };
            circuit.wires.push(Wire {
                entity: w.entity,
                id: w.id,
                thermal: WireHeat::new(&w.cable, &w.metal),
                cable: w.cable,
                metal: w.metal,
                length: w.length,
                priced: w.state.heat,
                state: w.state,
                saved: w.state,
                leak: OPEN,
                power: Power::default(),
                touched: false,
                stale: false,
                active: false,
                fresh: false,
                watts: 0.0,
                settled: f64::NAN,
                from: [0; 2],
                to: [0; 2],
                units: [a, b],
                island: 0,
                rank: 0,
                first: 0,
            });
        }
        circuit.coils = (circuit.units.iter().enumerate())
            .filter(|(_, u)| {
                matches!(
                    u.electric.map(|e| e.device),
                    Some(Device::Electromagnet { .. })
                )
            })
            .map(|(i, _)| i)
            .collect();
        circuit.split();
        (circuit, missing)
    }

    /// Range appareils et câbles par îlots et numérote leurs bornes.
    fn split(&mut self) {
        let mut groups = Groups::new(self.units.len());
        for wire in &self.wires {
            groups.join(wire.units[0], wire.units[1]);
        }
        let mut rank: HashMap<usize, usize> = HashMap::new();
        for (index, unit) in self.units.iter_mut().enumerate() {
            let root = groups.root(index);
            let island = *rank.entry(root).or_insert_with(|| {
                self.islands.push(Island {
                    dirty: true,
                    ..Island::default()
                });
                self.islands.len() - 1
            });
            unit.island = island;
            self.islands[island].units.push(index);
        }
        for (index, wire) in self.wires.iter_mut().enumerate() {
            wire.island = self.units[wire.units[0]].island;
            self.islands[wire.island].wires.push(index);
        }
        for i in 0..self.islands.len() {
            let mut next = 1; // 0 : la terre.
            let mut branches = Vec::new();
            for &u in &self.islands[i].units {
                let unit = &mut self.units[u];
                let passes = unit.electric.is_some_and(|e| e.device.has_output());
                unit.nodes = if passes {
                    [next, next + 1, next + 2, next + 3]
                } else {
                    [next, next + 1, next, next + 1]
                };
                next += if passes { 4 } else { 2 };
                unit.first = branches.len();
                unit.branches(&mut branches);
            }
            for &w in &self.islands[i].wires {
                let ends = |plug: se_ecs::Plug, unit: usize| {
                    let n = self.units[unit].nodes;
                    match plug.pole {
                        Pole::Plus => [n[PLUS], n[MINUS]],
                        Pole::Minus => [n[MINUS], n[PLUS]],
                        Pole::Out => [n[OUT], n[MINUS_OUT]],
                    }
                };
                let wire = &self.wires[w];
                let (from, to) = (
                    ends(wire.cable.from, wire.units[0]),
                    ends(wire.cable.to, wire.units[1]),
                );
                let wire = &mut self.wires[w];
                (wire.from, wire.to) = (from, to);
                wire.first = branches.len();
                wire.branches(&mut branches);
            }
            let island = &mut self.islands[i];
            island.network = Network::new(next, branches, Some(0));
            for u in island.units.clone() {
                let unit = &mut self.units[u];
                if unit
                    .electric
                    .is_some_and(|e| Guard::of(&e.device).is_some())
                {
                    island.guards.push(u);
                }
                if unit.bridges() {
                    island.bridges.push(u);
                }
                island.terminals.push(Terminals {
                    plus: unit.nodes[PLUS] as u32,
                    minus: unit.nodes[MINUS] as u32,
                    volts: f64::NAN,
                });
                island.renew(u, unit);
            }
            for w in island.wires.clone() {
                let wire = &mut self.wires[w];
                wire.rank = island.lines.len();
                island.lines.push(Line {
                    from: wire.from.map(|n| n as u32),
                    to: wire.to.map(|n| n as u32),
                    conductance: [0.0; 2],
                    watts: f64::NAN,
                });
                island.renew_wire(w, wire);
            }
        }
    }

    /// Tension (V) entre la borne `+` d'un appareil et la terre.
    #[must_use]
    pub fn to_earth(&self, unit: usize) -> f64 {
        let u = &self.units[unit];
        self.islands[u.island].network.volts[u.nodes[PLUS]]
    }

    /// Tension (V) entre le fil d'un câble et la terre, à son second bout.
    #[must_use]
    pub fn wire_to_earth(&self, wire: usize) -> f64 {
        let w = &self.wires[wire];
        self.islands[w.island].network.volts[w.to[0]]
    }

    /// Signale qu'un appareil a changé : son îlot sera recalculé.
    pub fn wake_unit(&mut self, unit: usize) {
        let u = &mut self.units[unit];
        self.islands[u.island].renew(unit, u);
    }

    /// Signale qu'un câble a changé.
    pub fn wake_wire(&mut self, wire: usize) {
        let w = &mut self.wires[wire];
        self.islands[w.island].renew_wire(wire, w);
    }

    /// Tend un cordon sur `distance` mètres : use et casse ses brins, un par appel. `true` : il
    /// en reste à casser.
    pub fn pull(&mut self, w: usize, distance: f64) -> bool {
        /// Tremblement qui n'est pas un changement de sens.
        const GATE: f64 = 1e-3;
        let wire = &mut self.wires[w];
        if !wire.cable.breakable() {
            return false;
        }
        let now = laws::stretch(distance, wire.length);
        let state = &mut wire.state;
        let rising = state.pull >= state.turn;
        if (rising && now >= state.pull) || (!rising && now <= state.pull) {
            state.pull = now;
        } else if (now - state.pull).abs() > GATE {
            if rising {
                state.fatigue += laws::wear(state.pull - state.turn);
            }
            state.turn = state.pull;
            state.pull = now;
        }
        let broken = laws::broken_strands(wire.cable.strands, now, state.fatigue);
        if broken <= wire.cable.broken {
            return false;
        }
        wire.cable.broken += 1;
        wire.cable.cut = wire.cable.broken >= wire.cable.strands;
        wire.touched = true;
        let more = broken > wire.cable.broken;
        self.refit(w);
        more
    }

    /// Reprend un câble dont les brins, la gaine ou la coupure ont changé.
    pub fn refit(&mut self, w: usize) {
        let wire = &mut self.wires[w];
        wire.thermal = WireHeat::new(&wire.cable, &wire.metal);
        self.wake_wire(w);
    }

    /// Îlot d'un câble.
    #[must_use]
    pub fn island_of(&self, w: usize) -> usize {
        self.wires[w].island
    }

    /// Appareils du même îlot que `unit`.
    #[must_use]
    pub fn neighbours(&self, unit: usize) -> &[usize] {
        &self.islands[self.units[unit].island].units
    }

    /// Nombre d'îlots où quelque chose évolue.
    #[must_use]
    pub fn active(&self) -> usize {
        self.islands.iter().filter(|i| i.dirty || i.busy).count()
    }

    /// Avance tous les circuits de `dt` secondes. Rend les îlots recalculés dans `moved`.
    pub fn step(&mut self, dt: f64, moved: &mut Vec<usize>) -> Vec<Event> {
        let mut events = Vec::new();
        for index in 0..self.islands.len() {
            if !self.islands[index].dirty && !self.islands[index].busy {
                continue;
            }
            // Sorti de la liste le temps du calcul : ses appareils restent modifiables.
            let mut island = std::mem::take(&mut self.islands[index]);
            self.advance(&mut island, dt, &mut events);
            self.islands[index] = island;
            moved.push(index);
        }
        events
    }

    /// Appareils et câbles d'un îlot.
    #[must_use]
    pub fn members(&self, island: usize) -> (&[usize], &[usize]) {
        let i = &self.islands[island];
        (&i.units, &i.wires)
    }

    /// Appareils et câbles à mesurer de nouveau dans un îlot, dans l'ordre ; la liste repart à
    /// zéro.
    pub fn fresh(&mut self, island: usize) -> (Vec<usize>, Vec<usize>) {
        let i = &mut self.islands[island];
        let mut units = std::mem::take(&mut i.fresh_units);
        let mut wires = std::mem::take(&mut i.fresh_wires);
        units.sort_unstable();
        wires.sort_unstable();
        for &u in &units {
            self.units[u].fresh = false;
        }
        for &w in &wires {
            self.wires[w].fresh = false;
        }
        (units, wires)
    }

    fn advance(&mut self, island: &mut Island, dt: f64, events: &mut Vec<Event>) {
        /// Coupures de suite dans un même pas.
        const MOST: usize = 24;
        let mut left = dt;
        for _ in 0..MOST {
            if island.dirty {
                self.solve(island);
                island.dirty = false;
            }
            // Le premier qui coupe soulage les autres : on s'arrête à son instant.
            let first = island
                .guards
                .iter()
                .filter_map(|&u| self.trips(island, u).map(|(t, fault)| (t, u, fault)))
                .filter(|(t, ..)| *t <= left)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let span = first.map_or(left, |(t, ..)| t);
            let before = events.len();
            self.integrate(island, span, span >= dt, events);
            left -= span;
            if let Some((_, unit, fault)) = first {
                self.cut(unit, fault);
                island.renew(unit, &mut self.units[unit]);
                events.push(Event::Fault(unit, fault));
            } else if events.len() == before {
                break;
            }
            // Une coupure pendant le pas compte dès maintenant, même sans temps restant.
            if left <= 0.0 && !island.dirty {
                break;
            }
        }
        if island.dirty {
            self.solve(island);
            // Reste à recalculer au prochain pas si la chaleur a changé une résistance.
            island.dirty = false;
            island.busy = true;
        }
    }

    /// Résout l'îlot, en ajustant les appareils dont la résistance dépend de la tension.
    fn solve(&mut self, island: &mut Island) {
        const TRIES: usize = 24;
        self.price(island);
        // Appareils dont la tension a changé.
        let mut hit: Vec<usize> = Vec::new();
        for attempt in 0..TRIES {
            island.network.solve();
            let mut worst: f64 = 0.0;
            for rank in 0..island.units.len() {
                let t = &mut island.terminals[rank];
                let volts = &island.network.volts;
                let volts = volts[t.plus as usize] - volts[t.minus as usize];
                if !apart(volts, t.volts, SAME) {
                    continue;
                }
                t.volts = volts;
                let u = island.units[rank];
                let unit = &mut self.units[u];
                let gap = (volts - unit.state.volts).abs() / volts.abs().max(1e-3);
                unit.state.volts = volts;
                hit.push(u);
                if unit.bends() && gap > SAME {
                    worst = worst.max(gap);
                    let device = unit.electric.map(|e| e.device);
                    let g =
                        device.map_or(OPEN, |d| laws::load_conductance(&d, volts, unit.running));
                    // Éteint faute de tension, il ne se rallume pas pendant ce calcul.
                    if g <= OPEN && attempt > 0 {
                        unit.running = false;
                    }
                    let [plus, minus, ..] = unit.nodes;
                    let branch = Branch::resistor(plus, minus, 1.0 / (g + unit.soaked));
                    island.network.set(unit.first, branch);
                }
            }
            if worst < SAME {
                break;
            }
        }
        hit.sort_unstable();
        hit.dedup();
        for u in hit {
            let unit = &mut self.units[u];
            island.stir(u, unit);
            if let Some(
                Device::Lamp {
                    volts: rated,
                    kind: BulbKind::Led,
                    ..
                }
                | Device::Appliance { volts: rated, .. },
            ) = unit.electric.map(|e| e.device)
            {
                let least = if unit.running { 0.7 } else { 0.85 };
                let running = unit.state.volts.abs() >= least * f64::from(rated);
                if running != unit.running {
                    unit.running = running;
                    // Sa nouvelle résistance comptera au prochain calcul.
                    let dirty = island.dirty;
                    island.renew(u, unit);
                    island.dirty = dirty;
                }
            }
        }
        for i in 0..island.bridges.len() {
            let u = island.bridges[i];
            island.stir(u, &mut self.units[u]);
        }
        for rank in 0..island.wires.len() {
            let line = &mut island.lines[rank];
            let watts = line.lost(&island.network.volts);
            if !apart(watts, line.watts, 2.0 * SAME) {
                continue;
            }
            line.watts = watts;
            let w = island.wires[rank];
            let wire = &mut self.wires[w];
            wire.watts = watts;
            island.show_wire(w, wire);
            if apart(watts, wire.settled, 1e-3) {
                island.stir_wire(w, wire);
            }
        }
    }

    /// Remet dans le réseau la valeur des branches qui ont changé.
    fn price(&mut self, island: &mut Island) {
        let mut list = std::mem::take(&mut self.scratch);
        let mut stale = std::mem::take(&mut island.stale_units);
        for u in stale.drain(..) {
            let unit = &mut self.units[u];
            unit.stale = false;
            // Son courant change même si sa tension ne bouge pas.
            if !std::mem::replace(&mut unit.fresh, true) {
                island.fresh_units.push(u);
            }
            list.clear();
            unit.branches(&mut list);
            for (nth, branch) in list.iter().enumerate() {
                island.network.set(unit.first + nth, *branch);
            }
        }
        island.stale_units = stale;
        let mut stale = std::mem::take(&mut island.stale_wires);
        for w in stale.drain(..) {
            let wire = &mut self.wires[w];
            wire.stale = false;
            wire.priced = wire.state.heat;
            list.clear();
            wire.branches(&mut list);
            for (nth, branch) in list.iter().enumerate() {
                island.network.set(wire.first + nth, *branch);
            }
            let line = &mut island.lines[wire.rank];
            for (nth, conductance) in line.conductance.iter_mut().enumerate() {
                if nth < usize::from(wire.cable.wires.min(2)) {
                    *conductance = list[nth].conductance;
                }
            }
            line.watts = f64::NAN;
        }
        island.stale_wires = stale;
        self.scratch = list;
    }

    /// Courant (A) dans la branche `nth` d'un appareil.
    fn amps(&self, island: &Island, unit: usize, nth: usize) -> f64 {
        island.network.branches()[self.units[unit].first + nth].amps(&island.network.volts)
    }

    /// Dans combien de temps cet appareil coupe, et pourquoi.
    fn trips(&self, island: &Island, u: usize) -> Option<(f64, Fault)> {
        let unit = &self.units[u];
        let electric = unit.electric.filter(|e| !e.burnt)?;
        match electric.device {
            Device::Generator { on: false, .. } | Device::Breaker { closed: false, .. } => None,
            Device::Breaker {
                differential: Some(most),
                ..
            } if (self.amps(island, u, 0) + self.amps(island, u, 1)).abs() * 1000.0
                > f64::from(most) =>
            {
                Some((0.03, Fault::Leak))
            }
            device => {
                let delay = Guard::of(&device)?.delay(unit.state.trip, self.amps(island, u, 0));
                delay.is_finite().then_some((delay, Fault::Overload))
            }
        }
    }

    /// Coupe un appareil : il faut le remplacer (fusible) ou le réarmer.
    pub fn cut(&mut self, u: usize, fault: Fault) {
        let unit = &mut self.units[u];
        unit.fault = Some(fault);
        unit.touched = true;
        unit.state.trip = 0.0;
        let Some(electric) = &mut unit.electric else {
            return;
        };
        match &mut electric.device {
            Device::Breaker { closed, .. } if fault != Fault::Burnt => *closed = false,
            Device::Generator { on, .. } if fault != Fault::Burnt => *on = false,
            _ => electric.burnt = true,
        }
    }

    /// Fait avancer charges, vitesses et chaleurs pendant `dt` secondes à courant constant.
    fn integrate(&mut self, island: &mut Island, dt: f64, whole: bool, events: &mut Vec<Event>) {
        let mut units = std::mem::take(&mut island.active_units);
        units.sort_unstable();
        // Un pas coupé en deux est trop court pour juger que rien ne bouge plus.
        units.retain(|&u| {
            let active = self.integrate_unit(island, u, dt, events) || !whole;
            self.units[u].active = active;
            active
        });
        // Une coupure a pu en ajouter.
        units.append(&mut island.active_units);
        island.active_units = units;
        let mut wires = std::mem::take(&mut island.active_wires);
        wires.sort_unstable();
        wires.retain(|&w| {
            let active = self.integrate_wire(island, w, dt, events) || !whole;
            let wire = &mut self.wires[w];
            wire.active = active;
            if !active {
                wire.settled = wire.watts;
            }
            active
        });
        wires.append(&mut island.active_wires);
        island.active_wires = wires;
        island.busy = !(island.active_units.is_empty() && island.active_wires.is_empty());
    }

    /// Avance un appareil. `false` : plus rien n'y évolue.
    fn integrate_unit(
        &mut self,
        island: &mut Island,
        u: usize,
        dt: f64,
        events: &mut Vec<Event>,
    ) -> bool {
        let mut busy = false;
        let mut dirty = false;
        let unit = &self.units[u];
        let Some(electric) = unit.electric.filter(|e| !e.burnt) else {
            return false;
        };
        let volts = unit.state.volts;
        let mut state = unit.state;
        let mut burnt = false;
        match electric.device {
            Device::Battery {
                volts: rated,
                watt_hours,
                rechargeable,
                ..
            } => {
                // Courant fourni par la borne positive.
                let given = -self.amps(island, u, 0);
                if given.abs() > 1e-9 {
                    let hours = f64::from(watt_hours) * 3600.0 / f64::from(rated);
                    let change = if given > 0.0 {
                        -given * dt / hours
                    } else if rechargeable {
                        -0.9 * given * dt / hours
                    } else {
                        0.0
                    };
                    let charge = (state.charge + change).clamp(0.0, 1.0);
                    let step = 2e-3;
                    dirty |= (charge / step).ceil() != (state.charge / step).ceil();
                    busy |= charge != state.charge;
                    state.charge = charge;
                }
            }
            Device::Generator { .. } | Device::Fuse { .. } | Device::Breaker { .. } => {
                if let Some(guard) = Guard::of(&electric.device) {
                    let amps = self.amps(island, u, 0);
                    let trip = guard.warm(state.trip, amps, dt);
                    busy |= (trip - state.trip).abs() > 1e-4 * dt;
                    state.trip = trip;
                }
            }
            Device::Motor {
                volts: rated,
                watts,
                rpm,
                load,
                blocked,
            } => {
                let law = MotorLaw::new(rated, watts, rpm, load, blocked);
                let speed = law.turn(state.speed, volts, dt);
                if (speed - state.speed).abs() > 1e-4 * law.speed {
                    dirty = true;
                    busy = true;
                    state.speed = speed;
                }
                let nominal = f64::from(watts) / f64::from(rated);
                let losses = (self.amps(island, u, 0) / nominal).powi(2);
                let heat = laws::winding_heat(state.heat, losses, dt);
                busy |= (heat - state.heat).abs() > 1e-3 * dt;
                state.heat = heat;
                burnt = heat > laws::WINDING;
            }
            Device::Lamp {
                volts: rated,
                kind: BulbKind::Filament,
                ..
            } => {
                let wear = laws::filament_wear(volts, rated);
                // Une lampe à sa tension s'use en 1000 h : rien à suivre à cette échelle.
                if wear > 1e-6 {
                    state.trip += wear * dt;
                    busy = true;
                    burnt = state.trip >= 1.0;
                }
            }
            Device::Lamp { volts: rated, .. } | Device::Appliance { volts: rated, .. } => {
                burnt = volts.abs() > 1.5 * f64::from(rated);
            }
            Device::Electromagnet {
                volts: rated,
                watts,
                ..
            }
            | Device::Heater {
                volts: rated,
                watts,
            } => {
                let amps = self.amps(island, u, 0);
                let losses = amps * volts / f64::from(watts);
                // Un radiateur supporte mieux la chaleur qu'un bobinage.
                let cool = if matches!(electric.device, Device::Heater { .. }) {
                    0.5
                } else {
                    1.0
                };
                let heat = laws::winding_heat(state.heat, losses * cool, dt);
                busy |= (heat - state.heat).abs() > 1e-3 * dt;
                state.heat = heat;
                burnt = heat > laws::WINDING || volts.abs() > 3.0 * f64::from(rated);
            }
            _ => {}
        }
        self.units[u].state = state;
        if burnt {
            self.cut(u, Fault::Burnt);
            events.push(Event::Fault(u, Fault::Burnt));
            dirty = true;
        }
        // Encore dans la liste : il n'y est pas ajouté une seconde fois.
        if dirty {
            island.renew(u, &mut self.units[u]);
        } else {
            let unit = &mut self.units[u];
            let drains = busy && matches!(electric.device, Device::Battery { .. });
            if drains || whole_degrees(unit.state.heat) != unit.power.celsius {
                island.show(u, unit);
            }
        }
        busy || dirty
    }

    /// Avance la chaleur d'un câble. `false` : elle est stable.
    fn integrate_wire(
        &mut self,
        island: &mut Island,
        w: usize,
        dt: f64,
        events: &mut Vec<Event>,
    ) -> bool {
        let mut busy = false;
        let mut dirty = false;
        let wire = &mut self.wires[w];
        // Un fil coupé ne chauffe plus, mais il refroidit encore.
        let cut = wire.cable.cut;
        let watts = if cut { 0.0 } else { wire.watts.abs() };
        let known = [wire.state.heat, wire.state.sheath];
        if dt <= 0.0 || (watts <= 1e-9 && known.iter().all(|h| *h < 1e-3)) {
            return false;
        }
        let per_meter = if wire.cable.whole() < 1.0 && !cut {
            let (all, hottest) = wire.ohms();
            hottest / all
        } else {
            1.0 / wire.length
        };
        let [heat, sheath] = wire.thermal.after(known, watts * per_meter, dt);
        busy |= (heat - known[0]).abs().max((sheath - known[1]).abs()) > 1e-3 * dt;
        wire.state.sheath = sheath;
        let before = 293.15 + wire.state.heat;
        wire.state.heat = heat;
        let now = 293.15 + heat;
        dirty |= !cut && (heat - wire.priced).abs() > DRIFT;
        if wire.cable.insulated && now >= SHEATH_MELTS {
            wire.cable.insulated = false;
            wire.state.trip = 1.0;
            wire.touched = true;
            events.push(Event::Melted(w));
            dirty = true;
        }
        if before < SHEATH_BURNS && now >= SHEATH_BURNS {
            events.push(Event::Burning(w));
        }
        if !cut && wire.metal.thermal.melting.is_some_and(|m| now >= m) {
            wire.cable.cut = true;
            wire.touched = true;
            events.push(Event::Cut(w));
            dirty = true;
        }
        let wire = &mut self.wires[w];
        if dirty {
            island.renew_wire(w, wire);
        } else if whole_degrees(wire.state.heat) != wire.power.celsius {
            island.show_wire(w, wire);
        }
        busy || dirty
    }

    /// Mesures d'un appareil, arrondies à ce qu'affiche un multimètre.
    #[must_use]
    pub fn measure(&self, u: usize) -> Power {
        let unit = &self.units[u];
        let network = &self.islands[unit.island].network;
        let amps_of = |nth: usize| network.branches()[unit.first + nth].amps(&network.volts);
        let volts = unit.state.volts;
        let mut power = Power {
            celsius: whole_degrees(unit.state.heat),
            fault: unit.fault,
            ..Power::default()
        };
        let Some(electric) = unit.electric else {
            // Objet conducteur : sa tension par rapport à la terre.
            power.volts = digits(network.volts[unit.nodes[PLUS]]);
            return power;
        };
        let live = volts.abs() > 1e-3;
        let (volts, amps, level) = match electric.device {
            Device::Socket => (volts, 0.0, f64::from(u8::from(live))),
            Device::Battery { .. } => (volts, amps_of(0), unit.state.charge),
            Device::Generator {
                volts: v, watts, ..
            } => (
                volts,
                amps_of(0),
                (-amps_of(0) * f64::from(v) / f64::from(watts)).max(0.0),
            ),
            Device::Switch { .. } | Device::Fuse { .. } | Device::Breaker { .. } => {
                let out = network.volts[unit.nodes[OUT]] - network.volts[unit.nodes[MINUS_OUT]];
                (out, amps_of(0), f64::from(u8::from(out.abs() > 1e-3)))
            }
            Device::Transformer {
                primary, secondary, ..
            } => {
                let out = network.volts[unit.nodes[OUT]] - network.volts[unit.nodes[MINUS_OUT]];
                let ratio = f64::from(primary) / f64::from(secondary);
                (out, amps_of(0) * ratio, (out / f64::from(secondary)).abs())
            }
            Device::Motor {
                volts: v,
                watts,
                rpm,
                load,
                blocked,
            } => {
                let law = MotorLaw::new(v, watts, rpm, load, blocked);
                (volts, amps_of(0), unit.state.speed / law.speed)
            }
            Device::Lamp { volts: v, kind, .. } => {
                let on = unit.running && !electric.burnt && live;
                let light = if electric.burnt {
                    0.0
                } else {
                    laws::lamp_light(volts, v, kind, on)
                };
                (volts, amps_of(0), light)
            }
            Device::Appliance { .. } => {
                let on = unit.running && !electric.burnt && live;
                (volts, amps_of(0), f64::from(u8::from(on)))
            }
            Device::Heater { volts: v, .. } | Device::Electromagnet { volts: v, .. } => {
                (volts, amps_of(0), (volts / f64::from(v)).powi(2))
            }
            Device::Resistor { .. } => (volts, amps_of(0), f64::from(u8::from(live))),
        };
        power.volts = digits(volts);
        power.amps = digits(amps);
        let passes = electric.device.has_output();
        power.watts = if passes { 0.0 } else { digits(volts * amps) };
        power.level = digits(level);
        if matches!(electric.device, Device::Battery { .. }) && unit.state.charge <= 0.0 {
            power.fault = power.fault.or(Some(Fault::Empty));
        }
        if electric.burnt && power.fault.is_none() {
            power.fault = Some(Fault::Burnt);
        }
        power
    }

    /// Mesures d'un câble.
    #[must_use]
    pub fn measure_wire(&self, w: usize) -> Power {
        let wire = &self.wires[w];
        let network = &self.islands[wire.island].network;
        let mut volts = 0.0;
        let mut watts = 0.0;
        let mut amps = 0.0_f64;
        for nth in 0..usize::from(wire.cable.wires.min(2)) {
            let branch = &network.branches()[wire.first + nth];
            let i = branch.amps(&network.volts);
            volts += branch.volts(&network.volts).abs();
            watts += i * i / branch.conductance;
            if i.abs() > amps.abs() {
                amps = i;
            }
        }
        Power {
            volts: digits(if wire.cable.cut { 0.0 } else { volts }),
            amps: digits(amps),
            watts: digits(watts),
            level: 0.0,
            celsius: whole_degrees(wire.state.heat),
            fault: if wire.cable.cut {
                Some(Fault::Cut)
            } else if wire.shorted() {
                Some(Fault::ShortCircuit)
            } else {
                None
            },
        }
    }
}

/// Quatre chiffres utiles, et zéro sous le microvolt.
fn digits(value: f64) -> f32 {
    if value.abs() < 1e-6 || !value.is_finite() {
        return 0.0;
    }
    let scale = 10f64.powi(3 - value.abs().log10().floor() as i32);
    ((value * scale).round() / scale) as f32
}

/// Température affichée (°C, au degré) pour cet échauffement.
fn whole_degrees(heat: f64) -> f32 {
    (20.0 + heat).round() as f32
}
