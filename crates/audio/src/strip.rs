//! Tranche de console d'un bus (phase 128) : volume avec fondu, filtre passe-bande,
//! atténuation déclenchée par un autre bus (« ducking ») et mesure du niveau. Tout tourne sur
//! le fil audio, sans allocation ni attente : le résultat ne dépend pas des images par seconde.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use kira::Frame;
use kira::effect::{Effect, EffectBuilder};
use kira::info::Info;

fn load(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

fn store(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

/// Réglages et mesures d'un bus, partagés avec le fil audio.
#[derive(Debug)]
pub(crate) struct StripShared {
    gain: AtomicU32,
    ramp_secs: AtomicU32,
    gain_version: AtomicU32,
    /// Coupe-bas et coupe-haut (Hz) ; 0 = coupé.
    low_cut: AtomicU32,
    high_cut: AtomicU32,
    /// Crête du dernier bloc sorti : déclenche l'atténuation des autres bus.
    level: AtomicU32,
    /// Crête depuis la dernière lecture.
    peak: AtomicU32,
    duck: AtomicU32,
    /// Règles à prendre au prochain bloc.
    pending: Mutex<Option<Vec<DuckRule>>>,
    rules_version: AtomicU32,
}

impl StripShared {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            gain: AtomicU32::new(1.0_f32.to_bits()),
            ramp_secs: AtomicU32::new(0),
            gain_version: AtomicU32::new(0),
            low_cut: AtomicU32::new(0),
            high_cut: AtomicU32::new(0),
            level: AtomicU32::new(0),
            peak: AtomicU32::new(0),
            duck: AtomicU32::new(1.0_f32.to_bits()),
            pending: Mutex::new(None),
            rules_version: AtomicU32::new(0),
        })
    }

    /// Nouveau volume, atteint en `secs` secondes.
    pub(crate) fn set_gain(&self, gain: f32, secs: f32) {
        store(&self.gain, gain);
        store(&self.ramp_secs, secs);
        self.gain_version.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn set_band(&self, low_cut_hz: f32, high_cut_hz: f32) {
        store(&self.low_cut, low_cut_hz);
        store(&self.high_cut, high_cut_hz);
    }

    pub(crate) fn set_rules(&self, rules: Vec<DuckRule>) {
        *self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(rules);
        self.rules_version.fetch_add(1, Ordering::Release);
    }

    /// Crête depuis la dernière lecture.
    pub(crate) fn take_peak(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, Ordering::Relaxed))
    }

    /// Atténuation en cours (1.0 = aucune).
    pub(crate) fn duck(&self) -> f32 {
        load(&self.duck)
    }
}

/// Atténuation d'un bus pendant qu'un autre parle.
#[derive(Debug, Clone)]
pub(crate) struct DuckRule {
    pub trigger: Arc<StripShared>,
    /// Niveau (linéaire) à partir duquel le déclencheur compte.
    pub threshold: f32,
    /// Gain appliqué pendant ce temps.
    pub amount: f32,
    pub attack_secs: f32,
    pub hold_secs: f32,
    pub release_secs: f32,
    /// État : gain actuel et maintien restant (s).
    pub gain: f32,
    pub hold_left: f32,
}

impl DuckRule {
    /// Avance d'un bloc de `secs` secondes.
    fn advance(&mut self, secs: f32) {
        if load(&self.trigger.level) > self.threshold {
            self.hold_left = self.hold_secs;
        } else {
            self.hold_left = (self.hold_left - secs).max(0.0);
        }
        let (target, time) = if self.hold_left > 0.0 {
            (self.amount, self.attack_secs)
        } else {
            (1.0, self.release_secs)
        };
        let step = secs * (1.0 - self.amount) / time.max(0.001);
        self.gain = if self.gain > target {
            (self.gain - step).max(target)
        } else {
            (self.gain + step).min(target)
        };
    }
}

/// Filtre du second ordre (Butterworth), un canal gauche et un droit.
#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    state: [[f64; 2]; 2],
}

impl Biquad {
    /// Coefficients pour une coupure à `hz` (transformée bilinéaire).
    fn tune(&mut self, hz: f64, dt: f64, low_pass: bool) {
        let w = TAU * (hz * dt).clamp(1e-5, 0.49);
        let (sin, cos) = w.sin_cos();
        let alpha = sin * FRAC_1_SQRT_2;
        let a0 = 1.0 + alpha;
        let edge = if low_pass { 1.0 - cos } else { 1.0 + cos };
        let middle = if low_pass { edge } else { -edge };
        self.b = [edge / 2.0 / a0, middle / a0, edge / 2.0 / a0];
        self.a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
    }

    fn run(&mut self, frame: &mut Frame) {
        for (value, s) in [&mut frame.left, &mut frame.right]
            .into_iter()
            .zip(&mut self.state)
        {
            let x = f64::from(*value);
            let y = self.b[0] * x + s[0];
            s[0] = self.b[1] * x - self.a[0] * y + s[1];
            s[1] = self.b[2] * x - self.a[1] * y;
            *value = y as f32;
        }
    }
}

/// Constructeur kira de la tranche.
pub(crate) struct StripBuilder(pub Arc<StripShared>);

impl EffectBuilder for StripBuilder {
    type Handle = ();

    fn build(self) -> (Box<dyn Effect>, ()) {
        let gain = load(&self.0.gain);
        (
            Box::new(Strip {
                shared: self.0,
                gain,
                target: gain,
                step: 0.0,
                gain_version: 0,
                started: false,
                rules: Vec::new(),
                rules_version: 0,
                duck: 1.0,
                low_cut: Biquad::default(),
                high_cut: Biquad::default(),
                tuned: (0.0, 0.0, 0.0),
            }),
            (),
        )
    }
}

struct Strip {
    shared: Arc<StripShared>,
    gain: f32,
    target: f32,
    /// Variation du gain par image pendant un fondu.
    step: f32,
    gain_version: u32,
    started: bool,
    rules: Vec<DuckRule>,
    rules_version: u32,
    duck: f32,
    low_cut: Biquad,
    high_cut: Biquad,
    /// (coupe-bas, coupe-haut, durée d'une image) des coefficients en place.
    tuned: (f32, f32, f64),
}

impl Strip {
    fn read_settings(&mut self, dt: f64) {
        let version = self.shared.gain_version.load(Ordering::Acquire);
        if version != self.gain_version {
            self.gain_version = version;
            self.target = load(&self.shared.gain);
            let frames = (f64::from(load(&self.shared.ramp_secs)) / dt).max(1.0) as f32;
            self.step = (self.target - self.gain) / frames;
            if !self.started {
                // Rien n'a encore joué : le réglage de départ s'applique sans fondu.
                self.gain = self.target;
            }
        }
        let version = self.shared.rules_version.load(Ordering::Acquire);
        if version != self.rules_version
            && let Ok(mut pending) = self.shared.pending.try_lock()
            && let Some(rules) = pending.as_mut()
        {
            self.rules_version = version;
            for rule in rules.iter_mut() {
                if let Some(old) = self
                    .rules
                    .iter()
                    .find(|o| Arc::ptr_eq(&o.trigger, &rule.trigger))
                {
                    rule.gain = old.gain.max(rule.amount);
                    rule.hold_left = old.hold_left;
                }
            }
            // Échange : l'ancienne liste sera libérée par le jeu, pas par le fil audio.
            std::mem::swap(&mut self.rules, rules);
        }
        let tuned = (load(&self.shared.low_cut), load(&self.shared.high_cut), dt);
        if tuned != self.tuned {
            self.tuned = tuned;
            self.low_cut.tune(f64::from(tuned.0), dt, false);
            self.high_cut.tune(f64::from(tuned.1), dt, true);
        }
    }
}

impl Effect for Strip {
    fn process(&mut self, input: &mut [Frame], dt: f64, _info: &Info) {
        self.read_settings(dt);
        self.started = true;
        if self.tuned.0 > 0.0 {
            input.iter_mut().for_each(|f| self.low_cut.run(f));
        }
        if self.tuned.1 > 0.0 {
            input.iter_mut().for_each(|f| self.high_cut.run(f));
        }
        let secs = (dt * input.len() as f64) as f32;
        // Plusieurs déclencheurs en même temps : le plus fort l'emporte, ils ne s'ajoutent pas.
        let mut duck_target = 1.0_f32;
        for rule in &mut self.rules {
            rule.advance(secs);
            duck_target = duck_target.min(rule.gain);
        }
        let duck_step = (duck_target - self.duck) / input.len().max(1) as f32;
        let mut peak = 0.0_f32;
        for frame in input.iter_mut() {
            if self.gain != self.target {
                let next = self.gain + self.step;
                let done = self.step == 0.0 || (next - self.target) * self.step.signum() >= 0.0;
                self.gain = if done { self.target } else { next };
            }
            self.duck += duck_step;
            *frame *= self.gain * self.duck;
            peak = peak.max(frame.left.abs().max(frame.right.abs()));
        }
        self.duck = duck_target;
        store(&self.shared.duck, duck_target);
        store(&self.shared.level, peak);
        store(&self.shared.peak, load(&self.shared.peak).max(peak));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gain mesuré d'un filtre sur une sinusoïde.
    fn response(filter: &mut Biquad, hz: f64) -> f32 {
        let dt = 1.0 / 48_000.0;
        let mut energy = 0.0_f32;
        for i in 0..48_000 {
            let mut f = Frame::from_mono((f64::from(i) * dt * hz * TAU).sin() as f32);
            filter.run(&mut f);
            if i >= 24_000 {
                energy += f.left * f.left;
            }
        }
        (energy / 12_000.0).sqrt()
    }

    #[test]
    fn filters_follow_butterworth() {
        let dt = 1.0 / 48_000.0;
        // −3 dB à la coupure, ×1 dans la bande, −12 dB par octave au-delà.
        for (low_pass, pass, stop) in [(true, 100.0, 4000.0), (false, 8000.0, 250.0)] {
            let gain = |hz| {
                let mut f = Biquad::default();
                f.tune(1000.0, dt, low_pass);
                response(&mut f, hz)
            };
            assert!((gain(1000.0) - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.005);
            assert!((gain(pass) - 1.0).abs() < 0.01);
            assert!(gain(stop) < 0.07);
        }
    }
}
