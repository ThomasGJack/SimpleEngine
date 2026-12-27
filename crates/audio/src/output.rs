//! Sortie audio qui survit aux casques débranchés (phase 128).
//!
//! Le mixage kira (« renderer ») appartient à un fil surveillant. Tant qu'une carte son est
//! là, elle tire les échantillons ; sinon une horloge muette continue de faire avancer le
//! mixage. Rien n'est donc perdu : musique, voix et réglages reprennent exactement où ils en
//! seraient quand un périphérique revient, change, ou apparaît après le lancement.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use kira::backend::{Backend, Renderer};
use serde::Serialize;

use crate::AudioError;

/// Fréquence supposée tant qu'aucun périphérique n'a répondu.
const FALLBACK_RATE: u32 = 48_000;
/// Pas de l'horloge muette.
const NULL_STEP: Duration = Duration::from_millis(10);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Un périphérique de sortie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    /// Identifiant du système.
    pub id: String,
    /// Nom lisible (« Casque USB »).
    pub name: String,
    /// Fréquence d'échantillonnage (Hz).
    pub sample_rate: u32,
}

/// Accès aux périphériques : cpal en vrai, [`SimulatedOutput`] dans les tests et les
/// vérifications MCP.
pub trait OutputSystem: Send {
    /// Périphérique de sortie par défaut du moment.
    ///
    /// # Errors
    /// Raison lisible s'il n'y en a pas.
    fn default_device(&mut self) -> Result<DeviceInfo, String>;

    /// Ouvre un flux qui tire ses échantillons de `source`.
    ///
    /// # Errors
    /// Raison lisible si le périphérique refuse.
    fn open(
        &mut self,
        device: &DeviceInfo,
        source: MixSource,
    ) -> Result<Box<dyn OutputStream>, String>;
}

/// Flux ouvert ; le détruire l'arrête.
pub trait OutputStream: Send {
    /// Panne du flux (casque débranché…), `None` s'il va bien.
    fn failure(&self) -> Option<String>;
}

/// Crée l'accès aux périphériques sur le fil surveillant (cpal n'est pas partageable partout).
pub type OutputFactory = Box<dyn FnOnce() -> Box<dyn OutputSystem> + Send>;

/// Source d'échantillons donnée à un flux.
pub struct MixSource {
    renderer: Arc<Mutex<Renderer>>,
    calls: Arc<AtomicU64>,
}

impl MixSource {
    /// Remplit un tampon entrelacé de `channels` canaux. Ne bloque jamais.
    pub fn fill(&mut self, out: &mut [f32], channels: u16) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        match self.renderer.try_lock() {
            Ok(mut renderer) if channels > 0 => {
                renderer.on_start_processing();
                renderer.process(out, channels);
            }
            _ => out.fill(0.0),
        }
    }
}

/// État de la sortie, lisible par le jeu et par MCP.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct DeviceStatus {
    /// Périphérique en service ; `None` = aucun, on attend qu'il en apparaisse un.
    pub device: Option<DeviceInfo>,
    /// Nombre de fois où le son a été repris sur un périphérique après une coupure ou un
    /// changement.
    pub recoveries: u32,
    /// Dernière coupure ou dernier refus, en clair.
    pub last_problem: Option<String>,
}

/// Cadences du fil surveillant.
#[derive(Debug, Clone, Copy)]
pub struct OutputTimings {
    /// Intervalle entre deux contrôles d'un flux en service.
    pub watch: Duration,
    /// Première attente avant de réessayer sans périphérique (double à chaque échec).
    pub retry: Duration,
    /// Attente maximale entre deux essais.
    pub max_retry: Duration,
    /// Durée sans aucun appel de la carte son au bout de laquelle le flux est jugé mort.
    pub stall: Duration,
}

impl Default for OutputTimings {
    fn default() -> Self {
        Self {
            watch: Duration::from_millis(400),
            retry: Duration::from_millis(250),
            max_retry: Duration::from_secs(1),
            stall: Duration::from_secs(2),
        }
    }
}

/// Réglages du backend surveillé.
pub(crate) struct SupervisedSettings {
    pub factory: OutputFactory,
    /// Rythme de surveillance ; une page web n'a pas de fil pour surveiller sa sortie.
    #[cfg_attr(target_arch = "wasm32", expect(dead_code))]
    pub timings: OutputTimings,
}

/// Backend kira qui confie le mixage au fil surveillant.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct SupervisedBackend {
    to_thread: Sender<Renderer>,
    status: Arc<Mutex<DeviceStatus>>,
    suspended: Arc<AtomicBool>,
}

#[cfg(not(target_arch = "wasm32"))]
impl SupervisedBackend {
    pub(crate) fn status(&self) -> DeviceStatus {
        lock(&self.status).clone()
    }

    /// Rend la carte son et fige le mixage, ou reprend où il en était.
    pub(crate) fn set_suspended(&self, suspended: bool) {
        self.suspended.store(suspended, Ordering::Relaxed);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Backend for SupervisedBackend {
    type Settings = SupervisedSettings;
    type Error = AudioError;

    fn setup(settings: Self::Settings, _block: usize) -> Result<(Self, u32), AudioError> {
        let (to_thread, from_game) = channel();
        let (rate_tx, rate_rx) = channel();
        let status = Arc::new(Mutex::new(DeviceStatus::default()));
        let shared = status.clone();
        let suspended = Arc::new(AtomicBool::new(false));
        let suspended_shared = suspended.clone();
        std::thread::Builder::new()
            .name("se_audio_output".to_owned())
            .spawn(move || {
                let mut system = (settings.factory)();
                let rate = system
                    .default_device()
                    .map_or(FALLBACK_RATE, |d| d.sample_rate);
                let _ = rate_tx.send(rate);
                if let Ok(renderer) = from_game.recv() {
                    Supervisor {
                        system,
                        renderer: Arc::new(Mutex::new(renderer)),
                        rate,
                        status: shared,
                        suspended: suspended_shared,
                        timings: settings.timings,
                        stop: from_game,
                    }
                    .run();
                }
            })
            .map_err(|e| AudioError::Device(e.to_string()))?;
        // Un pilote lent ne doit pas bloquer le lancement du jeu.
        let rate = rate_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or(FALLBACK_RATE);
        let backend = Self {
            to_thread,
            status,
            suspended,
        };
        Ok((backend, rate))
    }

    fn start(&mut self, renderer: Renderer) -> Result<(), AudioError> {
        self.to_thread
            .send(renderer)
            .map_err(|_| AudioError::Device("le fil de sortie audio s'est arrêté".to_owned()))
    }
}

/// Flux en service.
#[cfg(not(target_arch = "wasm32"))]
struct Running {
    stream: Box<dyn OutputStream>,
    device: DeviceInfo,
    calls: Arc<AtomicU64>,
    last_calls: u64,
    last_alive: Instant,
}

#[cfg(not(target_arch = "wasm32"))]
struct Supervisor {
    system: Box<dyn OutputSystem>,
    renderer: Arc<Mutex<Renderer>>,
    rate: u32,
    status: Arc<Mutex<DeviceStatus>>,
    /// Application en arrière-plan : pas de flux ouvert, mixage figé.
    suspended: Arc<AtomicBool>,
    timings: OutputTimings,
    /// Se ferme quand le moteur audio est détruit.
    stop: Receiver<Renderer>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Supervisor {
    /// Attend ; `false` si le moteur audio a disparu.
    fn wait(&self, time: Duration) -> bool {
        matches!(self.stop.recv_timeout(time), Err(RecvTimeoutError::Timeout))
    }

    /// Attend la fin d'une mise en arrière-plan ; `false` si le moteur audio a disparu.
    fn wait_resumed(&self) -> bool {
        while self.suspended.load(Ordering::Relaxed) {
            if !self.wait(self.timings.watch) {
                return false;
            }
        }
        true
    }

    fn run(mut self) {
        let mut opened_once = false;
        loop {
            if !self.wait_resumed() {
                return;
            }
            // Sans périphérique : horloge muette et essais réguliers.
            let mut clock = Instant::now();
            let mut retry = self.timings.retry;
            let mut next_try = clock;
            let mut running = loop {
                if Instant::now() >= next_try {
                    match self.open() {
                        Ok(running) => break running,
                        Err(problem) => {
                            lock(&self.status).last_problem = Some(problem);
                            next_try = Instant::now() + retry;
                            retry = (retry * 2).min(self.timings.max_retry);
                        }
                    }
                }
                if !self.wait(NULL_STEP) {
                    return;
                }
                self.render_unheard(&mut clock);
            };
            {
                let mut status = lock(&self.status);
                status.device = Some(running.device.clone());
                status.recoveries += u32::from(opened_once || status.last_problem.is_some());
            }
            opened_once = true;
            // En service : contrôles réguliers.
            let problem = loop {
                if !self.wait(self.timings.watch) {
                    return;
                }
                if self.suspended.load(Ordering::Relaxed) {
                    break None;
                }
                if let Some(problem) = self.problem(&mut running) {
                    break Some(problem);
                }
            };
            drop(running);
            let mut status = lock(&self.status);
            status.device = None;
            match problem {
                Some(problem) => status.last_problem = Some(problem),
                // Une mise en arrière-plan n'est pas une panne.
                None => opened_once = false,
            }
        }
    }

    fn open(&mut self) -> Result<Running, String> {
        let device = self.system.default_device()?;
        if device.sample_rate == 0 {
            return Err(format!("« {} » annonce une fréquence nulle", device.name));
        }
        if device.sample_rate != self.rate {
            self.rate = device.sample_rate;
            lock(&self.renderer).on_change_sample_rate(self.rate);
        }
        let calls = Arc::new(AtomicU64::new(0));
        let source = MixSource {
            renderer: self.renderer.clone(),
            calls: calls.clone(),
        };
        let stream = self.system.open(&device, source)?;
        Ok(Running {
            stream,
            device,
            calls,
            last_calls: 0,
            last_alive: Instant::now(),
        })
    }

    /// Raison d'abandonner le flux en service.
    fn problem(&mut self, running: &mut Running) -> Option<String> {
        if let Some(failure) = running.stream.failure() {
            return Some(failure);
        }
        let calls = running.calls.load(Ordering::Relaxed);
        if calls != running.last_calls {
            running.last_calls = calls;
            running.last_alive = Instant::now();
        } else if running.last_alive.elapsed() > self.timings.stall {
            return Some(format!("« {} » ne répond plus", running.device.name));
        }
        // macOS : interroger le périphérique pendant la lecture crée des craquements
        // (kira n° 38), et CoreAudio suit déjà le périphérique par défaut.
        if cfg!(target_os = "macos") {
            return None;
        }
        let now = self.system.default_device().ok()?;
        (now.id != running.device.id || now.sample_rate != running.device.sample_rate).then(|| {
            format!(
                "périphérique par défaut : « {} » remplace « {} »",
                now.name, running.device.name
            )
        })
    }

    /// Fait avancer le mixage du temps écoulé, sans l'émettre.
    fn render_unheard(&self, clock: &mut Instant) {
        // Après une mise en veille, on ne rattrape pas des heures de son.
        let elapsed = clock.elapsed().min(Duration::from_millis(250));
        *clock = Instant::now();
        let mut frames = (elapsed.as_secs_f64() * f64::from(self.rate)) as usize;
        let mut block = [0.0_f32; 512];
        let mut renderer = lock(&self.renderer);
        while frames > 0 {
            let n = frames.min(block.len() / 2);
            renderer.on_start_processing();
            renderer.process(&mut block[..n * 2], 2);
            frames -= n;
        }
    }
}

/// Backend kira d'une page web, qui n'a qu'un fil : le navigateur garde sa sortie ouverte d'un
/// casque à l'autre, et la page elle-même la met en pause en arrière-plan.
#[cfg(target_arch = "wasm32")]
pub(crate) struct SupervisedBackend {
    system: Box<dyn OutputSystem>,
    status: DeviceStatus,
    stream: Option<Mutex<Box<dyn OutputStream>>>,
}

#[cfg(target_arch = "wasm32")]
impl SupervisedBackend {
    pub(crate) fn status(&self) -> DeviceStatus {
        self.status.clone()
    }

    #[allow(clippy::unused_self)]
    pub(crate) fn set_suspended(&self, _suspended: bool) {}
}

#[cfg(target_arch = "wasm32")]
impl Backend for SupervisedBackend {
    type Settings = SupervisedSettings;
    type Error = AudioError;

    fn setup(settings: Self::Settings, _block: usize) -> Result<(Self, u32), AudioError> {
        let mut system = (settings.factory)();
        let device = system.default_device().map_err(AudioError::Device)?;
        let rate = device.sample_rate;
        let status = DeviceStatus {
            device: Some(device),
            ..DeviceStatus::default()
        };
        let backend = Self {
            system,
            status,
            stream: None,
        };
        Ok((backend, rate))
    }

    fn start(&mut self, renderer: Renderer) -> Result<(), AudioError> {
        let Some(device) = &self.status.device else {
            return Ok(());
        };
        let source = MixSource {
            renderer: Arc::new(Mutex::new(renderer)),
            calls: Arc::default(),
        };
        let stream = self.system.open(device, source);
        self.stream = Some(Mutex::new(stream.map_err(AudioError::Device)?));
        Ok(())
    }
}

/// Backend calculé à la demande (moteur muet, tests, vérifications de mixage).
pub(crate) struct OfflineBackend {
    renderer: Option<Mutex<Renderer>>,
}

/// Images calculées par bloc du moteur muet.
pub(crate) const OFFLINE_BLOCK: usize = 128;

impl OfflineBackend {
    /// Calcule un bloc stéréo entrelacé.
    pub(crate) fn render(&mut self) -> [f32; OFFLINE_BLOCK * 2] {
        let mut out = [0.0; OFFLINE_BLOCK * 2];
        if let Some(renderer) = &mut self.renderer {
            let renderer = renderer.get_mut().unwrap_or_else(PoisonError::into_inner);
            renderer.on_start_processing();
            renderer.process(&mut out, 2);
        }
        out
    }
}

impl Backend for OfflineBackend {
    type Settings = ();
    type Error = AudioError;

    fn setup(_settings: (), _block: usize) -> Result<(Self, u32), AudioError> {
        Ok((Self { renderer: None }, FALLBACK_RATE))
    }

    fn start(&mut self, renderer: Renderer) -> Result<(), AudioError> {
        self.renderer = Some(Mutex::new(renderer));
        Ok(())
    }
}

/// Carte son simulée : on la branche, la débranche et on écoute ce qui en sort.
#[derive(Clone, Default)]
pub struct SimulatedOutput {
    state: Arc<Mutex<Simulation>>,
}

#[derive(Default)]
struct Simulation {
    device: Option<DeviceInfo>,
    /// Change à chaque branchement : un flux ouvert avant est mort.
    generation: u64,
    frozen: bool,
    heard: VecDeque<f32>,
}

/// Échantillons gardés par la carte simulée (10 s à 48 kHz).
const SIMULATED_MEMORY: usize = 480_000;

impl SimulatedOutput {
    /// Aucun périphérique branché.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Branche un périphérique, qui devient celui par défaut.
    pub fn plug(&self, name: &str, sample_rate: u32) {
        let mut s = lock(&self.state);
        s.generation += 1;
        s.frozen = false;
        s.device = Some(DeviceInfo {
            id: format!("simulé:{name}"),
            name: name.to_owned(),
            sample_rate,
        });
    }

    /// Débranche le périphérique : son flux tombe en panne.
    pub fn unplug(&self) {
        let mut s = lock(&self.state);
        s.generation += 1;
        s.device = None;
    }

    /// Le pilote se fige : plus aucun appel, aucune erreur signalée.
    pub fn freeze(&self) {
        lock(&self.state).frozen = true;
    }

    /// Crête entendue depuis le dernier appel.
    #[must_use]
    pub fn take_peak(&self) -> f32 {
        lock(&self.state)
            .heard
            .drain(..)
            .fold(0.0, |m, v| m.max(v.abs()))
    }

    /// Fabrique à donner à [`crate::AudioEngine::with_output`].
    pub fn factory(&self) -> OutputFactory {
        let me = self.clone();
        Box::new(move || Box::new(me))
    }
}

impl OutputSystem for SimulatedOutput {
    fn default_device(&mut self) -> Result<DeviceInfo, String> {
        lock(&self.state)
            .device
            .clone()
            .ok_or_else(|| "aucun périphérique de sortie".to_owned())
    }

    fn open(
        &mut self,
        device: &DeviceInfo,
        mut source: MixSource,
    ) -> Result<Box<dyn OutputStream>, String> {
        let generation = lock(&self.state).generation;
        let stop = Arc::new(AtomicBool::new(false));
        let stream = SimulatedStream {
            state: self.state.clone(),
            generation,
            stop: stop.clone(),
        };
        let state = self.state.clone();
        let frames = device.sample_rate as usize / 100;
        std::thread::Builder::new()
            .name("se_audio_simulee".to_owned())
            .spawn(move || {
                let mut block = vec![0.0_f32; frames * 2];
                while !stop.load(Ordering::Relaxed) {
                    let (dead, frozen) = {
                        let s = lock(&state);
                        (s.generation != generation, s.frozen)
                    };
                    if dead {
                        return;
                    }
                    if !frozen {
                        source.fill(&mut block, 2);
                        let mut s = lock(&state);
                        s.heard.extend(block.iter().step_by(2));
                        let extra = s.heard.len().saturating_sub(SIMULATED_MEMORY);
                        s.heard.drain(..extra);
                    }
                    std::thread::sleep(NULL_STEP);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Box::new(stream))
    }
}

struct SimulatedStream {
    state: Arc<Mutex<Simulation>>,
    generation: u64,
    stop: Arc<AtomicBool>,
}

impl OutputStream for SimulatedStream {
    fn failure(&self) -> Option<String> {
        (lock(&self.state).generation != self.generation).then(|| "périphérique débranché".into())
    }
}

impl Drop for SimulatedStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
