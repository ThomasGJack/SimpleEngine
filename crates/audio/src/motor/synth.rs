//! Synthèse du moteur, échantillon par échantillon, sur le fil audio.
//!
//! Les gaz de chaque cylindre se calculent du piston au collecteur ([`super::gas`]), à une cadence
//! deux fois plus basse que la carte son. Ils entrent dans la ligne d'échappement
//! ([`super::exhaust`]), où ils rebondissent à chaque pièce et se raidissent quand ils sont forts (le
//! son devient cuivré), et l'onde qui revient change ce qui sort des soupapes. L'admission aspire à
//! l'avant, la mécanique claque, le turbo et le compresseur sifflent ; pneus et vent
//! s'ajoutent. Rien n'est joué depuis un fichier, rien n'est alloué une fois le son lancé.

use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

use glam::Vec4;

use super::design::EngineSound;
use super::drive::{MotorFaults, TyreGround};
use super::exhaust::{Duct, Exhaust};
use super::gas::Gas;
use super::tyres::{TYRES, TyreNoise, Tyres};

/// Échantillons entre deux mises à jour des réglages.
const STEP: usize = 64;
/// Retard de la seconde rangée quand les deux se rejoignent dans une seule ligne (s).
pub(super) const JOIN: f32 = 0.0006;
/// Part des variations du débit dans le son : elles dominent au-dessus de 200 Hz.
const RADIATED: f32 = 1.0 / (2.0 * PI * 320.0);
/// Débit à la sortie d'un tuyau d'admittance 1 pour une onde d'un pascal, en pression à un mètre une
/// fois dérivé : ρ / 4π, divisé par ρ c et par [`RADIATED`].
const FLOW: f32 = 1.2 / (4.0 * PI) / 7079.0 / RADIATED;
/// Passage de la pression calculée (Pa, à un mètre) à l'échelle des autres bruits du véhicule.
const PASCALS: f32 = 0.035;
/// Part des écarts de force entre échappements qui est gommée.
const EVEN: f32 = 0.3;
/// Niveau efficace visé à pleine charge, aux trois quarts du régime maximal.
const FULL_RMS: f32 = 0.2;
/// Niveau efficace, avant réglage, d'un moteur ordinaire dans les mêmes conditions.
const USUAL_RMS: f32 = 0.06;
/// Coups par tour du vilebrequin d'un compresseur à quatre lobes : deux rotors, poulie de 2,3.
const LOBES: f32 = 18.4;
/// Régime du démarreur, en part du ralenti.
const CRANKING: f32 = 0.2;

/// Ce que l'oreille reçoit du véhicule à cet instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotorState {
    /// Le moteur tourne.
    pub running: bool,
    /// Régime (tr/min).
    pub rpm: f32,
    /// Charge (0 à 1).
    pub load: f32,
    /// Vitesse (m/s).
    pub speed: f32,
    /// Ce que fait chaque pneu.
    pub tyres: [TyreNoise; TYRES],
    /// Volume des pneus qui glissent (0 à 2).
    pub tyre_volume: f32,
    /// Sol sur lequel la voiture roule.
    pub ground: TyreGround,
    /// Eau sur la route (0 à 1).
    pub wet: f32,
    /// Part des roues au sol.
    pub contact: f32,
    /// Oreille dans l'habitacle (0 à 1).
    pub inside: f32,
    /// Oreille devant (1) ou derrière (−1) le véhicule.
    pub front: f32,
    /// Pannes de la mécanique.
    pub faults: MotorFaults,
    /// Température du moteur (0 : froid, 1 : chaud).
    pub warmth: f32,
}

impl Default for MotorState {
    fn default() -> Self {
        Self {
            running: true,
            rpm: 850.0,
            load: 0.0,
            speed: 0.0,
            tyres: [TyreNoise::default(); TYRES],
            tyre_volume: 1.0,
            ground: TyreGround::Asphalt,
            wet: 0.0,
            contact: 1.0,
            inside: 0.0,
            front: 0.0,
            faults: MotorFaults::default(),
            warmth: 1.0,
        }
    }
}

/// Hasard rapide.
#[derive(Clone)]
pub(super) struct Noise(u32);

impl Noise {
    pub(super) fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    /// Quatre hasards d'un seul tirage, au 128e près : assez pour un souffle.
    #[inline]
    pub(super) fn four(&mut self) -> Vec4 {
        self.next();
        let bytes = self.0.to_le_bytes().map(f32::from);
        Vec4::from_array(bytes) * (1.0 / 127.5) - 1.0
    }
}

/// Filtre passe-bas du premier ordre.
#[derive(Clone, Copy, Default)]
pub(super) struct Low {
    k: f32,
    y: f32,
}

impl Low {
    pub(super) fn at(hz: f32, rate: f32) -> Self {
        let mut f = Self::default();
        f.tune(hz, rate);
        f
    }

    pub(super) fn tune(&mut self, hz: f32, rate: f32) {
        self.k = 1.0 - (-TAU * hz.min(rate * 0.45) / rate).exp();
    }

    #[inline]
    pub(super) fn run(&mut self, x: f32) -> f32 {
        self.y += (x - self.y) * self.k;
        self.y
    }

    /// Deux filtres à la suite.
    #[inline]
    pub(super) fn twice(pair: &mut [Self; 2], x: f32) -> f32 {
        let y = pair[0].run(x);
        pair[1].run(y)
    }
}

/// Résonance : passe-bande dont le sommet vaut 1.
#[derive(Clone, Copy, Default)]
pub(super) struct Ring {
    g: f32,
    a1: f32,
    a2: f32,
    x: [f32; 2],
    y: [f32; 2],
}

impl Ring {
    pub(super) fn at(hz: f32, q: f32, rate: f32) -> Self {
        let mut f = Self::default();
        f.tune(hz, q, rate);
        f
    }

    pub(super) fn tune(&mut self, hz: f32, q: f32, rate: f32) {
        let w = TAU * hz.min(rate * 0.45) / rate;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        self.g = alpha / a0;
        self.a1 = -2.0 * w.cos() / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    /// Force d'entrée et rappels du filtre.
    pub(super) fn weights(&self) -> [f32; 3] {
        [self.g, self.a1, self.a2]
    }

    #[inline]
    pub(super) fn run(&mut self, x: f32) -> f32 {
        let y = self.g * (x - self.x[1]) - self.a1 * self.y[0] - self.a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Réglages lissés, recalculés tous les [`STEP`] échantillons.
#[derive(Clone, Copy, Default)]
struct Live {
    rpm: f32,
    rpm_slow: f32,
    load: f32,
    on: f32,
    speed: f32,
    /// Sol meuble sous la voiture (0 à 1).
    loose: f32,
    wet: f32,
    contact: f32,
    inside: f32,
    front: f32,
    warmth: f32,
    /// Chaleur des gaz (1 : à pleine charge).
    heat: f32,
}

/// Oscillateurs lents ou sifflants (phases en tours).
#[derive(Clone, Copy, Default)]
struct Phases {
    gear: f32,
    turbo: f32,
    flutter: f32,
    chip: f32,
    lobes: f32,
    tappet: f32,
    electric: [f32; 4],
}

/// Un moteur, prêt à être calculé.
#[derive(Clone)]
pub struct Synth {
    design: EngineSound,
    rate: f32,
    gain: f32,
    /// Force de l'échappement devant le reste.
    scale: f32,
    /// Dernier échantillon de l'échappement, et de l'avant.
    heard: [f32; 2],
    target: MotorState,
    fresh: bool,
    live: Live,
    noise: Noise,
    gas: Box<Gas>,
    /// Échantillons rendus par pas du calcul des gaz : au-delà de 20 kHz, un sur deux suffit.
    every: usize,
    waiting: usize,
    /// Quatre derniers pas : échappement, avant, route, vent.
    past: [[f32; 4]; 4],
    /// Débit des gaz qui sortent.
    flow: f32,
    /// Lignes d'échappement : une, ou une par rangée.
    pipes: Vec<Duct>,
    parts: Exhaust,
    /// Ce que les pièces retiennent (0 à 1).
    quiet: f32,
    /// Admittance du premier tuyau de chaque ligne, inverse de celle du raccord, et de la sortie.
    joints: [[f32; 2]; 3],
    /// Force de chaque sortie : l'oreille est rarement à égale distance des deux.
    sides: [f32; 2],
    bass: Low,
    /// Tourbillons de la sortie : un souffle sourd.
    eddies: Low,
    before: f32,
    intake: [Ring; 2],
    knock: f32,
    knock_decay: f32,
    ticking: [Ring; 2],
    cabin: [Low; 2],
    dash: Low,
    boom: Ring,
    /// Coup du moteur dans la caisse quand son support est mort.
    thud: Ring,
    phases: Phases,
    spool: f32,
    release: f32,
    hiss: Ring,
    turbo_low: Low,
    /// Lever de pied récent : l'essence brûle dans l'échappement.
    afterburn: f32,
    pops: f32,
    roll: Ring,
    rumble: Low,
    tyres: Box<Tyres>,
    wind: [Low; 2],
    gust: Low,
    lope: Low,
    /// Ce qui ne change qu'aux mises à jour.
    now: Mix,
}

/// Forces de chaque bruit jusqu'à la prochaine mise à jour.
#[derive(Clone, Copy, Default)]
struct Mix {
    exhaust: f32,
    breath: f32,
    jet: f32,
    intake: f32,
    mechanical: f32,
    /// Vibration calculée du bloc.
    block: f32,
    chatter: f32,
    whine: f32,
    whistle: f32,
    electric: f32,
    roll: f32,
    hum: f32,
    spray: f32,
    wind: f32,
    behind: f32,
    ahead: f32,
    boom: f32,
    gear_step: f32,
    turbo_step: f32,
    lobes_step: f32,
    blower: f32,
    /// Claquement d'un poussoir usé, une fois par cycle.
    tappet_step: f32,
    tappet: f32,
    electric_step: f32,
    flutter_step: f32,
    /// Coups d'une dent cassée, et du moteur dans la caisse.
    chip_step: f32,
    thud: f32,
}

#[inline]
fn advance(phase: &mut f32, step: f32) -> f32 {
    *phase += step;
    // Toujours positive : la conversion coûte moins cher qu'un arrondi.
    *phase -= *phase as i32 as f32;
    *phase
}

/// Sinus de `phase` tours, positive, au millième.
#[inline]
fn wave(phase: f32) -> f32 {
    let x = 2.0 * (phase - phase as i32 as f32) - 1.0;
    let y = 4.0 * x * (x.abs() - 1.0);
    y * (0.775 + 0.225 * y.abs())
}

impl Synth {
    /// Moteur de caractère `design`. Les écarts de niveau entre moteurs sont réduits de moitié : un
    /// silencieux retiré s'entend, sans qu'une voiture de course couvre tout le jeu.
    #[must_use]
    pub fn new(design: &EngineSound) -> Self {
        let mut trial = Self::raw(design, 48_000.0);
        let mut out = [0.0; 1440];
        let (mut power, mut count) = ([0.0; 2], 0);
        // Plusieurs régimes : une résonance de la ligne ne décide pas seule du niveau.
        const SHARES: [f32; 4] = [0.4, 0.55, 0.7, 0.85];
        for share in SHARES {
            trial.set(MotorState {
                rpm: trial.design.redline_rpm * share,
                load: 1.0,
                speed: if trial.design.electric() { 30.0 } else { 0.0 },
                ..MotorState::default()
            });
            trial.fresh = true;
            trial.render(&mut out);
            for _ in 0..2400 / STEP {
                trial.update();
                for _ in 0..STEP {
                    trial.sample(1.0);
                    let [exhaust, front] = trial.heard;
                    power[0] += exhaust * exhaust;
                    power[1] += front * front;
                }
                count += STEP;
            }
        }
        let [exhaust, front] = power.map(|p| p / count.max(1) as f32);
        // En vrai, un échappement libre couvre cent fois une berline : l'écart est réduit, pour que
        // l'admission et la mécanique gardent leur place dans tous les moteurs.
        let scale = (USUAL_RMS / exhaust.sqrt().max(1e-6)).powf(EVEN);
        let rms = (scale * scale * exhaust + front).sqrt();
        // Un moteur électrique est bien plus discret.
        let quiet = if design.electric() { 0.3 } else { 1.0 };
        let mut made = Self::raw(design, 48_000.0);
        let loud = (0.6 * rms / USUAL_RMS).clamp(0.45, 1.6);
        made.scale = scale;
        made.gain = quiet * FULL_RMS / rms.max(1e-6) * if design.electric() { 1.0 } else { loud };
        made
    }

    fn raw(design: &EngineSound, rate: f32) -> Self {
        let design = design.safe();
        let parts = design.exhaust_parts();
        let quiet = parts.quiet(design.displacement);
        let rows = design.rows();
        let lines = if rows == 2 && parts.outlets == 2 {
            2
        } else {
            1
        };
        let sides = [1.0, if design.cross_plane { 1.0 } else { 0.9 }];
        let mut noise = Noise(0x9E37_79B9 ^ (design.cylinders * 7919));
        let gas = Box::new(Gas::new(&design, &parts, rate, &mut noise));
        let mut synth = Self {
            design,
            rate,
            gain: 1.0,
            scale: 1.0,
            heard: [0.0; 2],
            target: MotorState::default(),
            fresh: true,
            live: Live::default(),
            noise,
            gas,
            every: 1,
            waiting: 0,
            past: [[0.0; 4]; 4],
            flow: 0.0,
            pipes: vec![Duct::new(&[], rate); lines],
            parts,
            quiet,
            joints: [[0.0; 2]; 3],
            sides,
            bass: Low::default(),
            eddies: Low::default(),
            before: 0.0,
            intake: [Ring::default(); 2],
            knock: 0.0,
            knock_decay: 0.99,
            ticking: [Ring::default(); 2],
            cabin: [Low::default(); 2],
            dash: Low::default(),
            boom: Ring::default(),
            thud: Ring::default(),
            phases: Phases::default(),
            spool: 0.0,
            release: 0.0,
            hiss: Ring::default(),
            turbo_low: Low::default(),
            afterburn: 0.0,
            pops: 0.0,
            roll: Ring::default(),
            rumble: Low::default(),
            tyres: Box::new(Tyres::new()),
            wind: [Low::default(); 2],
            gust: Low::default(),
            lope: Low::default(),
            now: Mix::default(),
        };
        synth.set_rate(rate);
        synth
    }

    /// Fréquence d'échantillonnage de la sortie.
    pub fn set_rate(&mut self, rate: f32) {
        let rate = rate.clamp(8000.0, 192_000.0);
        self.rate = rate;
        self.every = if rate >= 40_000.0 { 2 } else { 1 };
        let gas_rate = rate / self.every as f32;
        let d = &self.design;
        *self.gas = Gas::new(d, &self.parts, gas_rate, &mut self.noise);
        (self.waiting, self.past) = (0, [[0.0; 4]; 4]);
        for (i, pipe) in self.pipes.iter_mut().enumerate() {
            // Les deux lignes d'un V ne font jamais tout à fait la même longueur ; un vilebrequin
            // plat est accordé avec plus de soin.
            let uneven = if d.cross_plane { 0.06 } else { 0.02 };
            let sections = self.parts.after_header(1.0 + uneven * i as f32);
            let ends =
                [sections.first(), sections.last()].map(|s| s.map_or(1.0, |s| s.admittance()));
            let all = ends[0] + self.gas.admittance(i);
            (self.joints[0][i], self.joints[1][i], self.joints[2][i]) =
                (ends[0], 1.0 / all, ends[0]);
            *pipe = Duct::new(&sections, gas_rate).in_pascals();
            pipe.choke(1.0 - 0.35 * d.turbo);
        }
        let size = (2.0 / d.displacement).powf(0.3);
        self.bass = Low::at(62.0, gas_rate);
        self.eddies = Low::at(700.0, gas_rate);
        self.intake = [
            Ring::at(135.0 * size.clamp(0.5, 1.8), 1.6, gas_rate),
            Ring::at(480.0 * size.clamp(0.6, 1.6), 2.0, gas_rate),
        ];
        self.knock_decay = (-1.0 / (0.0016 * gas_rate)).exp();
        self.ticking = [
            Ring::at(1500.0 * size.clamp(0.5, 1.4), 2.5, gas_rate),
            Ring::at(3400.0, 1.8, gas_rate),
        ];
        self.boom = Ring::at(82.0, 1.4, rate);
        self.thud = Ring::at(46.0, 2.2, rate);
        self.hiss = Ring::at(2300.0, 0.9, rate);
        self.turbo_low = Low::at(4500.0, rate);
        self.roll = Ring::at(950.0, 0.7, gas_rate);
        self.rumble = Low::at(130.0, gas_rate);
        self.tyres.set_rate(rate);
        self.wind = [Low::at(650.0, gas_rate), Low::at(260.0, gas_rate)];
        self.gust = Low::at(1.2, gas_rate);
        self.lope = Low::at(2.5, rate);
        self.fresh = true;
    }

    /// Ce que fait le véhicule à partir de maintenant.
    pub fn set(&mut self, state: MotorState) {
        let within = |v: f32, low: f32, high: f32| {
            if v.is_finite() {
                v.clamp(low, high)
            } else {
                low
            }
        };
        self.target = MotorState {
            running: state.running,
            rpm: within(state.rpm, 0.0, self.design.redline_rpm * 1.1),
            load: within(state.load, 0.0, 1.0),
            speed: within(state.speed.abs(), 0.0, 200.0),
            tyres: state.tyres.map(|t| TyreNoise {
                slide: within(t.slide.abs(), 0.0, 100.0),
                load: within(t.load, 0.0, 6.0),
                loose: within(t.loose, 0.0, 1.0),
                ground: t.ground,
            }),
            tyre_volume: within(state.tyre_volume, 0.0, 2.0),
            ground: state.ground,
            wet: within(state.wet, 0.0, 1.0),
            contact: within(state.contact, 0.0, 1.0),
            inside: within(state.inside, 0.0, 1.0),
            front: within(state.front, -1.0, 1.0),
            warmth: within(state.warmth, 0.0, 1.0),
            faults: MotorFaults {
                chip_hz: within(state.faults.chip_hz, 0.0, 400.0),
                ..state.faults
            },
        };
    }

    /// Régime entendu en ce moment (tr/min).
    #[must_use]
    pub fn rpm(&self) -> f32 {
        self.live.rpm
    }

    /// Les ondes ne dépassent pas la pression d'une combustion (Pa) : elles ne s'emballent pas.
    #[cfg(test)]
    pub(super) fn calm(&self) -> bool {
        self.gas.strongest() < 2e7
    }

    fn update(&mut self) {
        let t = self.target;
        let loose = t.ground.looseness();
        let d = &self.design;
        let dt = STEP as f32 / self.rate;
        let rpm = if t.running {
            // Plus lent que le ralenti : le démarreur l'entraîne.
            t.rpm.max(d.idle_rpm * CRANKING)
        } else {
            0.0
        };
        let l = &mut self.live;
        if self.fresh {
            self.fresh = false;
            *l = Live {
                rpm,
                rpm_slow: rpm,
                load: t.load,
                on: f32::from(t.running),
                speed: t.speed,
                loose,
                wet: t.wet,
                contact: t.contact,
                inside: t.inside,
                front: t.front,
                warmth: t.warmth,
                heat: 0.8,
            };
        }
        // Le jeu avance par pas de 50 ms : le régime glisse d'un pas à l'autre.
        let glide = |secs: f32| 1.0 - (-dt / secs).exp();
        l.rpm_slow += (rpm - l.rpm_slow) * glide(0.022);
        l.rpm += (l.rpm_slow - l.rpm) * glide(0.022);
        l.on += (f32::from(t.running) - l.on) * glide(if t.running { 0.15 } else { 0.3 });
        let lifted = l.load;
        l.load += (t.load - l.load) * glide(0.018);
        for (v, wanted, secs) in [
            (&mut l.speed, t.speed, 0.08),
            (&mut l.loose, loose, 0.08),
            (&mut l.wet, t.wet, 0.3),
            (&mut l.contact, t.contact, 0.04),
            (&mut l.inside, t.inside, 0.12),
            (&mut l.front, t.front, 0.1),
            (&mut l.warmth, t.warmth, 1.0),
        ] {
            *v += (wanted - *v) * glide(secs);
        }

        let revs = (l.rpm / d.redline_rpm).clamp(0.0, 1.1);
        // Des gaz moins chauds, au ralenti ou moteur froid : l'onde va moins vite, la note descend.
        let heat = (0.62 + 0.38 * (0.3 + 0.7 * l.load) * (0.4 + 0.6 * revs).min(1.0) / 0.88)
            * (0.7 + 0.3 * l.warmth);
        l.heat += (heat - l.heat) * glide(1.5);
        let cold = 1.0 - l.warmth;
        // Au ralenti, un gros arbre à cames fait boiter le régime.
        let slow = (1.0 - (l.rpm - d.idle_rpm) / (1.5 * d.idle_rpm).max(1.0)).clamp(0.0, 1.0);
        let hunt = self.lope.run(self.noise.next() * 14.0)
            * (d.roughness + 0.5 * d.wear + 0.35 * cold).min(1.3)
            * slow;
        let turning = l.rpm * (1.0 + 0.05 * hunt.clamp(-1.0, 1.0));

        // Pétarades : l'essence qui reste brûle dans l'échappement au lever de pied.
        if lifted > 0.5 && revs > 0.45 {
            self.afterburn = 1.0;
        }
        self.afterburn *= (-dt / 0.9).exp();
        self.pops = if l.load < 0.15 && revs > 0.3 {
            d.crackle * self.afterburn * 0.22
        } else {
            0.0
        };

        // Turbo : il met du temps à prendre ses tours, et se vide d'un coup au lever de pied.
        let blow = l.load.powf(0.7) * ((revs - 0.18) / 0.45).clamp(0.0, 1.0);
        let lag = if blow > self.spool { 0.32 } else { 0.7 };
        if d.turbo > 0.0 && lifted > 0.3 && l.load <= 0.3 && self.spool > 0.35 {
            self.release = self.spool;
        }
        self.spool += (blow - self.spool) * (1.0 - (-dt / lag).exp());
        self.release *= (-dt / 0.16).exp();

        // À vide et au ralenti, un peu plus fort qu'en vrai : l'écart réel ne tient pas sous une
        // musique.
        let gas = (0.19 + 0.81 * l.load.powf(0.8)) * (1.0 + 0.65 * slow * (1.0 - l.load));
        let open = 1.0 - self.quiet;
        let near = l.inside;
        let rolling = l.contact * (l.speed / 30.0).powf(1.5).min(3.0);
        self.tyres.update(&t.tyres, l.wet, dt);
        let out = 1.0 - near;
        // Sans courroie, les accessoires ne tournent plus.
        let quiet = if t.faults.belt { 0.45 } else { 1.0 };
        // Dix centimètres carrés par litre : vers Mach 0,2 à pleine charge.
        let mach = 0.03 + 0.17 * revs * (0.3 + 0.7 * l.load);
        for pipe in &mut self.pipes {
            pipe.tune(l.heat, mach);
        }
        self.gas.warm(l.heat);
        self.gas
            .ask(turning, l.load, d.idle_rpm, 0.6 * d.turbo * self.spool, dt);
        self.now = Mix {
            // Le calcul fait déjà taire un moteur au ralenti ou au lever de pied.
            exhaust: PASCALS
                * self.scale
                * (0.55 + 0.45 * l.load.powf(0.6))
                * (1.0 + 0.65 * slow * (1.0 - l.load))
                * (0.4 + 0.8 * revs),
            breath: 0.9 * l.load * revs * (0.3 + open) + 0.4 * d.wear,
            jet: 0.002 * (l.load * revs).powf(1.5) + 0.01 * d.wear,
            // Le papillon fermé retient aussi le bruit.
            intake: (0.02 + 0.05 * open) * d.intake * (0.4 + 0.8 * revs) * (0.2 + 0.8 * l.load),
            mechanical: d.mechanical
                * quiet
                * (0.2 + 1.2 * d.wear + 0.4 * cold)
                * (0.25 + 0.6 * revs)
                + 0.05 * d.diesel * (0.55 + 0.6 * l.load),
            block: PASCALS * 0.8,
            chatter: 0.05 * d.mechanical * quiet * revs,
            whine: 0.09 * d.gear_whine * (0.25 + l.load) * (l.speed / 15.0).min(1.0),
            whistle: 0.02 * d.turbo * self.spool.powi(2),
            electric: if d.electric() {
                (0.15 + 0.85 * l.load) * (revs * 6.0).min(1.0)
            } else {
                0.0
            },
            roll: 0.07 * rolling * (1.0 + 1.4 * l.loose),
            hum: 0.4 * rolling * (0.4 + near + l.loose),
            spray: 0.10 * rolling * l.wet,
            wind: (0.05 + 0.55 * near) * (l.speed / 50.0).powf(2.4).min(4.0),
            behind: (1.0 - 0.38 * l.front * out) * (1.0 - 0.45 * near),
            ahead: (1.0 + 0.4 * l.front * out) * (1.0 + 0.1 * near),
            boom: 1.1 * near,
            gear_step: l.speed * 42.0 / self.rate,
            turbo_step: (1800.0 + 7000.0 * self.spool) / self.rate,
            lobes_step: turning / 60.0 * LOBES / self.rate,
            blower: 0.11 * d.supercharger * revs * (0.25 + 0.75 * l.load),
            tappet_step: turning / 120.0 / self.rate,
            tappet: 5.0 * (d.wear - 0.25).max(0.0) + 2.0 * cold * d.mechanical,
            electric_step: l.rpm / 60.0 / self.rate,
            flutter_step: 31.0 / self.rate,
            chip_step: t.faults.chip_hz / self.rate,
            thud: if t.faults.mount {
                1.6 * gas * (0.35 + 0.65 * near)
            } else {
                0.0
            },
        };
        let shut = |outside: f32, inside: f32| outside * (inside / outside).powf(near);
        self.cabin[0].tune(shut(19_000.0, 520.0), self.rate);
        self.cabin[1].tune(shut(21_000.0, 900.0), self.rate);
        self.dash.tune(shut(21_000.0, 1900.0), self.rate);
    }

    /// Calcule la suite du son.
    pub fn render(&mut self, out: &mut [f32]) {
        for block in out.chunks_mut(STEP) {
            self.update();
            let on = self.live.on;
            for v in block {
                *v = self.sample(on);
            }
        }
    }

    #[inline]
    fn sample(&mut self, on: f32) -> f32 {
        let m = self.now;
        let hiss = self.noise.next();
        if self.waiting == 0 {
            self.waiting = self.every;
            self.burn(hiss);
        }
        self.waiting -= 1;
        let p = &self.past;
        // D'abord entre les deux pas du calcul des gaz (une courbe qui passe par ses voisins), puis
        // sur le second.
        let [gas, front, road, wind] = if self.every == 2 && self.waiting == 1 {
            std::array::from_fn(|k| 0.5625 * (p[1][k] + p[2][k]) - 0.0625 * (p[0][k] + p[3][k]))
        } else {
            p[2]
        };
        let gas = gas + hiss * m.jet * (0.3 + self.flow.abs());

        if m.chip_step > 0.0 {
            let before = self.phases.chip;
            if advance(&mut self.phases.chip, m.chip_step) < before {
                self.knock += 60.0;
            }
        }
        if m.tappet > 0.0 {
            let before = self.phases.tappet;
            if advance(&mut self.phases.tappet, m.tappet_step) < before {
                self.knock += m.tappet;
            }
        }
        // À l'avant : admission, mécanique, pignons, turbo.
        let mut front = front;
        if m.thud > 0.0 {
            front += self.thud.run(self.flow) * m.thud;
        }
        if m.whine > 1e-5 {
            let p = advance(&mut self.phases.gear, m.gear_step);
            front += m.whine * (wave(p) + 0.35 * wave(2.0 * p));
        }
        if m.blower > 1e-5 {
            let p = advance(&mut self.phases.lobes, m.lobes_step);
            front += m.blower
                * (wave(p) + 0.45 * wave(2.0 * p) + 0.2 * wave(3.0 * p) + 0.5 * hiss * wave(p));
        }
        if self.design.turbo > 0.0 {
            let p = advance(&mut self.phases.turbo, m.turbo_step);
            let rush = hiss - self.turbo_low.run(hiss);
            front += m.whistle * (0.6 * wave(p) + 0.45 * rush);
            if self.release > 1e-3 {
                let f = advance(&mut self.phases.flutter, m.flutter_step);
                let flutter = 0.65 + 0.35 * wave(f);
                front += self.hiss.run(hiss) * self.release * self.design.turbo * flutter * 0.8;
            }
        }
        if m.electric > 0.0 {
            // Ondulations du couple : multiples de la rotation.
            for (p, (order, share)) in self.phases.electric.iter_mut().zip([
                (4.0, 0.30),
                (8.0, 0.55),
                (24.0, 0.35),
                (48.0, 0.10),
            ]) {
                front += m.electric * share * wave(advance(p, m.electric_step * order));
            }
        }

        self.heard = [gas, front];

        // Pneus et vent : ils restent quand le moteur s'arrête.
        let road = road + self.tyres.sample(&mut self.noise) * self.target.tyre_volume;

        // L'habitacle garde le grave et étouffe le reste.
        let k = self.gain * self.design.volume * on;
        let gas = gas * k * m.behind;
        let mut behind = gas + road;
        behind = Low::twice(&mut self.cabin, behind);
        if m.boom > 1e-3 {
            behind += self.boom.run(gas) * m.boom;
        }
        let y = behind + self.dash.run(front * k * m.ahead) + wind;
        // Crêtes arrondies plutôt que coupées.
        y / (1.0 + 0.7 * y * y).sqrt()
    }

    /// Un pas du calcul des gaz : cylindres, lignes d'échappement, admission et bloc.
    fn burn(&mut self, hiss: f32) {
        self.past.rotate_left(1);
        let m = self.now;
        // Un bruit calculé une fois sur deux a deux fois plus d'énergie dans le grave.
        let calm = if self.every == 2 { FRAC_1_SQRT_2 } else { 1.0 };
        let rush = hiss * calm;
        let mut road = self.roll.run(rush) * m.roll + self.rumble.run(rush) * m.hum;
        road += hiss * m.spray;
        let gust = 1.0 + 9.0 * self.gust.run(rush);
        let wind = Low::twice(&mut self.wind, rush) * m.wind * gust * 6.0;
        self.knock *= self.knock_decay;
        let hit = rush * (self.knock * m.mechanical + m.chatter);
        let metal = self.ticking[0].run(hit) * 0.34 + self.ticking[1].run(hit) * 0.18;
        self.past[3] = [0.0, metal, road, wind];
        if self.gas.count == 0 {
            return;
        }
        let mut back = [0.0; 2];
        for (b, pipe) in back.iter_mut().zip(&mut self.pipes) {
            *b = pipe.arrive();
        }
        let revs = self.live.rpm / self.design.redline_rpm;
        let limited = revs > 0.992 && self.live.load > 0.5;
        let (dead, pops, knock) = (self.target.faults.dead, self.pops, &mut self.knock);
        let share = |i: usize, noise: &mut Noise| {
            // Un cylindre mort ne fait que pomper de l'air.
            if dead >> i & 1 != 0 {
                return 1e-3;
            }
            *knock += 0.6 + 0.4 * noise.next().abs();
            // Rupteur : au régime maximal, une explosion sur deux est coupée.
            f32::from(!(limited && noise.next() > 0.0))
        };
        let [line, all, _] = self.joints;
        let (sent, block) = self.gas.step(back, line, all, &mut self.noise, share);
        if pops > 0.0 {
            // L'essence qui reste brûle dans l'échappement.
            let each = self.gas.demand.turn / 720.0 * self.gas.count as f32;
            if self.noise.next().abs() < pops * each {
                let i = (self.noise.next().abs() * self.gas.count as f32) as usize;
                let size = 26_000.0 * (0.35 + self.noise.next().abs());
                self.gas.burst(i.min(self.gas.count - 1), size);
            }
        }
        let mut gas = 0.0;
        for (i, (pipe, near)) in self.pipes.iter_mut().zip(self.sides).enumerate() {
            gas += near * pipe.send(sent[i]) * self.joints[2][i];
        }
        gas *= FLOW;
        let gas = gas - self.bass.run(gas);
        // Dehors, on entend les variations du débit : un bout de tuyau rayonne mieux l'aigu.
        let rate = self.rate / self.every as f32;
        let rise = (gas - self.before) * rate * RADIATED * m.exhaust;
        self.before = gas;
        self.flow = gas * m.exhaust;
        // Tourbillons au bord de la sortie.
        let rise = rise * (1.0 + m.breath * self.eddies.run(hiss));
        let air = self.gas.drawn * m.intake * (1.0 + 0.10 * hiss);
        let air = self.intake[0].run(air) * 1.6 + self.intake[1].run(air) * 1.5;
        self.past[3][0] = rise;
        self.past[3][1] += air + block * m.block;
    }
}
