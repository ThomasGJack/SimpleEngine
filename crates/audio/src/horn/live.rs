//! Avertisseur joué en direct : le jeu dit s'il est tenu, le fil audio calcule le son.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use kira::Frame;
use kira::info::Info;
use kira::sound::{Sound, SoundData};

use super::synth::{HornSynth, RATE};

/// Fondu d'arrêt (s).
const FADE: f64 = 0.03;

/// Côté jeu.
pub(crate) struct HornShared {
    held: AtomicBool,
    volume: AtomicU32,
    /// Relâché, traîne comprise : la voix peut partir.
    silent: AtomicBool,
}

impl HornShared {
    pub(crate) fn new(held: bool, volume: f32) -> Arc<Self> {
        Arc::new(Self {
            held: AtomicBool::new(held),
            volume: AtomicU32::new(volume.to_bits()),
            silent: AtomicBool::new(false),
        })
    }

    pub(crate) fn set(&self, held: bool, volume: f32) {
        self.held.store(held, Ordering::Relaxed);
        self.volume.store(volume.to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn is_silent(&self) -> bool {
        self.silent.load(Ordering::Relaxed)
    }
}

/// Description du son donnée à kira.
pub(crate) struct HornData {
    pub shared: Arc<HornShared>,
    /// Mis à vrai pour l'éteindre en douceur.
    pub closing: Arc<AtomicBool>,
    pub synth: HornSynth,
}

impl SoundData for HornData {
    type Error = std::convert::Infallible;
    type Handle = ();

    fn into_sound(self) -> Result<(Box<dyn Sound>, ()), Self::Error> {
        Ok((
            Box::new(Live {
                shared: self.shared,
                closing: self.closing,
                synth: self.synth,
                between: [0.0; 2],
                at: 1.0,
                gain: 1.0,
            }),
            (),
        ))
    }
}

/// Côté carte son.
struct Live {
    shared: Arc<HornShared>,
    closing: Arc<AtomicBool>,
    synth: HornSynth,
    /// Deux derniers échantillons calculés à 48 kHz, et l'endroit entre eux : la carte son peut
    /// aller à une autre fréquence.
    between: [f32; 2],
    at: f64,
    gain: f32,
}

impl Sound for Live {
    fn on_start_processing(&mut self) {
        self.synth.hold(self.shared.held.load(Ordering::Relaxed));
        let volume = f32::from_bits(self.shared.volume.load(Ordering::Relaxed));
        self.synth.set_volume(volume);
    }

    fn process(&mut self, out: &mut [Frame], dt: f64, _info: &Info) {
        let step = dt * RATE;
        let fade = (dt / FADE) as f32;
        let closing = self.closing.load(Ordering::Relaxed);
        for frame in out {
            while self.at >= 1.0 {
                self.between = [self.between[1], self.synth.sample()];
                self.at -= 1.0;
            }
            let [a, b] = self.between;
            if closing {
                self.gain = (self.gain - fade).max(0.0);
            }
            *frame = Frame::from_mono((a + (b - a) * self.at as f32) * self.gain);
            self.at += step;
        }
        self.shared
            .silent
            .store(self.synth.is_silent(), Ordering::Relaxed);
    }

    fn finished(&self) -> bool {
        self.closing.load(Ordering::Relaxed) && self.gain <= 0.0
    }
}
