//! Limiteur de sortie (phase 128) : le mixage ne dépasse jamais le plafond, quel que soit le
//! nombre de sons.
//!
//! Limiteur à anticipation : le signal est retardé de quelques millisecondes, le temps de
//! connaître la prochaine crête. Le gain nécessaire est le minimum sur cette fenêtre, puis il
//! est lissé par une moyenne de même longueur. Chaque valeur moyennée étant déjà inférieure
//! ou égale au gain exigé par l'échantillon qui sort, le plafond est garanti par construction,
//! sans couper la forme d'onde.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use kira::Frame;
use kira::effect::{Effect, EffectBuilder};
use kira::info::Info;
use serde::{Deserialize, Serialize};

/// Anticipation du limiteur (s) : le retard ajouté à la sortie.
const LOOKAHEAD_SECS: f64 = 0.004;
/// Fréquence la plus haute prévue sans allocation sur le fil audio.
const MAX_RATE: f64 = 192_000.0;

/// Réglages du limiteur (`[limiter]` de `mixer.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LimiterConfig {
    /// `false` : le mixage passe tel quel (la carte son écrête ce qui dépasse).
    pub enabled: bool,
    /// Plafond en dBFS (0 = pleine échelle).
    pub ceiling_db: f32,
    /// Temps de retour au volume normal après une crête (s).
    pub release_secs: f32,
}

impl Default for LimiterConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ceiling_db: -1.0,
            release_secs: 0.12,
        }
    }
}

pub(crate) fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

/// Niveau en dBFS, −120 au plus bas (lisible dans un JSON, contrairement à −∞).
#[must_use]
pub fn gain_to_db(gain: f32) -> f32 {
    (20.0 * gain.max(1e-6).log10()).max(-120.0)
}

/// Réglages et mesures partagés entre le jeu et le fil audio, sans verrou.
#[derive(Debug)]
pub(crate) struct LimiterShared {
    enabled: AtomicBool,
    ceiling: AtomicU32,
    release: AtomicU32,
    peak_in: AtomicU32,
    peak_out: AtomicU32,
    min_gain: AtomicU32,
    over: AtomicU64,
}

/// Mesures du limiteur depuis la lecture précédente.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LimiterMeter {
    /// Crête du mixage avant le limiteur (1.0 = pleine échelle).
    pub peak_in: f32,
    /// Crête après le limiteur.
    pub peak_out: f32,
    /// Gain le plus bas appliqué (1.0 = rien à limiter).
    pub min_gain: f32,
    /// Images qui auraient saturé sans limiteur.
    pub over_frames: u64,
}

fn load(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

fn store(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

impl LimiterShared {
    pub(crate) fn new(config: &LimiterConfig) -> Arc<Self> {
        let shared = Self {
            enabled: AtomicBool::new(true),
            ceiling: AtomicU32::new(0),
            release: AtomicU32::new(0),
            peak_in: AtomicU32::new(0),
            peak_out: AtomicU32::new(0),
            min_gain: AtomicU32::new(1.0_f32.to_bits()),
            over: AtomicU64::new(0),
        };
        shared.set(config);
        Arc::new(shared)
    }

    pub(crate) fn set(&self, config: &LimiterConfig) {
        self.enabled.store(config.enabled, Ordering::Relaxed);
        store(&self.ceiling, db_to_gain(config.ceiling_db.min(0.0)));
        store(&self.release, config.release_secs.max(0.005));
    }

    /// Lit les mesures et les remet à zéro.
    pub(crate) fn take_meter(&self) -> LimiterMeter {
        let swap = |a: &AtomicU32, v: f32| f32::from_bits(a.swap(v.to_bits(), Ordering::Relaxed));
        LimiterMeter {
            peak_in: swap(&self.peak_in, 0.0),
            peak_out: swap(&self.peak_out, 0.0),
            min_gain: swap(&self.min_gain, 1.0),
            over_frames: self.over.swap(0, Ordering::Relaxed),
        }
    }
}

/// Constructeur kira du limiteur.
pub(crate) struct LimiterBuilder(pub Arc<LimiterShared>);

impl EffectBuilder for LimiterBuilder {
    type Handle = ();

    fn build(self) -> (Box<dyn Effect>, ()) {
        (Box::new(Limiter::new(self.0)), ())
    }
}

struct Limiter {
    shared: Arc<LimiterShared>,
    /// Longueur de la fenêtre (images), selon la fréquence de sortie.
    window: usize,
    /// Images en attente et gains lissés de la même fenêtre (tampons circulaires).
    delay: Vec<Frame>,
    held: Vec<f32>,
    at: usize,
    sum: f64,
    envelope: f32,
    /// File des minimums : (numéro d'image, gain), gains croissants.
    minima: std::collections::VecDeque<(u64, f32)>,
    clock: u64,
}

impl Limiter {
    fn new(shared: Arc<LimiterShared>) -> Self {
        let max = Self::window_for(1.0 / MAX_RATE);
        let mut limiter = Self {
            shared,
            window: 0,
            delay: Vec::with_capacity(max),
            held: Vec::with_capacity(max),
            at: 0,
            sum: 0.0,
            envelope: 1.0,
            minima: std::collections::VecDeque::with_capacity(max + 1),
            clock: 0,
        };
        limiter.resize(Self::window_for(1.0 / 48_000.0));
        limiter
    }

    fn window_for(dt: f64) -> usize {
        let dt = dt.max(1.0 / MAX_RATE);
        ((LOOKAHEAD_SECS / dt).round() as usize).max(1)
    }

    /// Change la fenêtre (nouveau casque, autre fréquence). Reste dans la capacité réservée.
    fn resize(&mut self, window: usize) {
        self.window = window;
        self.delay.clear();
        self.delay.resize(window, Frame::ZERO);
        self.held.clear();
        self.held.resize(window, 1.0);
        self.minima.clear();
        self.at = 0;
        self.sum = window as f64;
        self.envelope = 1.0;
    }

    /// Minimum des gains demandés sur les `window` dernières images.
    fn sliding_min(&mut self, need: f32) -> f32 {
        while self.minima.back().is_some_and(|(_, g)| *g >= need) {
            self.minima.pop_back();
        }
        self.minima.push_back((self.clock, need));
        let oldest = (self.clock + 1).saturating_sub(self.window as u64);
        while self.minima.front().is_some_and(|(t, _)| *t < oldest) {
            self.minima.pop_front();
        }
        self.clock += 1;
        self.minima.front().map_or(need, |(_, g)| *g)
    }
}

/// Un échantillon invalide (NaN, infini) ne doit jamais atteindre la carte son.
fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

impl Effect for Limiter {
    fn process(&mut self, input: &mut [Frame], dt: f64, _info: &Info) {
        let window = Self::window_for(dt);
        if window != self.window {
            self.resize(window);
        }
        let ceiling = load(&self.shared.ceiling);
        let enabled = self.shared.enabled.load(Ordering::Relaxed);
        let release = 1.0 - (-dt / f64::from(load(&self.shared.release))).exp() as f32;
        let (mut peak_in, mut peak_out, mut min_gain, mut over) = (0.0_f32, 0.0_f32, 1.0_f32, 0);
        for frame in input.iter_mut() {
            let x = Frame {
                left: finite(frame.left),
                right: finite(frame.right),
            };
            let peak = x.left.abs().max(x.right.abs());
            peak_in = peak_in.max(peak);
            over += u64::from(peak > 1.0);
            let need = if enabled && peak > ceiling {
                ceiling / peak
            } else {
                1.0
            };
            let min = self.sliding_min(need);
            // Descente immédiate (lissée ensuite par la moyenne), remontée progressive.
            self.envelope = if min < self.envelope {
                min
            } else {
                self.envelope + (min - self.envelope) * release
            };
            self.sum += f64::from(self.envelope) - f64::from(self.held[self.at]);
            self.held[self.at] = self.envelope;
            let delayed = std::mem::replace(&mut self.delay[self.at], x);
            self.at = (self.at + 1) % self.window;
            if self.at == 0 {
                // Repart d'une somme exacte à chaque tour : pas de dérive d'arrondi.
                self.sum = self.held.iter().map(|g| f64::from(*g)).sum();
            }
            let gain = (self.sum / self.window as f64) as f32;
            min_gain = min_gain.min(gain);
            // La borne ne sert qu'aux arrondis : le gain garantit déjà le plafond.
            let bound = if enabled { ceiling } else { f32::MAX };
            frame.left = (delayed.left * gain).clamp(-bound, bound);
            frame.right = (delayed.right * gain).clamp(-bound, bound);
            peak_out = peak_out.max(frame.left.abs().max(frame.right.abs()));
        }
        let s = &self.shared;
        store(&s.peak_in, load(&s.peak_in).max(peak_in));
        store(&s.peak_out, load(&s.peak_out).max(peak_out));
        store(&s.min_gain, load(&s.min_gain).min(min_gain));
        s.over.fetch_add(over, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kira::info::MockInfoBuilder;

    const DT: f64 = 1.0 / 48_000.0;

    fn run(limiter: &mut Limiter, signal: impl Fn(usize) -> f32, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames);
        let info = MockInfoBuilder::new().build();
        let mut at = 0;
        while at < frames {
            let mut block = [Frame::ZERO; 128];
            for (i, f) in block.iter_mut().enumerate() {
                *f = Frame::from_mono(signal(at + i));
            }
            limiter.process(&mut block, DT, &info);
            out.extend(block.iter().map(|f| f.left));
            at += block.len();
        }
        out
    }

    fn sine(i: usize) -> f32 {
        (i as f64 * DT * 440.0 * std::f64::consts::TAU).sin() as f32
    }

    #[test]
    fn quiet_signal_is_only_delayed() {
        let mut l = Limiter::new(LimiterShared::new(&LimiterConfig::default()));
        let out = run(&mut l, |i| 0.5 * sine(i), 4096);
        let delay = l.window;
        for (i, v) in out[delay..].iter().enumerate() {
            assert!((v - 0.5 * sine(i)).abs() < 1e-5, "image {i}");
        }
        assert_eq!(l.shared.take_meter().over_frames, 0);
    }

    #[test]
    fn ceiling_is_never_exceeded_and_wave_is_not_clipped() {
        let mut l = Limiter::new(LimiterShared::new(&LimiterConfig::default()));
        // Silence, choc brutal, puis 40 dB au-dessus de la pleine échelle.
        let out = run(
            &mut l,
            |i| match i {
                0..=999 => 0.0,
                1000 => 30.0,
                _ => 100.0 * sine(i),
            },
            48_000,
        );
        let ceiling = db_to_gain(-1.0);
        assert!(out.iter().all(|v| v.abs() <= ceiling));
        // Une sinusoïde écrêtée resterait collée au plafond ; limitée, elle garde sa forme.
        let tail = &out[24_000..];
        let stuck = tail.iter().filter(|v| v.abs() > ceiling * 0.999).count();
        assert!(stuck < tail.len() / 20, "{stuck} images au plafond");
        let peak = tail.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(peak > ceiling * 0.95, "crête {peak}");
        assert!(l.shared.take_meter().over_frames > 40_000);
    }

    #[test]
    fn volume_comes_back_after_a_peak_and_nan_is_removed() {
        let mut l = Limiter::new(LimiterShared::new(&LimiterConfig::default()));
        let out = run(
            &mut l,
            |i| match i {
                500..=700 => 8.0,
                800 => f32::NAN,
                801 => f32::INFINITY,
                _ => 0.5,
            },
            96_000,
        );
        assert!(out.iter().all(|v| v.is_finite()));
        assert!((out[95_000] - 0.5).abs() < 1e-3);
    }
}
