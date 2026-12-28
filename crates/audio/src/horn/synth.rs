//! Calcul d'un avertisseur, échantillon par échantillon. Unités SI : mètre, seconde, kilogramme,
//! pascal ; le résultat est la pression à un mètre.
//!
//! Le modèle électrique (bobine, noyau, membrane, contact) suit l'article FIAMM
//! <https://core.ac.uk/download/201724596.pdf>. Le timbre des escargots et des sirènes de navire a
//! été réglé sur les harmoniques mesurées de vrais avertisseurs (voir `docs/decisions.md`).

use std::f64::consts::{PI, TAU};

use glam::Vec4;

use super::design::{Horn, HornKind, HornNote, MAX_NOTES};

/// Fréquence du calcul (Hz) : les pavillons sont découpés en tranches d'un échantillon.
pub(crate) const RATE: f64 = 48_000.0;
const DT: f64 = 1.0 / RATE;
/// Masse volumique de l'air (kg/m³), vitesse du son (m/s), pression de l'air (Pa).
const AIR: f64 = 1.2;
const SPEED: f64 = 343.0;
const ATMOSPHERE: f64 = 101_325.0;

/// Hasard reproductible, de −1 à 1.
#[derive(Clone)]
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0.cast_signed()) / 2_147_483_648.0
    }
}

/// Une résonance de hauteur `hz` et de finesse `q`.
#[derive(Clone)]
struct Ring {
    a1: f64,
    a2: f64,
    g: f64,
    y: [f64; 2],
    x: [f64; 2],
}

impl Ring {
    fn new(hz: f64, q: f64) -> Self {
        let w = TAU * hz * DT;
        let r = (-w / (2.0 * q)).exp();
        Self {
            a1: 2.0 * r * w.cos(),
            a2: -r * r,
            g: (1.0 - r * r) * 0.5,
            y: [0.0; 2],
            x: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.g * (x - self.x[1]) + self.a1 * self.y[0] + self.a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Pas de calcul avant de ramener les ondes au début de leur mémoire.
const ROOM: usize = 512;

/// Pavillon : tranches dont la section change, l'onde se partage à chaque changement. Au bout,
/// les graves repartent en arrière et les aigus sortent.
///
/// Une onde met un ou deux pas à traverser une tranche. À deux pas, les échantillons pairs et
/// impairs ne se rencontrent jamais dans le pavillon : chacun a ses ondes et n'avance qu'à son tour,
/// le calcul coûte moitié moins.
#[derive(Clone)]
struct Flare {
    waves: Vec<Waves>,
    /// Les ondes dont c'est le tour.
    turn: usize,
    /// Tranches moins une.
    last: usize,
    /// Partage de l'onde à chaque changement de section, complété par des zéros.
    split: Vec<[f32; 4]>,
    /// Impédance de la gorge.
    z: f64,
    /// Ce qui reste d'une onde après un aller dans le pavillon.
    loss: f64,
    mouth: Mouth,
}

/// Bouche d'un pavillon : elle renvoie les graves et laisse sortir les aigus.
#[derive(Clone)]
struct Mouth {
    /// Inverse de l'impédance de la bouche.
    open: f64,
    k: f64,
    y: f64,
    u: f64,
}

/// Part des graves renvoyée par la bouche.
const RETURNED: f64 = 0.985;

impl Mouth {
    /// Pression à un mètre, et onde renvoyée, quand l'onde `out` arrive à la bouche.
    fn run(&mut self, out: f64) -> (f64, f64) {
        self.y += (out - self.y) * self.k;
        let back = -RETURNED * self.y;
        let u = (out - back) * self.open;
        let heard = AIR / (4.0 * PI) * (u - self.u) * RATE;
        self.u = u;
        (heard, back)
    }
}

/// Ondes d'un pavillon dans les deux sens, une valeur par tranche.
///
/// Une onde avance d'une tranche à chaque tour : c'est l'origine des tranches qui se déplace dans
/// la mémoire, et chaque valeur se met à jour sur place. Le processeur en traite plusieurs à la
/// fois.
#[derive(Clone)]
struct Waves {
    /// La tranche `i` est en `ROOM - step + i`.
    forward: Vec<f32>,
    /// La tranche `i` est en `step + i`.
    backward: Vec<f32>,
    step: usize,
}

impl Waves {
    fn new(count: usize) -> Self {
        Self {
            forward: vec![0.0; count + ROOM + 4],
            backward: vec![0.0; count + ROOM + 4],
            step: 0,
        }
    }

    /// Onde qui arrive à la bouche, `last` tranches plus loin que la gorge.
    fn front(&mut self, last: usize) -> f32 {
        if self.step == ROOM {
            self.forward.copy_within(..=last, ROOM);
            self.backward.copy_within(ROOM..=ROOM + last, 0);
            self.step = 0;
        }
        self.forward[ROOM - self.step + last]
    }

    /// Avance d'une tranche, avec ce qui entre à la gorge et ce que renvoie la bouche, `last`
    /// tranches plus loin.
    fn advance(&mut self, split: &[[f32; 4]], last: usize, input: f32, back: f32) {
        let (forward, _) = self.forward[ROOM - self.step..].as_chunks_mut::<4>();
        let (backward, _) = self.backward[self.step + 1..].as_chunks_mut::<4>();
        for ((x, y), split) in forward.iter_mut().zip(backward).zip(split) {
            let (a, b) = (Vec4::from_array(*x), Vec4::from_array(*y));
            let d = Vec4::from_array(*split) * (a - b);
            *x = (a + d).to_array();
            *y = (b + d).to_array();
        }
        self.step += 1;
        self.forward[ROOM - self.step] = input;
        self.backward[self.step + last] = back;
    }
}

impl Flare {
    fn new(length: f64, throat: f64, mouth: f64, cone: bool, span: usize) -> Self {
        let steps = ((length / SPEED * RATE).round() as usize).max(6) - 1;
        let count = (steps as f64 / span as f64).round() as usize + 1;
        let radius = |i: usize| {
            let t = (i as f64 + 0.5) / count as f64;
            if cone {
                throat + (mouth - throat) * t
            } else {
                throat * (mouth / throat).powf(t)
            }
        };
        let mut split = vec![[0.0; 4]; (count - 1).div_ceil(4)];
        for i in 0..count - 1 {
            let (a, b) = (radius(i).powi(2), radius(i + 1).powi(2));
            split[i / 4][i % 4] = ((a - b) / (a + b)) as f32;
        }
        let cutoff = (0.55 * SPEED / (TAU * mouth) * 1.6).min(0.45 * RATE);
        Self {
            waves: vec![Waves::new(count); span],
            turn: 0,
            last: count - 1,
            split,
            z: AIR * SPEED / (PI * throat * throat),
            loss: (-0.12 * length).exp(),
            mouth: Mouth {
                open: PI * mouth * mouth / (AIR * SPEED),
                k: 1.0 - (-TAU * cutoff * DT).exp(),
                y: 0.0,
                u: 0.0,
            },
        }
    }

    /// Onde qui revient à la gorge.
    fn back(&self) -> f32 {
        let waves = &self.waves[self.turn];
        waves.backward[waves.step]
    }

    /// Onde qui arrive à la bouche, avant les pertes du trajet.
    fn front(&mut self) -> f32 {
        self.waves[self.turn].front(self.last)
    }

    /// Fait entrer `input` à la gorge et `back` à la bouche ; passe à l'échantillon suivant.
    fn advance(&mut self, input: f32, back: f32) {
        self.waves[self.turn].advance(&self.split, self.last, input, back);
        self.turn = (self.turn + 1) % self.waves.len();
    }

    /// Fait entrer l'onde `input` à la gorge ; rend la pression à un mètre de la bouche.
    fn run(&mut self, input: f64) -> f64 {
        let out = f64::from(self.front()) * self.loss;
        let (heard, back) = self.mouth.run(out);
        self.advance(input as f32, (back * self.loss) as f32);
        heard
    }
}

/// Finesse de la membrane d'un escargot, et part de sa vibration dans le pavillon : réglées sur
/// deux vrais avertisseurs mesurés.
const PLATE_Q: f64 = 5.0;
const PLATE_PUSH: f64 = -2.5;

/// Ce que pousse la membrane d'un avertisseur électrique.
#[derive(Clone)]
enum Front {
    Shell { flare: Flare, plate: [Ring; 2] },
    Disc([Ring; 3]),
}

/// Bobine, noyau, membrane et contact qui se coupe tout seul.
#[derive(Clone)]
struct Electric {
    volts: f64,
    stiffness: f64,
    damping: f64,
    front: Front,
    noise: Noise,
    /// Endroit où le contact s'ouvre, un peu différent à chaque coup.
    opens: f64,
    was_open: bool,
    x: f64,
    v: f64,
    amps: f64,
    chamber: f64,
}

/// Masse du noyau et de la membrane (kg).
const CORE: f64 = 0.058;
/// Volume de la chambre d'un escargot (m³).
const CHAMBER: f64 = 6e-6;

impl Electric {
    fn new(horn: &Horn, note: HornNote, stiffness: Option<f64>) -> Self {
        let hz = f64::from(note.hz);
        let stiffness = stiffness.unwrap_or(CORE * (TAU * hz).powi(2) * 0.7);
        let front = if horn.kind == HornKind::Disque {
            let (f, q) = (f64::from(horn.disc_hz), f64::from(horn.disc_ring));
            Front::Disc([
                Ring::new(f, q),
                Ring::new(f * 1.52, q * 0.8),
                Ring::new(f * 2.27, q * 0.6),
            ])
        } else {
            // La membrane d'une note plus haute est plus petite : elle vibre plus haut.
            let plate = 1300.0 * (hz / 420.0).max(0.7);
            Front::Shell {
                flare: Flare::new(note.length.into(), 0.0075, note.mouth.into(), false, 1),
                plate: [Ring::new(plate, PLATE_Q), Ring::new(plate * 1.83, PLATE_Q)],
            }
        };
        Self {
            volts: horn.voltage.into(),
            stiffness,
            damping: 0.035 * (stiffness * CORE).sqrt(),
            front,
            noise: Noise(900 + note.hz as u32),
            opens: 1.0,
            was_open: false,
            x: 0.0,
            v: 0.0,
            amps: 0.0,
            chamber: 0.0,
        }
    }

    fn step(&mut self, held: bool) -> f64 {
        const OVER: u32 = 2;
        const COIL: f64 = 1.05e-6;
        let dt = DT / f64::from(OVER);
        // Surface utile de la membrane.
        let area = PI * 0.035 * 0.035 * 0.45;
        let shell = matches!(self.front, Front::Shell { .. });
        let (contact, stop) = if shell {
            (1.8e-4, 3e-4)
        } else {
            (2e-4, 4.6e-4)
        };
        let volts = if held { self.volts } else { 0.0 };
        let mut push = 0.0;
        for _ in 0..OVER {
            let gap = (6.5e-4 - self.x).max(5e-5);
            let near = 1.0 / gap;
            // Inverse de l'inductance de la bobine.
            let coil = gap / (2.0 * COIL);
            let open = self.x > contact * self.opens || !held;
            let ohms = if open { 91.1 } else { 1.1 };
            if open && !self.was_open {
                self.opens = 1.0 + 0.035 * self.noise.next();
            }
            self.was_open = open;
            self.amps =
                (self.amps + dt * volts * coil) / (1.0 + dt * (ohms * coil + self.v * near));
            self.amps = self.amps.max(0.0);
            let spring = if self.x > 0.0 { 1.0 } else { 0.8 };
            let mut force = COIL * (self.amps * near).powi(2)
                - self.stiffness * self.x * spring
                - self.damping * self.v;
            // Le noyau tape contre la bobine.
            if self.x > stop {
                force -= 2.2e7 * (self.x - stop) + 45.0 * self.v;
            }
            if shell {
                force -= self.chamber * area;
            }
            let a = force * (1.0 / CORE);
            self.v += a * dt;
            self.x += self.v * dt;
            push += a;
            if shell {
                self.chamber += AIR * SPEED * SPEED / CHAMBER * area * self.v * dt;
            }
        }
        push /= f64::from(OVER);
        match &mut self.front {
            Front::Shell { flare, plate } => {
                let back = f64::from(flare.back());
                // De la chambre à la gorge, pas implicite : sinon le calcul s'emballe.
                let q = AIR * SPEED * SPEED / CHAMBER / flare.z * DT;
                self.chamber = (self.chamber + q * 2.0 * back) / (1.0 + q);
                let plate = plate[0].run(push) + 0.2 * plate[1].run(push);
                flare.run(self.chamber - back + plate * PLATE_PUSH) * 1.3
            }
            Front::Disc([a, b, c]) => {
                let ring = a.run(push) * 2.6 + b.run(push) * 1.1 + c.run(push) * 0.5;
                // Deux fois plus : le disque est plaqué, tout part vers l'avant.
                AIR / (4.0 * PI) * (area * 2.8 * push + 0.0078 * ring) * 2.0
            }
        }
    }
}

/// Pas par tranche des pavillons à air : plus longs que ceux d'une voiture, ils y perdent moins d'un
/// décibel par tiers d'octave.
const AIR_SPAN: usize = 2;

/// Notes à air comprimé calculées ensemble, par groupes de quatre.
///
/// L'air décolle chaque membrane de son siège et passe par la fente ; l'onde du pavillon la commande
/// en retour.
#[derive(Clone)]
struct Air {
    groups: Vec<Four>,
    flares: Vec<Flare>,
    /// Ouverture de la valve, commune à toutes les notes, et le temps qu'elle prend (s).
    open: f64,
    rise: f64,
    /// Souffle de chaque note.
    noise: Vec<Noise>,
}

/// Quatre membranes, une par voie ; une voie sans note reste muette.
#[derive(Clone, Copy, Default)]
struct Four {
    /// Impédance de la gorge.
    z: Vec4,
    /// Tour de la fente (m), sur la racine de la masse volumique de l'air.
    slit: Vec4,
    pressure: Vec4,
    /// 1,4 pas sur le volume de la chambre, pas sur la masse.
    supple: Vec4,
    light: Vec4,
    inlet: Vec4,
    /// Surface côté chambre, surface côté gorge.
    faces: [Vec4; 2],
    /// Force d'un débit sur la membrane, côté gorge.
    gate: Vec4,
    stiffness: Vec4,
    damping: Vec4,
    /// Course à faire avant de quitter le siège.
    rest: Vec4,
    x: Vec4,
    v: Vec4,
    chamber: Vec4,
    flow: Vec4,
    /// Pendant un échantillon : deux fois l'onde qui revient, air disponible, débit cumulé.
    back: Vec4,
    supply: Vec4,
    total: Vec4,
    /// Pertes d'un aller dans le pavillon, puis les quatre bouches (voir [`Mouth`]).
    loss: Vec4,
    open: Vec4,
    k: Vec4,
    y: Vec4,
    u: Vec4,
    hiss: Vec4,
}

impl Four {
    /// Un pas de calcul de `dt` secondes.
    #[inline]
    fn step(&mut self, dt: f32) {
        let s = Vec4::splat;
        // Chaque ligne attend la précédente : ce qui ne dépend pas du débit se calcule d'abord.
        let missing = self.supply - self.chamber;
        let coming = self.inlet
            * (missing.abs() * (2.0 / (AIR as f32 * 3.0)))
                .sqrt()
                .copysign(missing);
        let swell = (s(ATMOSPHERE as f32) + self.chamber) * self.supple;
        let seat = Vec4::select(
            self.x.cmplt(Vec4::ZERO),
            -2e6 * self.x - 40.0 * self.v,
            Vec4::ZERO,
        );
        let own = seat + self.back * self.faces[1]
            - self.stiffness * (self.x + self.rest)
            - self.damping * self.v;
        // Ce qui passe par la fente (Bernoulli) contre ce que le pavillon accepte.
        let drive = 4.0 * (self.chamber - self.back).max(Vec4::ZERO);
        let slit = self.slit * self.x.max(Vec4::ZERO);
        let q = slit * slit;
        let qz = q * self.z;
        let u = 0.5 * ((qz * qz + q * drive).sqrt() - qz);
        self.flow += (u - self.flow) * 0.31;
        let u = self.flow;
        self.total += u;
        self.chamber = (self.chamber + swell * (coming - u)).max(Vec4::ZERO);
        let push = self.chamber * self.faces[0] + u * self.gate;
        self.v += (own + push) * self.light;
        self.x += self.v * dt;
    }
}

/// Une valeur par voie, sans passer par la mémoire : la relire d'un bloc ferait attendre.
#[inline]
fn four(lane: impl FnMut(usize) -> f32) -> Vec4 {
    Vec4::from_array(std::array::from_fn(lane))
}

impl Air {
    /// Pas de calcul par échantillon.
    const OVER: u32 = 2;

    fn new(horn: &Horn, notes: &[(HornNote, Option<f64>)]) -> Self {
        let a = &horn.air;
        let (mass, throat) = (f64::from(a.mass), f64::from(a.throat));
        let dt = DT / f64::from(Self::OVER);
        let pressure = f64::from(a.pressure) * 1e5;
        let back = PI * (f64::from(a.membrane).powi(2) - throat * throat) * 0.5;
        let mut groups = vec![Four::default(); notes.len().div_ceil(4)];
        let mut flares = Vec::new();
        for (i, (note, known)) in notes.iter().enumerate() {
            let stiffness = air_stiffness(horn, *note, *known);
            let flare = Flare::new(
                note.length.into(),
                throat,
                note.mouth.into(),
                false,
                AIR_SPAN,
            );
            let g = &mut groups[i / 4];
            let [front, gate] = &mut g.faces;
            for (lane, value) in [
                (&mut g.z, flare.z),
                (&mut g.slit, TAU * throat * 0.75 / AIR.sqrt()),
                (&mut g.pressure, pressure),
                (&mut g.supple, 1.4 * dt / f64::from(a.cavity)),
                (&mut g.light, dt / mass),
                (&mut g.inlet, a.inlet.into()),
                (front, back),
                (gate, PI * throat * throat),
                (&mut g.gate, PI * throat * throat * flare.z),
                (&mut g.stiffness, stiffness),
                (&mut g.damping, 0.05 * (stiffness * mass).sqrt()),
                (&mut g.loss, flare.loss),
                (&mut g.open, flare.mouth.open * AIR / (4.0 * PI) * RATE),
                (&mut g.k, flare.mouth.k),
                (&mut g.rest, f64::from(a.seat) * pressure * back / stiffness),
            ] {
                lane[i % 4] = value as f32;
            }
            flares.push(flare);
        }
        Self {
            groups,
            flares,
            open: 0.0,
            rise: a.rise.into(),
            noise: notes
                .iter()
                .map(|(note, _)| Noise(77 + note.hz as u32))
                .collect(),
        }
    }

    /// Pression à un mètre de chaque note, à l'échantillon suivant.
    fn step(&mut self, held: bool, out: &mut [f64]) {
        let dt = (DT / f64::from(Self::OVER)) as f32;
        let (target, time) = if held { (1.0, self.rise) } else { (0.0, 0.012) };
        self.open += (target - self.open) * DT / (4.0 * time);
        for (g, flares) in self.groups.iter_mut().zip(self.flares.chunks(4)) {
            g.back = 2.0 * four(|i| flares.get(i).map_or(0.0, Flare::back));
            g.supply = g.pressure * self.open as f32;
            g.total = Vec4::ZERO;
        }
        // Un pas de tous les groupes, puis le suivant : le processeur les mène de front.
        for _ in 0..Self::OVER {
            for g in &mut self.groups {
                g.step(dt);
            }
        }
        let notes = self.flares.chunks_mut(4).zip(self.noise.chunks_mut(4));
        for ((g, (flares, noise)), out) in self.groups.iter_mut().zip(notes).zip(out.chunks_mut(4))
        {
            let puff = four(|i| noise.get_mut(i).map_or(0.0, |n| n.next() as f32));
            let front = four(|i| flares.get_mut(i).map_or(0.0, Flare::front));
            g.hiss += (puff - g.hiss) * 0.2;
            let mean = g.total * (1.0 / Self::OVER as f32);
            let input = 0.5 * g.back + g.z * mean * (1.0 + 0.012 * g.hiss);
            let front = front * g.loss;
            g.y += (front - g.y) * g.k;
            let back = -(RETURNED as f32) * g.y;
            let u = (front - back) * g.open;
            let heard = u - g.u;
            g.u = u;
            let back = back * g.loss;
            let (input, back, heard) = (input.to_array(), back.to_array(), heard.to_array());
            for (i, (flare, out)) in flares.iter_mut().zip(out).enumerate() {
                flare.advance(input[i], back[i]);
                *out = heard[i].into();
            }
        }
    }
}

/// Raideur de la membrane d'une note à air : celle qu'on a trouvée, ou un premier essai.
fn air_stiffness(horn: &Horn, note: HornNote, known: Option<f64>) -> f64 {
    known.unwrap_or(f64::from(horn.air.mass) * (TAU * f64::from(note.hz) * 1.35).powi(2))
}

/// Roue dentée lancée par un petit moteur : chaque dent frappe la membrane.
#[derive(Clone)]
struct Toothed {
    flare: Flare,
    teeth: f64,
    rings: [Ring; 3],
    noise: Noise,
    speed: f64,
    phase: f64,
    hard: f64,
    slip: f64,
}

impl Toothed {
    fn new(note: HornNote) -> Self {
        Self {
            flare: Flare::new(note.length.into(), 0.011, note.mouth.into(), true, 1),
            teeth: note.hz.into(),
            rings: [
                Ring::new(520.0, 1.6),
                Ring::new(1220.0, 5.0),
                Ring::new(2600.0, 1.8),
            ],
            noise: Noise(31),
            speed: 0.0,
            phase: 0.0,
            hard: 1.0,
            slip: 0.0,
        }
    }

    fn step(&mut self, held: bool) -> f64 {
        let (target, time) = if held { (1.0, 0.06) } else { (0.0, 0.3) };
        self.speed += (target - self.speed) * DT / time;
        let hz = self.teeth * self.speed;
        self.phase += hz * (1.0 + self.slip) * DT;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            // Les dents ne sont pas toutes pareilles.
            self.hard = 1.0 + 0.18 * self.noise.next();
            self.slip = 0.012 * self.noise.next();
        }
        let t = self.phase / (0.11 * (0.4 + self.speed)).max(0.02);
        let hit = if t < 1.0 && hz > 18.0 {
            (PI * t).sin().powi(2) * self.speed.powf(1.5) * self.hard
        } else {
            0.0
        };
        let [a, b, c] = &mut self.rings;
        let v = a.run(hit) * 1.3 + b.run(hit) + c.run(hit) * 0.8;
        self.flare.run(f64::from(self.flare.back()) + v * 5200.0)
    }
}

/// Les notes d'un avertisseur.
#[derive(Clone)]
enum Tones {
    Electric(Vec<Electric>),
    Air(Air),
    Toothed(Vec<Toothed>),
}

impl Tones {
    /// Une raideur absente est devinée.
    fn new(horn: &Horn, notes: &[(HornNote, Option<f64>)]) -> Self {
        match horn.kind {
            HornKind::Escargot | HornKind::Disque => Self::Electric(
                notes
                    .iter()
                    .map(|(note, stiffness)| Electric::new(horn, *note, *stiffness))
                    .collect(),
            ),
            HornKind::Air => Self::Air(Air::new(horn, notes)),
            HornKind::Dents => {
                Self::Toothed(notes.iter().map(|(note, _)| Toothed::new(*note)).collect())
            }
        }
    }

    /// Pression à un mètre de chaque note, à l'échantillon suivant.
    fn step(&mut self, held: bool, out: &mut [f64]) {
        match self {
            Self::Electric(notes) => {
                for (n, out) in notes.iter_mut().zip(out) {
                    *out = n.step(held);
                }
            }
            Self::Air(notes) => notes.step(held, out),
            Self::Toothed(notes) => {
                for (n, out) in notes.iter_mut().zip(out) {
                    *out = n.step(held);
                }
            }
        }
    }

    /// `count` échantillons de la seule première note, avertisseur tenu.
    fn first(&mut self, count: usize) -> Vec<f64> {
        (0..count)
            .map(|_| {
                let mut y = [0.0];
                self.step(true, &mut y);
                y[0]
            })
            .collect()
    }
}

/// Hauteur du son `y` entre `low` et `high` Hz, par autocorrélation ; `None` : pas de note nette.
pub(crate) fn pitch(y: &[f64], low: f64, high: f64) -> Option<f64> {
    let half = y.len() / 2;
    let first = (RATE / high).floor() as usize;
    let last = ((RATE / low).ceil() as usize).min(half.saturating_sub(2));
    let own: f64 = y[..half].iter().map(|v| v * v).sum();
    if own < 1e-9 || first < 2 || last <= first {
        return None;
    }
    let like: Vec<f64> = (0..=last + 1)
        .map(|lag| {
            if lag + 1 < first {
                return 0.0;
            }
            let (mut s, mut q) = (0.0, 0.0);
            for (a, b) in y[..half].iter().zip(&y[lag..]) {
                s += a * b;
                q += b * b;
            }
            s / (own * q + 1e-12).sqrt()
        })
        .collect();
    let best = like[first..=last].iter().copied().fold(0.0, f64::max);
    if best < 0.5 {
        return None;
    }
    let lag = (first..=last)
        .find(|&l| like[l] > best * 0.93 && like[l] >= like[l - 1] && like[l] >= like[l + 1])?;
    let bend = like[lag - 1] - 2.0 * like[lag] + like[lag + 1];
    let shift = if bend == 0.0 {
        0.0
    } else {
        0.5 * (like[lag - 1] - like[lag + 1]) / bend
    };
    Some(RATE / (lag as f64 + shift))
}

/// Ouverture de la valve (s) quand on accorde ou qu'on mesure un avertisseur.
const QUICK: f32 = 0.012;

/// Accorde la membrane sur la note voulue, comme la vis de réglage d'un vrai avertisseur.
fn tuned(horn: &Horn, note: HornNote) -> Option<f64> {
    let mut reference = horn.clone();
    reference.voltage = 13.0;
    reference.air.rise = QUICK;
    let want = f64::from(note.hz);
    let mut stiffness = match horn.kind {
        HornKind::Escargot | HornKind::Disque => Electric::new(&reference, note, None).stiffness,
        HornKind::Air => air_stiffness(&reference, note, None),
        HornKind::Dents => return None,
    };
    let (mut best, mut error) = (stiffness, f64::INFINITY);
    for _ in 0..9 {
        let mut tone = Tones::new(&reference, &[(note, Some(stiffness))]);
        tone.first(7680);
        let heard = tone.first(5760);
        let Some(hz) = pitch(&heard, want * 0.4, want * 2.6) else {
            stiffness *= 1.12;
            continue;
        };
        let off = (hz / want - 1.0).abs();
        if off < error {
            (error, best) = (off, stiffness);
        }
        if off < 0.004 {
            break;
        }
        stiffness *= (want / hz).powf(1.7).clamp(0.6, 1.7);
    }
    Some(best)
}

/// Échos du sol et des façades au loin : huit retards mêlés qui s'éteignent peu à peu.
#[derive(Clone)]
struct Around {
    delays: [usize; 8],
    fade: [Vec4; 2],
    soft: [Vec4; 2],
    lines: Vec<[f32; 8]>,
    at: usize,
    level: f32,
}

/// Mémoire des échos (échantillons, puissance de deux).
const MEMORY: usize = 8192;

impl Around {
    fn new(tail: f64) -> Self {
        let far = tail > 1.5;
        let stretch = if far { 2.2 } else { 1.0 };
        let delays = [19.0, 23.0, 31.0, 37.0, 43.0, 53.0, 61.0, 73.0_f64]
            .map(|ms| ((ms * stretch * 0.001 * RATE).round() as usize).min(8000));
        let fade = delays.map(|d| 0.001_f64.powf(d as f64 * DT / tail.max(0.05)) as f32);
        Self {
            delays,
            fade: [Vec4::from_slice(&fade), Vec4::from_slice(&fade[4..])],
            soft: [Vec4::ZERO; 2],
            lines: vec![[0.0; 8]; MEMORY],
            at: 0,
            level: if far { 0.056 } else { 0.035 },
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        /// Un écho sur deux est retourné.
        const TURNED: Vec4 = Vec4::new(1.0, -1.0, 1.0, -1.0);
        self.at = (self.at + 1) % MEMORY;
        let late: [f32; 8] =
            std::array::from_fn(|i| self.lines[(self.at + MEMORY - self.delays[i]) % MEMORY][i]);
        let [a, b] = &mut self.soft;
        *a += (Vec4::from_slice(&late) * self.fade[0] - *a) * 0.45;
        *b += (Vec4::from_slice(&late[4..]) * self.fade[1] - *b) * 0.45;
        let both = *a + *b;
        let add = Vec4::splat(x as f32 - 0.25 * both.element_sum());
        let line = &mut self.lines[self.at];
        (*a + add).write_to_slice(&mut line[..4]);
        (*b + add).write_to_slice(&mut line[4..]);
        f64::from(both.dot(TURNED) * self.level)
    }
}

/// Mémoire des rebonds (échantillons, puissance de deux).
const BOUNCE: usize = 1024;

/// Rebonds des notes sur la carrosserie et sur le sol.
#[derive(Clone)]
struct Bounces {
    /// Ce que chaque note vient de jouer.
    past: Vec<[f64; MAX_NOTES]>,
    /// Retards de chaque note, par la carrosserie et par le sol (échantillons).
    late: Vec<[usize; 2]>,
    /// Toutes les notes s'adoucissent pareil : une fois suffit pour leur somme.
    soft: [f64; 2],
    /// Force des rebonds.
    share: f64,
    at: usize,
}

impl Bounces {
    fn new(count: usize, big: bool) -> Self {
        let late = (0..count).map(|i| {
            let i = i as f64;
            // Chemin en plus (m) : par la carrosserie, par le sol.
            let extra = if big {
                [0.5 + 0.13 * i, 2.3 + 0.17 * i]
            } else {
                [0.12 + 0.035 * i, 0.59 + 0.06 * i]
            };
            extra.map(|m| (m / SPEED * RATE).round() as usize)
        });
        Self {
            past: vec![[0.0; MAX_NOTES]; BOUNCE],
            late: late.collect(),
            soft: [0.0; 2],
            share: if big { 0.3 } else { 1.0 },
            at: 0,
        }
    }

    /// Somme des notes et de leurs rebonds.
    fn run(&mut self, notes: &[f64]) -> f64 {
        self.at = (self.at + 1) % BOUNCE;
        let mut late = [0.0; 2];
        for (i, (&y, [body, ground])) in notes.iter().zip(&self.late).enumerate() {
            self.past[self.at][i] = y;
            late[0] += self.past[(self.at + BOUNCE - body) % BOUNCE][i];
            late[1] += self.past[(self.at + BOUNCE - ground) % BOUNCE][i];
        }
        self.soft[0] += (late[0] - self.soft[0]) * 0.35;
        self.soft[1] += (late[1] - self.soft[1]) * 0.5;
        let sum: f64 = notes.iter().sum();
        (sum + self.share * (0.5 * self.soft[0] + 0.6 * self.soft[1])) / 1.3
    }
}

/// Avertisseur prêt à sonner : accordé, et ramené au même niveau que les autres.
#[derive(Clone)]
pub struct HornSynth {
    tones: Tones,
    /// Pression de chaque note seule à cet instant.
    now: Vec<f64>,
    /// Absents d'un avertisseur qui n'est pas monté sur un véhicule.
    bounces: Option<Bounces>,
    around: Option<Around>,
    held: bool,
    gain: f64,
    /// Niveau à deux mètres (dB).
    level_db: f32,
    /// Notes obtenues (Hz).
    heard: Vec<f32>,
    /// Sous ce niveau, l'avertisseur s'est tu.
    loud: f64,
    volume: f64,
}

/// Niveau moyen donné à la carte son par un avertisseur tenu.
const LEVEL: f64 = 0.25;

impl HornSynth {
    /// Fréquence d'échantillonnage du son calculé (Hz).
    pub const RATE: u32 = 48_000;

    /// Accorde `horn` et mesure son niveau : quelques millisecondes de calcul.
    #[must_use]
    pub fn new(horn: &Horn) -> Self {
        let horn = horn.safe();
        let big = horn.kind == HornKind::Air;
        let tuned: Vec<_> = horn
            .notes
            .iter()
            .map(|note| (*note, tuned(&horn, *note)))
            .collect();
        let ready = Self {
            tones: Tones::new(&horn, &tuned),
            now: vec![0.0; tuned.len()],
            bounces: horn.mounted.then(|| Bounces::new(tuned.len(), big)),
            around: (horn.tail > 0.0).then(|| Around::new(horn.tail.into())),
            held: false,
            gain: 1.0,
            level_db: 0.0,
            heard: Vec::new(),
            loud: 0.0,
            volume: 1.0,
        };
        // Mesuré valve grande ouverte : une valve lente n'aurait pas fini de s'ouvrir, et l'avertisseur
        // hurlerait ensuite.
        let mut quick = horn.clone();
        quick.air.rise = QUICK;
        let mut trial = Self {
            tones: Tones::new(&quick, &tuned),
            held: true,
            ..ready.clone()
        };
        for _ in 0..12_000 {
            trial.pressure();
        }
        let sum: f64 = (0..12_000).map(|_| trial.pressure().powi(2)).sum();
        let rms = (sum / 12_000.0).sqrt();
        let heard = tuned.iter().map(|note| {
            let mut tone = Tones::new(&quick, &[*note]);
            tone.first(12_000);
            pitch(&tone.first(5760), 40.0, 1200.0).unwrap_or(0.0) as f32
        });
        Self {
            heard: heard.collect(),
            gain: if rms.is_finite() && rms > 1e-3 {
                LEVEL / rms
            } else {
                0.0
            },
            level_db: (20.0 * (rms / 2e-5 + 1e-9).log10() - 6.0) as f32,
            ..ready
        }
    }

    /// Niveau à deux mètres (dB), avertisseur tenu.
    #[must_use]
    pub fn level_db(&self) -> f32 {
        self.level_db
    }

    /// Notes obtenues (Hz) ; 0 : pas de note nette.
    #[must_use]
    pub fn heard(&self) -> &[f32] {
        &self.heard
    }

    /// Appuie sur l'avertisseur, ou le relâche.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Volume (1 : le niveau calculé).
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = f64::from(volume);
    }

    /// Relâché, et sa traîne est finie.
    #[must_use]
    pub fn is_silent(&self) -> bool {
        !self.held && self.loud < LEVEL * 1e-3
    }

    fn pressure(&mut self) -> f64 {
        self.tones.step(self.held, &mut self.now);
        let sum = match &mut self.bounces {
            Some(bounces) => bounces.run(&self.now),
            None => self.now.iter().sum(),
        };
        let around = self.around.as_mut().map_or(0.0, |a| a.run(sum));
        sum + around
    }

    /// Échantillon suivant, à 48 kHz.
    pub fn sample(&mut self) -> f32 {
        let y = self.pressure() * self.gain;
        let y = if y.is_finite() { y } else { 0.0 };
        self.loud = (self.loud * 0.9995).max(y.abs());
        (y * self.volume) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::super::design::AirParts;
    use super::*;

    /// Une seconde de son tenu, après `skip` s.
    fn steady(s: &mut HornSynth, skip: f32) -> Vec<f32> {
        s.hold(true);
        for _ in 0..(skip * 48_000.0) as usize {
            s.sample();
        }
        (0..48_000).map(|_| s.sample()).collect()
    }

    /// Amplitude de `hz` dans une seconde de son.
    fn part(x: &[f32], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let (sin, cos) = (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin_cos();
            re += f64::from(*v) * cos;
            im += f64::from(*v) * sin;
        }
        re.hypot(im) / x.len() as f64
    }

    #[test]
    fn every_ready_horn_sounds_its_note_at_a_real_level() {
        // Règlement 28 de l'ONU : 105 à 118 dB(A) à deux mètres pour une voiture, 95 pour un
        // scooter ; les cornes à air d'un train et d'un paquebot dépassent 120 dB.
        for (name, notes, (low, high)) in [
            ("voiture", &[420.0, 510.0][..], (105.0, 125.0)),
            ("petite_voiture", &[360.0], (105.0, 118.0)),
            ("scooter", &[460.0], (95.0, 118.0)),
            ("camion", &[240.0, 300.0], (115.0, 130.0)),
            (
                "train",
                &[311.0, 370.0, 415.0, 494.0, 622.0],
                (120.0, 132.0),
            ),
            ("paquebot", &[110.0, 112.6], (120.0, 135.0)),
            ("ancien", &[396.0], (95.0, 110.0)),
        ] {
            let s = HornSynth::new(&Horn::preset(name).unwrap());
            let heard = s.heard();
            assert_eq!(heard.len(), notes.len(), "{name}");
            for (heard, asked) in heard.iter().zip(notes) {
                let off = (heard / asked - 1.0).abs();
                assert!(off < 0.025, "{name} : {heard} Hz au lieu de {asked}");
            }
            let level = s.level_db();
            assert!((low..high).contains(&level), "{name} : {level} dB");
        }
    }

    #[test]
    fn a_car_horn_blares_and_a_ship_horn_rumbles() {
        // Mesuré sur de vrais avertisseurs : une coquille a son maximum vers le quatrième
        // harmonique, un paquebot garde son énergie dans les tout premiers.
        let share = |name: &str, split: f64| {
            let mut s = HornSynth::new(&Horn::preset(name).unwrap());
            let hz = f64::from(s.heard()[0]);
            let x = steady(&mut s, 0.5);
            let power = |range: std::ops::RangeInclusive<i32>| -> f64 {
                range
                    .flat_map(|n| (-4..=4).map(move |d| f64::from(n) * hz + f64::from(d)))
                    .map(|f| part(&x, f).powi(2))
                    .sum()
            };
            let low = power(1..=split as i32);
            low / (low + power(split as i32 + 1..=16))
        };
        let (car, ship) = (share("petite_voiture", 2.0), share("paquebot", 5.0));
        assert!(ship > 0.7, "paquebot : {ship}");
        assert!(car < 0.7, "voiture : {car}");
    }

    #[test]
    fn a_released_horn_dies_away_and_can_sound_again() {
        let mut s = HornSynth::new(&Horn::preset("voiture").unwrap());
        assert!(s.is_silent());
        let loud = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        let first = loud(&steady(&mut s, 0.3));
        assert!((0.1..0.5).contains(&first), "{first}");
        s.hold(false);
        for _ in 0..4 * 48_000 {
            s.sample();
        }
        assert!(s.is_silent());
        let again = loud(&steady(&mut s, 0.3));
        assert!((again / first - 1.0).abs() < 0.2, "{first} puis {again}");
    }

    #[test]
    fn no_air_horn_blows_up() {
        // Des pièces tirées au hasard dans tout ce qu'une phrase ou un réglage permet, valve lente
        // comprise : jamais plus fort que les autres avertisseurs.
        let mut noise = Noise(12_345);
        let mut pick =
            |low: f32, high: f32| low * (high / low).powf((noise.next() as f32 + 1.0) / 2.0);
        for i in 0..24 {
            let mut horn = Horn::preset("paquebot").unwrap();
            horn.notes.truncate(1);
            let note = &mut horn.notes[0];
            note.hz = pick(70.0, 700.0);
            note.length = pick(0.12, 2.4);
            note.mouth = pick(0.02, 0.25);
            horn.air = AirParts {
                pressure: pick(2.5, 9.0),
                mass: pick(0.01, 2.0),
                throat: pick(0.005, 0.045),
                membrane: pick(0.03, 0.15),
                seat: pick(0.02, 0.6),
                cavity: pick(1e-5, 2e-3),
                inlet: pick(2e-5, 6e-4),
                rise: pick(0.005, 0.3),
            };
            let mut s = HornSynth::new(&horn);
            let x = steady(&mut s, 0.5);
            let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
            assert!(s.pressure().is_finite(), "{i} : {horn:?}");
            assert!(rms < 2.0 * LEVEL as f32, "{i} : {rms}, {horn:?}");
        }
    }

    #[test]
    fn a_slow_valve_does_not_make_a_horn_scream() {
        // Mesuré avant la fin de l'ouverture, cet avertisseur sortait quinze fois trop fort.
        let mut horn = Horn::preset("train").unwrap();
        horn.notes.truncate(1);
        horn.air = AirParts {
            pressure: 7.4,
            mass: 0.83,
            membrane: 0.0396,
            throat: 0.0298,
            seat: 0.3,
            cavity: 5.4e-4,
            inlet: 5.3e-4,
            rise: 0.27,
        };
        let x = steady(&mut HornSynth::new(&horn), 0.5);
        let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        assert!(rms < 2.0 * LEVEL as f32, "{rms}");
    }
}
