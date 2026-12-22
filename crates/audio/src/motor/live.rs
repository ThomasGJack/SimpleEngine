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
                step: 0.0,
                gain: 0.0,
                done: false,
                buffer: [0.0; BLOCK],
            }),
            (),
        ))
    }
}

/// Côté carte son.
struct Live {
    shared: Arc<LiveShared>,
    closing: Arc<AtomicBool>,
    synth: Synth,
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
            self.synth.set_rate((1.0 / dt) as f32);
        }
        let closing = self.closing.load(Ordering::Relaxed);
        let target = if closing { 0.0 } else { 1.0 };
        let fade = (dt / FADE) as f32;
        for frames in out.chunks_mut(BLOCK) {
            let samples = &mut self.buffer[..frames.len()];
            self.synth.render(samples);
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
