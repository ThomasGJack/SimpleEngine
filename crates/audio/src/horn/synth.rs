//! Calcul d'un avertisseur, échantillon par échantillon. Unités SI : mètre, seconde, kilogramme,
//! pascal ; le résultat est la pression à un mètre.
//!
//! Le modèle électrique (bobine, noyau, membrane, contact) suit l'article FIAMM
//! <https://core.ac.uk/download/201724596.pdf>. Le timbre des escargots et des sirènes de navire a
//! été réglé sur les harmoniques mesurées de vrais avertisseurs (voir `docs/decisions.md`).

use std::array::from_fn;
use std::f64::consts::{PI, TAU};

use super::design::{Horn, HornKind, HornNote};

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
/// Une onde avance d'une tranche par pas : c'est l'origine des tranches qui se déplace dans la
/// mémoire, et chaque valeur se met à jour sur place. Le processeur en traite plusieurs à la fois.
#[derive(Clone)]
struct Flare {
    /// La tranche `i` est en `ROOM - step + i`.
    forward: Vec<f32>,
    /// La tranche `i` est en `step + i`.
    backward: Vec<f32>,
    step: usize,
    split: Vec<f32>,
    /// Impédance de la gorge.
    z: f64,
    loss: f32,
    mouth_z: f64,
    mouth_k: f64,
    mouth_y: f64,
    mouth_u: f64,
}

impl Flare {
    fn new(length: f64, throat: f64, mouth: f64, cone: bool) -> Self {
        let count = ((length / SPEED * RATE).round() as usize).max(6);
        let radius = |i: usize| {
            let t = (i as f64 + 0.5) / count as f64;
            if cone {
                throat + (mouth - throat) * t
            } else {
                throat * (mouth / throat).powf(t)
            }
        };
        let split = (0..count - 1)
            .map(|i| {
                let (a, b) = (radius(i).powi(2), radius(i + 1).powi(2));
                ((a - b) / (a + b)) as f32
            })
            .collect();
        let cutoff = (0.55 * SPEED / (TAU * mouth) * 1.6).min(0.45 * RATE);
        Self {
            forward: vec![0.0; count + ROOM],
            backward: vec![0.0; count + ROOM],
            step: 0,
            split,
            z: AIR * SPEED / (PI * throat * throat),
            loss: (-0.12 * length / count as f64).exp() as f32,
            mouth_z: AIR * SPEED / (PI * mouth * mouth),
            mouth_k: 1.0 - (-TAU * cutoff * DT).exp(),
            mouth_y: 0.0,
            mouth_u: 0.0,
        }
    }

    /// Onde qui revient à la gorge.
    fn back(&self) -> f64 {
        self.backward[self.step].into()
    }

    /// Fait entrer l'onde `input` à la gorge ; rend la pression à un mètre de la bouche.
    fn run(&mut self, input: f64) -> f64 {
        let last = self.split.len();
        if self.step == ROOM {
            self.forward.copy_within(..=last, ROOM);
            self.backward.copy_within(ROOM.., 0);
            self.step = 0;
        }
        let first = ROOM - self.step;
        let out = f64::from(self.forward[first + last]);
        self.mouth_y += (out - self.mouth_y) * self.mouth_k;
        let back = -0.985 * self.mouth_y;
        let u = (out - back) / self.mouth_z;
        let heard = AIR / (4.0 * PI) * (u - self.mouth_u) * RATE;
        self.mouth_u = u;
        let loss = self.loss;
        let forward = &mut self.forward[first..first + last];
        let backward = &mut self.backward[self.step + 1..=self.step + last];
        for ((x, y), split) in forward.iter_mut().zip(backward).zip(&self.split) {
            let d = split * (*x - *y);
            *x = (*x + d) * loss;
            *y = (*y + d) * loss;
        }
        self.step += 1;
        self.forward[ROOM - self.step] = input as f32;
        self.backward[self.step + last] = back as f32 * loss;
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
                flare: Flare::new(note.length.into(), 0.0075, note.mouth.into(), false),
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
                let back = flare.back();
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

/// L'air comprimé décolle la membrane de son siège et passe par la fente ; l'onde du pavillon la
/// commande en retour.
#[derive(Clone)]
struct AirDriven {
    flare: Flare,
    throat: f64,
    mass: f64,
    stiffness: f64,
    damping: f64,
    pressure: f64,
    cavity: f64,
    inlet: f64,
    rise: f64,
    /// Surface côté chambre, surface côté gorge.
    faces: [f64; 2],
    /// Course à faire avant de quitter le siège.
    rest: f64,
    noise: Noise,
    open: f64,
    x: f64,
    v: f64,
    chamber: f64,
    flow: f64,
    hiss: f64,
}

impl AirDriven {
    fn new(horn: &Horn, note: HornNote, stiffness: Option<f64>) -> Self {
        let a = &horn.air;
        let (mass, throat) = (f64::from(a.mass), f64::from(a.throat));
        let hz = f64::from(note.hz);
        let stiffness = stiffness.unwrap_or(mass * (TAU * hz * 1.35).powi(2));
        let pressure = f64::from(a.pressure) * 1e5;
        let back = PI * (f64::from(a.membrane).powi(2) - throat * throat) * 0.5;
        Self {
            flare: Flare::new(note.length.into(), throat, note.mouth.into(), false),
            throat,
            mass,
            stiffness,
            damping: 0.05 * (stiffness * mass).sqrt(),
            pressure,
            cavity: a.cavity.into(),
            inlet: a.inlet.into(),
            rise: a.rise.into(),
            faces: [back, PI * throat * throat],
            rest: f64::from(a.seat) * pressure * back / stiffness,
            noise: Noise(77 + note.hz as u32),
            open: 0.0,
            x: 0.0,
            v: 0.0,
            chamber: 0.0,
            flow: 0.0,
            hiss: 0.0,
        }
    }

    /// Fait avancer `N` notes ensemble : le processeur calcule deux notes presque au prix d'une.
    fn step<const N: usize>(mut notes: [&mut Self; N], held: bool) -> [f64; N] {
        const OVER: u32 = 4;
        let dt = DT / f64::from(OVER);
        let back: [f64; N] = from_fn(|i| notes[i].flare.back());
        let z: [f64; N] = from_fn(|i| notes[i].flare.z);
        let supply: [f64; N] = from_fn(|i| {
            let n = &mut *notes[i];
            let (target, time) = if held { (1.0, n.rise) } else { (0.0, 0.012) };
            n.open += (target - n.open) * dt / time;
            n.pressure * n.open
        });
        let round: [f64; N] = from_fn(|i| TAU * notes[i].throat * 0.75);
        let supple: [f64; N] = from_fn(|i| 1.4 * dt / notes[i].cavity);
        let light: [f64; N] = from_fn(|i| dt / notes[i].mass);
        let inlet: [f64; N] = from_fn(|i| notes[i].inlet);
        let faces: [[f64; 2]; N] = from_fn(|i| notes[i].faces);
        let stiffness: [f64; N] = from_fn(|i| notes[i].stiffness);
        let damping: [f64; N] = from_fn(|i| notes[i].damping);
        let rest: [f64; N] = from_fn(|i| notes[i].rest);
        let mut x: [f64; N] = from_fn(|i| notes[i].x);
        let mut v: [f64; N] = from_fn(|i| notes[i].v);
        let mut chamber: [f64; N] = from_fn(|i| notes[i].chamber);
        let mut flow: [f64; N] = from_fn(|i| notes[i].flow);
        let mut mean = [0.0; N];
        for _ in 0..OVER {
            for i in 0..N {
                let slit = round[i] * x[i].max(0.0);
                // Ce qui passe par la fente (Bernoulli) contre ce que le pavillon accepte.
                let drive = (chamber[i] - 2.0 * back[i]).max(0.0);
                let q = slit * slit * (1.0 / AIR);
                let u = 0.5 * ((q * (q * z[i] * z[i] + 4.0 * drive)).sqrt() - q * z[i]);
                flow[i] += (u - flow[i]) * 0.17;
                let u = flow[i];
                mean[i] += u;
                let gate = 2.0 * back[i] + z[i] * u;
                let missing = supply[i] - chamber[i];
                let coming = inlet[i]
                    * (missing.abs() * (2.0 / (AIR * 3.0)))
                        .sqrt()
                        .copysign(missing);
                chamber[i] += (ATMOSPHERE + chamber[i]) * supple[i] * (coming - u);
                chamber[i] = chamber[i].max(0.0);
                let seat = if x[i] < 0.0 {
                    -2e6 * x[i] - 40.0 * v[i]
                } else {
                    0.0
                };
                let force = chamber[i] * faces[i][0] + gate * faces[i][1]
                    - stiffness[i] * (x[i] + rest[i])
                    - damping[i] * v[i]
                    + seat;
                v[i] += force * light[i];
                x[i] += v[i] * dt;
            }
        }
        from_fn(|i| {
            let n = &mut *notes[i];
            (n.x, n.v, n.chamber, n.flow) = (x[i], v[i], chamber[i], flow[i]);
            n.hiss += (n.noise.next() - n.hiss) * 0.2;
            let mean = mean[i] / f64::from(OVER);
            n.flare.run(back[i] + z[i] * mean * (1.0 + 0.012 * n.hiss))
        })
    }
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
            flare: Flare::new(note.length.into(), 0.011, note.mouth.into(), true),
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
        self.flare.run(self.flare.back() + v * 5200.0)
    }
}

#[derive(Clone)]
enum Tone {
    Electric(Electric),
    Air(AirDriven),
    Toothed(Toothed),
}

impl Tone {
    fn new(horn: &Horn, note: HornNote, stiffness: Option<f64>) -> Self {
        match horn.kind {
            HornKind::Escargot | HornKind::Disque => {
                Self::Electric(Electric::new(horn, note, stiffness))
            }
            HornKind::Air => Self::Air(AirDriven::new(horn, note, stiffness)),
            HornKind::Dents => Self::Toothed(Toothed::new(note)),
        }
    }

    fn step(&mut self, held: bool) -> f64 {
        match self {
            Self::Electric(t) => t.step(held),
            Self::Air(t) => {
                let [y] = AirDriven::step([t], held);
                y
            }
            Self::Toothed(t) => t.step(held),
        }
    }

    /// Fait avancer deux notes d'un même avertisseur.
    fn step_two(a: &mut Self, b: &mut Self, held: bool) -> [f64; 2] {
        match (a, b) {
            (Self::Air(a), Self::Air(b)) => AirDriven::step([a, b], held),
            (a, b) => [a.step(held), b.step(held)],
        }
    }

    fn stiffness(&self) -> Option<f64> {
        match self {
            Self::Electric(t) => Some(t.stiffness),
            Self::Air(t) => Some(t.stiffness),
            Self::Toothed(_) => None,
        }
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

/// Accorde la membrane sur la note voulue, comme la vis de réglage d'un vrai avertisseur.
fn tuned(horn: &Horn, note: HornNote) -> Option<f64> {
    let mut reference = horn.clone();
    reference.voltage = 13.0;
    reference.air.rise = 0.012;
    let want = f64::from(note.hz);
    let mut stiffness = Tone::new(&reference, note, None).stiffness()?;
    let (mut best, mut error) = (stiffness, f64::INFINITY);
    for _ in 0..9 {
        let mut tone = Tone::new(&reference, note, Some(stiffness));
        for _ in 0..7680 {
            tone.step(true);
        }
        let heard: Vec<f64> = (0..5760).map(|_| tone.step(true)).collect();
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
    fade: [f64; 8],
    soft: [f64; 8],
    lines: Vec<[f64; 8]>,
    at: usize,
    level: f64,
}

/// Mémoire des échos (échantillons, puissance de deux).
const MEMORY: usize = 8192;

impl Around {
    fn new(tail: f64) -> Self {
        let far = tail > 1.5;
        let stretch = if far { 2.2 } else { 1.0 };
        let delays = [19.0, 23.0, 31.0, 37.0, 43.0, 53.0, 61.0, 73.0_f64]
            .map(|ms| ((ms * stretch * 0.001 * RATE).round() as usize).min(8000));
        Self {
            delays,
            fade: delays.map(|d| 0.001_f64.powf(d as f64 * DT / tail.max(0.05))),
            soft: [0.0; 8],
            lines: vec![[0.0; 8]; MEMORY],
            at: 0,
            level: if far { 0.056 } else { 0.035 },
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        self.at = (self.at + 1) % MEMORY;
        let (mut sum, mut out) = (0.0, 0.0);
        for i in 0..8 {
            let late = self.lines[(self.at + MEMORY - self.delays[i]) % MEMORY][i];
            self.soft[i] += (late * self.fade[i] - self.soft[i]) * 0.45;
            sum += self.soft[i];
            out += if i % 2 == 1 {
                -self.soft[i]
            } else {
                self.soft[i]
            };
        }
        self.lines[self.at] = self.soft.map(|z| x + z - sum / 4.0);
        out * self.level
    }
}

/// Une note et ses deux rebonds.
#[derive(Clone)]
struct Mounted {
    tone: Tone,
    /// Pression de la note seule à cet instant.
    now: f64,
    past: Vec<f64>,
    /// Retards du rebond sur la carrosserie et sur le sol (échantillons).
    late: [usize; 2],
    soft: [f64; 2],
}

/// Mémoire des rebonds (échantillons, puissance de deux).
const BOUNCE: usize = 1024;

/// Avertisseur prêt à sonner : accordé, et ramené au même niveau que les autres.
#[derive(Clone)]
pub struct HornSynth {
    notes: Vec<Mounted>,
    around: Option<Around>,
    mounted: bool,
    big: bool,
    at: usize,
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
        let samples = |m: f64| (m / SPEED * RATE).round() as usize;
        let notes = horn.notes.iter().enumerate().map(|(i, note)| {
            let i = i as f64;
            // Chemin en plus (m) : par la carrosserie, par le sol.
            let extra = if big {
                [0.5 + 0.13 * i, 2.3 + 0.17 * i]
            } else {
                [0.12 + 0.035 * i, 0.59 + 0.06 * i]
            };
            Mounted {
                tone: Tone::new(&horn, *note, tuned(&horn, *note)),
                now: 0.0,
                past: vec![0.0; BOUNCE],
                late: extra.map(samples),
                soft: [0.0; 2],
            }
        });
        let ready = Self {
            notes: notes.collect(),
            around: (horn.tail > 0.0).then(|| Around::new(horn.tail.into())),
            mounted: horn.mounted,
            big,
            at: 0,
            held: false,
            gain: 1.0,
            level_db: 0.0,
            heard: Vec::new(),
            loud: 0.0,
            volume: 1.0,
        };
        let mut trial = ready.clone();
        trial.held = true;
        for _ in 0..12_000 {
            trial.pressure();
        }
        let sum: f64 = (0..12_000).map(|_| trial.pressure().powi(2)).sum();
        let rms = (sum / 12_000.0).sqrt();
        let heard = ready.notes.iter().map(|n| {
            let mut tone = n.tone.clone();
            for _ in 0..12_000 {
                tone.step(true);
            }
            let y: Vec<f64> = (0..5760).map(|_| tone.step(true)).collect();
            pitch(&y, 40.0, 1200.0).unwrap_or(0.0) as f32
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
        self.at = (self.at + 1) % BOUNCE;
        let share = if self.big { 0.3 } else { 1.0 };
        let mut sum = 0.0;
        let (pairs, alone) = self.notes.as_chunks_mut::<2>();
        for [a, b] in pairs {
            [a.now, b.now] = Tone::step_two(&mut a.tone, &mut b.tone, self.held);
        }
        for n in alone {
            n.now = n.tone.step(self.held);
        }
        for n in &mut self.notes {
            let y = n.now;
            if !self.mounted {
                sum += y;
                continue;
            }
            n.past[self.at] = y;
            let late = n.late.map(|d| n.past[(self.at + BOUNCE - d) % BOUNCE]);
            n.soft[0] += (late[0] - n.soft[0]) * 0.35;
            n.soft[1] += (late[1] - n.soft[1]) * 0.5;
            sum += (y + share * (0.5 * n.soft[0] + 0.6 * n.soft[1])) / 1.3;
        }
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
}
