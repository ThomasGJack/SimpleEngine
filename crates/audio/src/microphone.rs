//! Micro du joueur.
//!
//! Le micro n'est ouvert que le temps d'un [`Microphone`] : le détruire le referme. Un fil à
//! part l'ouvre, car un pilote peut mettre une seconde à répondre, et le surveille : un micro
//! débranché est rouvert dès qu'un autre est là.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::output::OutputStream;

/// Intervalle entre deux contrôles, et entre deux essais d'ouverture.
const WATCH: Duration = Duration::from_millis(500);
/// Son gardé si le jeu tarde à le lire.
const KEPT_SECONDS: u32 = 1;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Accès au micro : cpal en vrai, [`SimulatedMicrophone`] dans les tests.
pub trait InputSystem {
    /// Ouvre le micro par défaut du moment, qui verse son son dans `sink`.
    ///
    /// # Errors
    /// Raison lisible : pas de micro, accès refusé par le système…
    fn open(&mut self, sink: MicSink) -> Result<Box<dyn OutputStream>, String>;
}

/// Crée l'accès au micro sur son fil (un flux cpal ne change pas de fil partout).
pub type InputFactory = Arc<dyn Fn() -> Box<dyn InputSystem> + Send + Sync>;

#[derive(Default)]
struct Heard {
    rate: u32,
    samples: VecDeque<f32>,
    problem: Option<String>,
}

/// Où un micro verse ce qu'il entend.
#[derive(Clone)]
pub struct MicSink {
    heard: Arc<Mutex<Heard>>,
}

impl MicSink {
    /// Annonce la fréquence du micro, avant le premier son.
    pub fn start(&self, sample_rate: u32) {
        let mut heard = lock(&self.heard);
        heard.rate = sample_rate;
        heard.samples.clear();
        heard.problem = None;
    }

    /// Ajoute un tampon entrelacé de `channels` canaux, ramené à un seul.
    pub fn push(&self, interleaved: impl ExactSizeIterator<Item = f32>, channels: u16) {
        let channels = usize::from(channels.max(1));
        let mut heard = lock(&self.heard);
        let mut sum = 0.0;
        for (i, sample) in interleaved.enumerate() {
            sum += sample;
            if i % channels == channels - 1 {
                let mono = sum / channels as f32;
                heard
                    .samples
                    .push_back(if mono.is_finite() { mono } else { 0.0 });
                sum = 0.0;
            }
        }
        let extra = heard
            .samples
            .len()
            .saturating_sub((heard.rate * KEPT_SECONDS) as usize);
        heard.samples.drain(..extra);
    }
}

/// Micro ouvert. Le détruire l'éteint.
pub struct Microphone {
    heard: Arc<Mutex<Heard>>,
    /// Se ferme avec le micro : le fil s'arrête et rend le périphérique.
    _stop: Sender<()>,
}

impl Microphone {
    /// Ouvre le micro par `factory`. Rend la main tout de suite : le son arrive quand le
    /// pilote a répondu.
    #[must_use]
    pub fn open(factory: &InputFactory) -> Self {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let (stop, stopped) = channel();
        let sink = MicSink {
            heard: heard.clone(),
        };
        let factory = factory.clone();
        let thread = std::thread::Builder::new()
            .name("se_audio_micro".to_owned())
            .spawn(move || listen(&factory, &sink, &stopped));
        if let Err(e) = thread {
            lock(&heard).problem = Some(e.to_string());
        }
        Self { heard, _stop: stop }
    }

    /// Fréquence du son (Hz) ; `None` tant que le micro n'a pas répondu.
    #[must_use]
    pub fn sample_rate(&self) -> Option<u32> {
        Some(lock(&self.heard).rate).filter(|rate| *rate > 0)
    }

    /// Prend le son entendu depuis le dernier appel (un seul canal).
    pub fn take(&self) -> Vec<f32> {
        lock(&self.heard).samples.drain(..).collect()
    }

    /// Pourquoi rien n'arrive, en clair ; `None` si tout va bien.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        lock(&self.heard).problem.clone()
    }
}

fn listen(factory: &InputFactory, sink: &MicSink, stop: &Receiver<()>) {
    let mut system = factory();
    loop {
        match system.open(sink.clone()) {
            Ok(stream) => loop {
                if !matches!(stop.recv_timeout(WATCH), Err(RecvTimeoutError::Timeout)) {
                    return;
                }
                if let Some(failure) = stream.failure() {
                    lock(&sink.heard).problem = Some(failure);
                    break;
                }
            },
            Err(problem) => {
                lock(&sink.heard).problem = Some(problem);
                if !matches!(stop.recv_timeout(WATCH), Err(RecvTimeoutError::Timeout)) {
                    return;
                }
            }
        }
    }
}

/// Micro simulé : on parle dedans, on le débranche.
#[derive(Clone, Default)]
pub struct SimulatedMicrophone {
    state: Arc<Mutex<Simulation>>,
}

#[derive(Default)]
struct Simulation {
    rate: Option<u32>,
    sink: Option<MicSink>,
    /// Flux ouverts en ce moment.
    open: usize,
    generation: u64,
}

impl SimulatedMicrophone {
    /// Aucun micro branché.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Branche un micro.
    pub fn plug(&self, sample_rate: u32) {
        let mut state = lock(&self.state);
        state.rate = Some(sample_rate);
        state.generation += 1;
    }

    /// Débranche le micro.
    pub fn unplug(&self) {
        let mut state = lock(&self.state);
        state.rate = None;
        state.sink = None;
        state.generation += 1;
    }

    /// Parle dans le micro (un canal). Sans effet s'il n'est pas ouvert.
    pub fn say(&self, samples: &[f32]) {
        if let Some(sink) = &lock(&self.state).sink {
            sink.push(samples.iter().copied(), 1);
        }
    }

    /// Le jeu écoute-t-il en ce moment ?
    #[must_use]
    pub fn is_open(&self) -> bool {
        lock(&self.state).open > 0
    }

    /// Accès à donner à [`Microphone::open`].
    #[must_use]
    pub fn factory(&self) -> InputFactory {
        let state = self.state.clone();
        Arc::new(move || {
            Box::new(SimulatedSystem {
                state: state.clone(),
            })
        })
    }
}

struct SimulatedSystem {
    state: Arc<Mutex<Simulation>>,
}

impl InputSystem for SimulatedSystem {
    fn open(&mut self, sink: MicSink) -> Result<Box<dyn OutputStream>, String> {
        let mut state = lock(&self.state);
        let rate = state.rate.ok_or_else(|| "aucun micro".to_owned())?;
        sink.start(rate);
        state.sink = Some(sink);
        state.open += 1;
        Ok(Box::new(SimulatedStream {
            generation: state.generation,
            state: self.state.clone(),
        }))
    }
}

struct SimulatedStream {
    state: Arc<Mutex<Simulation>>,
    generation: u64,
}

impl OutputStream for SimulatedStream {
    fn failure(&self) -> Option<String> {
        (lock(&self.state).generation != self.generation).then(|| "micro débranché".to_owned())
    }
}

impl Drop for SimulatedStream {
    fn drop(&mut self) {
        let mut state = lock(&self.state);
        state.open -= 1;
        if state.generation == self.generation {
            state.sink = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_microphone_is_heard_only_while_it_is_open() {
        let simulated = SimulatedMicrophone::new();
        simulated.plug(48_000);
        assert!(!simulated.is_open());
        let mic = Microphone::open(&simulated.factory());
        until("jamais ouvert", || simulated.is_open());
        assert_eq!(mic.sample_rate(), Some(48_000));
        simulated.say(&[0.25; 100]);
        assert_eq!(mic.take(), vec![0.25; 100]);
        drop(mic);
        until("jamais refermé", || !simulated.is_open());
    }

    #[test]
    fn a_missing_microphone_says_so_and_is_used_once_plugged() {
        let simulated = SimulatedMicrophone::new();
        let mic = Microphone::open(&simulated.factory());
        until("aucune explication", || mic.problem().is_some());
        assert_eq!(mic.sample_rate(), None);
        simulated.plug(16_000);
        until("jamais repris", || mic.sample_rate() == Some(16_000));
        assert_eq!(mic.problem(), None);
        simulated.unplug();
        until("débranchement ignoré", || mic.problem().is_some());
    }

    #[test]
    fn a_stereo_microphone_becomes_one_voice_and_old_sound_is_dropped() {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let sink = MicSink {
            heard: heard.clone(),
        };
        sink.start(8_000);
        sink.push([0.2, 0.4, 0.6, 0.8].into_iter(), 2);
        let samples: Vec<f32> = lock(&heard).samples.iter().copied().collect();
        assert!((samples[0] - 0.3).abs() < 1e-6 && (samples[1] - 0.7).abs() < 1e-6);
        sink.push(vec![0.0; 40_000].into_iter(), 1);
        assert_eq!(lock(&heard).samples.len(), 8_000);
    }
}
