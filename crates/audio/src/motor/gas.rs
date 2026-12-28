//! Gaz d'un moteur, calculés du cylindre au collecteur.
//!
//! Chaque cylindre comprime son air, brûle son essence et ouvre ses soupapes : sa pression, sa
//! masse de gaz et ce qui passe par les soupapes se calculent à chaque pas. La bouffée n'est donc
//! dessinée nulle part : elle dépend du régime, de la charge, de la cylindrée et de l'onde qui
//! revient du collecteur. Unités SI.
//!
//! Le calcul vient de la page « Forge à sons » (phase 227), allégé : une seule rotation pour tous
//! les cylindres, quatre cylindres à la fois, une loi de sinus approchée au millième.

use std::f32::consts::{PI, TAU};

use glam::Vec4;

use super::design::{EngineSound, MAX_CYLINDERS};
use super::exhaust::Exhaust;
use super::synth::{Noise, Ring};

const ATMOSPHERE: f32 = 101_325.0;
/// Constante de l'air (J/kg/K).
const AIR: f32 = 287.0;
/// Rapport des chaleurs massiques des gaz chauds.
const GAMMA: f32 = 1.33;
/// Gaz du collecteur, moteur chaud (K).
const HOT: f32 = 950.0;
/// Air admis (K).
const COOL: f32 = 310.0;
/// Énergie de l'essence passée aux gaz (J/kg).
const FUEL: f32 = 43e6 * 0.74;
/// Durée de la combustion (degrés).
const BURN: f32 = 90.0;
/// Fermeture de l'admission, et son ouverture (degrés, sur deux tours).
const INTAKE: [f32; 2] = [705.0, 940.0];
/// Force des tourbillons du jet à la soupape : réglée sur un vrai V8 au ralenti.
const JET: f32 = 0.2;
/// Écarts de fabrication d'un cylindre à l'autre : sans eux, un moteur sonne comme un orgue.
const OWN: [f32; 12] = [
    0.6, -1.0, 0.3, 0.9, -0.5, -0.2, 1.0, -0.8, 0.1, 0.7, -0.6, 0.4,
];
/// Résonances du bloc : hauteur (Hz), finesse, force. Larges et serrées, aucune ne chante.
const BLOCK: [(f32, f32, f32); 8] = [
    (430.0, 3.5, 0.5),
    (690.0, 4.0, 0.8),
    (980.0, 4.5, 1.0),
    (1290.0, 5.0, 1.0),
    (1650.0, 5.0, 1.0),
    (2080.0, 5.5, 0.9),
    (2560.0, 5.5, 0.8),
    (3300.0, 6.0, 0.6),
];

/// Une valeur par cylindre, par groupes de quatre qui se calculent ensemble.
type Each = [Vec4; GROUPS];
const GROUPS: usize = MAX_CYLINDERS / 4;

fn four(x: f32) -> Vec4 {
    Vec4::splat(x)
}

/// Ondes de tubes, dans les deux sens : un pas après l'autre, quatre tubes à la fois.
pub(super) type Line = Vec<[Vec4; 2]>;

/// sin(π x) pour `x` de 0 à 1, au millième.
#[inline]
fn arch(x: Vec4) -> Vec4 {
    let y = 4.0 * x * (1.0 - x);
    y * (0.775 + 0.225 * y)
}

/// Résonances du bloc, calculées ensemble : elles reçoivent toutes le même coup.
#[derive(Clone, Copy, Default)]
struct Block {
    g: [Vec4; 2],
    a1: [Vec4; 2],
    a2: [Vec4; 2],
    x: [f32; 2],
    y: [[Vec4; 2]; 2],
}

impl Block {
    fn new(size: f32, rate: f32) -> Self {
        let mut b = Self::default();
        for (i, (hz, q, force)) in BLOCK.into_iter().enumerate() {
            let [g, a1, a2] = Ring::at((hz * size).min(0.4 * rate), q, rate).weights();
            // Une sur deux à l'envers, comme des modes voisins ; l'entrée porte la force.
            let (k, lane) = (i / 4, i % 4);
            b.g[k][lane] = if i % 2 == 1 { -g * force } else { g * force };
            b.a1[k][lane] = a1;
            b.a2[k][lane] = a2;
        }
        b
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let dx = x - self.x[1];
        self.x = [x, self.x[0]];
        for k in 0..2 {
            let [near, far] = self.y[k];
            self.y[k] = [self.g[k] * dx - self.a1[k] * near - self.a2[k] * far, near];
        }
        (self.y[0][0] + self.y[1][0]).element_sum()
    }
}

/// Débit de quatre soupapes d'échappement, bloqué à la vitesse du son (m³/s), et densité du gaz
/// qui passe. `area` : section ouverte ; `pressure`, `density` : dans le cylindre ; `back` : onde
/// qui revient du tube, d'impédance `impedance`.
#[inline]
fn leave(area: Vec4, pressure: Vec4, density: Vec4, back: Vec4, impedance: f32) -> (Vec4, Vec4) {
    let pipe = four(ATMOSPHERE / AIR / HOT);
    let drive = pressure - ATMOSPHERE - 2.0 * back;
    let out = drive.cmpgt(Vec4::ZERO);
    // Le gaz se détend jusqu'à la pression du tuyau : il y prend plus de place.
    let x = (ATMOSPHERE / pressure).min(Vec4::ONE).sqrt();
    let up = Vec4::select(out, density, pipe);
    let down = Vec4::select(out, density * x * x.sqrt(), pipe);
    let thin = 1.0 / down;
    let wide = area * thin;
    let k = 2.0 * wide * wide * up;
    let kz = k * impedance;
    let free = 0.5 * ((kz * kz + 4.0 * drive.abs() * k).sqrt() - kz);
    let most = 0.58 * wide * (GAMMA * pressure.max(four(ATMOSPHERE)) * up).sqrt();
    (free.min(most).copysign(drive), down)
}

/// Trajet de quatre ondes de pression `v` : une surpression va plus vite et rattrape sa base
/// (front raide, son cuivré), une dépression traîne. Rend les pas entiers (dans les bits bas de
/// chaque nombre) et le reste.
#[inline]
fn hurry(delay: Vec4, v: Vec4) -> (Vec4, Vec4) {
    // Ajouter ce nombre arrondit à l'entier, bien moins cher qu'une conversion.
    const ROUND: f32 = 8_388_608.0;
    let s = (0.87 / ATMOSPHERE * v).max(four(-0.12)).min(four(0.35)) * 0.7;
    let delay = (delay / (1.0 + s)).max(Vec4::ONE);
    let whole = delay - 0.5 + ROUND;
    (whole, delay - (whole - ROUND))
}

/// Le trajet d'une seule, en échantillons, dans une ligne d'échappement.
#[inline]
pub(super) fn hurried(delay: f32, v: f32) -> f32 {
    (delay / (1.0 + (0.87 / ATMOSPHERE * v).clamp(-0.12, 0.35))).max(1.0)
}

/// Ce que le conducteur demande, jusqu'à la prochaine mise à jour.
#[derive(Clone, Copy, Default)]
pub(super) struct Demand {
    /// Avance du vilebrequin (degrés par pas).
    pub turn: f32,
    /// Charge (0 à 1).
    pub load: f32,
    /// Pression dans l'admission (Pa).
    manifold: f32,
    /// Ce qui fuit par l'allumage coupé : le frein moteur sort moins fort.
    over: f32,
    /// Part du premier feu d'un diesel, et sa durée (degrés).
    premix: f32,
    quick: f32,
    /// L'allumage est coupé.
    pub cut: bool,
    pub idle: bool,
}

/// Cylindres et tubes du collecteur.
#[derive(Clone)]
pub(super) struct Gas {
    pub count: usize,
    diesel: bool,
    rough: f32,
    dt: f32,
    /// Position du vilebrequin : cosinus et sinus.
    crank: [f32; 2],
    /// Retard de chaque cylindre : cosinus et sinus.
    late: [Each; 2],
    turn: Each,
    volume: Each,
    pressure: Each,
    mass: Each,
    heat: Each,
    premix: Each,
    missed: [bool; MAX_CYLINDERS],
    /// Remplissage de chacun.
    fill: Each,
    bank: [usize; MAX_CYLINDERS],
    /// 1 pour les cylindres qui existent, et pour ceux de la seconde rangée.
    real: Each,
    second: Each,
    dead: f32,
    swept: f32,
    valves: [f32; 2],
    /// Ouverture de l'échappement (degrés), et inverse de sa durée.
    opens: f32,
    closes: f32,
    /// Allumage (degrés).
    spark: f32,
    burning: [f32; BURN as usize + 1],
    /// Tubes du collecteur : ondes dans les deux sens, l'un après l'autre.
    line: Line,
    size: usize,
    at: usize,
    delay: Each,
    whole: [usize; MAX_CYLINDERS],
    part: Each,
    ends: Each,
    starts: Each,
    delays: Each,
    gain: f32,
    wool: f32,
    impedance: f32,
    /// Admittance d'un tube, dans l'unité de [`super::exhaust::Section`].
    admittance: f32,
    jet: [Each; 2],
    jet_k: f32,
    jet_gain: f32,
    pop: [f32; 2],
    bang: [f32; 2],
    fades: [f32; 2],
    leak: f32,
    pub demand: Demand,
    /// Air aspiré à ce pas, 1 : le plus qu'un cylindre demande à plein gaz.
    pub drawn: f32,
    draw_scale: f32,
    /// Bloc : résonances et leurs forces.
    block: Block,
    hit: f32,
}

impl Gas {
    pub(super) fn new(d: &EngineSound, parts: &Exhaust, rate: f32, noise: &mut Noise) -> Self {
        let fires = d.firing();
        let count = fires.len().min(MAX_CYLINDERS);
        let swept = d.displacement / 1000.0 / count.max(1) as f32;
        let bore = (4.0 * swept / PI).cbrt();
        let piston = PI * bore * bore / 4.0;
        let diesel = d.diesel > 0.0;
        let ratio = if diesel { 17.0 } else { 10.5 };
        // Un moteur qui tourne vite a de plus grandes soupapes, ouvertes plus longtemps.
        let quick = ((d.redline_rpm - 6500.0) / 2500.0).clamp(0.0, 1.0);
        let uneven = (d.roughness + 0.5 * d.wear).min(1.0);
        let shared = d.rows() == 2 && parts.outlets < 2;
        let speed = 20.05 * HOT.sqrt();
        let area = PI * 0.25e-6 * parts.header_mm * parts.header_mm;
        let mut gas = Self {
            count,
            diesel,
            rough: (d.roughness + 0.6 * d.wear).min(1.4),
            dt: 1.0 / rate,
            crank: [1.0, 0.0],
            late: [[Vec4::ZERO; GROUPS]; 2],
            // Soupapes fermées : un cylindre qui n'existe pas y reste.
            turn: [four(250.0); GROUPS],
            volume: [four(swept); GROUPS],
            pressure: [four(ATMOSPHERE); GROUPS],
            mass: [four(ATMOSPHERE * swept / AIR / 330.0); GROUPS],
            heat: [four(0.0); GROUPS],
            premix: [four(1.0); GROUPS],
            missed: [false; MAX_CYLINDERS],
            fill: [four(1.0); GROUPS],
            bank: [0; MAX_CYLINDERS],
            real: [Vec4::ZERO; GROUPS],
            second: [Vec4::ZERO; GROUPS],
            dead: swept / (ratio - 1.0),
            swept,
            valves: [piston * (0.15 + 0.06 * quick), piston * 0.2],
            opens: 500.0 - 22.0 * quick,
            closes: 735.0 + 14.0 * quick,
            spark: if diesel { 354.0 } else { 342.0 },
            burning: [0.0; BURN as usize + 1],
            line: Vec::new(),
            size: 0,
            at: 0,
            delay: [four(1.0); GROUPS],
            whole: [1; MAX_CYLINDERS],
            part: [four(0.0); GROUPS],
            ends: [four(0.0); GROUPS],
            starts: [four(0.0); GROUPS],
            delays: [four(1.0); GROUPS],
            gain: (-0.1 * parts.header_length).exp(),
            wool: 0.0,
            impedance: ATMOSPHERE / AIR / HOT * speed / area,
            admittance: area * HOT.sqrt(),
            jet: [[Vec4::ZERO; GROUPS]; 2],
            jet_k: 0.0,
            jet_gain: 0.0,
            pop: [0.0; 2],
            bang: [0.0; 2],
            fades: [0.0; 2],
            leak: 0.0,
            demand: Demand::default(),
            drawn: 0.0,
            draw_scale: 1.0,
            block: Block::default(),
            hit: 0.0,
        };
        // Loi de Wiebe : part de la chaleur dégagée à chaque degré.
        let burnt = |i: usize| {
            let x = i as f32 / BURN;
            if diesel {
                1.0 - (-5.0 * x.powf(1.6)).exp()
            } else {
                1.0 - (-5.0 * (x / 0.62).min(1.0).powi(3)).exp()
            }
        };
        for (i, part) in gas.burning[..BURN as usize].iter_mut().enumerate() {
            *part = (burnt(i + 1) - burnt(i)) / burnt(BURN as usize);
        }
        let mut seen = [0_u8; 2];
        for (i, (angle, bank)) in fires.into_iter().enumerate() {
            let own = OWN[i % OWN.len()];
            let (g, lane) = (i / 4, i % 4);
            let nth = f32::from(seen[bank]);
            seen[bank] += 1;
            let angle = angle + 4.0 * uneven * noise.next();
            gas.late[0][g][lane] = angle.to_radians().cos();
            gas.late[1][g][lane] = angle.to_radians().sin();
            gas.turn[g][lane] = (720.0 - angle).rem_euclid(720.0);
            gas.fill[g][lane] = 1.0 + 0.06 * own + 0.2 * uneven * noise.next();
            // Les tubes d'un collecteur n'ont pas tous la même longueur, surtout en croix.
            let spread = if d.cross_plane { 0.19 } else { 0.095 };
            let place = (nth * 2.6 + i as f32 * 0.7) % 3.0 - 0.9;
            let mut length = parts.header_length
                * (1.0 + spread * place)
                * (1.0 + 0.07 * OWN[(i * 5 + 2) % OWN.len()]);
            if shared && bank == 1 {
                // Une seule ligne : la seconde rangée vient de plus loin.
                length += super::synth::JOIN * speed;
            }
            gas.delay[g][lane] = (length.max(0.06) / speed * rate).max(1.0);
            gas.bank[i] = if shared { 0 } else { bank };
            gas.real[g][lane] = 1.0;
            gas.second[g][lane] = gas.bank[i] as f32;
        }
        for (v, x) in gas.volume.iter_mut().zip(gas.late[0]) {
            *v = gas.dead + swept * (0.5 - 0.5 * x + 0.075 * (1.0 - x * x));
        }
        let longest = (gas.delay.iter()).fold(1.0, |m: f32, d| m.max(d.max_element()));
        // Marge : un moteur froid ralentit l'onde.
        gas.size = ((longest * 1.6) as usize + 4).next_power_of_two();
        gas.line = vec![[Vec4::ZERO; 2]; gas.size * count.div_ceil(4)];
        let low = |hz: f32| 1.0 - (-TAU * hz.min(rate * 0.45) / rate).exp();
        let radius = 0.0005 * parts.header_mm;
        gas.wool = low(9000.0 * (radius / 0.025).sqrt() / parts.header_length.max(0.2));
        // Même souffle à toute fréquence de calcul.
        gas.jet_k = 1.0 - 0.91_f32.powf(48_000.0 / rate);
        gas.jet_gain = JET * (0.09 / gas.jet_k).sqrt();
        gas.fades = [0.0003, 0.0011].map(|t| (-1.0 / (t * rate)).exp());
        gas.draw_scale = 235.0 / (1.6 * ATMOSPHERE / AIR / 330.0 * swept);
        let size = (0.5e-3 / swept).powf(0.13);
        gas.block = Block::new(size, rate);
        gas.hit = 6e-5 * rate / 48_000.0;
        gas.warm(1.0);
        gas
    }

    /// Chaleur des gaz (1 : moteur chaud) : l'onde ralentit quand ils refroidissent.
    pub(super) fn warm(&mut self, heat: f32) {
        let slower = 1.0 / heat.clamp(0.45, 1.3).sqrt();
        for i in 0..self.count {
            let (g, lane) = (i / 4, i % 4);
            let delay = (self.delay[g][lane] * slower).clamp(1.0, (self.size - 3) as f32);
            self.whole[i] = delay as usize;
            self.part[g][lane] = delay.fract();
            self.delays[g][lane] = delay;
        }
    }

    /// Nouveau réglage : régime (tr/min), charge, ralenti, suralimentation (part de l'atmosphère),
    /// durée depuis le précédent (s).
    pub(super) fn ask(&mut self, rpm: f32, load: f32, idle_rpm: f32, boost: f32, secs: f32) {
        // Le vilebrequin garde un rayon de 1.
        let [c, s] = self.crank;
        let fix = 1.5 - 0.5 * (c * c + s * s);
        self.crank = [c * fix, s * fix];
        let near = (1.0 - (rpm - idle_rpm) / 500.0).max(0.0);
        let starting = rpm < 0.5 * idle_rpm;
        let cut = load < 0.03 && rpm > idle_rpm + 700.0;
        let load = load.max(0.1 * near.min(1.0)).max(0.02);
        self.leak += (if cut { 0.22 } else { 0.0 } - self.leak) * (1.0 - (-secs / 0.05).exp());
        let open = (0.28 + 0.72 * load.powf(0.6) + self.leak).min(1.0);
        let vacuum = (rpm / 700.0).min(1.0);
        self.demand = Demand {
            turn: rpm * 6.0 * self.dt,
            load,
            manifold: ATMOSPHERE
                * (1.0 + boost)
                * if self.diesel {
                    1.0
                } else {
                    1.0 - vacuum * (1.0 - open)
                },
            // Réglage à l'oreille : sans lui, le frein moteur sort plus fort que plein gaz.
            over: 1.0 - 2.6 * self.leak,
            premix: if self.diesel {
                0.1 + 0.3 * (1.0 - load).powi(2)
            } else {
                0.0
            },
            quick: (0.0066 * rpm).clamp(3.0, 9.0),
            cut: cut || starting,
            idle: near > 0.0,
        };
    }

    /// Onde la plus forte des collecteurs (Pa).
    #[cfg(test)]
    pub(super) fn strongest(&self) -> f32 {
        (self.line.iter().flatten()).fold(0.0, |m: f32, w| m.max(w.abs().max_element()))
    }

    /// Admittance de tous les tubes d'une rangée.
    pub(super) fn admittance(&self, bank: usize) -> f32 {
        let own = self.bank[..self.count].iter().filter(|b| **b == bank);
        self.admittance * own.count() as f32
    }

    /// Essence qui brûle dans la ligne de la rangée du cylindre `i`.
    pub(super) fn burst(&mut self, i: usize, pascals: f32) {
        let pop = &mut self.pop[self.bank[i]];
        *pop = pop.max(pascals);
    }

    /// Allume le cylindre `i`, avec `share` de son essence.
    fn ignite(&mut self, i: usize, share: f32, noise: &mut Noise) {
        let d = &self.demand;
        let low = 1.0 - d.load;
        let spread = self.rough * (0.12 + 0.5 * low * low);
        let strength = (1.0 + spread * (noise.next() + noise.next())).max(0.1);
        let rich = if self.diesel {
            (0.12 + 0.62 * d.load) * if d.idle { 0.8 } else { 1.0 }
        } else {
            0.92
        };
        let (g, lane) = (i / 4, i % 4);
        self.heat[g][lane] = if d.cut {
            0.0
        } else {
            self.mass[g][lane] / 14.7 * rich * FUEL * strength * self.fill[g][lane] * share
        };
        self.premix[g][lane] = 1.0 + 0.5 * noise.next();
    }

    /// Énergie rendue à ce pas par le cylindre `lane` du groupe `g`, `since` degrés après son
    /// allumage.
    #[inline]
    fn burn(&self, g: usize, lane: usize, since: f32) -> f32 {
        let d = &self.demand;
        let heat = self.heat[g][lane];
        if heat <= 0.0 {
            return 0.0;
        }
        let w = d.premix * self.premix[g][lane];
        let mut burn = self.burning[since as usize] * (1.0 - w);
        if w > 0.0 && since < d.quick {
            burn += w * PI / 2.0 / d.quick * (PI * since / d.quick).sin();
        }
        (GAMMA - 1.0) * heat * burn * d.turn
    }

    /// Mélange du cylindre `i`, s'il n'a pas brûlé : il s'enflamme une fois sur deux dans
    /// l'échappement.
    fn waste(&mut self, i: usize, noise: &mut Noise) {
        if std::mem::take(&mut self.missed[i]) && noise.next() > 0.0 {
            self.burst(i, 9000.0 * (1.0 + 0.5 * noise.next()));
        }
    }

    /// Ondes qui arrivent aux deux bouts des tubes ; rend, pour chaque rangée, la somme de celles
    /// du bout commun.
    #[inline]
    fn arrive(&mut self) -> [f32; 2] {
        let mask = self.size - 1;
        let (mut sum, mut second) = (0.0, 0.0);
        for g in 0..self.count.div_ceil(4) {
            let (whole, part) = hurry(self.delays[g], self.ends[g]);
            let whole = whole.to_array();
            let line = &self.line[g * self.size..][..self.size];
            let (mut ends, mut starts) = ([Vec4::ZERO; 2], [Vec4::ZERO; 2]);
            for k in 0..4 {
                let at = self.at.wrapping_sub(whole[k].to_bits() as usize);
                ends[0][k] = line[at & mask][0][k];
                ends[1][k] = line[at.wrapping_sub(1) & mask][0][k];
                let at = self.at.wrapping_sub(self.whole[4 * g + k]);
                starts[0][k] = line[at & mask][1][k];
                starts[1][k] = line[at.wrapping_sub(1) & mask][1][k];
            }
            let [near, far] = ends;
            let wave = near + (far - near) * part;
            let e = self.ends[g] + (wave * self.gain - self.ends[g]) * self.wool;
            self.ends[g] = e;
            sum += e.element_sum();
            second += e.dot(self.second[g]);
            let [near, far] = starts;
            let wave = near + (far - near) * self.part[g];
            self.starts[g] += (wave * self.gain - self.starts[g]) * self.wool;
        }
        [sum - second, second]
    }

    /// Un pas. `back` : onde qui revient de chaque ligne ; `line` : admittance de son premier
    /// tuyau ; `all` : la même, tubes compris. `share` : essence reçue par le cylindre qui
    /// s'allume. Rend l'onde envoyée dans chaque ligne, et la vibration du bloc.
    #[inline]
    pub(super) fn step(
        &mut self,
        back: [f32; 2],
        line: [f32; 2],
        all: [f32; 2],
        noise: &mut Noise,
        mut share: impl FnMut(usize, &mut Noise) -> f32,
    ) -> ([f32; 2], f32) {
        let d = self.demand;
        let sum = self.arrive();
        let joint: [f32; 2] =
            std::array::from_fn(|b| 2.0 * (sum[b] * self.admittance + line[b] * back[b]) * all[b]);
        // Rotation du vilebrequin : un développement suffit pour deux degrés par pas.
        let w = d.turn * (PI / 180.0);
        let (cos, sin) = (1.0 - w * w * (0.5 - w * w / 24.0), w * (1.0 - w * w / 6.0));
        let [c, s] = self.crank;
        self.crank = [c * cos - s * sin, s * cos + c * sin];
        let [c, s] = self.crank;

        let (mut slam, mut drawn) = (0, 0.0);
        let mut rise = 0.0;
        let long = 1.0 / (self.closes - self.opens);
        let place = self.at & (self.size - 1);
        for g in 0..self.count.div_ceil(4) {
            // Bielle de une fois et deux tiers la course.
            let x = c * self.late[0][g] + s * self.late[1][g];
            let volume = self.dead + self.swept * (0.5 - 0.5 * x + 0.075 * (1.0 - x * x));
            let pressure = self.pressure[g];
            let mut change = -GAMMA * pressure * (volume - self.volume[g]);
            self.volume[g] = volume;
            let before = self.turn[g];
            let turn = before + d.turn * self.real[g];
            let turn = turn - Vec4::select(turn.cmpge(four(720.0)), four(720.0), Vec4::ZERO);
            self.turn[g] = turn;

            let since = turn - self.spark;
            let lit = (since.cmpge(Vec4::ZERO) & since.cmplt(four(BURN))).bitmask();
            if lit != 0 {
                for lane in (0..4).filter(|lane| lit >> lane & 1 != 0) {
                    let i = 4 * g + lane;
                    if before[lane] < self.spark {
                        let share = share(i, noise);
                        self.missed[i] = share <= 0.0;
                        self.ignite(i, share, noise);
                    }
                    change[lane] += self.burn(g, lane, since[lane]);
                }
            }

            // Échappement.
            let te = turn + Vec4::select(turn.cmplt(four(40.0)), four(720.0), Vec4::ZERO);
            let open = te.cmpgt(four(self.opens)) & te.cmplt(four(self.closes));
            let mut enter = self.starts[g];
            if open.any() {
                let l = arch((te - self.opens) * long);
                let area = 0.72 * self.valves[0] * (1.5 * l * l).min(Vec4::ONE);
                let area = Vec4::select(open, area, Vec4::ZERO);
                let mass = self.mass[g];
                let density = (mass / volume).max(four(0.15));
                let (q, down) = leave(area, pressure, density, self.starts[g], self.impedance);
                let most = 0.2 * mass;
                let gone = (q * down * self.dt).max(-most).min(most);
                change -= GAMMA * pressure * gone / density;
                self.mass[g] = mass - gone;
                let [slow, slower] = [self.jet[0][g], self.jet[1][g]];
                let slow = slow + (noise.four() - slow) * self.jet_k;
                let slower = slower + (slow - slower) * self.jet_k;
                (self.jet[0][g], self.jet[1][g]) = (slow, slower);
                enter += self.impedance * d.over * q * (1.0 + slower * self.jet_gain);
                slam += (open & (te + d.turn).cmpge(four(self.closes)))
                    .bitmask()
                    .count_ones();
                let late = (before.cmplt(four(520.0)) & turn.cmpge(four(520.0))).bitmask();
                if late != 0 {
                    for lane in (0..4).filter(|lane| late >> lane & 1 != 0) {
                        self.waste(4 * g + lane, noise);
                    }
                }
            }

            // Admission.
            let ti = turn + Vec4::select(turn.cmplt(four(300.0)), four(720.0), Vec4::ZERO);
            let open = ti.cmpgt(four(INTAKE[0])) & ti.cmplt(four(INTAKE[1]));
            if open.any() {
                let l = arch((ti - INTAKE[0]) * (1.0 / (INTAKE[1] - INTAKE[0])));
                let l = Vec4::select(open, l, Vec4::ZERO);
                let rho = d.manifold * (1.0 / (AIR * COOL));
                let gap = d.manifold - pressure;
                let speed = (gap.abs() * (2.0 / rho) + 25.0).sqrt() - 5.0;
                let q = (0.7 * self.valves[1] * self.dt * l * l * speed).min(0.12 * volume);
                let room = gap.abs() * volume * (0.25 / (GAMMA * AIR * 330.0));
                let come = (q * rho).min(room).copysign(gap);
                self.mass[g] += come;
                change += GAMMA * AIR * COOL * come;
                drawn += come.element_sum();
                slam += (open & (ti + d.turn).cmpge(four(INTAKE[1])))
                    .bitmask()
                    .count_ones();
            }

            let p = (pressure + change / volume).max(four(8000.0));
            rise += (p - pressure).element_sum();
            self.pressure[g] = p;
            self.mass[g] = self.mass[g].max(four(1e-7));

            // Ondes qui partent.
            let out = joint[0] + (joint[1] - joint[0]) * self.second[g] - self.ends[g];
            let real = self.real[g];
            self.line[g * self.size + place] = [enter * real, out * real];
        }
        self.at = self.at.wrapping_add(1);
        self.drawn = drawn * self.draw_scale / d.turn.max(0.05);

        let mut out = [0.0; 2];
        for b in 0..2 {
            out[b] = joint[b] - back[b];
            if self.pop[b] > 50.0 || self.bang[b] > 50.0 {
                self.bang[b] = self.pop[b] + (self.bang[b] - self.pop[b]) * self.fades[0];
                self.pop[b] *= self.fades[1];
                out[b] += self.bang[b] * (1.0 + 0.3 * noise.next());
            }
        }

        // Bloc : la montée de pression et les soupapes font vibrer la fonte.
        let revs = d.turn / self.dt / 36_000.0;
        let hit = rise * self.hit + slam as f32 * 0.22 * revs * (0.6 + 0.4 * noise.next());
        (out, self.block.run(hit))
    }
}
