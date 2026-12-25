//! Bruit des pneus qui glissent, roue par roue.
//!
//! Sur un sol dur et sec, les pavés de gomme collent au sol, se tendent, lâchent et reviennent,
//! environ mille fois par seconde : c'est le crissement. Chaque roue a son oscillateur, tiré par
//! un frottement qui faiblit quand la gomme glisse plus vite ; la note, ses harmoniques et sa
//! baisse quand la voiture ralentit sortent du calcul. Les vrais dérapages enregistrés (voir
//! `examples/derapages.rs`) ont leur note entre 900 et 1 600 Hz, trois à cinq harmoniques de plus
//! en plus faibles, et un souffle de gomme râpée jusqu'à 8 kHz.
//!
//! Sur un sol meuble, rien ne colle : la gomme laboure. Des cailloux tapent, la terre s'arrache,
//! l'herbe amortit tout.

use super::drive::TyreGround;
use super::synth::{Low, Noise, Ring};

/// Roues entendues au plus.
pub const TYRES: usize = 4;

/// Un pneu, tel que l'oreille le reçoit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TyreNoise {
    /// Vitesse de la gomme par rapport au sol (m/s) ; 0 : elle roule.
    pub slide: f32,
    /// Charge, relative à celle de la voiture arrêtée.
    pub load: f32,
    /// Part de la gomme qui a décroché (0 : elle tient, 1 : tout glisse).
    pub loose: f32,
    /// Sol sous cette roue.
    pub ground: TyreGround,
}

impl Default for TyreNoise {
    fn default() -> Self {
        Self {
            slide: 0.0,
            load: 1.0,
            loose: 0.0,
            ground: TyreGround::Asphalt,
        }
    }
}

/// Voix d'un sol, sec.
#[derive(Clone, Copy, Default)]
struct Voice {
    /// Crissement : force, et note d'une roue à sa charge de repos (Hz).
    squeal: f32,
    pitch: f32,
    /// Gomme râpée : force, et bande (Hz).
    scrape: f32,
    low: f32,
    high: f32,
    /// Grains arrachés : force, nombre par mètre glissé, note moyenne (Hz).
    grain: f32,
    per_metre: f32,
    grain_hz: f32,
    /// Sol labouré : force et hauteur (Hz).
    plough: f32,
    plough_hz: f32,
    /// Joints entre pavés (part du son qu'ils coupent).
    joints: f32,
}

impl Voice {
    fn of(ground: TyreGround) -> Self {
        let v = |squeal: [f32; 2], scrape: [f32; 3], grain: [f32; 3], plough: [f32; 2]| Self {
            squeal: squeal[0],
            pitch: squeal[1],
            scrape: scrape[0],
            low: scrape[1],
            high: scrape[2],
            grain: grain[0],
            per_metre: grain[1],
            grain_hz: grain[2],
            plough: plough[0],
            plough_hz: plough[1],
            joints: 0.0,
        };
        let none = [0.0, 10.0, 2000.0];
        match ground {
            TyreGround::Asphalt => v([1.0, 1080.0], [0.50, 600.0, 2600.0], none, [0.10, 200.0]),
            // Plus lisse : la gomme colle mieux, la note est plus haute et plus pure.
            TyreGround::Concrete => v([1.1, 1290.0], [0.30, 800.0, 3300.0], none, [0.06, 200.0]),
            TyreGround::Cobbles => Self {
                joints: 0.85,
                ..v([0.6, 960.0], [0.6, 400.0, 2400.0], none, [0.45, 170.0])
            },
            TyreGround::Gravel => v(
                [0.0, 1000.0],
                [0.75, 300.0, 3000.0],
                [1.0, 70.0, 1700.0],
                [0.42, 330.0],
            ),
            TyreGround::Dirt => v(
                [0.0, 1000.0],
                [0.75, 200.0, 1500.0],
                [0.40, 22.0, 900.0],
                [0.45, 240.0],
            ),
            // Les brins plient et se déchirent, la terre humide amortit : ni note, ni aigu.
            TyreGround::Grass => v(
                [0.0, 1000.0],
                [0.70, 180.0, 950.0],
                [0.12, 38.0, 520.0],
                [0.40, 210.0],
            ),
            TyreGround::Sand => v([0.0, 1000.0], [0.7, 300.0, 2200.0], none, [0.4, 200.0]),
            TyreGround::Snow => v(
                [0.0, 1000.0],
                [0.3, 300.0, 1900.0],
                [0.35, 60.0, 700.0],
                [0.35, 220.0],
            ),
            TyreGround::Ice => v([0.0, 1000.0], [0.22, 1200.0, 6500.0], none, [0.05, 200.0]),
            TyreGround::Wood => v([0.6, 760.0], [0.4, 300.0, 2600.0], none, [0.4, 170.0]),
            TyreGround::Metal => v([0.8, 1450.0], [0.4, 900.0, 5000.0], none, [0.3, 220.0]),
        }
    }

    /// Le même sol sous l'eau : le film empêche la gomme de coller, elle chuinte.
    fn wet(self, water: f32) -> Self {
        let film = water.clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * film;
        Self {
            squeal: self.squeal * (1.0 - film).powi(2),
            scrape: self.scrape * mix(1.0, 0.8),
            low: mix(self.low, self.low.max(1500.0)),
            high: mix(self.high, self.high.max(6500.0)),
            grain: self.grain * mix(1.0, 0.6),
            ..self
        }
    }

    /// Glisse vers `to` : une roue passe d'un sol à l'autre sans claquer.
    fn glide(&mut self, to: &Self, k: f32) {
        for (v, t) in [
            (&mut self.squeal, to.squeal),
            (&mut self.pitch, to.pitch),
            (&mut self.scrape, to.scrape),
            (&mut self.low, to.low),
            (&mut self.high, to.high),
            (&mut self.grain, to.grain),
            (&mut self.per_metre, to.per_metre),
            (&mut self.grain_hz, to.grain_hz),
            (&mut self.plough, to.plough),
            (&mut self.plough_hz, to.plough_hz),
            (&mut self.joints, to.joints),
        ] {
            *v += (t - *v) * k;
        }
    }
}

/// Pavés de gomme d'une roue, qui collent et décrochent. Vitesses en parts de celle du
/// glissement.
#[derive(Clone, Copy, Default)]
struct Block {
    bend: f32,
    speed: f32,
    drift: Low,
    grit: [Low; 2],
    /// Réglages jusqu'à la prochaine mise à jour.
    step: f32,
    pull: f32,
    level: f32,
}

/// Frottement (parts de la charge) selon la vitesse relative : il monte tout de suite, puis
/// faiblit quand la gomme glisse plus vite.
#[inline]
fn friction(v: f32) -> f32 {
    let a = v.abs();
    (v / (a + 0.07)) * (0.45 + 1.1 / (1.0 + 2.2 * a))
}

/// Frottement à la vitesse du glissement : il ne fait que tendre la gomme.
const STEADY: f32 = (0.45 + 1.1 / 3.2) / 1.07;
/// Perte de la gomme : elle amortit fort.
const LOSS: f32 = 0.05;
/// Les roues n'ont ni la même usure ni la même charge : leurs notes battent entre elles.
const SPREAD: [f32; TYRES] = [1.0, 1.062, 0.93, 1.135];

impl Block {
    #[inline]
    fn run(&mut self, noise: f32) -> f32 {
        // Le grain de la route fait trembler l'appui, donc la note et sa force.
        let drift = self.drift.run(noise);
        let grit = Low::twice(&mut self.grit, noise);
        let w = self.step * (1.0 + 2.5 * drift);
        let pull = self.pull * (1.0 + 6.0 * grit).max(0.0);
        let force = pull * (friction(1.0 - self.speed) - STEADY) - self.bend - LOSS * self.speed;
        // Assez de bruit pour repartir de rien.
        self.speed += w * (force + 0.05 * noise);
        self.speed = self.speed.clamp(-4.0, 4.0);
        self.bend += w * self.speed;
        // La pression suit l'accélération de la gomme.
        force * self.level * (1.0 + 11.0 * grit).max(0.1)
    }
}

/// Grain qui tape : cailloux, mottes.
#[derive(Clone, Copy, Default)]
struct Grain {
    ring: Ring,
    kick: f32,
    fade: f32,
}

/// Tous les pneus d'un véhicule.
#[derive(Clone)]
pub(super) struct Tyres {
    voices: [Voice; TYRES],
    slide: [f32; TYRES],
    load: [f32; TYRES],
    loose: [f32; TYRES],
    blocks: [Block; TYRES],
    /// Caisse d'air du pneu et coin entre la gomme et la route : ils portent le crissement.
    horn: Ring,
    scrape_low: Low,
    /// Sous 60 Hz, un pneu ne rayonne plus rien.
    depth: Low,
    scrape_high: [Low; 2],
    plough: [Low; 2],
    lumps: Low,
    grains: [Grain; 3],
    next: usize,
    rate: f32,
    scrape: f32,
    ploughing: f32,
    grain: f32,
    grain_hz: f32,
    chance: f32,
    joint: f32,
    joint_step: f32,
    joints: f32,
    squealing: bool,
    active: bool,
}

impl Tyres {
    pub(super) fn new() -> Self {
        Self {
            voices: [Voice::of(TyreGround::Asphalt); TYRES],
            slide: [0.0; TYRES],
            load: [1.0; TYRES],
            loose: [0.0; TYRES],
            blocks: [Block::default(); TYRES],
            horn: Ring::default(),
            scrape_low: Low::default(),
            depth: Low::default(),
            scrape_high: [Low::default(); 2],
            plough: [Low::default(); 2],
            lumps: Low::default(),
            grains: [Grain::default(); 3],
            next: 0,
            rate: 48_000.0,
            scrape: 0.0,
            ploughing: 0.0,
            grain: 0.0,
            grain_hz: 2000.0,
            chance: 0.0,
            joint: 0.0,
            joint_step: 0.0,
            joints: 0.0,
            squealing: false,
            active: false,
        }
    }

    pub(super) fn set_rate(&mut self, rate: f32) {
        self.rate = rate;
        self.horn = Ring::at(1900.0, 0.55, rate);
        self.lumps = Low::at(14.0, rate);
        self.depth = Low::at(60.0, rate);
        for (i, b) in self.blocks.iter_mut().enumerate() {
            b.drift = Low::at(5.0 + i as f32, rate);
            b.grit = [Low::at(45.0 + 9.0 * i as f32, rate); 2];
        }
    }

    /// Suit les roues, une fois tous les `dt` secondes.
    pub(super) fn update(&mut self, wheels: &[TyreNoise; TYRES], water: f32, dt: f32) {
        let k = 1.0 - (-dt / 0.03).exp();
        let (mut power, mut metres) = (0.0, 0.0);
        let mut bed = Voice::default();
        self.squealing = false;
        for (i, wheel) in wheels.iter().enumerate() {
            self.slide[i] += (wheel.slide - self.slide[i]) * k;
            self.load[i] += (wheel.load - self.load[i]) * k;
            self.loose[i] += (wheel.loose - self.loose[i]) * k;
            let (slide, load, loose) = (self.slide[i], self.load[i], self.loose[i]);
            let voice = Voice::of(wheel.ground).wet(water);
            // Une roue muette prend tout de suite la voix de son nouveau sol.
            self.voices[i].glide(&voice, if loose < 1e-3 { 1.0 } else { k });
            let voice = self.voices[i];

            // Puissance perdue en frottement : elle fait le bruit.
            let effort = loose * load.max(0.0).sqrt();
            let pace = slide / (slide + 4.0);
            let b = &mut self.blocks[i];
            b.level = voice.squeal * effort * pace * 0.32;
            // Plus la gomme glisse vite, moins elle reste collée : la note monte. Écrasée, elle
            // est plus molle : la note descend.
            let hz = voice.pitch * SPREAD[i] * (0.78 + 0.62 * slide / (slide + 7.0))
                / load.clamp(0.3, 3.0).powf(0.18);
            b.step = std::f32::consts::TAU * hz.min(self.rate * 0.12) / self.rate;
            // Trop vite, ou à peine glissée, la gomme ne recolle plus aussi bien.
            b.pull = 2.3 * loose.sqrt() * (1.0 - 0.45 * slide / (slide + 22.0));
            self.squealing |= b.level > 1e-4;

            let share = effort * pace;
            power += share;
            metres += loose * slide;
            for (v, t) in [
                (&mut bed.scrape, voice.scrape),
                (&mut bed.low, voice.low),
                (&mut bed.high, voice.high),
                (&mut bed.grain, voice.grain),
                (&mut bed.per_metre, voice.per_metre),
                (&mut bed.grain_hz, voice.grain_hz),
                (&mut bed.plough, voice.plough),
                (&mut bed.plough_hz, voice.plough_hz),
                (&mut bed.joints, voice.joints),
            ] {
                *v += t * share;
            }
        }
        self.active = power > 1e-4;
        if !self.active {
            return;
        }
        let mean = |v: f32| v / power;
        // Quatre roues ne font pas quatre fois le bruit d'une seule.
        let loud = power.sqrt();
        self.scrape = mean(bed.scrape) * loud;
        self.ploughing = mean(bed.plough) * loud;
        self.grain = mean(bed.grain) * loud;
        self.grain_hz = mean(bed.grain_hz);
        self.chance = (mean(bed.per_metre) * metres / self.rate).min(0.05);
        self.joints = mean(bed.joints);
        self.joint_step = metres / 0.11 / (TYRES as f32 * self.rate);
        self.scrape_low.tune(mean(bed.low), self.rate);
        for f in &mut self.scrape_high {
            f.tune(mean(bed.high), self.rate);
        }
        for f in &mut self.plough {
            f.tune(mean(bed.plough_hz), self.rate);
        }
    }

    #[inline]
    pub(super) fn sample(&mut self, noise: &mut Noise) -> f32 {
        if !self.active {
            return 0.0;
        }
        let hiss = noise.next();
        // La gomme mord par paquets.
        let lumps = 1.0 + 16.0 * self.lumps.run(hiss);
        let lumps = lumps.clamp(0.25, 2.2);
        let mut cut = 1.0;
        if self.joints > 0.01 {
            self.joint += self.joint_step;
            self.joint -= self.joint.floor();
            let top = (self.joint * std::f32::consts::PI).sin();
            cut = 1.0 - self.joints * (1.0 - top * top.sqrt());
        }
        let mut out = 0.0;
        if self.squealing {
            let mut cry = 0.0;
            for b in &mut self.blocks {
                if b.level > 1e-4 {
                    cry += b.run(noise.next());
                }
            }
            out += (0.34 * cry + 0.9 * self.horn.run(cry)) * cut;
        }
        let band = Low::twice(&mut self.scrape_high, hiss);
        let band = band - self.scrape_low.run(band);
        out += band * self.scrape * lumps * cut;
        let earth = Low::twice(&mut self.plough, hiss);
        let earth = earth - self.depth.run(earth);
        out += earth * self.ploughing * lumps * (1.6 - 0.6 * cut) * 4.0;
        if self.grain > 1e-3 {
            if noise.next().abs() < self.chance {
                let size = noise.next().abs();
                let hz = self.grain_hz * (0.45 + 1.4 * noise.next().abs());
                let g = &mut self.grains[self.next];
                g.ring.tune(hz, 3.0, self.rate);
                g.kick = 0.25 + 2.2 * size * size * size;
                g.fade = (-hz / (1.5 * self.rate)).exp();
                self.next = (self.next + 1) % self.grains.len();
            }
            let mut stones = 0.0;
            for g in &mut self.grains {
                stones += g.ring.run(g.kick * hiss);
                g.kick *= g.fade;
            }
            out += stones * self.grain * 1.4;
        }
        out
    }
}
