//! Phase 97 — Tamis : rythme des images.
//!
//! - [`PresentChoice`] : mode de présentation demandé (synchro verticale, synchro rapide,
//!   immédiat), résolu selon ce que la surface accepte ([`PresentChoice::resolve`]).
//! - [`FrameLimiter`] : limiteur de FPS régulier (sommeil puis attente active sur la fin,
//!   échéances fixes : pas de dérive, pas de rafale de rattrapage après une image lente).
//! - [`FrameStats`] : temps entre deux images sur une fenêtre glissante (moyenne, médiane,
//!   95ᵉ et 99ᵉ centiles, saccades), publiés pour l'outil MCP `get_render_profile`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Serialize;

/// Mode de présentation demandé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PresentChoice {
    /// Synchro verticale classique (FIFO) : jamais de déchirure, latence d'une image ou deux.
    #[default]
    Vsync,
    /// Synchro rapide (mailbox) : pas de déchirure, la dernière image prête est affichée ;
    /// repli sur la synchro verticale si l'écran ne la propose pas.
    Fast,
    /// Immédiat : latence minimale, déchirure possible ; repli sur mailbox puis FIFO.
    Immediate,
}

impl PresentChoice {
    /// Tous les modes, dans l'ordre.
    pub const ALL: [Self; 3] = [Self::Vsync, Self::Fast, Self::Immediate];

    /// Nom (`vsync`, `fast`, `immediate`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Vsync => "vsync",
            Self::Fast => "fast",
            Self::Immediate => "immediate",
        }
    }

    /// Lit un nom ; `None` si inconnu.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == text)
    }

    /// Mode wgpu à utiliser parmi ceux que la surface accepte (`available`). FIFO est
    /// toujours accepté (garanti par Vulkan, DirectX 12 et Metal).
    #[must_use]
    pub fn resolve(self, available: &[wgpu::PresentMode]) -> wgpu::PresentMode {
        let wanted: &[wgpu::PresentMode] = match self {
            Self::Vsync => &[wgpu::PresentMode::Fifo],
            Self::Fast => &[wgpu::PresentMode::Mailbox, wgpu::PresentMode::Fifo],
            Self::Immediate => &[
                wgpu::PresentMode::Immediate,
                wgpu::PresentMode::Mailbox,
                wgpu::PresentMode::Fifo,
            ],
        };
        wanted
            .iter()
            .copied()
            .find(|m| available.contains(m))
            .unwrap_or(wgpu::PresentMode::Fifo)
    }
}

/// Bilan des images créées.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct CreatedFrames {
    /// Images créées montrées depuis l'ouverture de la fenêtre.
    pub created: u64,
    /// Vraies images montrées avec elles.
    pub real: u64,
    /// Temps médian entre deux images montrées, créées comprises (ms).
    pub step_ms: f32,
    /// Irrégularité : écart médian au temps médian, en part de celui-ci (0 = parfait).
    pub uneven: f32,
    /// Attente de la vraie image, prête, pour laisser sa place à l'image créée (ms).
    pub held_ms: f32,
}

/// Marge avant l'échéance où le limiteur arrête de dormir et attend activement (le
/// sommeil du système peut déborder d'une à deux millisecondes, surtout sous Windows).
const SPIN_MARGIN: Duration = Duration::from_micros(1500);

/// Limiteur de FPS à échéances fixes.
#[derive(Debug, Clone, Default)]
pub struct FrameLimiter {
    period: Option<Duration>,
    next: Option<Instant>,
}

impl FrameLimiter {
    /// Limiteur à `fps` images par seconde (0 ou moins = pas de limite).
    #[must_use]
    pub fn new(fps: f32) -> Self {
        let mut limiter = Self::default();
        limiter.set_fps(fps);
        limiter
    }

    /// Change la limite (0 ou moins = pas de limite). Ne fait rien si elle ne change pas.
    pub fn set_fps(&mut self, fps: f32) {
        let period = (fps.is_finite() && fps > 0.0)
            .then(|| Duration::from_secs_f64(1.0 / f64::from(fps.min(10_000.0))));
        if period != self.period {
            self.period = period;
            self.next = None;
        }
    }

    /// Limite courante, en images par seconde (0 = aucune).
    #[must_use]
    pub fn fps(&self) -> f32 {
        self.period.map_or(0.0, |p| (1.0 / p.as_secs_f64()) as f32)
    }

    /// Instant où l'image suivante peut commencer, vu à `now`, et avance l'échéance.
    /// Échéances fixes (`précédente + période`) : la cadence ne dérive pas. Une image en
    /// retard de plus d'une période repart de `now` au lieu d'enchaîner des images pour
    /// rattraper le temps perdu.
    pub fn deadline(&mut self, now: Instant) -> Option<Instant> {
        let period = self.period?;
        let due = match self.next {
            Some(next) if next + period >= now => next,
            _ => now,
        };
        self.next = Some(due.max(now.checked_sub(period).unwrap_or(now)) + period);
        Some(due)
    }

    /// Phase 122 : une image a été montrée à `at` sans passer par le limiteur ; attend une
    /// période après elle (sans limite : rien).
    pub fn wait_after(&mut self, at: Instant) {
        if let Some(period) = self.period {
            self.next = Some(at + period);
            self.wait();
        }
    }

    /// Attend l'échéance de l'image suivante (sans limite : rend la main tout de suite).
    /// Dort jusqu'à un peu avant l'échéance, puis attend activement la fin.
    pub fn wait(&mut self) {
        let Some(due) = self.deadline(Instant::now()) else {
            return;
        };
        let now = Instant::now();
        if due > now + SPIN_MARGIN {
            std::thread::sleep(due - now - SPIN_MARGIN);
        }
        while Instant::now() < due {
            std::hint::spin_loop();
            std::thread::yield_now();
        }
    }
}

/// Résumé de la cadence sur la fenêtre glissante.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct CadenceSummary {
    /// Images mesurées.
    pub frames: u32,
    /// Images par seconde moyennes.
    pub fps: f32,
    /// Temps moyen entre deux images (ms).
    pub mean_ms: f32,
    /// Médiane (ms).
    pub p50_ms: f32,
    /// 95ᵉ centile (ms).
    pub p95_ms: f32,
    /// 99ᵉ centile (ms) : les pires images, celles que le joueur sent.
    pub p99_ms: f32,
    /// Pire image (ms).
    pub max_ms: f32,
    /// Écart type (ms) : 0 = rythme parfaitement régulier.
    pub jitter_ms: f32,
    /// Saccades : images plus longues que 1,5 fois la médiane (et d'au moins 4 ms de plus).
    pub stutters: u32,
}

/// Temps entre deux images sur une fenêtre glissante.
#[derive(Debug, Clone)]
pub struct FrameStats {
    samples: VecDeque<f32>,
    capacity: usize,
    last: Option<Instant>,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self::new(240)
    }
}

impl FrameStats {
    /// Fenêtre de `capacity` images (au moins 2).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(2);
        Self {
            samples: VecDeque::with_capacity(capacity),
            capacity,
            last: None,
        }
    }

    /// Note qu'une image a été présentée à `now` (le premier appel ne fait que démarrer).
    pub fn tick(&mut self, now: Instant) {
        if let Some(last) = self.last {
            self.record((now - last).as_secs_f32() * 1000.0);
        }
        self.last = Some(now);
    }

    /// Ajoute un temps d'image (ms) ; ignoré s'il n'est pas fini et positif.
    pub fn record(&mut self, frame_ms: f32) {
        if !frame_ms.is_finite() || frame_ms <= 0.0 {
            return;
        }
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(frame_ms);
    }

    /// Oublie les mesures (après un changement de réglage, pour mesurer l'effet seul).
    pub fn clear(&mut self) {
        self.samples.clear();
        self.last = None;
    }

    /// Résumé de la fenêtre.
    #[must_use]
    pub fn summary(&self) -> CadenceSummary {
        let n = self.samples.len();
        if n == 0 {
            return CadenceSummary::default();
        }
        let mut sorted: Vec<f32> = self.samples.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let at = |p: f32| sorted[((n - 1) as f32 * p).round() as usize];
        let mean = sorted.iter().sum::<f32>() / n as f32;
        let var = sorted.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n as f32;
        let p50 = at(0.5);
        let limit = (p50 * 1.5).max(p50 + 4.0);
        CadenceSummary {
            frames: n as u32,
            fps: if mean > 0.0 { 1000.0 / mean } else { 0.0 },
            mean_ms: mean,
            p50_ms: p50,
            p95_ms: at(0.95),
            p99_ms: at(0.99),
            max_ms: sorted[n - 1],
            jitter_ms: var.sqrt(),
            stutters: self.samples.iter().filter(|v| **v > limit).count() as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_choice_falls_back() {
        let fifo_only = [wgpu::PresentMode::Fifo];
        let all = [
            wgpu::PresentMode::Fifo,
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::Immediate,
        ];
        assert_eq!(
            PresentChoice::Immediate.resolve(&fifo_only),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            PresentChoice::Immediate
                .resolve(&[wgpu::PresentMode::Fifo, wgpu::PresentMode::Mailbox]),
            wgpu::PresentMode::Mailbox
        );
        assert_eq!(
            PresentChoice::Fast.resolve(&all),
            wgpu::PresentMode::Mailbox
        );
        assert_eq!(PresentChoice::Vsync.resolve(&all), wgpu::PresentMode::Fifo);
        assert_eq!(PresentChoice::Vsync.resolve(&[]), wgpu::PresentMode::Fifo);
        for m in PresentChoice::ALL {
            assert_eq!(PresentChoice::parse(m.name()), Some(m));
        }
        assert_eq!(PresentChoice::parse("turbo"), None);
    }

    #[test]
    fn limiter_keeps_fixed_deadlines_without_burst() {
        let mut l = FrameLimiter::new(50.0);
        let period = Duration::from_millis(20);
        let t0 = Instant::now();
        assert_eq!(l.deadline(t0), Some(t0));
        // Image rapide (5 ms) : on attend l'échéance t0 + 20 ms.
        assert_eq!(l.deadline(t0 + Duration::from_millis(5)), Some(t0 + period));
        // Image un peu en retard (25 ms après) : échéance déjà passée, pas d'attente, et la
        // suivante reste calée sur la grille (t0 + 40 ms).
        let due = l.deadline(t0 + Duration::from_millis(45));
        assert_eq!(due, Some(t0 + 2 * period));
        assert_eq!(
            l.deadline(t0 + Duration::from_millis(50)),
            Some(t0 + 3 * period)
        );
        // Grosse pause (1 s) : pas de rafale, on repart de maintenant.
        let late = t0 + Duration::from_secs(1);
        assert_eq!(l.deadline(late), Some(late));
        assert_eq!(l.deadline(late), Some(late + period));
        // Sans limite : pas d'échéance.
        l.set_fps(0.0);
        assert_eq!(l.deadline(late), None);
        assert!(l.fps().abs() < f32::EPSILON);
    }

    #[test]
    fn limiter_wait_holds_the_rate() {
        let mut l = FrameLimiter::new(200.0);
        let start = Instant::now();
        for _ in 0..21 {
            l.wait();
        }
        // 20 périodes de 5 ms : au moins 100 ms (la première image part tout de suite).
        assert!(start.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn stats_find_percentiles_and_stutters() {
        let mut s = FrameStats::new(100);
        for _ in 0..95 {
            s.record(16.0);
        }
        for _ in 0..5 {
            s.record(40.0);
        }
        s.record(f32::NAN);
        s.record(-1.0);
        let r = s.summary();
        assert_eq!(r.frames, 100);
        assert!((r.p50_ms - 16.0).abs() < 1e-3);
        assert!((r.p99_ms - 40.0).abs() < 1e-3);
        assert!((r.max_ms - 40.0).abs() < 1e-3);
        assert_eq!(r.stutters, 5);
        assert!(r.jitter_ms > 4.0);
        // Fenêtre glissante : les vieilles images sortent.
        for _ in 0..100 {
            s.record(10.0);
        }
        let r = s.summary();
        assert_eq!((r.frames, r.stutters), (100, 0));
        assert!((r.fps - 100.0).abs() < 0.01);
        assert!(r.jitter_ms < 1e-3);
        s.clear();
        assert_eq!(s.summary(), CadenceSummary::default());
    }

    #[test]
    fn stats_tick_measures_intervals() {
        let mut s = FrameStats::default();
        let t0 = Instant::now();
        s.tick(t0);
        s.tick(t0 + Duration::from_millis(10));
        s.tick(t0 + Duration::from_millis(30));
        let r = s.summary();
        assert_eq!(r.frames, 2);
        assert!((r.max_ms - 20.0).abs() < 0.01);
    }
}
