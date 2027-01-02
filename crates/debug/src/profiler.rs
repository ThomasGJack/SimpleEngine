//! Profileur CPU par portées.
//!
//! Utilisation, une image après l'autre :
//!
//! ```
//! # use se_debug::ProfilerHandle;
//! let profiler = ProfilerHandle::default();
//! profiler.start();
//! profiler.begin_frame();
//! {
//!     let _s = profiler.scope("logique");
//!     // … travail mesuré …
//! }
//! profiler.end_frame();
//! assert_eq!(profiler.frame_count(), 1);
//! ```
//!
//! Les dernières images sont gardées dans un anneau ([`DEFAULT_FRAME_CAPACITY`]). Elles
//! s'exportent en JSON « Chrome trace » ([`Profiler::chrome_trace`]), ouvrable dans
//! <https://ui.perfetto.dev> ou `chrome://tracing`. Avec la feature `tracy`, chaque portée
//! est aussi envoyée à Tracy.
//!
//! Le temps GPU d'une image se note avec [`ProfilerHandle::record_gpu`] (mesuré par
//! `se_render` avec les requêtes d'horodatage wgpu quand l'adaptateur les gère).

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use se_ecs::prelude::Resource;
use serde::Serialize;
use serde_json::{Value, json};

/// Nombre d'images gardées par défaut (environ 10 s à 60 images/s).
pub const DEFAULT_FRAME_CAPACITY: usize = 600;

/// Une portée mesurée dans une image.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScopeSample {
    /// Nom de la portée (« logique », « rendu »…).
    pub name: String,
    /// Profondeur d'imbrication (0 = portée de premier niveau).
    pub depth: u32,
    /// Début, en microsecondes depuis le début de l'image.
    pub start_us: f64,
    /// Durée en microsecondes.
    pub duration_us: f64,
}

/// Une image mesurée.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrameProfile {
    /// Numéro de l'image (depuis le lancement du profileur).
    pub index: u64,
    /// Début de l'image, en microsecondes depuis la création du profileur.
    pub start_us: f64,
    /// Durée CPU totale en microsecondes.
    pub duration_us: f64,
    /// Temps GPU de l'image en millisecondes, s'il a été mesuré.
    pub gpu_ms: Option<f64>,
    /// Portées, dans l'ordre de fin.
    pub scopes: Vec<ScopeSample>,
}

/// Statistiques d'une portée sur les images enregistrées.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScopeStats {
    /// Nom de la portée.
    pub name: String,
    /// Nombre de mesures.
    pub count: usize,
    /// Moyenne en millisecondes.
    pub mean_ms: f64,
    /// 95ᵉ centile en millisecondes.
    pub p95_ms: f64,
    /// Maximum en millisecondes.
    pub max_ms: f64,
}

struct OpenScope {
    name: String,
    start: Instant,
}

/// État du profileur. Partagé via [`ProfilerHandle`].
pub struct Profiler {
    origin: Instant,
    recording: bool,
    /// Chaque image est mesurée pour [`Profiler::take_last`], enregistrement lancé ou non.
    watched: bool,
    last: Option<FrameProfile>,
    capacity: usize,
    frames: VecDeque<FrameProfile>,
    next_index: u64,
    frame_start: Option<Instant>,
    open: Vec<OpenScope>,
    current: Vec<ScopeSample>,
    pending_gpu: Option<f64>,
    last_gpu: Option<f64>,
    gpu_supported: Option<bool>,
    gpu_history: VecDeque<f64>,
}

impl Default for Profiler {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_FRAME_CAPACITY)
    }
}

/// Centile `p` (0..=1) d'une liste triée.
pub(crate) fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn micros(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1e6
}

impl Profiler {
    /// Profileur qui garde au plus `capacity` images.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            origin: Instant::now(),
            recording: false,
            watched: false,
            last: None,
            capacity: capacity.max(1),
            frames: VecDeque::new(),
            next_index: 0,
            frame_start: None,
            open: Vec::new(),
            current: Vec::new(),
            pending_gpu: None,
            last_gpu: None,
            gpu_supported: None,
            gpu_history: VecDeque::new(),
        }
    }

    /// Lance l'enregistrement (vide les images précédentes).
    pub fn start(&mut self) {
        self.frames.clear();
        self.next_index = 0;
        self.recording = true;
    }

    /// Arrête l'enregistrement (les images restent lisibles).
    pub fn stop(&mut self) {
        self.recording = false;
        if !self.watched {
            self.frame_start = None;
            self.open.clear();
            self.current.clear();
        }
    }

    /// Mesure chaque image pour [`Self::take_last`], sans rien garder d'autre.
    pub fn watch(&mut self, on: bool) {
        self.watched = on;
        if !on {
            self.last = None;
        }
    }

    /// Dernière image mesurée, rendue une seule fois. Il faut [`Self::watch`].
    pub fn take_last(&mut self) -> Option<FrameProfile> {
        self.last.take()
    }

    /// `true` si l'enregistrement est en cours.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.recording
    }

    /// Début d'une image.
    pub fn begin_frame(&mut self) {
        if !self.recording && !self.watched {
            return;
        }
        self.frame_start = Some(Instant::now());
        self.open.clear();
        self.current.clear();
    }

    /// Fin d'une image : elle rejoint l'anneau.
    pub fn end_frame(&mut self) {
        let Some(start) = self.frame_start else {
            return;
        };
        let now = Instant::now();
        // Portées oubliées : fermées à la fin de l'image.
        while !self.open.is_empty() {
            self.close_scope();
        }
        self.frame_start = None;
        let frame = FrameProfile {
            index: self.next_index,
            start_us: micros(start - self.origin),
            duration_us: micros(now - start),
            gpu_ms: self.pending_gpu.take(),
            scopes: std::mem::take(&mut self.current),
        };
        if !self.recording {
            self.last = Some(frame);
            return;
        }
        if self.watched {
            self.last = Some(frame.clone());
        }
        self.next_index += 1;
        if self.frames.len() == self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    /// Ouvre une portée (préférer [`ProfilerHandle::scope`], qui la ferme toute seule).
    pub fn open_scope(&mut self, name: &str) {
        if self.frame_start.is_some() {
            self.open.push(OpenScope {
                name: name.to_owned(),
                start: Instant::now(),
            });
        }
    }

    /// Ferme la dernière portée ouverte.
    pub fn close_scope(&mut self) {
        let (Some(scope), Some(frame_start)) = (self.open.pop(), self.frame_start) else {
            return;
        };
        let now = Instant::now();
        #[allow(clippy::cast_possible_truncation)]
        let depth = self.open.len() as u32;
        self.current.push(ScopeSample {
            name: scope.name,
            depth,
            start_us: micros(scope.start.saturating_duration_since(frame_start)),
            duration_us: micros(now - scope.start),
        });
    }

    /// Note le temps GPU (ms) de l'image en cours. `None` : l'adaptateur ne le mesure pas.
    pub fn record_gpu(&mut self, gpu_ms: Option<f64>) {
        match gpu_ms {
            Some(ms) => {
                self.gpu_supported = Some(true);
                self.last_gpu = Some(ms);
                if self.gpu_history.len() == self.capacity {
                    self.gpu_history.pop_front();
                }
                self.gpu_history.push_back(ms);
                if self.frame_start.is_some() {
                    self.pending_gpu = Some(ms);
                }
            }
            None => {
                if self.gpu_supported.is_none() {
                    self.gpu_supported = Some(false);
                }
            }
        }
    }

    /// Déclare si le GPU sait mesurer ses temps (requêtes d'horodatage).
    pub fn set_gpu_supported(&mut self, supported: bool) {
        self.gpu_supported = Some(supported);
    }

    /// `Some(true)` si des temps GPU sont mesurés, `Some(false)` si l'adaptateur ne le
    /// permet pas, `None` si aucun rendu n'a eu lieu.
    #[must_use]
    pub fn gpu_supported(&self) -> Option<bool> {
        self.gpu_supported
    }

    /// Derniers temps GPU (ms), du plus ancien au plus récent.
    #[must_use]
    pub fn gpu_history(&self) -> Vec<f64> {
        self.gpu_history.iter().copied().collect()
    }

    /// Dernier temps GPU mesuré (ms).
    #[must_use]
    pub fn last_gpu_ms(&self) -> Option<f64> {
        self.last_gpu
    }

    /// Images enregistrées, de la plus ancienne à la plus récente.
    #[must_use]
    pub fn frames(&self) -> Vec<FrameProfile> {
        self.frames.iter().cloned().collect()
    }

    /// Nombre d'images enregistrées.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Durées (ms) de toutes les mesures, par nom : « frame », « gpu » et chaque portée.
    #[must_use]
    pub fn samples(&self) -> BTreeMap<String, Vec<f64>> {
        let mut by_name: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for frame in &self.frames {
            by_name
                .entry("frame".to_owned())
                .or_default()
                .push(frame.duration_us / 1000.0);
            if let Some(gpu) = frame.gpu_ms {
                by_name.entry("gpu".to_owned()).or_default().push(gpu);
            }
            for scope in &frame.scopes {
                by_name
                    .entry(scope.name.clone())
                    .or_default()
                    .push(scope.duration_us / 1000.0);
            }
        }
        by_name
    }

    /// Statistiques par portée (dont « frame » et « gpu »), triées par nom.
    #[must_use]
    pub fn stats(&self) -> Vec<ScopeStats> {
        self.samples()
            .into_iter()
            .map(|(name, mut values)| {
                values.sort_by(f64::total_cmp);
                #[allow(clippy::cast_precision_loss)]
                let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
                ScopeStats {
                    name,
                    count: values.len(),
                    mean_ms: mean,
                    p95_ms: percentile(&values, 0.95),
                    max_ms: values.last().copied().unwrap_or(0.0),
                }
            })
            .collect()
    }

    /// Résumé JSON (pour l'IA) : état, images, statistiques, GPU.
    #[must_use]
    pub fn summary(&self) -> Value {
        json!({
            "recording": self.recording,
            "frames": self.frames.len(),
            "capacity": self.capacity,
            "gpu_supported": self.gpu_supported,
            "last_gpu_ms": self.last_gpu,
            "stats": self.stats(),
        })
    }

    /// Export « Chrome trace » (format JSON des évènements de trace) : une piste CPU avec
    /// l'image et ses portées, une piste GPU avec la durée GPU de chaque image.
    #[must_use]
    pub fn chrome_trace(&self) -> Value {
        let mut events = vec![
            json!({"name": "process_name", "ph": "M", "pid": 1, "tid": 1,
                   "args": {"name": "SimpleEngine"}}),
            json!({"name": "thread_name", "ph": "M", "pid": 1, "tid": 1,
                   "args": {"name": "CPU"}}),
            json!({"name": "thread_name", "ph": "M", "pid": 1, "tid": 2,
                   "args": {"name": "GPU"}}),
        ];
        for frame in &self.frames {
            events.push(json!({
                "name": format!("image {}", frame.index),
                "cat": "frame", "ph": "X", "pid": 1, "tid": 1,
                "ts": frame.start_us, "dur": frame.duration_us,
            }));
            for scope in &frame.scopes {
                events.push(json!({
                    "name": scope.name, "cat": "scope", "ph": "X", "pid": 1, "tid": 1,
                    "ts": frame.start_us + scope.start_us, "dur": scope.duration_us,
                    "args": {"depth": scope.depth},
                }));
            }
            if let Some(gpu) = frame.gpu_ms {
                events.push(json!({
                    "name": "gpu", "cat": "gpu", "ph": "X", "pid": 1, "tid": 2,
                    "ts": frame.start_us, "dur": gpu * 1000.0,
                }));
            }
        }
        json!({ "traceEvents": events, "displayTimeUnit": "ms" })
    }
}

/// Profileur partagé (clonable, ressource du monde ECS pour les outils MCP).
#[derive(Resource, Clone, Default)]
pub struct ProfilerHandle(Arc<Mutex<Profiler>>);

/// Portée ouverte : se ferme quand elle est détruite.
#[must_use = "la portée se ferme dès qu'elle est détruite : la garder dans une variable"]
pub struct Scope<'a> {
    handle: &'a ProfilerHandle,
    #[cfg(feature = "tracy")]
    _span: tracing::span::EnteredSpan,
}

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        self.handle.lock().close_scope();
    }
}

impl ProfilerHandle {
    /// Accès direct au profileur.
    pub fn lock(&self) -> MutexGuard<'_, Profiler> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Voir [`Profiler::start`].
    pub fn start(&self) {
        self.lock().start();
    }

    /// Voir [`Profiler::stop`].
    pub fn stop(&self) {
        self.lock().stop();
    }

    /// Voir [`Profiler::is_recording`].
    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.lock().is_recording()
    }

    /// Voir [`Profiler::begin_frame`].
    pub fn begin_frame(&self) {
        self.lock().begin_frame();
    }

    /// Voir [`Profiler::end_frame`].
    pub fn end_frame(&self) {
        self.lock().end_frame();
    }

    /// Ouvre une portée fermée automatiquement à la fin du bloc.
    pub fn scope(&self, name: &str) -> Scope<'_> {
        self.lock().open_scope(name);
        Scope {
            handle: self,
            #[cfg(feature = "tracy")]
            _span: tracing::info_span!("scope", name = name).entered(),
        }
    }

    /// Voir [`Profiler::record_gpu`].
    pub fn record_gpu(&self, gpu_ms: Option<f64>) {
        self.lock().record_gpu(gpu_ms);
    }

    /// Voir [`Profiler::frame_count`].
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.lock().frame_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_frames_and_scopes() {
        let p = ProfilerHandle::default();
        p.begin_frame(); // pas encore lancé : ignoré
        p.end_frame();
        assert_eq!(p.frame_count(), 0);
        p.start();
        for _ in 0..3 {
            p.begin_frame();
            {
                let _a = p.scope("logique");
                let _b = p.scope("scripts");
            }
            p.record_gpu(Some(1.5));
            p.end_frame();
        }
        let prof = p.lock();
        assert_eq!(prof.frame_count(), 3);
        let frame = &prof.frames()[0];
        assert_eq!(frame.scopes.len(), 2);
        assert_eq!(frame.scopes[0].name, "scripts");
        assert_eq!(frame.scopes[0].depth, 1);
        assert_eq!(frame.gpu_ms, Some(1.5));
        let names: Vec<_> = prof.stats().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["frame", "gpu", "logique", "scripts"]);
    }

    #[test]
    fn a_watched_frame_is_given_once_and_not_kept() {
        let mut p = Profiler::default();
        p.watch(true);
        p.begin_frame();
        p.open_scope("logique");
        p.end_frame();
        assert_eq!(p.take_last().map(|f| f.scopes.len()), Some(1));
        assert!(p.take_last().is_none());
        assert_eq!(p.frame_count(), 0, "rien n'est enregistré sans demande");
        p.begin_frame();
        p.stop();
        p.end_frame();
        assert!(p.take_last().is_some(), "l'arrêt ne coupe pas l'image");
    }

    #[test]
    fn ring_keeps_last_frames() {
        let mut p = Profiler::with_capacity(4);
        p.start();
        for _ in 0..10 {
            p.begin_frame();
            p.end_frame();
        }
        let idx: Vec<_> = p.frames().iter().map(|f| f.index).collect();
        assert_eq!(idx, [6, 7, 8, 9]);
    }

    #[test]
    fn chrome_trace_is_valid_json() {
        let p = ProfilerHandle::default();
        p.start();
        p.begin_frame();
        {
            let _s = p.scope("rendu");
        }
        p.record_gpu(Some(0.8));
        p.end_frame();
        let text = serde_json::to_string(&p.lock().chrome_trace()).unwrap();
        let back: Value = serde_json::from_str(&text).unwrap();
        let events = back["traceEvents"].as_array().unwrap();
        assert!(
            events
                .iter()
                .any(|e| e["name"] == "rendu" && e["ph"] == "X")
        );
        assert!(events.iter().any(|e| e["tid"] == 2 && e["name"] == "gpu"));
        for e in events.iter().filter(|e| e["ph"] == "X") {
            assert!(e["ts"].is_number() && e["dur"].is_number());
        }
    }
}
