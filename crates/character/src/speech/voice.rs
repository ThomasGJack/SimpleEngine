//! Voix d'essai : dit une suite de sons par synthèse à formants, sans enregistrement ni réseau.
//! Elle sert à essayer une réplique avant d'avoir la vraie voix, et aux tests : on sait exactement
//! quand chaque son commence. Elle sonne comme un robot, c'est voulu.
//!
//! Source : impulsions glottiques et bruit, filtrés par trois résonateurs du second ordre (D. Klatt,
//! « Software for a cascade/parallel formant synthesizer », 1980).

use super::Speech;
use super::phone::{Kind, Phone};

/// Réglages de la voix d'essai.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Voice {
    /// Hauteur moyenne (Hz) : 110 pour une voix grave, 200 pour une voix aiguë.
    pub pitch: f32,
    /// Longueur du conduit vocal relative à un homme adulte : 0,85 pour une femme.
    pub tract: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            pitch: 120.0,
            tract: 1.0,
        }
    }
}

/// Résonateur du second ordre, gain 1 à la fréquence nulle.
#[derive(Default, Clone, Copy)]
struct Resonator {
    y1: f32,
    y2: f32,
}

impl Resonator {
    fn run(&mut self, x: f32, f: f32, width: f32, rate: f32) -> f32 {
        let r = (-std::f32::consts::PI * width / rate).exp();
        let c = -r * r;
        let b = 2.0 * r * (std::f32::consts::TAU * f / rate).cos();
        let y = (1.0 - b - c) * x + b * self.y1 + c * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Force de la voix et du souffle d'un son à la fraction `x` de sa durée.
fn strength(phone: Phone, x: f32) -> (f32, f32) {
    match phone.kind() {
        Kind::Silence => (0.0, 0.0),
        Kind::Vowel => (1.0, 0.0),
        Kind::Glide => (0.7, 0.0),
        Kind::Nasal => (0.45, 0.0),
        // Fermeture, puis explosion sur le dernier quart.
        Kind::Stop => (0.0, if x > 0.75 { 0.5 } else { 0.0 }),
        Kind::VoicedStop => (0.16, if x > 0.8 { 0.25 } else { 0.0 }),
        Kind::Hiss => (0.0, if phone == Phone::H { 0.25 } else { 0.6 }),
        Kind::Buzz => (0.35, 0.3),
    }
}

/// Dit `speech` et rend des échantillons mono entre -1 et 1, à `rate` Hz.
#[must_use]
pub fn trial_voice(speech: &Speech, voice: Voice, rate: u32) -> Vec<f32> {
    let rate_f = rate.max(8000) as f32;
    let total = speech.duration();
    let mut out = Vec::with_capacity((total * rate_f) as usize);
    let all: Vec<_> = speech.timed().map(|(s, a, b)| (s.phone, a, b)).collect();
    let mut formants = [500.0f32, 1500.0, 2500.0];
    let mut hiss = [2000.0f32, 6000.0];
    let (mut voiced, mut breath) = (0.0f32, 0.0f32);
    let mut filters = [Resonator::default(); 3];
    let mut noise_filter = [Resonator::default(); 2];
    let (mut phase, mut seed, mut last) = (0.0f32, 0x9e37_79b9_u32, 0.0f32);
    let glide = 1.0 - (-1.0 / (0.012 * rate_f)).exp();
    let quick = 1.0 - (-1.0 / (0.004 * rate_f)).exp();
    let mut i = 0;
    let shift = 1.0 / voice.tract.clamp(0.5, 1.5);
    for n in 0..(total * rate_f) as usize {
        let t = n as f32 / rate_f;
        while i + 1 < all.len() && t >= all[i].2 {
            i += 1;
        }
        let Some(&(phone, a, b)) = all.get(i) else {
            break;
        };
        let x = ((t - a) / (b - a).max(1e-4)).clamp(0.0, 1.0);
        let noisy = matches!(phone.kind(), Kind::Hiss);
        let target = phone.formants();
        if noisy {
            hiss = [target[0], target[1]];
        } else {
            for (f, goal) in formants.iter_mut().zip(target) {
                if goal > 0.0 {
                    *f += (goal * shift - *f) * glide;
                }
            }
            hiss = match phone {
                Phone::Z => [4000.0, 7800.0],
                Phone::Zh => [2000.0, 5500.0],
                Phone::V | Phone::Dh => [1500.0, 7500.0],
                Phone::T | Phone::D => [3000.0, 7000.0],
                Phone::K | Phone::G => [1500.0, 3500.0],
                Phone::P | Phone::B => [500.0, 2000.0],
                _ => hiss,
            };
        }
        let (v, h) = strength(phone, x);
        voiced += (v - voiced) * quick;
        breath += (h - breath) * quick;
        // La voix descend le long de la phrase et monte sur les accents.
        let fall = 1.12 - 0.22 * t / total.max(0.1);
        let pitch = voice.pitch.clamp(60.0, 400.0) * fall * (1.0 + 0.18 * speech.accent_at(t));
        phase = (phase + pitch / rate_f).fract();
        // Débit d'air : ouverture en demi-sinus, fermeture nette.
        let flow = if phase < 0.6 {
            (std::f32::consts::PI * phase / 0.6).sin()
        } else {
            0.0
        };
        let mut wave = (flow - last) * 6.0;
        last = flow;
        for (k, f) in filters.iter_mut().enumerate() {
            wave = f.run(wave, formants[k], [70.0, 100.0, 140.0][k], rate_f);
        }
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
        let wide = (hiss[1] - hiss[0]).max(500.0);
        let mid = ((hiss[0] + hiss[1]) * 0.5).min(rate_f * 0.45);
        let mut air = noise_filter[0].run(noise, mid, wide, rate_f);
        // Sans grave : la différence d'avec un filtre plus lent.
        let low = noise_filter[1].run(air, 300.0, 600.0, rate_f);
        air -= low;
        out.push(wave * voiced + air * breath * 0.5);
    }
    let peak = out.iter().fold(1e-6f32, |m, s| m.max(s.abs()));
    for s in &mut out {
        *s *= 0.85 / peak;
    }
    out
}
