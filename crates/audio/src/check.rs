//! Vérifications du mixage sans écouter (phase 128) : saturation, atténuation sous la voix,
//! casque débranché. Utilisées par les outils MCP et les tests ; les mesures portent sur les
//! échantillons qu'une carte son recevrait.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::mixer::MixerConfig;
use crate::output::{OutputTimings, SimulatedOutput};
use crate::{AudioEngine, AudioError, gain_to_db};

const RATE: u32 = 48_000;
/// Images par bloc du moteur muet.
const BLOCK: usize = 128;

/// Ce qu'on fait jouer à [`check_mix`].
#[derive(Debug, Clone)]
pub struct MixCheckOptions {
    /// Nombre de sons lancés en même temps.
    pub sounds: usize,
    /// Bus utilisé ; `None` = répartis sur tous les bus.
    pub bus: Option<String>,
    /// Fichiers joués à tour de rôle ; vide = notes à pleine échelle, le pire cas.
    pub files: Vec<PathBuf>,
    /// Durée mesurée (s).
    pub secs: f32,
    /// Mixage appliqué ; `None` = celui par défaut.
    pub mix: Option<String>,
}

impl Default for MixCheckOptions {
    fn default() -> Self {
        Self {
            sounds: 200,
            bus: None,
            files: Vec::new(),
            secs: 2.0,
            mix: None,
        }
    }
}

/// Résultat de [`check_mix`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MixCheck {
    /// Sons lancés.
    pub sounds: usize,
    /// Images de sortie calculées.
    pub frames: usize,
    /// Crête avant le limiteur (dBFS).
    pub peak_before_db: f32,
    /// Crête en sortie (dBFS).
    pub peak_out_db: f32,
    /// Plafond réglé (dBFS).
    pub ceiling_db: f32,
    /// Plus forte réduction du limiteur (dB).
    pub reduction_db: f32,
    /// Images qui auraient saturé sans limiteur.
    pub would_saturate: u64,
    /// Images de sortie à pleine échelle ou au-delà.
    pub saturated: usize,
    /// `true` si rien ne sature et que du son est bien sorti.
    pub ok: bool,
}

/// Note à pleine échelle, un peu différente pour chaque son (gamme sur deux octaves).
fn tone(index: usize, secs: f32) -> Vec<f32> {
    let hz = 220.0 * 2.0_f32.powf((index % 24) as f32 / 12.0);
    (0..(secs * RATE as f32) as usize)
        .map(|i| (i as f32 / RATE as f32 * hz * std::f32::consts::TAU).sin())
        .collect()
}

fn blocks(secs: f32) -> usize {
    ((secs.max(0.0) * RATE as f32) as usize).div_ceil(BLOCK)
}

/// Fait jouer beaucoup de sons à la fois avec la console du projet et mesure la sortie.
///
/// # Errors
/// Bus ou mixage inconnu, son illisible.
pub fn check_mix(config: &MixerConfig, options: &MixCheckOptions) -> Result<MixCheck, AudioError> {
    let mut audio = AudioEngine::new_silent()?;
    audio.set_mixer(config)?;
    if let Some(mix) = &options.mix {
        audio.set_mix(mix, Some(0.0))?;
    }
    let buses = match &options.bus {
        Some(name) => vec![audio.bus(name)?],
        None => config
            .buses
            .iter()
            .map(|b| audio.bus(&b.name))
            .collect::<Result<_, _>>()?,
    };
    let secs = options.secs.clamp(0.1, 30.0);
    for i in 0..options.sounds {
        let bus = buses[i % buses.len()];
        if options.files.is_empty() {
            audio.play_pcm(bus, &tone(i, secs), RATE)?;
        } else {
            audio.play(bus, &options.files[i % options.files.len()])?;
        }
    }
    let (mut peak, mut frames, mut saturated) = (0.0_f32, 0, 0);
    audio.render_offline(blocks(secs), |block| {
        for [left, right] in block.as_chunks::<2>().0 {
            let level = left.abs().max(right.abs());
            peak = peak.max(level);
            frames += 1;
            saturated += usize::from(level >= 1.0);
        }
    });
    let meter = audio.take_levels().limiter;
    Ok(MixCheck {
        sounds: options.sounds,
        frames,
        peak_before_db: gain_to_db(meter.peak_in),
        peak_out_db: gain_to_db(peak),
        ceiling_db: config.limiter.ceiling_db,
        reduction_db: gain_to_db(meter.min_gain),
        would_saturate: meter.over_frames,
        saturated,
        ok: saturated == 0 && (options.sounds == 0 || peak > 0.0),
    })
}

/// Résultat de [`check_ducking`] : volume d'un bus avant, pendant et après un autre.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DuckingCheck {
    /// Bus qui se fait entendre.
    pub trigger: String,
    /// Bus mesuré.
    pub target: String,
    /// Atténuation pendant (dB, par rapport au niveau d'avant).
    pub during_db: f32,
    /// Atténuation après le retour au calme (0 attendu).
    pub after_db: f32,
}

/// Joue le bus `target` en continu, puis une seconde de `trigger`, et mesure l'atténuation.
///
/// # Errors
/// Bus inconnu.
pub fn check_ducking(
    config: &MixerConfig,
    trigger: &str,
    target: &str,
) -> Result<DuckingCheck, AudioError> {
    let mut audio = AudioEngine::new_silent()?;
    audio.set_mixer(config)?;
    let (from, to) = (audio.bus(trigger)?, audio.bus(target)?);
    let quiet: Vec<f32> = tone(0, 10.0).iter().map(|v| v * 0.3).collect();
    let speech: Vec<f32> = tone(7, 1.0).iter().map(|v| v * 0.3).collect();
    audio.play_pcm(to, &quiet, RATE)?;
    // Crête du bus sur un dixième de seconde, après une attente.
    let level = |audio: &mut AudioEngine, wait: f32| {
        audio.render_silent(blocks(wait));
        audio.take_levels();
        audio.render_silent(blocks(0.1));
        audio
            .take_levels()
            .buses
            .iter()
            .find(|b| b.name == target)
            .map_or(-120.0, |b| b.peak_db)
    };
    let before = level(&mut audio, 0.1);
    audio.play_pcm(from, &speech, RATE)?;
    let during = level(&mut audio, 0.8);
    let after = level(&mut audio, 5.0);
    Ok(DuckingCheck {
        trigger: trigger.to_owned(),
        target: target.to_owned(),
        during_db: during - before,
        after_db: after - before,
    })
}

/// Résultat de [`check_device_recovery`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceCheck {
    /// Crête entendue sur le premier périphérique (dBFS).
    pub before_db: f32,
    /// Crête pendant la coupure (rien ne doit sortir).
    pub unplugged_db: f32,
    /// Crête après le rebranchement, sans aucune action du jeu.
    pub after_db: f32,
    /// Délai entre le rebranchement et le retour du son (ms).
    pub back_after_ms: Option<u64>,
    /// `true` si le son est revenu tout seul.
    pub ok: bool,
}

/// Joue `music` (ou une note) sur une carte simulée, la débranche, la rebranche à une autre
/// fréquence et mesure le retour du son. Prend environ une seconde, en temps réel.
///
/// # Errors
/// Son illisible, ou fil de sortie impossible à créer.
pub fn check_device_recovery(
    config: &MixerConfig,
    music: Option<&Path>,
) -> Result<DeviceCheck, AudioError> {
    let card = SimulatedOutput::new();
    card.plug("casque", RATE);
    let timings = OutputTimings {
        watch: Duration::from_millis(50),
        retry: Duration::from_millis(50),
        ..OutputTimings::default()
    };
    let mut audio = AudioEngine::with_output(card.factory(), timings)?;
    audio.set_mixer(config)?;
    match music {
        Some(path) => audio.play_music(path)?,
        None => audio.play_pcm(crate::Bus::Effects, &tone(0, 20.0), RATE)?,
    }
    let wait_for_sound = || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
            let peak = card.take_peak();
            if peak > 0.001 {
                return (peak, Some(start.elapsed().as_millis() as u64));
            }
        }
        (0.0, None)
    };
    let (before, _) = wait_for_sound();
    card.unplug();
    std::thread::sleep(Duration::from_millis(100));
    let _ = card.take_peak();
    std::thread::sleep(Duration::from_millis(200));
    let unplugged = card.take_peak();
    card.plug("casque", 44_100);
    let (after, back_after_ms) = wait_for_sound();
    Ok(DeviceCheck {
        before_db: gain_to_db(before),
        unplugged_db: gain_to_db(unplugged),
        after_db: gain_to_db(after),
        back_after_ms,
        ok: before > 0.0 && unplugged == 0.0 && back_after_ms.is_some(),
    })
}
