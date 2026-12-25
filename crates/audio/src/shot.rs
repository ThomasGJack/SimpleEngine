//! Lecture d'un son bref (choc, pas, casse) : préparé d'avance, à vitesse normale. Il va
//! droit de la mémoire à sa voix, sans passer par le lecteur général de kira.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use kira::Frame;
use kira::info::Info;
use kira::sound::static_sound::StaticSoundData;
use kira::sound::{Sound, SoundData};

/// Fondu d'arrêt laissé à la voix (s).
const CLOSING: f64 = 0.03;
/// Fondu d'entrée d'un son repris en route (s).
const RESUME: f64 = 0.01;

/// Avance de la lecture, partagée avec le jeu.
#[derive(Default)]
pub(crate) struct ShotShared {
    /// Images lues.
    read: AtomicU32,
    ended: AtomicBool,
    /// Mis à vrai pour l'éteindre.
    pub closing: AtomicBool,
}

impl ShotShared {
    pub(crate) fn ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    /// Endroit lu, pour un son à `rate` Hz (s).
    pub(crate) fn position(&self, rate: u32) -> f64 {
        f64::from(self.read.load(Ordering::Relaxed)) / f64::from(rate.max(1))
    }
}

/// Description du son donnée à kira.
pub(crate) struct ShotData {
    pub shared: Arc<ShotShared>,
    pub frames: Arc<[Frame]>,
    pub rate: u32,
    /// Départ (s).
    pub from: f64,
}

impl ShotData {
    pub(crate) fn new(data: &StaticSoundData, from: f64) -> Self {
        Self {
            shared: Arc::default(),
            frames: data.frames.clone(),
            rate: data.sample_rate,
            from,
        }
    }
}

impl SoundData for ShotData {
    type Error = std::convert::Infallible;
    type Handle = ();

    fn into_sound(self) -> Result<(Box<dyn Sound>, ()), Self::Error> {
        Ok((
            Box::new(Shot {
                at: self.from * f64::from(self.rate),
                gain: if self.from > 0.0 { 0.0 } else { 1.0 },
                left: CLOSING,
                shared: self.shared,
                frames: self.frames,
                rate: f64::from(self.rate),
            }),
            (),
        ))
    }
}

struct Shot {
    shared: Arc<ShotShared>,
    frames: Arc<[Frame]>,
    rate: f64,
    /// Endroit lu, en images.
    at: f64,
    gain: f32,
    /// Temps restant une fois l'arrêt demandé (s).
    left: f64,
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
impl Sound for Shot {
    fn process(&mut self, out: &mut [Frame], dt: f64, _info: &Info) {
        let step = self.rate * dt;
        let first = self.at as usize;
        if (step - 1.0).abs() < 1e-6 && self.at.fract() < 1e-6 {
            // Même fréquence que la carte son : une simple copie.
            let rest = self.frames.get(first..).unwrap_or_default();
            let n = rest.len().min(out.len());
            out[..n].copy_from_slice(&rest[..n]);
            out[n..].fill(Frame::ZERO);
        } else {
            for (i, o) in out.iter_mut().enumerate() {
                let at = self.at + i as f64 * step;
                let (k, t) = (at as usize, at.fract() as f32);
                let get = |k: usize| self.frames.get(k).copied().unwrap_or(Frame::ZERO);
                let before = if k == 0 { get(0) } else { get(k - 1) };
                *o = kira::interpolate_frame(before, get(k), get(k + 1), get(k + 2), t);
            }
        }
        self.at += step * out.len() as f64;
        if self.gain < 1.0 {
            for o in out.iter_mut() {
                self.gain = (self.gain + (dt / RESUME) as f32).min(1.0);
                *o *= self.gain;
            }
        }
        if self.shared.closing.load(Ordering::Relaxed) {
            self.left -= dt * out.len() as f64;
        }
        let read = (self.at as usize).min(self.frames.len());
        self.shared.read.store(read as u32, Ordering::Relaxed);
        if self.finished() {
            self.shared.ended.store(true, Ordering::Relaxed);
        }
    }

    fn finished(&self) -> bool {
        self.at as usize >= self.frames.len() || self.left <= 0.0
    }
}
