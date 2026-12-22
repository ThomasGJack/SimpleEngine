//! Son qui arrive par morceaux pendant qu'on l'écoute (voix des joueurs).
//!
//! Le jeu dépose des échantillons à chaque image ; la carte son les lit à son rythme. Les deux
//! horloges ne battent jamais pareil : une petite réserve absorbe les images irrégulières, et la
//! vitesse de lecture s'ajuste d'un cheveu pour que cette réserve ne se vide ni ne grossisse.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use kira::Frame;
use kira::info::Info;
use kira::sound::{Sound, SoundData};

/// Réserve visée (s) : trois images à 60 par seconde.
const RESERVE: f64 = 0.05;
/// Réserve au-delà de laquelle le retard s'entendrait : le plus ancien est jeté (s).
const TOO_LATE: f64 = 0.25;
/// Plus grand écart de vitesse, inaudible sur une voix.
const STRETCH: f64 = 0.02;
/// Fondu quand le son manque ou revient (s) : pas de claquement.
const FADE: f64 = 0.004;

/// Côté jeu.
pub(crate) struct StreamShared {
    incoming: Mutex<VecDeque<f32>>,
    closed: AtomicBool,
    rate: u32,
}

impl StreamShared {
    pub(crate) fn new(rate: u32) -> Arc<Self> {
        Arc::new(Self {
            incoming: Mutex::default(),
            closed: AtomicBool::new(false),
            rate,
        })
    }

    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    pub(crate) fn push(&self, samples: &[f32]) {
        let mut incoming = self.incoming.lock().unwrap_or_else(PoisonError::into_inner);
        incoming.extend(samples.iter().map(|s| {
            if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        }));
        // Carte son absente : personne ne lit, rien ne doit s'accumuler.
        let extra = incoming
            .len()
            .saturating_sub((TOO_LATE * f64::from(self.rate)) as usize);
        incoming.drain(..extra);
    }

    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

/// Description du flux donnée à kira.
pub(crate) struct StreamData(pub Arc<StreamShared>);

impl SoundData for StreamData {
    type Error = std::convert::Infallible;
    type Handle = ();

    fn into_sound(self) -> Result<(Box<dyn Sound>, ()), Self::Error> {
        let room = (2.0 * TOO_LATE * f64::from(self.0.rate)) as usize + 4;
        Ok((
            Box::new(Stream {
                shared: self.0,
                queue: VecDeque::with_capacity(room),
                past: [0.0; 2],
                fraction: 0.0,
                playing: false,
                gain: 0.0,
            }),
            (),
        ))
    }
}

/// Côté carte son.
struct Stream {
    shared: Arc<StreamShared>,
    queue: VecDeque<f32>,
    /// Les deux derniers échantillons lus.
    past: [f32; 2],
    fraction: f64,
    /// `false` : la réserve se remplit.
    playing: bool,
    gain: f32,
}

impl Sound for Stream {
    fn on_start_processing(&mut self) {
        // Le fil du son n'attend jamais le jeu : au pire, il prendra ces échantillons au bloc
        // suivant.
        if let Ok(mut incoming) = self.shared.incoming.try_lock() {
            self.queue.extend(incoming.drain(..));
        }
        let rate = f64::from(self.shared.rate);
        let extra = self.queue.len().saturating_sub((TOO_LATE * rate) as usize);
        self.queue.drain(..extra);
        if !self.playing && self.queue.len() as f64 >= RESERVE * rate {
            self.playing = true;
        }
    }

    fn process(&mut self, out: &mut [Frame], dt: f64, _info: &Info) {
        let rate = f64::from(self.shared.rate);
        let fade = (dt / FADE) as f32;
        let ahead = self.queue.len() as f64 / (RESERVE * rate) - 1.0;
        let step = dt * rate * (1.0 + (ahead * STRETCH).clamp(-STRETCH, STRETCH));
        for frame in out {
            // Fin de réserve : le fondu finit sur les derniers échantillons.
            let left = self.queue.len() as f64 - self.fraction;
            if left <= FADE * rate + 2.0 {
                self.playing = false;
            }
            let target = if self.playing { 1.0 } else { 0.0 };
            self.gain += (target - self.gain).clamp(-fade, fade);
            if !self.playing && self.gain <= 0.0 {
                *frame = Frame::ZERO;
                continue;
            }
            let at = |i: usize| Frame::from_mono(self.queue.get(i).copied().unwrap_or(0.0));
            let [before, now] = self.past.map(Frame::from_mono);
            *frame = kira::interpolate_frame(before, now, at(0), at(1), self.fraction as f32)
                * self.gain;
            self.fraction += step;
            while self.fraction >= 1.0 {
                self.fraction -= 1.0;
                self.past = [self.past[1], self.queue.pop_front().unwrap_or(0.0)];
            }
        }
    }

    fn finished(&self) -> bool {
        self.shared.closed.load(Ordering::Relaxed)
    }
}
