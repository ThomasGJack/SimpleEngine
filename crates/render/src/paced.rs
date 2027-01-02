//! Affichage des images créées : l'image du milieu dès qu'elle est prête, la vraie une
//! demi-période plus tard.
//!
//! Un fil à part présente les deux, pendant que le jeu prépare l'image suivante. Les cartes affichent
//! dans l'ordre du travail reçu : le calcul de l'image suivante est donc coupé en deux, et la vraie
//! image part entre les moitiés. La carte graphique ne s'arrête pas. Seules les vraies images comptent dans les images par seconde.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::CreatedFrames;

/// Images dont l'écart est gardé pour le bilan.
const KEPT: usize = 240;
/// Plus longue attente entre les deux images d'une paire : au-delà, le jeu rame trop pour que
/// l'image du milieu serve.
const LONGEST: Duration = Duration::from_millis(50);
/// Attente de la carte graphique avant de renoncer.
const PATIENCE: Duration = Duration::from_secs(2);

/// Deux images prêtes à montrer, et ce qu'il faut pour les copier à l'écran.
pub(crate) struct Pair {
    pub surface: Arc<wgpu::Surface<'static>>,
    pub window: Arc<winit::window::Window>,
    /// Format dans lequel dessiner sur la surface.
    pub format: wgpu::TextureFormat,
    /// `None` : les deux vraies images ne se suivent pas.
    pub created: Option<wgpu::BindGroup>,
    pub real: wgpu::BindGroup,
    pub copy: wgpu::RenderPipeline,
}

#[derive(Default)]
struct State {
    next: Option<Pair>,
    /// Paires reçues, copiées vers l'écran, montrées.
    asked: u64,
    copied: u64,
    shown: u64,
    stop: bool,
    /// Fin au plus tôt de la première moitié de l'image suivante, sur la carte graphique.
    half: Option<Half>,
    /// La surface n'accepte plus d'images : à régler de nouveau.
    broken: bool,
    counts: CreatedFrames,
    at: VecDeque<Instant>,
}

/// Première moitié de l'image suivante, envoyée à la carte graphique.
#[derive(Debug, Clone, Copy)]
struct Half {
    sent: Instant,
    work: Duration,
}

/// Moment de montrer la vraie image : `due`, ou avant si la carte graphique allait manquer de
/// travail, car la seconde moitié n'est envoyée qu'ensuite. Une carte déjà au maximum ne perd ainsi
/// aucune vraie image. `done` : fin de l'image précédente.
fn moment(due: Instant, done: Instant, half: Option<Half>) -> Instant {
    half.map_or(due, |h| due.min(h.sent.max(done) + h.work.mul_f32(0.85)))
}

struct Shared {
    state: Mutex<State>,
    moved: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.moved
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn update(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.lock());
        self.moved.notify_all();
    }
}

/// Fil qui montre les images.
pub(crate) struct Presenter {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Presenter {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            moved: Condvar::new(),
        });
        let own = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("se-affichage".to_owned())
            .spawn(move || run(&own, &device, &queue))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Donne la paire suivante. Attend que la précédente soit partie.
    pub fn show(&self, pair: Pair) {
        let mut state = self.shared.lock();
        while state.next.is_some() {
            state = self.shared.wait(state);
        }
        state.next = Some(pair);
        state.asked += 1;
        drop(state);
        self.shared.moved.notify_all();
    }

    /// Attend que toutes les copies vers l'écran soient envoyées : une image envoyée avant elles à
    /// la carte graphique les retarderait, et les images à copier peuvent être réécrites.
    pub fn wait_copied(&self) {
        let mut state = self.shared.lock();
        while state.copied < state.asked {
            state = self.shared.wait(state);
        }
    }

    /// La première moitié de l'image suivante est partie : la carte y passera `ms` millisecondes.
    pub fn half_sent(&self, ms: f32) {
        let half = Half {
            sent: Instant::now(),
            work: Duration::try_from_secs_f32(ms / 1000.0).unwrap_or_default(),
        };
        self.shared.update(|s| s.half = Some(half));
    }

    /// Attend que la dernière paire soit montrée.
    pub fn wait_shown(&self) {
        let mut state = self.shared.lock();
        while state.shown < state.asked {
            state = self.shared.wait(state);
        }
    }

    /// Attend que tout soit montré. `true` si la surface est à régler de nouveau.
    pub fn finish(&self) -> bool {
        self.wait_shown();
        std::mem::take(&mut self.shared.lock().broken)
    }

    /// La surface n'a pas accepté la dernière image.
    pub fn is_broken(&self) -> bool {
        self.shared.lock().broken
    }

    pub fn report(&self) -> CreatedFrames {
        let state = self.shared.lock();
        let (step, uneven) = spacing(&state.at);
        CreatedFrames {
            step_ms: step,
            uneven,
            ..state.counts
        }
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.shared.update(|s| s.stop = true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn median(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f32::total_cmp);
    values[values.len() / 2]
}

/// Temps médian entre deux images (ms) et irrégularité.
fn spacing(at: &VecDeque<Instant>) -> (f32, f32) {
    let mut gaps: Vec<f32> = at
        .iter()
        .zip(at.iter().skip(1))
        .map(|(a, b)| b.duration_since(*a).as_secs_f32() * 1000.0)
        .collect();
    let step = median(&mut gaps);
    for gap in &mut gaps {
        *gap = (*gap - step).abs();
    }
    (step, median(&mut gaps) / step.max(1e-3))
}

/// Temps lissé entre deux vraies images.
#[derive(Default)]
struct Period {
    last: Option<Instant>,
    smooth: Option<Duration>,
}

impl Period {
    /// Une vraie image est finie à `now` ; temps à laisser à l'image créée.
    fn half(&mut self, now: Instant) -> Duration {
        let gap = self.last.replace(now).map(|last| now.duration_since(last));
        let Some(gap) = gap.filter(|g| *g < LONGEST * 4) else {
            self.smooth = None;
            return Duration::ZERO;
        };
        // Une image lente ne doit pas décaler les suivantes : on suit vite à la baisse.
        let smooth = match self.smooth {
            Some(old) if gap > old => old + (gap - old) / 8,
            Some(old) => old - (old - gap) / 4,
            None => gap,
        };
        self.smooth = Some(smooth);
        (smooth / 2).min(LONGEST)
    }
}

/// Attend le [`moment`], qui peut avancer quand l'image suivante part.
fn wait_moment(shared: &Shared, due: Instant, done: Instant) {
    const SPIN: Duration = Duration::from_micros(1500);
    let mut state = shared.lock();
    loop {
        let (at, now) = (moment(due, done, state.half), Instant::now());
        if now >= at {
            return;
        }
        if at > now + SPIN {
            state = shared
                .moved
                .wait_timeout(state, at - now - SPIN)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        } else {
            drop(state);
            std::hint::spin_loop();
            std::thread::yield_now();
            state = shared.lock();
        }
    }
}

fn run(shared: &Shared, device: &wgpu::Device, queue: &wgpu::Queue) {
    let mut period = Period::default();
    loop {
        let pair = {
            let mut state = shared.lock();
            loop {
                if let Some(pair) = state.next.take() {
                    // La moitié déjà envoyée était celle de cette paire, pas de l'image suivante.
                    state.half = None;
                    break pair;
                }
                if state.stop {
                    return;
                }
                state = shared.wait(state);
            }
        };
        shared.moved.notify_all();
        let shown = show(shared, device, queue, &pair, &mut period);
        shared.update(|s| {
            s.copied = s.copied.max(s.shown + 1);
            s.shown += 1;
            s.broken |= shown.is_none();
        });
    }
}

/// Copie `image` vers l'écran, sans la montrer encore. `None` : la surface n'en veut pas.
fn copy(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pair: &Pair,
    image: &wgpu::BindGroup,
) -> Option<(wgpu::SurfaceTexture, wgpu::SubmissionIndex)> {
    let frame = match pair.surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(frame)
        | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
        _ => return None,
    };
    let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(pair.format),
        ..wgpu::TextureViewDescriptor::default()
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("se_render.to_screen"),
    });
    crate::three::full_screen(&mut encoder, &view, &pair.copy, &[(1, image)]);
    let sent = queue.submit([encoder.finish()]);
    Some((frame, sent))
}

fn show(
    shared: &Shared,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pair: &Pair,
    period: &mut Period,
) -> Option<()> {
    let present = |frame: wgpu::SurfaceTexture, created: bool, held: Duration| {
        pair.window.pre_present_notify();
        queue.present(frame);
        shared.update(|s| {
            if created {
                s.counts.created += 1;
            } else {
                s.counts.real += 1;
                s.counts.held_ms = held.as_secs_f32() * 1000.0;
            }
        });
    };
    let seen = |at: Instant| {
        shared.update(|s| {
            s.at.push_back(at);
            while s.at.len() > KEPT {
                s.at.pop_front();
            }
        });
    };
    let mut first = None;
    if let Some(created) = &pair.created {
        let (frame, sent) = copy(device, queue, pair, created)?;
        present(frame, true, Duration::ZERO);
        first = Some(sent);
    }
    let (frame, sent) = copy(device, queue, pair, &pair.real)?;
    shared.update(|s| s.copied = s.shown + 1);
    let mut held = Duration::ZERO;
    // Sans image créée, on attend quand même la carte : la cadence reste suivie.
    let waited = device.poll(wgpu::PollType::Wait {
        submission_index: Some(first.clone().unwrap_or(sent)),
        timeout: Some(PATIENCE),
    });
    let done = Instant::now();
    let half = period.half(done);
    if first.is_some() {
        // Présentée plus tôt, l'image créée n'est visible qu'une fois calculée.
        seen(done);
    }
    if waited.is_ok() && first.is_some() {
        wait_moment(shared, done + half * 9 / 10, done);
        held = done.elapsed();
    }
    present(frame, false, held);
    seen(Instant::now());
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_card_never_waits_for_its_second_half() {
        let ms = Duration::from_millis;
        let done = Instant::now() + ms(100);
        let due = done + ms(20);
        // Rien d'envoyé : on montre à l'heure.
        assert_eq!(moment(due, done, None), due);
        // Carte au maximum : la première moitié (10 ms) a commencé dès la fin de l'image.
        let half = |sent, work| Some(Half { sent, work });
        let at = moment(due, done, half(done - ms(5), ms(10)));
        assert!(at < done + ms(10) && at > done + ms(8));
        // Temps inconnu : tout de suite.
        assert_eq!(moment(due, done, half(done - ms(5), ms(0))), done);
        // Carte au repos : l'heure prévue passe avant.
        assert_eq!(moment(due, done, half(done + ms(18), ms(10))), due);
    }

    #[test]
    fn the_real_image_waits_half_a_period_and_forgets_stalls() {
        let ms = Duration::from_millis;
        let start = Instant::now();
        let mut period = Period::default();
        assert_eq!(period.half(start), Duration::ZERO);
        let mut now = start;
        for _ in 0..10 {
            now += ms(20);
            assert_eq!(period.half(now), ms(10));
        }
        // Une image lente ne pèse presque pas.
        now += ms(60);
        assert!(period.half(now) < ms(14));
        // Un arrêt (chargement) repart de zéro.
        now += ms(900);
        assert_eq!(period.half(now), Duration::ZERO);
    }

    #[test]
    fn spacing_tells_even_from_uneven() {
        let start = Instant::now();
        let at = |steps: &[u64]| -> VecDeque<Instant> {
            let mut t = start;
            steps
                .iter()
                .map(|s| {
                    t += Duration::from_millis(*s);
                    t
                })
                .collect()
        };
        let (step, uneven) = spacing(&at(&[8; 20]));
        assert!((step - 8.0).abs() < 0.01 && uneven < 0.01);
        let pairs: Vec<u64> = (0..21).map(|i| if i % 2 == 0 { 2 } else { 14 }).collect();
        assert!(spacing(&at(&pairs)).1 > 0.5);
    }
}
