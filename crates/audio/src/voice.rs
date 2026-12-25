//! Voix en relief (phase 129) : le traitement d'un son placé dans le monde, sur le fil audio.
//!
//! Le son entre dans une ligne à retard ; chaque trajet (direct, par une ouverture, écho) le
//! relit avec son propre retard, qui glisse quand la distance change : c'est l'effet Doppler.
//! Il passe par les gains de ses bandes, puis par les filtres des deux oreilles. Rien n'est
//! alloué et rien n'attend sur le fil audio.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use glam::Vec3;
use kira::Frame;
use kira::effect::{Effect, EffectBuilder};
use kira::info::Info;

use crate::acoustics::{Arrival, ArrivalKind};
use crate::bands::{SPEED_IN_AIR, ShelfBank, ShelfGains};
use crate::hrtf::{EarPair, Filters, MAX_EAR_DELAY, MAX_TAPS};

/// Plus grand bloc traité d'un coup.
const MAX_BLOCK: usize = 512;
/// Trajets joués à la fois, y compris ceux qui s'effacent.
const PATHS: usize = 14;
/// Trajets envoyés au plus par le jeu.
pub(crate) const MAX_ARRIVALS: usize = 9;
/// Fondu d'un trajet qui apparaît ou disparaît (s).
const FADE_SECS: f32 = 0.02;
/// Glissement des gains et des directions (s).
const SLIDE_SECS: f32 = 0.025;
/// Raideur du suivi de la distance (1/s) : lisse les pas du jeu sans traîner.
const FOLLOW: f32 = 60.0;
/// Au plus, une source approche ou s'éloigne à cette part de la vitesse du son.
const MAX_CLOSING: f32 = 0.95;
/// Échantillons d'avance dont la lecture entre deux échantillons a besoin.
const AHEAD: f32 = 2.0;
/// Quand la tête tourne, les filtres glissent par pas de tant d'échantillons (0,3 ms).
const TURN_STEP: usize = 16;
/// Mémoire de l'écart entre les oreilles : 192 kHz compris.
const EAR_HISTORY: usize = 192;

/// Façon d'écouter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Casque : filtres des deux oreilles.
    Binaural,
    /// Enceintes : volume réparti entre la gauche et la droite.
    Panned,
}

/// Réglages communs à toutes les voix, et son envoyé à la réverbération.
pub(crate) struct Stage {
    mode: AtomicU32,
    /// Son mono à réverbérer pour le bloc en cours. Seul le fil audio y touche.
    pub wet: Mutex<Vec<f32>>,
}

impl Stage {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            mode: AtomicU32::new(0),
            wet: Mutex::new(vec![0.0; MAX_BLOCK]),
        })
    }

    pub(crate) fn set_mode(&self, mode: Mode) {
        self.mode
            .store(u32::from(mode == Mode::Panned), Ordering::Relaxed);
    }

    pub(crate) fn mode(&self) -> Mode {
        if self.mode.load(Ordering::Relaxed) == 0 {
            Mode::Binaural
        } else {
            Mode::Panned
        }
    }
}

/// Un trajet demandé par le jeu.
#[derive(Debug, Clone, Copy, Default)]
struct PathTarget {
    key: u64,
    direction: Vec3,
    delay: f32,
    gains: ShelfGains,
    wet: f32,
}

/// Dernière demande du jeu pour une voix.
#[derive(Debug, Clone, Default)]
struct Request {
    paths: [PathTarget; MAX_ARRIVALS],
    count: usize,
    /// Temps prévu jusqu'à la prochaine demande (s).
    glide: f32,
    /// Vitesse du son autour de l'auditeur.
    speed: f32,
    /// Change quand la source ou l'auditeur a sauté : on ne glisse pas, on recommence.
    jump: u32,
}

/// Réglages d'une voix, partagés avec le fil audio.
pub(crate) struct VoiceShared {
    request: Mutex<Request>,
    version: AtomicU32,
    /// Fréquence de sortie, connue une fois la voix démarrée.
    rate: AtomicU32,
    closing: AtomicU32,
}

impl VoiceShared {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            request: Mutex::default(),
            version: AtomicU32::new(0),
            rate: AtomicU32::new(48_000),
            closing: AtomicU32::new(0),
        })
    }

    /// Nouveaux trajets. `wet` : son envoyé à la réverbération par rapport au son entendu.
    pub(crate) fn set(&self, arrivals: &[Arrival], wet: f32, speed: f32, glide: f32, jump: bool) {
        #[allow(clippy::cast_precision_loss)]
        let rate = self.rate.load(Ordering::Relaxed) as f32;
        let mut paths = [PathTarget::default(); MAX_ARRIVALS];
        let count = arrivals.len().min(MAX_ARRIVALS);
        for (path, a) in paths.iter_mut().zip(arrivals) {
            *path = PathTarget {
                key: a.key,
                direction: a.direction,
                delay: a.delay,
                gains: ShelfGains::fit(&a.gains, rate),
                wet: if a.kind == ArrivalKind::Reflection {
                    0.0
                } else {
                    wet
                },
            };
        }
        let mut request = self.request.lock().unwrap_or_else(PoisonError::into_inner);
        request.paths = paths;
        request.count = count;
        request.glide = glide;
        request.speed = speed;
        if jump {
            request.jump = request.jump.wrapping_add(1);
        }
        drop(request);
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Efface la voix en douceur avant de libérer sa piste.
    pub(crate) fn close(&self) {
        self.closing.store(1, Ordering::Relaxed);
    }
}

/// Un trajet en train d'être joué.
struct Path {
    active: bool,
    leaving: bool,
    target: PathTarget,
    /// Retard demandé, en route de `ramp.0` vers `ramp.1`, `ramp.2` parcouru.
    ramp: (f32, f32, f32),
    delay: f32,
    delay_speed: f32,
    direction: Vec3,
    level: f32,
    wet: f32,
    bank: ShelfBank,
    ears: EarPair,
    ear_ready: bool,
    /// Direction des filtres en place.
    looked: Vec3,
    pan: [f32; 2],
    history: [f32; EAR_HISTORY],
    convolved: [[f32; MAX_TAPS]; 2],
}

impl Path {
    fn new() -> Self {
        Self {
            active: false,
            leaving: false,
            target: PathTarget::default(),
            ramp: (0.0, 0.0, 1.0),
            delay: 0.0,
            delay_speed: 0.0,
            direction: Vec3::Z,
            level: 0.0,
            wet: 0.0,
            bank: ShelfBank::default(),
            ears: EarPair::default(),
            ear_ready: false,
            looked: Vec3::Z,
            pan: [0.0; 2],
            history: [0.0; EAR_HISTORY],
            convolved: [[0.0; MAX_TAPS]; 2],
        }
    }

    fn start(&mut self, target: PathTarget, level: f32, rate: f32) {
        self.active = true;
        self.leaving = false;
        self.ramp = (target.delay, target.delay, 1.0);
        self.delay = target.delay;
        self.delay_speed = 0.0;
        self.direction = target.direction;
        self.level = level;
        self.wet = target.wet;
        self.bank.reset(target.gains, rate);
        self.ear_ready = false;
        self.pan = pan(target.direction);
        self.history = [0.0; EAR_HISTORY];
        self.convolved = [[0.0; MAX_TAPS]; 2];
        self.target = target;
    }

    fn retarget(&mut self, target: PathTarget) {
        self.ramp = (self.ramp_now(), target.delay, 0.0);
        self.leaving = false;
        self.target = target;
    }

    fn ramp_now(&self) -> f32 {
        self.ramp.0 + (self.ramp.1 - self.ramp.0) * self.ramp.2
    }
}

/// Volumes gauche et droite sur enceintes, à puissance constante au centre (1, 1 de face,
/// comme un son sans position).
fn pan(direction: Vec3) -> [f32; 2] {
    let side = direction.x.clamp(-1.0, 1.0) * 0.8;
    [(1.0 - side).sqrt(), (1.0 + side).sqrt()]
}

/// Fabrique d'une voix.
pub(crate) struct VoiceBuilder {
    pub shared: Arc<VoiceShared>,
    pub stage: Arc<Stage>,
    /// Plus long retard à prévoir (s).
    pub max_delay: f32,
    /// Sans les filtres des oreilles, même au casque.
    pub simple: bool,
}

impl EffectBuilder for VoiceBuilder {
    type Handle = ();

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        (
            Box::new(VoiceEffect {
                shared: self.shared,
                stage: self.stage,
                max_delay: self.max_delay.clamp(0.0, 3.0),
                simple: self.simple,
                seen: 0,
                jump: 0,
                started: false,
                request: Request::default(),
                line: Vec::new(),
                write: 0,
                paths: (0..PATHS).map(|_| Path::new()).collect(),
                filters: None,
                rate: 48_000.0,
                fade: 1.0,
                mono: [0.0; MAX_BLOCK],
                ear_line: [0.0; EAR_HISTORY + MAX_BLOCK],
                ear_in: [0.0; MAX_TAPS + MAX_BLOCK],
                next_ears: EarPair::default(),
            }),
            (),
        )
    }
}

struct VoiceEffect {
    shared: Arc<VoiceShared>,
    stage: Arc<Stage>,
    max_delay: f32,
    simple: bool,
    seen: u32,
    jump: u32,
    started: bool,
    request: Request,
    /// Ligne à retard (longueur puissance de deux).
    line: Vec<f32>,
    write: usize,
    paths: Vec<Path>,
    filters: Option<Arc<Filters>>,
    rate: f32,
    fade: f32,
    mono: [f32; MAX_BLOCK],
    ear_line: [f32; EAR_HISTORY + MAX_BLOCK],
    ear_in: [f32; MAX_TAPS + MAX_BLOCK],
    next_ears: EarPair,
}

/// Lecture entre deux échantillons (cubique d'Hermite) à `back` échantillons du dernier écrit.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn read_line(line: &[f32], last: usize, back: f32) -> f32 {
    let mask = line.len() - 1;
    let whole = back as usize;
    let t = back - whole as f32;
    let at = |k: usize| line[last.wrapping_sub(k) & mask];
    let (y0, y1, y2) = (at(whole), at(whole + 1), at(whole + 2));
    // Le plus récent n'existe pas encore quand le retard est nul : on prolonge.
    let before = if whole == 0 {
        2.0 * y0 - y1
    } else {
        at(whole - 1)
    };
    hermite(before, y0, y1, y2, t)
}

fn hermite(before: f32, a: f32, b: f32, after: f32, t: f32) -> f32 {
    let c1 = 0.5 * (b - before);
    let c2 = before - 2.5 * a + 2.0 * b - 0.5 * after;
    let c3 = 0.5 * (after - before) + 1.5 * (a - b);
    ((c3 * t + c2) * t + c1) * t + a
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    // Par paquets de seize : le compilateur en fait des instructions vectorielles, et assez de
    // sommes séparées pour ne pas attendre la précédente.
    let mut sums = [0.0_f32; 16];
    let ((chunks_a, rest_a), (chunks_b, rest_b)) = (a.as_chunks::<16>(), b.as_chunks::<16>());
    for (x, y) in chunks_a.iter().zip(chunks_b) {
        for i in 0..16 {
            sums[i] += x[i] * y[i];
        }
    }
    let rest: f32 = rest_a.iter().zip(rest_b).map(|(x, y)| x * y).sum();
    let half: [f32; 8] = std::array::from_fn(|i| sums[i] + sums[i + 8]);
    let quarter: [f32; 4] = std::array::from_fn(|i| half[i] + half[i + 4]);
    (quarter[0] + quarter[2]) + (quarter[1] + quarter[3]) + rest
}

impl VoiceEffect {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn prepare(&mut self, sample_rate: u32) {
        self.rate = sample_rate as f32;
        self.shared.rate.store(sample_rate, Ordering::Relaxed);
        let samples = (self.max_delay * self.rate) as usize + MAX_BLOCK + 8;
        self.line = vec![0.0; samples.next_power_of_two()];
        self.write = 0;
    }

    fn take_request(&mut self) {
        let version = self.shared.version.load(Ordering::Acquire);
        if version == self.seen {
            return;
        }
        // Le jeu est en train d'écrire : ce sera pour le prochain bloc.
        let Ok(request) = self.shared.request.try_lock() else {
            return;
        };
        self.request.clone_from(&request);
        drop(request);
        self.seen = version;
        let jumped = self.request.jump != self.jump;
        self.jump = self.request.jump;
        for path in &mut self.paths {
            path.leaving = true;
        }
        for i in 0..self.request.count {
            let mut target = self.request.paths[i];
            target.delay = target.delay.min(self.max_delay);
            let known = (!jumped)
                .then(|| {
                    self.paths
                        .iter()
                        .position(|p| p.active && p.target.key == target.key)
                })
                .flatten();
            if let Some(p) = known {
                self.paths[p].retarget(target);
            } else {
                // Plus de place : le trajet le plus effacé cède la sienne.
                let free = self
                    .paths
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| !p.active || p.leaving)
                    .min_by(|a, b| {
                        let level = |p: &Path| if p.active { p.level } else { -1.0 };
                        level(a.1).total_cmp(&level(b.1))
                    })
                    .map(|(k, _)| k);
                if let Some(k) = free {
                    let level = if self.started { 0.0 } else { 1.0 };
                    self.paths[k].start(target, level, self.rate);
                }
            }
        }
        self.started = true;
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn block(&mut self, out: &mut [Frame], wet: &mut [f32]) {
        let n = out.len();
        let secs = n as f32 / self.rate;
        let mask = self.line.len() - 1;
        for frame in out.iter_mut() {
            self.write = self.write.wrapping_add(1);
            self.line[self.write & mask] = 0.5 * (frame.left + frame.right);
            *frame = Frame::ZERO;
        }
        let closing = self.shared.closing.load(Ordering::Relaxed) != 0;
        let fade_from = self.fade;
        if closing {
            self.fade = (self.fade - secs / FADE_SECS).max(0.0);
        }
        let mode = self.stage.mode();
        let slide = 1.0 - (-secs / SLIDE_SECS).exp();
        let speed = self.request.speed.max(1.0);
        for path in &mut self.paths {
            if !path.active {
                continue;
            }
            // Retard : rampe jusqu'à la prochaine demande, puis suivi amorti.
            let glide = self.request.glide.max(1e-3);
            path.ramp.2 = (path.ramp.2 + secs / glide).min(1.0);
            let wanted = path.ramp_now();
            let pull = FOLLOW * FOLLOW * (wanted - path.delay) - 2.0 * FOLLOW * path.delay_speed;
            path.delay_speed = (path.delay_speed + pull * secs).clamp(-MAX_CLOSING, MAX_CLOSING);
            let from = path.delay;
            path.delay = (path.delay + path.delay_speed * secs).clamp(0.0, self.max_delay);
            let level_from = path.level;
            let step = secs / FADE_SECS;
            path.level = if path.leaving {
                (path.level - step).max(0.0)
            } else {
                (path.level + step).min(1.0)
            };
            if path.leaving && path.level <= 0.0 && level_from <= 0.0 {
                path.active = false;
                continue;
            }

            let mono = &mut self.mono[..n];
            let steady = from == path.delay && level_from == path.level && fade_from == self.fade;
            let back = from * self.rate;
            if steady && self.simple {
                // Rien ne bouge : l'échantillon le plus proche, sans calcul entre deux.
                let start = self.write.wrapping_sub(n - 1 + back.round() as usize);
                let gain = path.level * self.fade;
                for (i, m) in mono.iter_mut().enumerate() {
                    *m = self.line[start.wrapping_add(i) & mask] * gain;
                }
            } else {
                // Le plus vieil échantillon du bloc est à n − 1 du dernier écrit.
                for (i, m) in mono.iter_mut().enumerate() {
                    let t = (i + 1) as f32 / n as f32;
                    let delay = (from + (path.delay - from) * t) * self.rate;
                    let back = delay + (n - 1 - i) as f32;
                    let gain = (level_from + (path.level - level_from) * t)
                        * (fade_from + (self.fade - fade_from) * t);
                    *m = read_line(&self.line, self.write, back) * gain;
                }
            }
            path.bank
                .process(mono, &path.target.gains, slide, self.rate);

            let wet_from = path.wet;
            path.wet += (path.target.wet - path.wet) * slide;
            if path.wet > 0.0 || wet_from > 0.0 {
                for (i, (w, m)) in wet.iter_mut().zip(mono.iter()).enumerate() {
                    let t = (i + 1) as f32 / n as f32;
                    *w += m * (wet_from + (path.wet - wet_from) * t);
                }
            }

            path.direction = path
                .direction
                .lerp(path.target.direction, slide)
                .normalize_or(path.target.direction);
            if path.direction.distance_squared(path.target.direction) < 1e-7 {
                path.direction = path.target.direction;
            }
            let filters = self
                .filters
                .as_ref()
                .filter(|_| mode == Mode::Binaural && !self.simple)
                .cloned();
            let Some(filters) = filters else {
                let to = pan(path.direction);
                for (i, (o, m)) in out.iter_mut().zip(mono.iter()).enumerate() {
                    let t = (i + 1) as f32 / n as f32;
                    o.left += m * (path.pan[0] + (to[0] - path.pan[0]) * t);
                    o.right += m * (path.pan[1] + (to[1] - path.pan[1]) * t);
                }
                path.pan = to;
                path.ear_ready = false;
                continue;
            };
            let turned = !path.ear_ready || path.looked != path.direction;
            if turned {
                filters.lookup(path.direction, &mut self.next_ears);
                if !path.ear_ready {
                    path.ears.clone_from(&self.next_ears);
                    path.ear_ready = true;
                }
            } else {
                self.next_ears.delays = path.ears.delays;
            }
            // Sous l'eau le son va plus vite : l'écart entre les oreilles rétrécit.
            let lead = self.rate * SPEED_IN_AIR / speed;
            self.ear_line[..EAR_HISTORY].copy_from_slice(&path.history);
            self.ear_line[EAR_HISTORY..EAR_HISTORY + n].copy_from_slice(mono);
            let taps = filters.taps;
            for ear in 0..2 {
                let (d0, d1) = (
                    path.ears.delays[ear].min(MAX_EAR_DELAY) * lead + AHEAD,
                    self.next_ears.delays[ear].min(MAX_EAR_DELAY) * lead + AHEAD,
                );
                let hist = taps - 1;
                self.ear_in[..hist].copy_from_slice(&path.convolved[ear][..hist]);
                read_shifted(&self.ear_line, &mut self.ear_in[hist..hist + n], (d0, d1));
                let mut mixed = [0.0; MAX_TAPS];
                for (k, frames) in out.chunks_mut(TURN_STEP).enumerate() {
                    let first = k * TURN_STEP;
                    let (old, new) = (&path.ears.taps[ear], &self.next_ears.taps[ear]);
                    let filter = if turned {
                        let t = (first + frames.len()) as f32 / n as f32;
                        for ((m, a), b) in mixed.iter_mut().zip(old).zip(new).take(taps) {
                            *m = a + (b - a) * t;
                        }
                        &mixed[..taps]
                    } else {
                        &old[..taps]
                    };
                    for (i, frame) in frames.iter_mut().enumerate() {
                        // `ear_in` va du plus ancien au plus récent, les filtres sont retournés.
                        let y = dot(&self.ear_in[first + i..first + i + taps], filter);
                        if ear == 0 {
                            frame.left += y;
                        } else {
                            frame.right += y;
                        }
                    }
                }
                path.convolved[ear][..hist].copy_from_slice(&self.ear_in[n..n + hist]);
            }
            path.history
                .copy_from_slice(&self.ear_line[n..n + EAR_HISTORY]);
            if turned {
                std::mem::swap(&mut path.ears, &mut self.next_ears);
                path.looked = path.direction;
            }
        }
    }
}

/// Lit `line` (du plus ancien au plus récent) pour remplir `out` avec un retard qui glisse de
/// `delays.0` à `delays.1` échantillons ; `out[0]` sans retard serait `line[EAR_HISTORY]`.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn read_shifted(line: &[f32], out: &mut [f32], delays: (f32, f32)) {
    let step = (delays.1 - delays.0) / out.len().max(1) as f32;
    let from = (EAR_HISTORY as f32 - delays.0).max(1.0);
    for (k, chunk) in out.chunks_mut(TURN_STEP).enumerate() {
        // Une seule case de départ par petit paquet : la part entre deux échantillons déborde
        // au plus d'un centième, la courbe la suit.
        let first = (k * TURN_STEP) as f32;
        let at = from + first * (1.0 - step);
        let whole = at as usize;
        let start = at - whole as f32;
        let end = whole + chunk.len() + 1;
        let Some(window) = line.get(whole - 1..=end) else {
            continue;
        };
        for (i, (o, w)) in chunk.iter_mut().zip(window.windows(4)).enumerate() {
            let t = start - step * (i + 1) as f32;
            *o = hermite(w[0], w[1], w[2], w[3], t);
        }
    }
}

impl Effect for VoiceEffect {
    fn init(&mut self, sample_rate: u32, _internal_buffer_size: usize) {
        self.prepare(sample_rate);
        self.filters = Some(Filters::get(sample_rate));
    }

    fn on_change_sample_rate(&mut self, sample_rate: u32) {
        // Changement de carte son : le fil audio alloue ici une fois, pendant la coupure.
        self.prepare(sample_rate);
        self.filters = Filters::try_get(sample_rate);
        for path in &mut self.paths {
            path.active = false;
        }
        self.started = false;
        self.seen = self.seen.wrapping_sub(1);
    }

    fn process(&mut self, input: &mut [Frame], _dt: f64, _info: &Info<'_>) {
        if self.line.is_empty() {
            return;
        }
        if self.filters.is_none() {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let rate = self.rate as u32;
            self.filters = Filters::try_get(rate);
        }
        self.take_request();
        let stage = self.stage.clone();
        let mut wet = stage.wet.try_lock();
        let mut spare = [0.0_f32; MAX_BLOCK];
        let mut from = 0;
        for block in input.chunks_mut(MAX_BLOCK) {
            let n = block.len();
            match wet.as_mut().ok().and_then(|w| w.get_mut(from..from + n)) {
                Some(w) => self.block(block, w),
                None => self.block(block, &mut spare[..n]),
            }
            from += n;
        }
    }
}
