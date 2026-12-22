//! Réverbération du moteur (phase 129) : 16 lignes à retard bouclées par une matrice de
//! Hadamard (Jot et Chaigne, 1991). Chaque ligne perd à chaque tour ce qu'il faut pour que
//! chaque bande d'octave s'éteigne dans la durée calculée pour la pièce.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use kira::Frame;
use kira::effect::{Effect, EffectBuilder};
use kira::info::Info;

use crate::bands::{ShelfBank, ShelfGains, from_db};
use crate::room::RoomSound;
use crate::voice::Stage;

const LINES: usize = 16;
/// Longueurs à 48 kHz : nombres premiers entre 14 et 53 ms, pour que les échos ne tombent
/// jamais ensemble.
const LENGTHS: [usize; LINES] = [
    683, 787, 883, 997, 1103, 1213, 1319, 1429, 1543, 1663, 1789, 1913, 2053, 2203, 2371, 2551,
];
const MAX_BLOCK: usize = 512;
/// Glissement d'une pièce à l'autre (s).
const SLIDE_SECS: f32 = 0.15;

/// Réglages voulus, préparés par le jeu.
#[derive(Debug, Clone, Copy)]
struct Wanted {
    lines: [ShelfGains; LINES],
    level: f32,
}

pub(crate) struct ReverbShared {
    wanted: Mutex<Wanted>,
    room: Mutex<RoomSound>,
    version: AtomicU32,
    rate: AtomicU32,
}

#[allow(clippy::cast_precision_loss)]
fn prepare(room: &RoomSound, rate: f32) -> Wanted {
    Wanted {
        lines: LENGTHS.map(|length| {
            let secs = length as f32 / 48_000.0;
            ShelfGains::fit(&room.t60.map(|t| from_db(-60.0 * secs / t.max(0.01))), rate)
        }),
        // L'énergie de la queue est proportionnelle à sa durée : `level` est le niveau vers 1 kHz.
        level: room.level * (NORMAL / room.t60[4].max(0.01)).sqrt(),
    }
}

/// Énergie d'une impulsion dans la queue, par seconde de réverbération : 1 à 60 dB / T60 donne
/// `T60 / 13,8`, réparti sur la durée moyenne d'un tour (vérifié par un test).
const NORMAL: f32 = 13.815_511 * 0.033_2;

impl ReverbShared {
    pub(crate) fn new() -> Arc<Self> {
        let room = RoomSound::outdoors();
        Arc::new(Self {
            wanted: Mutex::new(prepare(&room, 48_000.0)),
            room: Mutex::new(room),
            version: AtomicU32::new(0),
            rate: AtomicU32::new(48_000),
        })
    }

    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn set(&self, room: &RoomSound) {
        let wanted = prepare(room, self.rate.load(Ordering::Relaxed) as f32);
        *self.room.lock().unwrap_or_else(PoisonError::into_inner) = *room;
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = wanted;
        self.version.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn room(&self) -> RoomSound {
        *self.room.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Fabrique de la réverbération.
pub(crate) struct ReverbBuilder {
    pub shared: Arc<ReverbShared>,
    pub stage: Arc<Stage>,
}

impl EffectBuilder for ReverbBuilder {
    type Handle = ();

    fn build(self) -> (Box<dyn Effect>, Self::Handle) {
        let wanted = prepare(&RoomSound::outdoors(), 48_000.0);
        (
            Box::new(Reverb {
                shared: self.shared,
                stage: self.stage,
                seen: u32::MAX,
                started: false,
                wanted,
                level: 0.0,
                lines: Vec::new(),
                heads: [0; LINES],
                banks: std::array::from_fn(|_| ShelfBank::default()),
                blocks: vec![[0.0; MAX_BLOCK]; LINES],
                rate: 48_000.0,
                quiet: 0.0,
            }),
            (),
        )
    }
}

struct Reverb {
    shared: Arc<ReverbShared>,
    stage: Arc<Stage>,
    seen: u32,
    started: bool,
    wanted: Wanted,
    level: f32,
    lines: Vec<Vec<f32>>,
    heads: [usize; LINES],
    banks: [ShelfBank; LINES],
    blocks: Vec<[f32; MAX_BLOCK]>,
    rate: f32,
    /// Secondes sans rien d'audible : la réverbération s'arrête de calculer.
    quiet: f32,
}

/// Hadamard d'ordre 16 sur place : mélange les lignes sans rien perdre ni ajouter.
fn mix(v: &mut [f32; LINES]) {
    let mut half = 1;
    while half < LINES {
        for start in (0..LINES).step_by(half * 2) {
            for i in start..start + half {
                let (a, b) = (v[i], v[i + half]);
                v[i] = a + b;
                v[i + half] = a - b;
            }
        }
        half *= 2;
    }
    for x in v {
        *x *= 0.25;
    }
}

/// Signe de la ligne `i` à l'entrée, à gauche et à droite : trois motifs indépendants.
fn sign(i: usize, pattern: u16) -> f32 {
    if pattern >> i & 1 == 0 { 1.0 } else { -1.0 }
}
const IN: u16 = 0b0110_1001_1100_0011;
const LEFT: u16 = 0b0101_0011_1010_0101;
const RIGHT: u16 = 0b0011_1001_0110_1010;

impl Reverb {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn prepare(&mut self, sample_rate: u32) {
        self.rate = sample_rate as f32;
        self.lines = LENGTHS
            .map(|l| vec![0.0; (l as f32 * self.rate / 48_000.0) as usize])
            .into();
        self.heads = [0; LINES];
        self.started = false;
        self.shared.rate.store(sample_rate, Ordering::Relaxed);
        self.wanted = prepare(&self.shared.room(), self.rate);
        self.seen = self.shared.version.load(Ordering::Acquire);
    }

    #[allow(clippy::cast_precision_loss)]
    fn block(&mut self, wet: &mut [f32], out: &mut [Frame]) {
        let n = out.len();
        let secs = n as f32 / self.rate;
        let loud = wet.iter().any(|x| x.abs() > 1e-6);
        let tail = self.shared_tail();
        if loud {
            self.quiet = 0.0;
        } else {
            if self.quiet > tail {
                return;
            }
            self.quiet += secs;
        }
        let slide = if self.started {
            1.0 - (-secs / SLIDE_SECS).exp()
        } else {
            for (bank, gains) in self.banks.iter_mut().zip(self.wanted.lines) {
                bank.reset(gains, self.rate);
            }
            self.level = self.wanted.level;
            self.started = true;
            1.0
        };
        let level_from = self.level;
        self.level += (self.wanted.level - self.level) * slide;
        // Ligne la plus courte > bloc : on lit tout un bloc, on filtre, puis on réécrit.
        for (i, block) in self.blocks.iter_mut().enumerate() {
            let line = &self.lines[i];
            let head = self.heads[i];
            let first = n.min(line.len() - head);
            block[..first].copy_from_slice(&line[head..head + first]);
            block[first..n].copy_from_slice(&line[..n - first]);
            self.banks[i].process(&mut block[..n], &self.wanted.lines[i], slide, self.rate);
        }
        for (k, frame) in out.iter_mut().enumerate() {
            let mut v: [f32; LINES] = std::array::from_fn(|i| self.blocks[i][k]);
            let (mut left, mut right) = (0.0, 0.0);
            for (i, x) in v.iter().enumerate() {
                left += x * sign(i, LEFT);
                right += x * sign(i, RIGHT);
            }
            let level = level_from + (self.level - level_from) * (k + 1) as f32 / n as f32;
            // 1/√16 : seize lignes indépendantes s'ajoutent en énergie.
            frame.left += left * 0.25 * level;
            frame.right += right * 0.25 * level;
            mix(&mut v);
            for (i, x) in v.iter().enumerate() {
                self.blocks[i][k] = x + wet[k] * sign(i, IN);
            }
        }
        for (i, line) in self.lines.iter_mut().enumerate() {
            let head = self.heads[i];
            let first = n.min(line.len() - head);
            line[head..head + first].copy_from_slice(&self.blocks[i][..first]);
            line[..n - first].copy_from_slice(&self.blocks[i][first..n]);
            self.heads[i] = (head + n) % line.len();
        }
        wet.fill(0.0);
    }

    /// Durée après laquelle la queue est inaudible : 100 dB.
    fn shared_tail(&self) -> f32 {
        // Gain par tour de la ligne la plus lente, dans les graves ou le médium.
        let slowest = self.wanted.lines[0].base.clamp(0.0, 0.9999);
        let turn = 0.014;
        (turn * 5.0 / -slowest.max(1e-6).log10()).clamp(0.5, 25.0)
    }
}

impl Effect for Reverb {
    fn init(&mut self, sample_rate: u32, _internal_buffer_size: usize) {
        self.prepare(sample_rate);
    }

    fn on_change_sample_rate(&mut self, sample_rate: u32) {
        self.prepare(sample_rate);
    }

    fn process(&mut self, input: &mut [Frame], _dt: f64, _info: &Info<'_>) {
        if self.lines.is_empty() {
            return;
        }
        let version = self.shared.version.load(Ordering::Acquire);
        if version != self.seen
            && let Ok(wanted) = self.shared.wanted.try_lock()
        {
            self.wanted = *wanted;
            self.seen = version;
        }
        let stage = self.stage.clone();
        let Ok(mut wet) = stage.wet.try_lock() else {
            return;
        };
        let mut from = 0;
        for block in input.chunks_mut(MAX_BLOCK) {
            let n = block.len();
            if let Some(w) = wet.get_mut(from..from + n) {
                self.block(w, block);
            }
            from += n;
        }
    }
}
