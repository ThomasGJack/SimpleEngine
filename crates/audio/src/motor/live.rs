//! Moteur joué en direct : le jeu dépose l'état du véhicule, le fil audio calcule le son.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use kira::Frame;
use kira::info::Info;
use kira::sound::{Sound, SoundData};

use super::synth::{MotorState, Synth};

/// Fondu de départ et d'arrêt (s).
const FADE: f64 = 0.06;
/// Plus grand bloc calculé d'un coup.
const BLOCK: usize = 512;

/// Côté jeu.
pub(crate) struct LiveShared {
    state: Mutex<MotorState>,
}

impl LiveShared {
    pub(crate) fn new(state: MotorState) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(state),
        })
    }

    pub(crate) fn set(&self, state: MotorState) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }
}

/// Description du son donnée à kira.
pub(crate) struct LiveData {
    pub shared: Arc<LiveShared>,
    /// Mis à vrai pour l'éteindre en douceur.
    pub closing: Arc<AtomicBool>,
    pub synth: Synth,
    /// Voiture lointaine : un échantillon calculé sur deux, l'air a déjà mangé les aigus.
    pub coarse: bool,
}

impl SoundData for LiveData {
    type Error = std::convert::Infallible;
    type Handle = ();

    fn into_sound(mut self) -> Result<(Box<dyn Sound>, ()), Self::Error> {
        let state = self.shared.state.lock();
        self.synth
            .set(*state.unwrap_or_else(PoisonError::into_inner));
        Ok((
            Box::new(Live {
                shared: self.shared,
                closing: self.closing,
                synth: self.synth,
                coarse: self.coarse,
                between: None,
                last: 0.0,
                step: 0.0,
                gain: 0.0,
                done: false,
                buffer: [0.0; BLOCK],
            }),
            (),
        ))
    }
}

/// Remplit `out` en ne calculant qu'un échantillon sur deux ; les autres sont au milieu.
/// `between` et `last` gardent le fil d'un bloc à l'autre.
fn stretch(synth: &mut Synth, out: &mut [f32], between: &mut Option<f32>, last: &mut f32) {
    let mut start = 0;
    if let Some(v) = between.take()
        && let Some(first) = out.first_mut()
    {
        *first = v;
        start = 1;
    }
    let rest = &mut out[start..];
    let count = rest.len().div_ceil(2);
    let mut fresh = [0.0; BLOCK / 2 + 1];
    synth.render(&mut fresh[..count]);
    for (k, v) in fresh[..count].iter().enumerate() {
        rest[2 * k] = 0.5 * (*last + v);
        match rest.get_mut(2 * k + 1) {
            Some(slot) => *slot = *v,
            None => *between = Some(*v),
        }
        *last = *v;
    }
}

/// Côté carte son.
struct Live {
    shared: Arc<LiveShared>,
    closing: Arc<AtomicBool>,
    synth: Synth,
    coarse: bool,
    /// Un sur deux : échantillon calculé qui attend son tour, et le dernier calculé.
    between: Option<f32>,
    last: f32,
    /// Durée d'un échantillon pour laquelle le moteur est réglé.
    step: f64,
    gain: f32,
    done: bool,
    buffer: [f32; BLOCK],
}

impl Sound for Live {
    fn on_start_processing(&mut self) {
        // Le fil du son n'attend jamais le jeu : au pire, il garde l'état d'avant.
        if let Ok(state) = self.shared.state.try_lock() {
            self.synth.set(*state);
        }
    }

    fn process(&mut self, out: &mut [Frame], dt: f64, _info: &Info) {
        if self.step != dt && dt > 0.0 {
            self.step = dt;
            self.synth
                .set_rate((if self.coarse { 0.5 } else { 1.0 } / dt) as f32);
        }
        let closing = self.closing.load(Ordering::Relaxed);
        let target = if closing { 0.0 } else { 1.0 };
        let fade = (dt / FADE) as f32;
        for frames in out.chunks_mut(BLOCK) {
            let samples = &mut self.buffer[..frames.len()];
            if self.coarse {
                stretch(&mut self.synth, samples, &mut self.between, &mut self.last);
            } else {
                self.synth.render(samples);
            }
            for (frame, s) in frames.iter_mut().zip(samples) {
                self.gain += (target - self.gain).clamp(-fade, fade);
                *frame = Frame::from_mono(*s * self.gain);
            }
        }
        self.done = closing && self.gain <= 0.0;
    }

    fn finished(&self) -> bool {
        self.done
    }
}

#[cfg(test)]
mod tests {
    use super::super::check::spectrum_peak;
    use super::super::design::EngineSound;
    use super::*;

    #[test]
    fn a_far_engine_keeps_its_pitch_whatever_the_block() {
        let design = EngineSound::preset("sportive").unwrap();
        let state = MotorState {
            rpm: 5000.0,
            load: 1.0,
            ..MotorState::default()
        };
        let play = |sizes: &[usize]| {
            let mut synth = Synth::new(&design);
            synth.set_rate(24_000.0);
            synth.set(state);
            let (mut between, mut last) = (None, 0.0);
            let mut out = Vec::new();
            for size in sizes.iter().cycle() {
                let mut block = vec![0.0; *size];
                stretch(&mut synth, &mut block, &mut between, &mut last);
                out.extend(block);
                if out.len() > 70_000 {
                    break;
                }
            }
            out.truncate(70_000);
            out
        };
        let whole = play(&[512]);
        let firing = design.firing_hz(5000.0);
        let peak = spectrum_peak(&whole, 48_000, firing * 0.8, firing * 1.2);
        assert!((peak.hz / firing - 1.0).abs() < 0.015, "{peak:?} {firing}");
        // Des blocs impairs ne sautent ni ne répètent aucun échantillon.
        let odd = play(&[1, 7, 128, 33]);
        let jump = |s: &[f32]| {
            s.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max)
        };
        assert!(
            jump(&odd) < 1.5 * jump(&whole),
            "{} {}",
            jump(&odd),
            jump(&whole)
        );
        let odd_peak = spectrum_peak(&odd, 48_000, firing * 0.8, firing * 1.2);
        assert!((odd_peak.hz / firing - 1.0).abs() < 0.015, "{odd_peak:?}");
    }
}
