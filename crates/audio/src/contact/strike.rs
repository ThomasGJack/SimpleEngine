//! Son d'un choc et d'un frottement entre deux objets.

use std::f32::consts::PI;

use super::body::{AIR_IMPEDANCE, AIR_SPEED, Form, HIGHEST, bounded};
use super::{Burst, SoundBody};

/// Fréquence d'échantillonnage des sons calculés (Hz).
pub const RATE: u32 = 48_000;
/// Pression de référence des décibels (Pa).
pub(super) const QUIET: f32 = 2e-5;
/// Durée sur laquelle l'oreille juge un niveau (s) : pondération « Fast » des sonomètres.
pub(super) const FAST: f32 = 0.125;
/// Durée maximale d'un son de choc (s).
const LONGEST: f32 = 3.0;
/// Durée de la boucle d'un frottement (s), et de son raccord.
const LOOP: f32 = 1.5;
const SEAM: f32 = 0.2;
/// Part de l'énergie d'un choc qui peut passer en vibrations.
const VIBRATION_SHARE: f32 = 0.5;
/// Modes calculés ensemble.
const LANES: usize = 8;

/// Une vibration qui s'éteint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Partial {
    /// Fréquence (Hz).
    pub hz: f32,
    /// Extinction de l'amplitude (1/s).
    pub decay: f32,
    /// Amplitude à 1 m (Pa).
    pub pressure: f32,
}

/// Coup d'air d'un objet arrêté net : sa masse change de vitesse d'un bloc et pousse l'air
/// devant elle, avant même de vibrer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thud {
    /// Rayon de la boule de même volume (m).
    pub radius: f32,
    /// Changement de vitesse (m/s).
    pub speed: f32,
}

/// Coup d'air calculé au plus (s) : au-delà, la poussée est trop lente pour s'entendre. Sans
/// cette borne, un objet au poids absurde figeait la partie pendant dix secondes.
const LONGEST_THUD: f32 = 2.0;

impl Thud {
    /// Pression à 1 m, échantillon par échantillon, pour un choc de `contact` secondes.
    ///
    /// Boule rigide qui accélère, solution exacte au loin : ρ·c·v·(a/r)·cos θ, à travers un
    /// passe-haut du second ordre accordé sur le temps que met le son à la traverser. La
    /// direction est prise en moyenne (cos² θ = 1/3).
    fn pressure(self, contact: f32) -> impl Iterator<Item = f32> {
        let rate = RATE as f32;
        let cross = self.radius / AIR_SPEED;
        let push = AIR_IMPEDANCE * self.speed * self.radius / 3.0_f32.sqrt();
        // Passe-haut s²T² / (2 + 2sT + s²T²), transformée bilinéaire.
        let k = 2.0 * rate * cross;
        let (k2, all) = (k * k, 2.0 + 2.0 * k + k * k);
        let (g, a1, a2) = (k2 / all, 2.0 * (2.0 - k2) / all, (2.0 - 2.0 * k + k2) / all);
        let secs = (contact + 12.0 * cross).min(LONGEST_THUD);
        let mut x = [0.0_f32; 2];
        let mut y = [0.0_f32; 2];
        (0..(secs * rate) as usize + 2).map(move |i| {
            let t = (i as f32 / rate / contact.max(1e-6)).min(1.0);
            let v = 0.5 - 0.5 * (PI * t).cos();
            let out = g * (v - 2.0 * x[0] + x[1]) - a1 * y[0] - a2 * y[1];
            x = [v, x[0]];
            y = [out, y[0]];
            push * out
        })
    }
}

/// Choc calculé, avant d'en faire un son.
#[derive(Debug, Clone, PartialEq)]
pub struct Strike {
    /// Vibrations des deux objets.
    pub partials: Vec<Partial>,
    /// Durée du contact (s).
    pub contact: f32,
    /// Bruit des grains d'un sol meuble : fréquence (Hz), durée (s), amplitude (Pa).
    pub grains: Option<[f32; 3]>,
    /// Coups d'air des deux objets.
    pub thuds: [Option<Thud>; 2],
    /// Niveau à 1 m (dB).
    pub level: f32,
    seed: u32,
}

/// Son prêt à jouer, de crête 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    /// Échantillons mono à [`RATE`] Hz.
    pub samples: Vec<f32>,
    /// Niveau à 1 m (dB).
    pub level: f32,
}

/// Suite de nombres au hasard, la même pour la même graine.
pub(super) struct Dice(pub(super) u32);

impl Dice {
    pub(super) fn next(&mut self) -> f32 {
        // xorshift32
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
    pub(super) fn signed(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

pub(super) fn decibels(pressure: f32) -> f32 {
    20.0 * (pressure / QUIET).max(1e-3).log10()
}

/// Durée d'un choc élastique (Hertz, *Contact Mechanics* de Johnson, éq. 11.24) :
/// 2,87·(m²/(R·E*²·v))^⅕, avec `radius` en m, `modulus` = E* en Pa.
#[must_use]
pub fn contact_time(mass: f32, radius: f32, modulus: f32, speed: f32) -> f32 {
    let [m, r, e, v] = [mass, radius, modulus, speed].map(f64::from);
    (2.87 * (m * m / (r * e * e * v)).powf(0.2)) as f32
}

/// Part de l'élan qui excite une vibration de `hz` : spectre d'une demi-sinusoïde de `time`
/// secondes, lissé au-delà de son premier creux.
pub(super) fn pulse(hz: f32, time: f32) -> f32 {
    let x = 2.0 * hz * time;
    if x < 1.5 && (x - 1.0).abs() > 1e-3 {
        ((PI * x / 2.0).cos() / (1.0 - x * x)).abs()
    } else if x < 1.5 {
        PI / 4.0
    } else {
        // Enveloppe des lobes suivants, raccordée à 1,5 (0,5657).
        0.5657 * 1.25 / (x * x - 1.0)
    }
}

/// Rayon, module et masse du contact entre deux objets.
fn meeting(a: &SoundBody, b: &SoundBody) -> (f32, f32, f32) {
    let series = |x: f32, y: f32| 1.0 / (1.0 / x + 1.0 / y);
    (
        series(a.tip_radius(), b.tip_radius()).clamp(1e-3, 10.0),
        series(a.substance.contact_modulus(), b.substance.contact_modulus()),
        series(a.struck_mass(), b.struck_mass()),
    )
}

/// Un choc plus rapide (m/s) vient d'une physique qui a échappé au jeu.
const FASTEST: f32 = 1000.0;

/// Choc de deux objets à `speed` m/s. `seed` change le point touché, donc le dosage des
/// vibrations, jamais leur hauteur.
#[must_use]
pub fn strike(a: &SoundBody, b: &SoundBody, speed: f32, seed: u32) -> Strike {
    strike_seen(a, b, speed, seed, None)
}

/// Comme [`strike`], entendu d'une direction : `facing` va de 0 (dans le plan de l'objet plat)
/// à 1 (face à lui). `None` : moyenne de toutes les directions.
#[must_use]
pub fn strike_seen(
    a: &SoundBody,
    b: &SoundBody,
    speed: f32,
    seed: u32,
    facing: Option<f32>,
) -> Strike {
    let speed = bounded(speed, [1e-3, FASTEST]);
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9) | 1);
    let (radius, modulus, mass) = meeting(a, b);
    let grain = a.substance.grain.max(b.substance.grain);
    // Un sol meuble s'enfonce au lieu de rebondir : l'arrêt dure des millisecondes.
    let contact = if grain > 0.0 {
        0.01 + 0.5 * grain
    } else {
        contact_time(mass, radius, modulus, speed)
    };
    let momentum = mass * speed;
    let mut partials = Vec::new();
    let mut vibration = 0.0;
    for body in [a, b] {
        for mode in body.modes().iter() {
            // Le point touché n'est ni toujours au ventre, ni toujours au nœud du mode.
            let place = (PI * dice.next()).sin().max(0.1);
            let velocity = momentum * pulse(mode.hz, contact) * place / mode.mass;
            vibration += 0.5 * mode.count * mode.mass * velocity * velocity;
            // Deux faces en opposition : 3·cos² θ en énergie, 1 en moyenne sur la sphère.
            let aim = facing.map_or(1.0, |f| {
                (1.0 - mode.beam + mode.beam * 3.0 * f * f).max(0.0).sqrt()
            });
            partials.push(Partial {
                hz: mode.hz,
                decay: mode.decay,
                pressure: velocity * mode.radiation * aim,
            });
        }
    }
    let thuds = [a, b].map(|body| {
        (body.mass.is_finite() && grain <= 0.0).then(|| Thud {
            radius: body.girth(),
            speed: momentum / body.mass,
        })
    });
    // Le reste de l'énergie du choc part en rebond et en écrasement.
    let available = VIBRATION_SHARE * 0.5 * mass * speed * speed;
    let limit = (available / vibration.max(1e-30)).sqrt().min(1.0);
    for p in &mut partials {
        p.pressure *= limit;
    }
    let grains = (grain > 0.0).then(|| {
        // Les grains se cognent entre eux, plus aigu quand ils sont petits. La part
        // d'énergie rendue à l'air (un cent-millième) est un réglage, pas une mesure.
        let hz = (30.0 / grain.max(0.002)).clamp(800.0, 9000.0);
        let secs = (0.04 + 3.0 * grain) * (1.0 + speed).sqrt();
        let moving = a.mass.min(b.mass).min(5.0);
        let energy = 0.5 * moving * speed * speed * 1e-5 * (grain / 0.012).sqrt();
        let pressure = (energy / secs * AIR_IMPEDANCE / (4.0 * PI)).sqrt();
        [hz, secs, pressure]
    });
    let puff: f32 = thuds
        .iter()
        .flatten()
        .map(|t| t.pressure(contact).map(|p| p * p).sum::<f32>() / RATE as f32)
        .sum();
    let heard: f32 = (partials.iter().map(|p| energy(p, FAST)).sum::<f32>() + puff) / FAST
        + grains.map_or(0.0, |[_, secs, p]| p * p * (secs / FAST).min(1.0));
    Strike {
        partials,
        contact,
        grains,
        thuds,
        level: decibels(heard.sqrt()),
        seed: dice.0,
    }
}

/// Vitesse d'une fissure rapide, en part de la vitesse du son dans une barre : environ
/// 1 500 m/s dans le verre, où le son va à 5 200 m/s.
const CRACK_SPEED: f32 = 0.29;
/// Éclats calculés un par un ; chacun porte l'énergie de ceux qu'il représente.
const SHARDS: u32 = 12;
/// Vibrations gardées dans le bruit d'une casse : les plus fortes.
const BURST_PARTIALS: usize = 160;

/// Bruit d'un objet qui casse. La matière était tendue ; chaque fissure la relâche d'un coup,
/// et les éclats se mettent à vibrer, chacun à la hauteur de sa taille. `shard` est un éclat
/// de taille moyenne. La chute des éclats fait ensuite ses propres chocs.
#[must_use]
pub fn shatter(shard: &SoundBody, burst: Burst, seed: u32) -> Strike {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9) | 1);
    let s = &shard.substance;
    let size = match shard.form {
        Form::Plate { a, .. } => a,
        Form::Bar { length, .. }
        | Form::Shell { length, .. }
        | Form::Vessel { height: length, .. } => length,
        Form::Ball { radius } => 2.0 * radius,
        Form::Block { size } | Form::Crate { size, .. } => size.abs().max_element(),
    };
    // La tension tombe pendant que la fissure traverse l'éclat.
    let release = size / (CRACK_SPEED * (s.young / s.density).sqrt()).max(1.0);
    let modes = shard.modes();
    let weights: Vec<f32> = modes
        .iter()
        .map(|m| m.count * pulse(m.hz, release).powi(2))
        .collect();
    let total: f32 = weights.iter().sum::<f32>().max(1e-30);
    let voices = burst.pieces.clamp(1, SHARDS);
    // Des sons sans rapport entre eux s'ajoutent en énergie, pas en amplitude.
    let each = VIBRATION_SHARE * burst.energy.max(0.0) / voices as f32;
    let mut partials = Vec::with_capacity(modes.len() * voices as usize);
    for _ in 0..voices {
        // Éclats de la moitié au double de la taille moyenne ; une plaque deux fois plus
        // petite sonne quatre fois plus haut, un bloc deux fois.
        let scale = 2.0_f32.powf(dice.signed());
        let higher = match shard.form {
            Form::Plate { .. } | Form::Bar { .. } => scale.powi(-2),
            _ => 1.0 / scale,
        };
        for (mode, weight) in modes.iter().zip(&weights) {
            let place = (PI * dice.next()).sin().max(0.1);
            let share = each * weight / total;
            let velocity = (2.0 * share / (mode.count * mode.mass)).sqrt() * place;
            let hz = mode.hz * higher;
            if hz < HIGHEST {
                partials.push(Partial {
                    hz,
                    decay: mode.decay * higher,
                    pressure: velocity * mode.radiation,
                });
            }
        }
    }
    partials.sort_by(|a, b| energy(b, FAST).total_cmp(&energy(a, FAST)));
    partials.truncate(BURST_PARTIALS);
    let heard = partials.iter().map(|p| energy(p, FAST)).sum::<f32>() / FAST;
    Strike {
        partials,
        contact: release,
        grains: None,
        thuds: [None; 2],
        level: decibels(heard.sqrt()),
        seed: dice.0,
    }
}

/// ∫p² d'une vibration pendant `secs` secondes (Pa²·s).
pub(super) fn energy(p: &Partial, secs: f32) -> f32 {
    p.pressure * p.pressure / (4.0 * p.decay) * (1.0 - (-2.0 * p.decay * secs).exp())
}

impl Strike {
    /// Vibrations données d'avance, après un contact de `contact` secondes.
    pub(crate) fn ringing(partials: Vec<Partial>, contact: f32) -> Self {
        let heard = partials.iter().map(|p| energy(p, FAST)).sum::<f32>() / FAST;
        Self {
            partials,
            contact,
            grains: None,
            thuds: [None; 2],
            level: decibels(heard.sqrt()),
            seed: 1,
        }
    }

    /// Durée mise pour perdre 60 dB (s), toutes vibrations réunies.
    #[must_use]
    pub fn t60(&self) -> f32 {
        let total: f32 = self.partials.iter().map(|p| energy(p, 60.0)).sum();
        let left = |t: f32| -> f32 {
            self.partials
                .iter()
                .map(|p| energy(p, 60.0) * (-2.0 * p.decay * t).exp())
                .sum()
        };
        let (mut low, mut high) = (0.0, 60.0);
        for _ in 0..40 {
            let middle = 0.5 * (low + high);
            if left(middle) > 1e-6 * total {
                low = middle;
            } else {
                high = middle;
            }
        }
        high
    }

    /// Hauteur moyenne pondérée par l'énergie (Hz) : ce qui fait dire « clair » ou « sourd ».
    #[must_use]
    pub fn brightness(&self) -> f32 {
        let (mut sum, mut weight) = (0.0, 0.0);
        for p in &self.partials {
            let e = energy(p, FAST);
            sum += e * p.hz;
            weight += e;
        }
        sum / weight.max(1e-30)
    }

    /// Calcule le son.
    #[must_use]
    pub fn render(&self) -> Rendered {
        normalize(self.pressures(), self.level)
    }

    /// Pression à 1 m (Pa), échantillon par échantillon.
    #[must_use]
    pub fn pressures(&self) -> Vec<f32> {
        let rate = RATE as f32;
        let peak = self
            .partials
            .iter()
            .map(|p| p.pressure)
            .fold(1e-9, f32::max);
        // Une vibration s'arrête une fois 60 dB sous la plus forte.
        let mut wanted: Vec<(usize, Partial)> = self
            .partials
            .iter()
            .filter(|p| p.pressure > peak * 1e-3 && p.hz < HIGHEST)
            .map(|p| {
                let secs = (p.pressure / (peak * 1e-3)).ln() / p.decay;
                ((secs.min(LONGEST) * rate) as usize + 1, *p)
            })
            .collect();
        wanted.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        let grains = self.grains.map_or(0, |[_, s, _]| (3.0 * s * rate) as usize);
        let length = wanted.first().map_or(0, |(n, _)| *n).max(grains).max(480);
        let mut samples = vec![0.0_f32; length];
        let mut dice = Dice(self.seed | 1);
        for group in wanted.chunks(LANES) {
            let [mut now, mut before, mut k1, mut k2] = [[0.0_f32; LANES]; 4];
            for (i, (_, p)) in group.iter().enumerate() {
                let (w, shrink) = (2.0 * PI * p.hz / rate, (-p.decay / rate).exp());
                let phase = 0.3 * dice.signed();
                now[i] = p.pressure * phase.sin();
                before[i] = p.pressure * (phase - w).sin() / shrink;
                k1[i] = 2.0 * shrink * w.cos();
                k2[i] = shrink * shrink;
            }
            for out in &mut samples[..group[0].0] {
                let mut sum = 0.0;
                for i in 0..LANES {
                    sum += now[i];
                    let next = k1[i] * now[i] - k2[i] * before[i];
                    before[i] = now[i];
                    now[i] = next;
                }
                *out += sum;
            }
        }
        // La force monte et redescend pendant le contact : le son ne démarre pas d'un coup.
        let rise = ((self.contact * rate) as usize).clamp(8, length);
        for (i, s) in samples[..rise].iter_mut().enumerate() {
            *s *= (PI / 2.0 * i as f32 / rise as f32).sin().powi(2);
        }
        for thud in self.thuds.iter().flatten() {
            for (s, p) in samples.iter_mut().zip(thud.pressure(self.contact)) {
                *s += p;
            }
        }
        if let Some([hz, secs, pressure]) = self.grains {
            add_grains(&mut samples, &mut dice, hz, secs, pressure);
        }
        // Fin sans clic : la coupure tombe déjà 60 dB plus bas.
        let fade = (length / 4).min(480);
        for (i, s) in samples[length - fade..].iter_mut().enumerate() {
            *s *= 1.0 - i as f32 / fade as f32;
        }
        samples
    }
}

/// Bruit de grains : de petits chocs au hasard, filtrés autour de `hz`.
fn add_grains(samples: &mut [f32], dice: &mut Dice, hz: f32, secs: f32, pressure: f32) {
    let rate = RATE as f32;
    let mut band = Band::new(hz, 0.7);
    for (i, s) in samples.iter_mut().enumerate() {
        let t = i as f32 / rate;
        let shape = (t / 0.004).min(1.0) * (-t / (0.5 * secs)).exp();
        // Grains distincts : des pointes, pas un souffle régulier.
        let hit = if dice.next() < 0.08 {
            dice.signed()
        } else {
            0.0
        };
        *s += pressure * shape * 8.0 * band.run(hit);
    }
}

pub(super) fn normalize(mut samples: Vec<f32>, level: f32) -> Rendered {
    let peak = samples.iter().fold(1e-12_f32, |m, s| m.max(s.abs()));
    for s in &mut samples {
        *s /= peak;
    }
    Rendered { samples, level }
}

/// Filtre passe-bande à deux pôles.
struct Band {
    k1: f32,
    k2: f32,
    gain: f32,
    y: [f32; 2],
    x: [f32; 2],
}

impl Band {
    fn new(hz: f32, width: f32) -> Self {
        let w = (2.0 * PI * hz / RATE as f32).min(2.8);
        let alpha = w.sin() * width / 2.0;
        Self {
            k1: 2.0 * w.cos() / (1.0 + alpha),
            k2: (1.0 - alpha) / (1.0 + alpha),
            gain: alpha / (1.0 + alpha),
            y: [0.0; 2],
            x: [0.0; 2],
        }
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.gain * (x - self.x[1]) + self.k1 * self.y[0] - self.k2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Façon dont deux objets restent en contact en bougeant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RubKind {
    /// Glissement : les aspérités s'accrochent.
    Slide,
    /// Roulement : elles s'écrasent sans s'accrocher.
    Roll,
}

impl RubKind {
    /// Roulement ou glissement.
    #[must_use]
    pub fn of(rolling: bool) -> Self {
        if rolling { Self::Roll } else { Self::Slide }
    }
}

/// Frottement calculé.
#[derive(Debug, Clone, PartialEq)]
pub struct Scrape {
    /// Vibrations entretenues : fréquence, extinction, amplitude efficace à 1 m.
    pub partials: Vec<Partial>,
    /// Niveau à 1 m (dB).
    pub level: f32,
    seed: u32,
}

/// Écart entre deux aspérités, pour une aspérité de hauteur 1.
const ASPERITY_SPACING: f32 = 25.0;

/// Deux objets pressés avec `force` newtons, qui se frottent à `speed` m/s.
///
/// La force au contact tremble à chaque aspérité : un bruit qui monte jusqu'à vitesse /
/// distance entre aspérités, et qui excite les vibrations des deux objets. La part tremblante
/// de la force croît avec la rugosité ; elle est réglée pour qu'une caisse de 50 kg traînée à
/// 1 m/s sur du béton fasse autour de 75 dB à 1 m.
#[must_use]
pub fn scrape(
    a: &SoundBody,
    b: &SoundBody,
    kind: RubKind,
    speed: f32,
    force: f32,
    seed: u32,
) -> Scrape {
    let rough = |body: &SoundBody| body.substance.roughness.max(body.substance.grain * 0.1);
    let height = (rough(a).powi(2) + rough(b).powi(2)).sqrt().max(1e-6);
    let spacing = (height * ASPERITY_SPACING).clamp(2e-4, 0.02);
    let (share, spacing) = match kind {
        RubKind::Slide => (0.03, spacing),
        RubKind::Roll => (0.006, spacing * 6.0),
    };
    // Plus d'appui fait travailler plus d'aspérités, mais pas en cadence : racine carrée.
    let shake = share * (height / 5e-5).powf(0.4) * (force.max(0.0) * 100.0).sqrt();
    let cutoff = (speed.abs().max(1e-3) / spacing).min(HIGHEST);
    let density = shake * shake * (speed.abs().min(4.0)).powf(0.4) / cutoff;
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9) | 1);
    let mut partials = Vec::new();
    for body in [a, b] {
        for mode in body.modes().iter() {
            let place = (PI * dice.next()).sin().max(0.1);
            let above = mode.hz / cutoff;
            // Bruit blanc de densité S sur un mode : ⟨v²⟩ = S / (8·M²·δ).
            let spectrum = density / (1.0 + above * above * above * above);
            let v2 = spectrum * place * place / (8.0 * mode.mass * mode.mass * mode.decay);
            partials.push(Partial {
                hz: mode.hz,
                decay: mode.decay,
                pressure: v2.sqrt() * mode.radiation / 2.0_f32.sqrt(),
            });
        }
    }
    // Un sol meuble crisse sans vibrer d'un bloc.
    let grain = a.substance.grain.max(b.substance.grain);
    if grain > 0.0 {
        let hz = (30.0 / grain.max(0.002)).clamp(800.0, 9000.0);
        partials.push(Partial {
            hz,
            decay: hz,
            pressure: 1e-3 * shake * speed.abs().min(4.0).powf(0.7),
        });
    }
    let power: f32 = partials.iter().map(|p| p.pressure * p.pressure).sum();
    Scrape {
        partials,
        level: decibels(power.sqrt()),
        seed: dice.0,
    }
}

impl Scrape {
    /// Bruit entretenu de ces vibrations.
    pub(super) fn of(partials: Vec<Partial>, level: f32, seed: u32) -> Self {
        Self {
            partials,
            level,
            seed: seed.wrapping_mul(0x9E37_79B9) | 1,
        }
    }

    /// Calcule une boucle sans raccord audible.
    #[must_use]
    pub fn render(&self) -> Rendered {
        let rate = RATE as f32;
        let seam = (SEAM * rate) as usize;
        let length = (LOOP * rate) as usize;
        // Les vibrations s'installent avant le début de la boucle.
        let warm = seam;
        let total = warm + length + seam;
        let peak = self
            .partials
            .iter()
            .map(|p| p.pressure)
            .fold(1e-12, f32::max);
        let kept: Vec<&Partial> = self
            .partials
            .iter()
            .filter(|p| p.pressure > peak * 3e-3 && p.hz < HIGHEST)
            .collect();
        let mut dice = Dice(self.seed | 1);
        let mut samples = vec![0.0_f32; total];
        let mut noise = vec![0.0_f32; total];
        for group in kept.chunks(LANES) {
            // Un bruit par groupe : les vibrations ne montent pas toutes ensemble.
            noise.fill_with(|| dice.signed());
            let [mut now, mut before, mut k1, mut k2, mut gain] = [[0.0_f32; LANES]; 5];
            for (i, p) in group.iter().enumerate() {
                let (w, r) = (2.0 * PI * p.hz / rate, (-p.decay / rate).exp());
                k1[i] = 2.0 * r * w.cos();
                k2[i] = r * r;
                // Écart-type d'une résonance nourrie d'un bruit de variance 1/3.
                let r2 = r * r;
                let spread = (1.0 + r2)
                    / ((1.0 - r2) * (1.0 - 2.0 * r2 * (2.0 * w).cos() + r2 * r2)).max(1e-12);
                gain[i] = p.pressure / (spread / 3.0).sqrt();
            }
            for (out, x) in samples.iter_mut().zip(&noise) {
                let mut sum = 0.0;
                for i in 0..LANES {
                    let next = k1[i] * now[i] - k2[i] * before[i] + gain[i] * x;
                    before[i] = now[i];
                    now[i] = next;
                    sum += next;
                }
                *out += sum;
            }
        }
        let tail: Vec<f32> = samples[warm + length..].to_vec();
        let mut looped = samples[warm..warm + length].to_vec();
        for (i, s) in looped[..seam].iter_mut().enumerate() {
            let x = i as f32 / seam as f32 * PI / 2.0;
            *s = *s * x.sin() + tail[i] * x.cos();
        }
        normalize(looped, self.level)
    }
}
