//! Synthèse du moteur, échantillon par échantillon, sur le fil audio.
//!
//! Chaque cylindre lâche une bouffée de gaz à l'ouverture de sa soupape. Les bouffées d'une même
//! rangée se suivent dans un tuyau ouvert, où elles rebondissent (résonances), se raidissent quand
//! elles sont fortes (le son devient cuivré), puis traversent le silencieux. L'admission aspire à
//! l'avant, la mécanique claque, le turbo siffle ; pneus et vent s'ajoutent. Rien n'est joué
//! depuis un fichier, rien n'est alloué une fois le son lancé.

use std::f32::consts::{PI, TAU};

use super::design::{EngineSound, MAX_CYLINDERS};
use super::drive::{MotorFaults, TyreGround};
use super::tyres::{TYRES, TyreNoise, Tyres};

/// Échantillons entre deux mises à jour des réglages.
const STEP: usize = 32;
/// Ligne à retard d'un échappement : 10 m aller et retour à 96 kHz.
const PIPE: usize = 4096;
/// Vitesse du son dans les gaz chauds (m/s).
const HOT_SOUND: f32 = 480.0;
/// Durée d'une bouffée d'échappement d'un cylindre d'un demi-litre (s).
const PULSE_SECS: f32 = 0.0019;
/// Points de la forme d'une bouffée, et sa longueur en durées de bouffée.
const SHAPE: usize = 256;
const SHAPE_LENGTH: f32 = 4.0;
/// Angle pendant lequel une soupape d'échappement est ouverte (degrés).
const OPEN: f32 = 245.0;
/// Niveau efficace visé à pleine charge, aux trois quarts du régime maximal.
const FULL_RMS: f32 = 0.2;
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

    #[inline]
    pub(super) fn run(&mut self, x: f32) -> f32 {
        let y = self.g * (x - self.x[1]) - self.a1 * self.y[0] - self.a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Un cylindre.
#[derive(Clone, Copy, Default)]
struct Cylinder {
    bank: usize,
    /// Angle (degrés sur deux tours) depuis l'ouverture de sa soupape d'échappement.
    angle: f32,
    /// Écart fixe de ce cylindre, et force de son cycle en cours.
    spread: f32,
    strength: f32,
}

/// Un échappement.
#[derive(Clone)]
struct Pipe {
    line: Box<[f32; PIPE]>,
    write: usize,
    /// Aller et retour dans la ligne entière et dans le collecteur (échantillons).
    long: usize,
    short: usize,
    echo: Low,
    echo_short: Low,
    before: f32,
}

impl Pipe {
    fn new() -> Self {
        Self {
            line: Box::new([0.0; PIPE]),
            write: 0,
            long: 100,
            short: 30,
            echo: Low::default(),
            echo_short: Low::default(),
            before: 0.0,
        }
    }

    #[inline]
    fn run(&mut self, x: f32, steep: f32) -> f32 {
        let mask = PIPE - 1;
        let back = |n: usize| self.line[self.write.wrapping_sub(n) & mask];
        // Bout ouvert : l'onde revient à l'envers. Entrée du silencieux : un peu à l'endroit.
        let y = x - 0.56 * self.echo.run(back(self.long))
            + 0.22 * self.echo_short.run(back(self.short));
        self.line[self.write & mask] = y;
        self.write = self.write.wrapping_add(1);
        // Une onde forte rattrape sa base : front raide, son cuivré.
        let slope = (y - self.before) * (steep * y).clamp(-1.6, 1.6);
        self.before = y;
        y + slope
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
}

/// Oscillateurs lents ou sifflants (phases en tours).
#[derive(Clone, Copy, Default)]
struct Phases {
    gear: f32,
    turbo: f32,
    flutter: f32,
    chip: f32,
    electric: [f32; 4],
}

/// Un moteur, prêt à être calculé.
#[derive(Clone)]
pub struct Synth {
    design: EngineSound,
    rate: f32,
    gain: f32,
    target: MotorState,
    fresh: bool,
    live: Live,
    noise: Noise,
    shape: Box<[f32; SHAPE + 2]>,
    cylinders: [Cylinder; MAX_CYLINDERS],
    count: usize,
    pipes: [Pipe; 2],
    /// Force de chaque sortie : l'oreille est rarement à égale distance des deux.
    sides: [f32; 2],
    muffler: [Low; 2],
    chamber: Pipe,
    bass: Low,
    body: Low,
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
    turn: f32,
    inverse_pulse: f32,
    push: f32,
    exhaust: f32,
    breath: f32,
    intake: f32,
    steep: f32,
    mechanical: f32,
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
    electric_step: f32,
    flutter_step: f32,
    /// Coups d'une dent cassée, et du moteur dans la caisse.
    chip_step: f32,
    thud: f32,
}

#[inline]
fn advance(phase: &mut f32, step: f32) -> f32 {
    *phase += step;
    *phase -= phase.floor();
    *phase
}

#[inline]
fn wave(phase: f32) -> f32 {
    (phase * TAU).sin()
}

impl Synth {
    /// Moteur de caractère `design`, réglé pour sonner aussi fort que les autres à pleine charge.
    #[must_use]
    pub fn new(design: &EngineSound) -> Self {
        let mut trial = Self::raw(design, 48_000.0);
        let (rpm, speed) = (trial.design.redline_rpm * 0.75, 0.0);
        trial.set(MotorState {
            rpm,
            load: 1.0,
            speed: if trial.design.electric() { 30.0 } else { speed },
            ..MotorState::default()
        });
        let mut out = [0.0; 480];
        let mut power = 0.0;
        for i in 0..20 {
            trial.render(&mut out);
            if i >= 6 {
                power += out.iter().map(|v| v * v).sum::<f32>();
            }
        }
        let rms = (power / (14.0 * 480.0)).sqrt();
        // Un moteur électrique est bien plus discret.
        let quiet = if design.electric() { 0.3 } else { 1.0 };
        let mut made = Self::raw(design, 48_000.0);
        made.gain = quiet * FULL_RMS / rms.max(1e-6);
        made
    }

    fn raw(design: &EngineSound, rate: f32) -> Self {
        let design = design.safe();
        let sides = [1.0, if design.cross_plane { 0.5 } else { 0.8 }];
        let mut noise = Noise(0x9E37_79B9 ^ (design.cylinders * 7919));
        let mut cylinders = [Cylinder::default(); MAX_CYLINDERS];
        let fires = design.firing();
        for (c, (at, bank)) in cylinders.iter_mut().zip(&fires) {
            c.bank = *bank;
            // Collecteurs de longueurs inégales : chaque bouffée arrive un peu décalée.
            c.angle = (720.0 - at + noise.next() * 9.0 * design.roughness).rem_euclid(720.0);
            c.spread = 1.0 + 0.32 * design.roughness * noise.next();
            c.strength = c.spread;
        }
        let mut shape = Box::new([0.0; SHAPE + 2]);
        for (i, v) in shape.iter_mut().take(SHAPE).enumerate() {
            let x = i as f32 / SHAPE as f32 * SHAPE_LENGTH;
            let end = 1.0 - (x / SHAPE_LENGTH).powi(3);
            *v = (1.0 - (-13.0 * x).exp()).powi(2) * (-1.35 * x).exp() * end * 1.6;
        }
        let mut synth = Self {
            design,
            rate,
            gain: 1.0,
            target: MotorState::default(),
            fresh: true,
            live: Live::default(),
            noise,
            shape,
            cylinders,
            count: fires.len(),
            pipes: [Pipe::new(), Pipe::new()],
            sides,
            muffler: [Low::default(); 2],
            chamber: Pipe::new(),
            bass: Low::default(),
            body: Low::default(),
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
        let d = &self.design;
        let trip = |metres: f32| ((2.0 * metres / HOT_SOUND * rate) as usize).clamp(4, PIPE - 1);
        for (i, pipe) in self.pipes.iter_mut().enumerate() {
            // Les deux lignes d'un V ne font jamais tout à fait la même longueur.
            let uneven = 1.0 + 0.06 * i as f32;
            pipe.long = trip(d.exhaust_length * uneven);
            pipe.short = trip(0.55 * (0.7 + 0.15 * d.displacement.min(4.0)) * uneven);
            pipe.echo = Low::at(1400.0, rate);
            pipe.echo_short = Low::at(2600.0, rate);
        }
        self.chamber.long = trip(0.52);
        self.chamber.short = trip(0.31);
        self.chamber.echo = Low::at(900.0, rate);
        self.chamber.echo_short = Low::at(1500.0, rate);
        let open = 420.0 + 8500.0 * (1.0 - d.muffler).powi(2);
        self.muffler = [Low::at(open, rate), Low::at(open * 1.6, rate)];
        let size = (2.0 / d.displacement).powf(0.3);
        self.bass = Low::at(28.0, rate);
        self.body = Low::at(420.0 * size.clamp(0.6, 1.5), rate);
        self.intake = [
            Ring::at(135.0 * size.clamp(0.5, 1.8), 1.6, rate),
            Ring::at(480.0 * size.clamp(0.6, 1.6), 2.0, rate),
        ];
        self.knock_decay = (-1.0 / (0.0016 * rate)).exp();
        self.ticking = [
            Ring::at(1500.0 * size.clamp(0.5, 1.4), 2.5, rate),
            Ring::at(3400.0, 1.8, rate),
        ];
        self.boom = Ring::at(82.0, 1.4, rate);
        self.thud = Ring::at(46.0, 2.2, rate);
        self.hiss = Ring::at(2300.0, 0.9, rate);
        self.turbo_low = Low::at(4500.0, rate);
        self.roll = Ring::at(950.0, 0.7, rate);
        self.rumble = Low::at(130.0, rate);
        self.tyres.set_rate(rate);
        self.wind = [Low::at(650.0, rate), Low::at(260.0, rate)];
        self.gust = Low::at(1.2, rate);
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
        ] {
            *v += (wanted - *v) * glide(secs);
        }

        let revs = (l.rpm / d.redline_rpm).clamp(0.0, 1.1);
        // Au ralenti, un gros arbre à cames fait boiter le régime.
        let slow = (1.0 - (l.rpm - d.idle_rpm) / (1.5 * d.idle_rpm).max(1.0)).clamp(0.0, 1.0);
        let hunt = self.lope.run(self.noise.next() * 14.0) * d.roughness * slow;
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

        let size = (d.displacement / d.cylinders as f32 / 0.5).powf(0.33);
        let pulse = PULSE_SECS * size.clamp(0.5, 2.2);
        // À vide et au ralenti, un peu plus fort qu'en vrai : l'écart réel ne tient pas sous une
        // musique.
        let gas = (0.19 + 0.81 * l.load.powf(0.8)) * (1.0 + 0.9 * slow * (1.0 - l.load));
        let open = 1.0 - d.muffler;
        let near = l.inside;
        let rolling = l.contact * (l.speed / 30.0).powf(1.5).min(3.0);
        self.tyres.update(&t.tyres, l.wet, dt);
        let out = 1.0 - near;
        // Sans courroie, les accessoires ne tournent plus.
        let quiet = if t.faults.belt { 0.45 } else { 1.0 };
        self.now = Mix {
            turn: turning * 6.0 / self.rate,
            inverse_pulse: SHAPE as f32 / SHAPE_LENGTH / (pulse * (turning * 6.0).max(1.0)),
            push: 0.25 * revs,
            exhaust: gas * (0.75 + 0.35 * revs),
            breath: 0.10 * l.load * revs * (0.3 + open),
            intake: 1.5 * d.intake * (0.06 + 0.94 * l.load) * (0.4 + 0.8 * revs),
            steep: 1.7 * open * gas,
            mechanical: d.mechanical * quiet * (0.25 + 0.6 * revs)
                + 1.6 * d.diesel * (0.55 + 0.6 * l.load),
            chatter: 0.05 * d.mechanical * quiet * revs,
            whine: 0.09 * d.gear_whine * (0.25 + l.load) * (l.speed / 15.0).min(1.0),
            whistle: 0.10 * d.turbo * self.spool.powi(2),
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

    /// Explosion du cylindre `i` : force de son prochain cycle.
    fn fire(&mut self, i: usize) {
        let d = &self.design;
        let revs = self.live.rpm / d.redline_rpm;
        let steady = 0.03 + 0.30 * d.roughness * (1.0 - revs).max(0.0).powi(2);
        let mut strength = self.cylinders[i].spread * (1.0 + steady * self.noise.next());
        // Rupteur : au régime maximal, une explosion sur deux est coupée.
        if revs > 0.992 && self.live.load > 0.5 && self.noise.next() > 0.0 {
            strength *= 0.1;
        }
        if self.pops > 0.0 && self.noise.next().abs() < self.pops {
            strength *= 5.0 + 5.0 * self.noise.next().abs();
        }
        // Un cylindre mort ne fait que pomper de l'air.
        if self.target.faults.dead >> i & 1 != 0 {
            self.cylinders[i].strength = 0.05 * strength;
            return;
        }
        self.cylinders[i].strength = strength;
        self.knock += 0.6 + 0.4 * self.noise.next().abs();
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
        let mut flow = [0.0_f32; 2];
        let mut suck = 0.0;
        for i in 0..self.count {
            let c = &mut self.cylinders[i];
            c.angle += m.turn;
            if c.angle >= 720.0 {
                c.angle -= 720.0;
                self.fire(i);
            }
            let c = &self.cylinders[i];
            if c.angle < OPEN {
                let x = c.angle * m.inverse_pulse;
                let mut q = m.push * (c.angle * (PI / OPEN)).sin();
                if x < SHAPE as f32 {
                    let k = x as usize;
                    let (a, b) = (self.shape[k], self.shape[k + 1]);
                    q += (a + (b - a) * (x - k as f32)) * (1.0 - c.angle / OPEN);
                }
                flow[c.bank] += q * c.strength;
            } else if c.angle < 465.0 {
                // Admission : la soupape s'ouvre quand l'autre se ferme.
                let x = (c.angle - OPEN) * (1.0 / 220.0);
                suck += 4.0 * x * (1.0 - x);
            }
        }

        // Échappement.
        let mut gas = 0.0;
        for ((pipe, q), near) in self.pipes.iter_mut().zip(flow).zip(self.sides) {
            let x = q * m.exhaust;
            gas += near * pipe.run(x + hiss * x.abs() * m.breath, m.steep);
        }
        let muffled = self.chamber.run(gas, 0.0);
        let share = self.design.muffler;
        let gas = gas + (muffled * 0.8 - gas) * share;
        let gas = Low::twice(&mut self.muffler, gas);
        let gas = gas - self.bass.run(gas);
        // Un bout de tuyau rayonne mieux l'aigu que le grave.
        let gas = 0.42 * gas + 1.5 * (gas - self.body.run(gas));

        if m.chip_step > 0.0 {
            let before = self.phases.chip;
            if advance(&mut self.phases.chip, m.chip_step) < before {
                self.knock += 14.0;
            }
        }
        // À l'avant : admission, mécanique, pignons, turbo.
        let air = suck * m.intake * (1.0 + 0.10 * hiss);
        let air = self.intake[0].run(air) * 1.6 + self.intake[1].run(air) * 1.5;
        self.knock *= self.knock_decay;
        let hit = hiss * (self.knock * m.mechanical + m.chatter);
        let metal = self.ticking[0].run(hit) * 1.3 + self.ticking[1].run(hit) * 0.8;
        let mut front = air + metal;
        if m.thud > 0.0 {
            front += self.thud.run(flow[0] + flow[1]) * m.thud;
        }
        if m.whine > 1e-5 {
            let p = advance(&mut self.phases.gear, m.gear_step);
            front += m.whine * (wave(p) + 0.35 * wave(2.0 * p));
        }
        if self.design.turbo > 0.0 {
            let p = advance(&mut self.phases.turbo, m.turbo_step);
            let rush = hiss - self.turbo_low.run(hiss);
            front += m.whistle * (0.6 * wave(p) + 0.45 * rush);
            if self.release > 1e-3 {
                let f = advance(&mut self.phases.flutter, m.flutter_step);
                let flutter = 0.65 + 0.35 * wave(f);
                front += self.hiss.run(hiss) * self.release * self.design.turbo * flutter * 1.6;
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

        // Pneus et vent : ils restent quand le moteur s'arrête.
        let mut road = self.roll.run(hiss) * m.roll + self.rumble.run(hiss) * m.hum;
        road += hiss * m.spray;
        road += self.tyres.sample(&mut self.noise) * self.target.tyre_volume;
        let gust = 1.0 + 9.0 * self.gust.run(hiss);
        let air = Low::twice(&mut self.wind, hiss) * m.wind * gust * 6.0;

        // L'habitacle garde le grave et étouffe le reste.
        let k = self.gain * self.design.volume * on;
        let gas = gas * k * m.behind;
        let mut behind = gas + road;
        behind = Low::twice(&mut self.cabin, behind);
        if m.boom > 1e-3 {
            behind += self.boom.run(gas) * m.boom;
        }
        let y = behind + self.dash.run(front * k * m.ahead) + air;
        // Crêtes arrondies plutôt que coupées.
        y / (1.0 + y.abs() * 0.35)
    }
}
