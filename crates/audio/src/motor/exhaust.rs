//! Échappement en vraies pièces : collecteur, catalyseur, résonateur, silencieux, sortie.
//!
//! L'onde de chaque bouffée avance et recule dans une suite de tuyaux. À chaque changement de
//! section, une part repart en arrière, selon le rapport des impédances ; au bout ouvert, le grave
//! revient à l'envers et l'aigu sort. Les résonances d'un tuyau et l'atténuation d'une chambre
//! (Munjal, *Acoustics of Ducts and Mufflers*) ne sont donc écrites nulle part : elles en
//! découlent, et [`transmission_loss`] et [`pipe_resonances`] les mesurent.

use std::f32::consts::PI;

use glam::Vec4;
use serde::{Deserialize, Serialize};

use super::design::EngineSound;
use super::gas::{Line, hurried};

/// Tuyaux d'une ligne au plus : collecteur, trois pièces et les tubes entre elles.
const MOST: usize = 8;
/// Longueur du pain d'un catalyseur et d'un résonateur (m).
const CATALYST_LENGTH: f32 = 0.13;
/// Part de la section d'un catalyseur où l'onde se détend : le reste est fait de canaux étroits.
const CATALYST_OPEN: f32 = 0.17;
const RESONATOR_LENGTH: f32 = 0.3;
/// Température des gaz (K) du collecteur à la sortie, moteur chaud et chargé.
const TEMPERATURES: [f32; 5] = [950.0, 900.0, 720.0, 600.0, 520.0];
/// Part de l'onde que renvoient les soupapes, presque toujours fermées.
const VALVES: f32 = 0.88;
/// Perte dans un tuyau d'acier (par mètre) : frottement, chaleur et gaz en mouvement.
const LOSS: f32 = 0.045;
/// Part de l'onde grave que renvoie un bout ouvert, sans courant.
const OPEN_END: f32 = 0.97;
/// Perte à chaque raccord, par Mach des gaz.
const FLOW_LOSS: f32 = 1.5;
/// Tuyau le plus court (m).
const SHORTEST: f32 = 0.04;

/// Ligne d'échappement, pièce par pièce. Un volume à 0 retire la pièce.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Exhaust {
    /// Longueur des tubes du collecteur, de la soupape à leur réunion (m).
    pub header_length: f32,
    /// Diamètre d'un tube du collecteur (mm).
    pub header_mm: f32,
    /// Volume du catalyseur (L).
    pub catalyst_l: f32,
    /// Longueur de la ligne, du collecteur à la sortie, silencieux compris (m).
    pub pipe_length: f32,
    /// Diamètre de la ligne (mm).
    pub pipe_mm: f32,
    /// Volume du silencieux central (L).
    pub resonator_l: f32,
    /// Volume du silencieux arrière (L).
    pub muffler_l: f32,
    /// Longueur du silencieux arrière (m).
    pub muffler_length: f32,
    /// Laine dans les silencieux (0 : chambres vides, 1 : remplis) : elle avale l'aigu.
    pub packing: f32,
    /// Sorties : 1, ou 2. Sur un moteur à deux rangées, 2 donne une ligne à chacune.
    pub outlets: u32,
    /// Diamètre d'une sortie (mm).
    pub outlet_mm: f32,
}

impl Default for Exhaust {
    fn default() -> Self {
        Self::suited(&EngineSound::default())
    }
}

fn disc(mm: f32) -> f32 {
    PI * 0.25e-6 * mm * mm
}

fn across(area: f32) -> f32 {
    (area * 4.0e6 / PI).sqrt()
}

impl Exhaust {
    /// Échappement d'usine d'un moteur, d'après sa cylindrée et ses anciens réglages
    /// (`exhaust_length`, `muffler`).
    #[must_use]
    pub fn suited(engine: &EngineSound) -> Self {
        let litres = engine.displacement.max(0.05);
        let each = litres / engine.cylinders.max(1) as f32;
        let quiet = engine.muffler;
        let outlets = if engine.rows() == 2 && (engine.cylinders >= 8 || quiet < 0.4) {
            2
        } else {
            1
        };
        // Pièces cherchées pour sonner comme la page « Forge à sons », à des tailles de vraies pièces :
        // un silencieux trop gros creusait un trou entre 150 et 300 Hz.
        // Neuf centimètres carrés par litre, et plus pour un moteur qui monte haut : il sort plus de
        // gaz par seconde, qu'un tuyau trop étroit étoufferait.
        let revs = (engine.redline_rpm / 7000.0).clamp(1.0, 1.6);
        let pipe_mm = across(8.7e-4 * litres * revs / outlets as f32).round();
        let lines = if outlets == 2 { 2.0 } else { 1.0 };
        let volume = |per_litre: f32| (per_litre * litres / lines * 10.0).round() / 10.0;
        let header_length = 0.15 * engine.exhaust_length.clamp(1.5, 5.0);
        Self {
            header_length,
            header_mm: across(20e-4 * each).round(),
            catalyst_l: if quiet >= 0.2 { volume(0.8) } else { 0.0 },
            pipe_length: (engine.exhaust_length - header_length).max(0.3),
            pipe_mm,
            resonator_l: volume(1.3 * (quiet - 0.5).max(0.0)),
            muffler_l: volume(3.0 * quiet.powf(2.7)),
            muffler_length: (0.5 + 0.03 * litres).min(0.9),
            packing: 0.06 + 0.12 * quiet,
            outlets,
            outlet_mm: pipe_mm,
        }
        .safe()
    }

    /// Mêmes pièces, dimensions ramenées dans leurs limites.
    #[must_use]
    pub fn safe(&self) -> Self {
        let within = |v: f32, low: f32, high: f32| {
            if v.is_finite() {
                v.clamp(low, high)
            } else {
                low
            }
        };
        Self {
            header_length: within(self.header_length, 0.08, 2.0),
            header_mm: within(self.header_mm, 12.0, 150.0),
            catalyst_l: within(self.catalyst_l, 0.0, 60.0),
            pipe_length: within(self.pipe_length, 0.1, 10.0),
            pipe_mm: within(self.pipe_mm, 12.0, 250.0),
            resonator_l: within(self.resonator_l, 0.0, 150.0),
            muffler_l: within(self.muffler_l, 0.0, 300.0),
            muffler_length: within(self.muffler_length, 0.1, 2.0),
            packing: within(self.packing, 0.0, 1.0),
            outlets: self.outlets.clamp(1, 2),
            outlet_mm: within(self.outlet_mm, 12.0, 250.0),
        }
    }

    /// Ce que les pièces retiennent du bruit d'un moteur de `litres` (0 : tuyau libre, vers 1 :
    /// très étouffé).
    #[must_use]
    pub fn quiet(&self, litres: f32) -> f32 {
        let lines = self.outlets as f32;
        let volume = (self.muffler_l + self.resonator_l + 0.5 * self.catalyst_l) * lines;
        let per_litre = volume / litres.max(0.05);
        1.0 - 1.0 / (1.0 + per_litre * (0.6 + 0.8 * self.packing) / 5.0)
    }

    /// Part de la puissance que laisse passer la ligne : des tuyaux étroits et des pièces pleines
    /// retiennent les gaz.
    #[must_use]
    pub fn flow(&self, litres: f32, redline_rpm: f32) -> f32 {
        let lines = self.outlets as f32;
        // Vitesse moyenne des gaz chauds au régime maximal (m/s).
        let volume = litres * 1e-3 * redline_rpm / 120.0 * 2.6;
        let speed = volume / (disc(self.pipe_mm.min(self.outlet_mm)) * lines);
        let parts = 1.0
            + 0.9 * f32::from(self.catalyst_l > 0.0)
            + 0.7 * f32::from(self.resonator_l > 0.0)
            + 1.4 * f32::from(self.muffler_l > 0.0) * (1.2 - 0.7 * self.packing);
        1.0 - (0.014 * parts * (speed / 140.0).powi(2)).min(0.45)
    }

    /// [`Self::sections`] sans les tubes du collecteur.
    pub(super) fn after_header(&self, uneven: f32) -> Vec<Section> {
        let mut all = self.sections(uneven);
        let header = self.safe().header_length * uneven;
        let alone = all.len() < 2;
        match all.first_mut() {
            // Un tuyau de même diamètre continuait le tube.
            Some(first) if first.length > header + 0.01 => first.length -= header,
            Some(_) if !alone => {
                all.remove(0);
            }
            _ => {}
        }
        all
    }

    /// Suite de tuyaux de la ligne d'une rangée, `uneven` fois plus longue que l'autre.
    #[must_use]
    pub fn sections(&self, uneven: f32) -> Vec<Section> {
        let e = self.safe();
        let pipe = disc(e.pipe_mm);
        let [hot, near, middle, far, end] = TEMPERATURES;
        let mut cans = [
            (e.catalyst_l, CATALYST_LENGTH, near, 0.35, 0.8),
            (e.resonator_l, RESONATOR_LENGTH, middle, e.packing, 1.0),
            (e.muffler_l, e.muffler_length, far, e.packing, 1.0),
        ];
        let whole = e.pipe_length * uneven;
        let used: f32 = cans.iter().filter(|c| c.0 > 0.0).map(|c| c.1).sum();
        // Ligne courte : les pièces raccourcissent et grossissent, à volume égal.
        let shrink = (0.7 * whole / used.max(1e-3)).min(1.0);
        for c in &mut cans {
            c.1 *= shrink;
        }
        let rest = whole - used * shrink;
        let mut out = vec![Section {
            length: e.header_length * uneven,
            area: disc(e.header_mm),
            kelvin: hot,
            packing: 0.0,
            pass: 1.0,
        }];
        let mut tube = |length: f32, area: f32, kelvin: f32| {
            match out.last_mut() {
                // Pièce absente : le même tuyau continue.
                Some(last) if last.area == area && last.packing == 0.0 => last.length += length,
                _ => out.push(Section {
                    length,
                    area,
                    kelvin,
                    packing: 0.0,
                    pass: 1.0,
                }),
            }
        };
        let parts = [(0.12, near), (0.34, middle), (0.28, far)];
        let mut made = Vec::new();
        for ((litres, length, kelvin, packing, pass), (share, warm)) in cans.into_iter().zip(parts)
        {
            tube(share * rest, pipe, warm);
            // Une pièce plus étroite que son tuyau n'est que du tuyau.
            let mut area = litres * 1e-3 / length.max(SHORTEST);
            if kelvin == near {
                area = pipe + (area - pipe) * CATALYST_OPEN;
            }
            if litres > 0.0 && area > 1.05 * pipe {
                made.push(Section {
                    length: length.max(SHORTEST),
                    area,
                    kelvin,
                    packing,
                    pass,
                });
                // Empêche le tube suivant de se fondre dans le précédent.
                tube(0.0, -1.0, 0.0);
            }
        }
        tube(0.26 * rest, disc(e.outlet_mm), end);
        let mut cans = made.into_iter();
        out.into_iter()
            .filter_map(|s| if s.area < 0.0 { cans.next() } else { Some(s) })
            .map(|s| Section {
                length: s.length.max(SHORTEST),
                ..s
            })
            .collect()
    }
}

/// Un tuyau.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Section {
    /// Longueur (m).
    pub length: f32,
    /// Section de passage (m²).
    pub area: f32,
    /// Température des gaz (K).
    pub kelvin: f32,
    /// Laine (0 à 1).
    pub packing: f32,
    /// Part de l'onde qui le traverse (canaux d'un catalyseur).
    pub pass: f32,
}

impl Section {
    /// Vitesse du son dans ses gaz (m/s).
    #[must_use]
    pub fn sound_speed(&self) -> f32 {
        20.05 * self.kelvin.sqrt()
    }

    /// Admittance, à un facteur près : S / (ρ c), et ρ c varie comme 1 / √T.
    pub(super) fn admittance(&self) -> f32 {
        self.area * self.kelvin.sqrt()
    }
}

/// Une valeur par tuyau, par groupes de quatre qui se calculent ensemble.
type Tubes = [Vec4; MOST / 4];

/// Une ligne, prête à être calculée échantillon par échantillon.
#[derive(Clone)]
pub struct Duct {
    count: usize,
    /// Ondes de chaque tuyau, dans les deux sens, l'un après l'autre.
    line: Line,
    size: usize,
    write: usize,
    /// Durée du trajet (échantillons), gaz chauds ; celle d'à présent, entière et reste.
    delay: [f32; MOST],
    whole: [usize; MOST],
    part: Tubes,
    /// Perte du trajet, et la même sans courant de gaz.
    gain: Tubes,
    still: Tubes,
    /// Filtre des parois et de la laine.
    wool: Tubes,
    /// Ondes arrivées au bout de chaque tuyau, à l'aller et au retour.
    ahead: Tubes,
    back: Tubes,
    /// Part renvoyée au raccord qui suit chaque tuyau.
    joints: Tubes,
    /// Part renvoyée au départ.
    start: f32,
    /// Bout ouvert : part renvoyée à l'envers, filtre, mémoire. `None` : sans retour.
    open: Option<(f32, f32)>,
    end: f32,
    pascals: bool,
    /// Une bouffée d'un même débit fait la même pression dehors, quels que soient les tubes.
    scale: f32,
}

impl Duct {
    /// Ligne `sections` : la dernière débouche à l'air libre.
    #[must_use]
    pub fn new(sections: &[Section], rate: f32) -> Self {
        Self::ended(sections, rate, true)
    }

    fn ended(sections: &[Section], rate: f32, open: bool) -> Self {
        let sections = &sections[..sections.len().min(MOST)];
        let last = sections.len().saturating_sub(1);
        let zero = [Vec4::ZERO; MOST / 4];
        let scale = match (sections.first(), sections.last()) {
            (Some(a), Some(b)) => b.admittance() / a.admittance(),
            _ => 1.0,
        };
        let mut duct = Self {
            count: sections.len(),
            line: Vec::new(),
            size: 0,
            write: 0,
            delay: [1.0; MOST],
            whole: [1; MOST],
            part: zero,
            gain: zero,
            still: zero,
            wool: zero,
            ahead: zero,
            back: zero,
            joints: zero,
            start: VALVES,
            open: None,
            end: 0.0,
            pascals: false,
            scale,
        };
        for (i, s) in sections.iter().enumerate() {
            let (g, lane) = (i / 4, i % 4);
            let c = s.sound_speed();
            let mut delay = s.length / c * rate;
            if open && i == last {
                // Au-delà de ka = 1, l'onde sort au lieu de revenir.
                let radius = (s.area / PI).sqrt();
                let k = 1.0 - (-c / radius / rate).exp();
                duct.open = Some((OPEN_END, k));
                // L'air qui dépasse du bout l'allonge de 0,61 rayon ; le filtre en fait déjà
                // une part.
                delay += 0.61 * radius / c * rate - 0.5 * (1.0 - k) / k;
            }
            // L'aigu se perd sur les parois et dans les coudes, bien plus dans la laine.
            let high = 9000.0 / (0.3 + s.length) * 0.015_f32.powf(s.packing);
            let wool = 1.0 - (-2.0 * PI * high.min(0.4 * rate) / rate).exp();
            // Le filtre retarde l'onde : le tuyau en est raccourci d'autant.
            duct.delay[i] = (delay - (1.0 - wool) / wool).max(1.0);
            duct.wool[g][lane] = wool;
            duct.still[g][lane] = s.pass * (-LOSS * s.length).exp();
            if let Some(next) = sections.get(i + 1) {
                let (a, b) = (s.admittance(), next.admittance());
                duct.joints[g][lane] = (a - b) / (a + b);
            }
        }
        duct.gain = duct.still;
        // Marge : un moteur froid ralentit l'onde.
        let longest = duct.delay.iter().copied().fold(1.0, f32::max);
        duct.size = ((longest * 1.6) as usize + 4).next_power_of_two();
        duct.line = vec![[Vec4::ZERO; 2]; duct.size * duct.count.div_ceil(4)];
        duct.travel(1.0);
        duct
    }

    /// Durée de chaque trajet, `slower` fois celle des gaz chauds.
    fn travel(&mut self, slower: f32) {
        for i in 0..self.count {
            let delay = (self.delay[i] * slower).clamp(1.0, (self.size - 3) as f32);
            self.whole[i] = delay as usize;
            self.part[i / 4][i % 4] = delay.fract();
        }
    }

    /// Une turbine dans le collecteur retient une part des coups.
    pub fn choke(&mut self, pass: f32) {
        self.gain[0][0] *= pass;
        self.still[0][0] *= pass;
    }

    /// Les ondes sont en pascals : les fortes vont plus vite dans le premier tuyau.
    pub(super) fn in_pascals(mut self) -> Self {
        self.pascals = true;
        self
    }

    /// Température des gaz (1 : moteur chaud) et leur vitesse (en part de celle du son).
    pub fn tune(&mut self, heat: f32, mach: f32) {
        // Le courant arrache des tourbillons à chaque raccord et au bout du tuyau : l'onde y
        // laisse de l'énergie, et les résonances s'amortissent.
        let rub = (-FLOW_LOSS * mach).exp();
        if let Some(tip) = &mut self.open {
            tip.0 = OPEN_END * (1.0 - mach) / (1.0 + mach);
        }
        self.travel(1.0 / heat.clamp(0.45, 1.3).sqrt());
        self.gain = self.still.map(|g| g * rub);
    }

    /// Fait entrer le débit `flow` au départ ; rend celui qui sort.
    #[inline]
    pub fn run(&mut self, flow: f32) -> f32 {
        // Départ : soupapes.
        let back = self.start * self.arrive();
        self.send(flow + back)
    }

    /// Avance d'un pas ; rend l'onde qui revient au départ. [`Self::send`] doit suivre.
    #[inline]
    pub(super) fn arrive(&mut self) -> f32 {
        let mask = self.size - 1;
        for g in 0..self.count.div_ceil(4) {
            let line = &self.line[g * self.size..][..self.size];
            let (mut near, mut far) = ([Vec4::ZERO; 2], [Vec4::ZERO; 2]);
            for k in 0..4 {
                let at = self.write.wrapping_sub(self.whole[4 * g + k]);
                let (a, b) = (&line[at & mask], &line[at.wrapping_sub(1) & mask]);
                (near[0][k], near[1][k]) = (a[0][k], a[1][k]);
                (far[0][k], far[1][k]) = (b[0][k], b[1][k]);
            }
            if g == 0 && self.pascals {
                let delay = hurried(self.whole[0] as f32 + self.part[0].x, self.ahead[0].x);
                let whole = delay as i32;
                let at = self.write.wrapping_sub(whole as usize);
                let (a, b) = (line[at & mask][0].x, line[at.wrapping_sub(1) & mask][0].x);
                near[0].x = a + (b - a) * (delay - whole as f32);
                far[0].x = near[0].x;
            }
            for (k, low) in [&mut self.ahead[g], &mut self.back[g]]
                .into_iter()
                .enumerate()
            {
                let wave = (near[k] + (far[k] - near[k]) * self.part[g]) * self.gain[g];
                *low += (wave - *low) * self.wool[g];
            }
        }
        self.back[0][0]
    }

    /// Fait entrer l'onde `enter` au départ ; rend le débit qui sort.
    #[inline]
    pub(super) fn send(&mut self, enter: f32) -> f32 {
        let place = self.write & (self.size - 1);
        self.write = self.write.wrapping_add(1);
        let Some(last) = self.count.checked_sub(1) else {
            return enter * self.scale;
        };
        // Bout de la ligne.
        let out = self.ahead[last / 4][last % 4];
        let returned = match self.open {
            Some((share, k)) => {
                self.end += (out - self.end) * k;
                -share * self.end
            }
            None => 0.0,
        };
        // Onde qui entre dans chaque tuyau, à l'aller, et celle du tuyau d'avant.
        let mut before = enter;
        for g in 0..=last / 4 {
            let after = self.back.get(g + 1).map_or(0.0, |b| b.x);
            let b = self.back[g];
            let after = Vec4::new(b.y, b.z, b.w, after);
            let extra = self.joints[g] * (self.ahead[g] - after);
            let mut backward = after + extra;
            if g == last / 4 {
                backward[last % 4] = returned;
            }
            let next = self.ahead[g] + extra;
            let forward = Vec4::new(before, next.x, next.y, next.z);
            before = next.w;
            self.line[g * self.size + place] = [forward, backward];
        }
        (out - returned) * self.scale
    }
}

/// Fréquence d'échantillonnage des bancs ci-dessous.
const BENCH: f32 = 48_000.0;

/// Atténuation d'une chambre de volume `litres` et de longueur `length` (m) entre deux tuyaux de
/// `pipe_mm`, sans laine, dans des gaz à `kelvin` : fréquence (Hz), mesure et formule de Munjal,
/// 10 log(1 + ¼ (m − 1/m)² sin² kL), en dB.
#[must_use]
pub fn transmission_loss(
    litres: f32,
    length: f32,
    pipe_mm: f32,
    kelvin: f32,
    hertz: &[f32],
) -> Vec<[f32; 3]> {
    let tube = |length: f32, area: f32| Section {
        length,
        area,
        kelvin,
        packing: 0.0,
        pass: 1.0,
    };
    let (pipe, can) = (disc(pipe_mm), litres * 1e-3 / length);
    let answer = |sections: &[Section]| {
        let mut duct = Duct::ended(sections, BENCH, false);
        // Une seule bouffée, sans retour au départ : l'onde qui sort est celle que passe la
        // pièce.
        duct.start = 0.0;
        let mut out: Vec<f32> = (0..BENCH as usize / 2)
            .map(|i| duct.run(f32::from(u8::from(i == 0))))
            .collect();
        out.truncate(16_384);
        out
    };
    let with = answer(&[tube(0.4, pipe), tube(length, can), tube(0.4, pipe)]);
    let without = answer(&[tube(0.4, pipe), tube(length, pipe), tube(0.4, pipe)]);
    let c = tube(1.0, pipe).sound_speed();
    let ratio = can / pipe;
    hertz
        .iter()
        .map(|&f| {
            let measured = 20.0 * (level_at(&without, f) / level_at(&with, f)).log10();
            let s = (2.0 * PI * f / c * length).sin();
            let law = 10.0 * (1.0 + 0.25 * (ratio - 1.0 / ratio).powi(2) * s * s).log10();
            [f, measured, law]
        })
        .collect()
}

/// Niveau de la fréquence `hz` dans `samples`.
fn level_at(samples: &[f32], hz: f32) -> f32 {
    let w = 2.0 * std::f64::consts::PI * f64::from(hz) / f64::from(BENCH);
    let (mut re, mut im) = (0.0, 0.0);
    for (i, s) in samples.iter().enumerate() {
        let (sin, cos) = (w * i as f64).sin_cos();
        re += f64::from(*s) * cos;
        im += f64::from(*s) * sin;
    }
    (re * re + im * im).sqrt() as f32
}

/// Premières résonances d'un tuyau de `length` m et `pipe_mm`, dans des gaz à `kelvin`, fermé au
/// départ (`closed` : quart d'onde) ou ouvert aux deux bouts (demi-onde) : mesure et calcul (Hz),
/// les bouts ouverts allongeant le tuyau de 0,61 rayon.
#[must_use]
pub fn pipe_resonances(length: f32, pipe_mm: f32, kelvin: f32, closed: bool) -> Vec<[f32; 2]> {
    let section = Section {
        length,
        area: disc(pipe_mm),
        kelvin,
        packing: 0.0,
        pass: 1.0,
    };
    let c = section.sound_speed();
    let tip = 0.61 * pipe_mm * 0.5e-3;
    // Le départ d'un tuyau ouvert aux deux bouts a lui aussi son bout d'air.
    let near = Section {
        length: length + if closed { 0.0 } else { tip },
        ..section
    };
    let mut duct = Duct::new(&[near], BENCH);
    duct.start = if closed { 0.97 } else { -0.97 };
    let samples: Vec<f32> = (0..16_384)
        .map(|i| duct.run(f32::from(u8::from(i == 0))))
        .collect();
    (0..3_u8)
        .map(|n| {
            let n = f32::from(n);
            let wanted = if closed {
                (2.0 * n + 1.0) * c / (4.0 * (length + tip))
            } else {
                (n + 1.0) * c / (2.0 * (length + 2.0 * tip))
            };
            let best = (-120..=120_i16)
                .map(|i| wanted * (1.0 + f32::from(i) * 0.001))
                .map(|f| (f, level_at(&samples, f)))
                .fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
            [best.0, wanted]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_pipe_rings_where_the_law_says() {
        for length in [0.4, 1.0, 2.5] {
            for mm in [38.0, 63.0] {
                for kelvin in [293.0, 800.0] {
                    for closed in [true, false] {
                        for [heard, law] in pipe_resonances(length, mm, kelvin, closed) {
                            let off = (heard / law - 1.0).abs();
                            assert!(off < 0.03, "{length} m {mm} mm {closed} : {heard} {law}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_chamber_holds_back_what_munjal_says() {
        let hertz: Vec<f32> = (1..=60_u8).map(|i| 25.0 * f32::from(i)).collect();
        for (litres, length, mm) in [(5.0, 0.3, 50.0), (12.0, 0.45, 50.0), (20.0, 0.6, 76.0)] {
            for [f, measured, law] in transmission_loss(litres, length, mm, 600.0, &hertz) {
                let gap = (measured - law).abs();
                assert!(
                    gap < 2.0,
                    "{litres} L à {f} Hz : {measured} dB, loi {law} dB"
                );
            }
        }
    }

    #[test]
    fn the_parts_follow_each_other_in_order_and_keep_their_volume() {
        let e = Exhaust {
            catalyst_l: 1.5,
            resonator_l: 4.0,
            muffler_l: 14.0,
            ..Exhaust::default()
        };
        let s = e.sections(1.0);
        assert_eq!(s.len(), 8, "{s:?}");
        let litres = |i: usize| s[i].area * s[i].length * 1000.0;
        assert!((litres(4) - 4.0).abs() < 0.01);
        // Un catalyseur est plein de canaux : l'onde n'y trouve pas tout son volume.
        assert!((0.3..1.2).contains(&litres(2)), "{s:?}");
        assert!((litres(6) - 14.0).abs() < 0.01, "{s:?}");
        let long: f32 = s[1..].iter().map(|s| s.length).sum();
        assert!((long - e.pipe_length).abs() < 0.01, "{long}");
        // Sans rien, il ne reste que le collecteur et son tuyau.
        let free = Exhaust {
            catalyst_l: 0.0,
            resonator_l: 0.0,
            muffler_l: 0.0,
            ..e
        };
        assert_eq!(free.sections(1.0).len(), 2, "{:?}", free.sections(1.0));
        assert!(free.quiet(2.0) < 0.01 && e.quiet(2.0) > 0.5);
        assert!(free.flow(2.0, 6500.0) > e.flow(2.0, 6500.0));
    }

    #[test]
    fn a_duct_calms_down_whatever_its_parts() {
        for (v, length) in [(0.0, 0.1), (300.0, 10.0), (1.0, 0.2)] {
            let e = Exhaust {
                muffler_l: v,
                resonator_l: v,
                catalyst_l: v,
                pipe_length: length,
                ..Exhaust::default()
            }
            .safe();
            for rate in [8000.0, 48_000.0, 192_000.0] {
                let mut duct = Duct::new(&e.sections(1.06), rate);
                duct.tune(0.45, 0.0);
                let mut last = 0.0_f32;
                for i in 0..(rate as usize * 2) {
                    let y = duct.run(f32::from(u8::from(i < 50)));
                    assert!(y.is_finite());
                    if i > rate as usize * 3 / 2 {
                        last = last.max(y.abs());
                    }
                }
                assert!(last < 1e-2, "{v} L, {rate} Hz : {last}");
            }
        }
    }
}
