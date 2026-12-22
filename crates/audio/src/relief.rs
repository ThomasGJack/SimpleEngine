//! Vérifications du son en relief (phase 129), sans casque ni oreille : elles mesurent les
//! échantillons qu'une carte son recevrait et les comparent à des références publiées.
//!
//! - **Position** : écart de temps entre les oreilles face à la formule de Woodworth (1938),
//!   écart de niveau face à la tête sphérique de Duda et Martens (1998).
//! - **Devant, derrière, dessus** : modèle d'auditeur de Langendijk et Bronkhorst (2002), qui
//!   compare le spectre reçu à celui de chaque direction. C'est un auditeur idéal, dont les
//!   oreilles sont celles du mannequin : il dit si l'information est dans le son, pas qu'un
//!   humain l'entend. L'essai à l'aveugle reste à faire avec des personnes.
//! - **Pièce** : durée mesurée par la méthode de Schroeder, face à la formule de Sabine.
//! - **Porte**, **retard** et **Doppler** : mesurés de la même façon.

use std::f32::consts::{PI, TAU};
use std::path::Path;

use glam::{Quat, Vec3};
use serde::Serialize;

use crate::acoustics::{
    Acoustics, Ambience, Arrival, ArrivalKind, Hearing, Listener, Obstacle, Source,
};
use crate::bands::{BAND_HZ, BANDS, Bands, SPEED_IN_AIR};
use crate::geometry::Block;
use crate::hrtf::{fft, reference};
use crate::room::RoomSound;
use crate::surface::{DOOR_GAP, Surface};
use crate::{AudioEngine, AudioError, Bus, Listening};

const RATE: u32 = 48_000;
const RATE_F: f32 = 48_000.0;
const BLOCK: usize = 128;
/// Rayon de la tête des modèles sphériques (m).
const HEAD: f32 = 0.0875;

/// Deux oreilles, un échantillon par instant.
type Ears = [Vec<f32>; 2];

/// Joue `samples` (48 kHz, mono) et renvoie ce que reçoit chaque oreille pendant `secs`.
/// `hear(t)` donne ce qu'on entend à l'instant `t` ; `room` la pièce de l'auditeur.
///
/// # Errors
/// Moteur muet impossible à créer (ne devrait pas arriver).
pub fn render_ears(
    samples: &[f32],
    secs: f32,
    listening: Listening,
    room: Option<&Ambience>,
    mut hear: impl FnMut(f32) -> Hearing,
) -> Result<[Vec<f32>; 2], AudioError> {
    let mut audio = AudioEngine::new_silent()?;
    audio.set_listening(listening);
    if let Some(room) = room {
        audio.set_room(room);
    }
    let voice = audio.play_spatial_pcm(Bus::Effects, samples, RATE, false, &hear(0.0))?;
    let mut out: Ears = [Vec::new(), Vec::new()];
    let step = BLOCK as f32 / RATE_F;
    let blocks = (secs / step).ceil() as usize;
    for k in 0..blocks {
        if k > 0 {
            audio.move_voice(voice, &hear(k as f32 * step), step, false);
        }
        audio.render_offline(1, |block| {
            for [left, right] in block.as_chunks::<2>().0 {
                out[0].push(*left);
                out[1].push(*right);
            }
        });
    }
    Ok(out)
}

/// Écrit un son stéréo 16 bits (48 kHz), à écouter au casque.
///
/// # Errors
/// Écriture impossible.
pub fn write_wav(path: &Path, ears: &[Vec<f32>; 2]) -> std::io::Result<()> {
    let frames = ears[0].len().min(ears[1].len());
    let bytes = u32::try_from(frames * 4).map_err(std::io::Error::other)?;
    let mut out = Vec::with_capacity(44 + frames * 4);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    for half in [1_u16, 2] {
        out.extend(half.to_le_bytes());
    }
    for word in [RATE, RATE * 4] {
        out.extend(word.to_le_bytes());
    }
    for half in [4_u16, 16] {
        out.extend(half.to_le_bytes());
    }
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for (l, r) in ears[0].iter().zip(&ears[1]) {
        for s in [l, r] {
            out.extend(((s.clamp(-1.0, 1.0) * 32_767.0).round() as i16).to_le_bytes());
        }
    }
    std::fs::write(path, out)
}

/// Direction dans le repère de la tête : azimut positif à droite, élévation vers le haut
/// (degrés).
fn direction(azimuth: f32, elevation: f32) -> Vec3 {
    let (a, e) = (azimuth.to_radians(), elevation.to_radians());
    Vec3::new(a.sin() * e.cos(), e.sin(), a.cos() * e.cos())
}

fn from_direction(azimuth: f32, elevation: f32) -> Hearing {
    toward(direction(azimuth, elevation))
}

/// Un son qui arrive d'une direction, sans distance ni pièce.
fn toward(direction: Vec3) -> Hearing {
    Hearing {
        arrivals: vec![Arrival {
            kind: ArrivalKind::Direct,
            key: 0,
            direction,
            length: 1.0,
            delay: 0.0,
            gains: [1.0; BANDS],
        }],
        ..Hearing::default()
    }
}

/// Niveau (dB) d'un signal par bande de `per_octave` par octave, entre `low` et `high` Hz.
fn spectrum_db(signal: &[f32], low: f32, high: f32, per_octave: f32) -> Vec<f32> {
    let n = signal.len().next_power_of_two();
    let mut re = signal.to_vec();
    re.resize(n, 0.0);
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im, false);
    let bin = |hz: f32| ((hz * n as f32 / RATE_F).round() as usize).min(n / 2);
    let mut out = Vec::new();
    let mut hz = low;
    let step = 2.0_f32.powf(1.0 / per_octave);
    while hz * step <= high * 1.001 {
        let (a, b) = (bin(hz), bin(hz * step).max(bin(hz) + 1));
        let power: f64 = (a..b)
            .map(|k| f64::from(re[k] * re[k] + im[k] * im[k]))
            .sum();
        out.push((10.0 * (power / (b - a) as f64).max(1e-30).log10()) as f32);
        hz *= step;
    }
    out
}

/// Bruit blanc reproductible (−1 à 1).
fn noise(count: usize, mut seed: u32) -> Vec<f32> {
    (0..count)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        })
        .collect()
}

/// Indices de position d'une direction à l'horizontale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PositionCue {
    /// Azimut (degrés, positif à droite).
    pub azimuth: f32,
    /// Avance de l'oreille proche, mesurée (µs).
    pub time_us: f32,
    /// La même par la formule de Woodworth (µs).
    pub woodworth_us: f32,
    /// Niveau de l'oreille proche au-dessus de l'autre, mesuré de 350 à 700 Hz (dB).
    pub level_500_db: f32,
    /// Le même pour la tête sphérique de Duda et Martens (dB).
    pub sphere_500_db: f32,
    /// Mesuré de 700 à 1400 Hz (dB).
    pub level_1000_db: f32,
    /// Tête sphérique (dB).
    pub sphere_1000_db: f32,
}

/// Instant d'arrivée (échantillons) : 5 % de la crête.
const ONSET: f32 = 0.05;

fn onset(signal: &[f32]) -> f32 {
    let peak = signal.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
    let k = signal
        .iter()
        .position(|x| x.abs() >= ONSET * peak)
        .unwrap_or(0);
    let (a, b) = (
        signal.get(k.wrapping_sub(1)).map_or(0.0, |x| x.abs()),
        signal.get(k).map_or(0.0, |x| x.abs()),
    );
    k as f32 - 1.0 + ((ONSET * peak - a) / (b - a).max(1e-12)).clamp(0.0, 1.0)
}

/// Retire ce qui dépasse 3 kHz, pour repérer l'arrivée comme dans les mesures de tête.
fn smooth_onset(signal: &[f32]) -> f32 {
    // Suréchantillonne huit fois par remplissage du spectre.
    let n = signal.len().next_power_of_two();
    let mut re = signal.to_vec();
    re.resize(n, 0.0);
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im, false);
    let up = 8;
    let (mut wide_re, mut wide_im) = (vec![0.0; n * up], vec![0.0; n * up]);
    for k in 0..n / 2 {
        let hz = k as f32 * RATE_F / n as f32;
        let g = 1.0 / (1.0 + (hz / 3000.0).powi(8));
        let mirror = (n * up - k) % (n * up);
        (wide_re[k], wide_im[k]) = (re[k] * g, im[k] * g);
        (wide_re[mirror], wide_im[mirror]) = (re[k] * g, -im[k] * g);
    }
    fft(&mut wide_re, &mut wide_im, true);
    onset(&wide_re) / up as f32
}

/// Mesure les indices de position tout autour de l'auditeur.
///
/// # Errors
/// Moteur muet impossible à créer.
pub fn check_position_cues() -> Result<Vec<PositionCue>, AudioError> {
    let mut click = vec![0.0; 1024];
    click[512] = 0.5;
    [15.0_f32, 30.0, 45.0, 60.0, 75.0, 90.0]
        .into_iter()
        .map(|azimuth| {
            let [left, right] = render_ears(&click, 0.06, Listening::Headphones, None, |_| {
                from_direction(azimuth, 0.0)
            })?;
            let time_us = (smooth_onset(&left) - smooth_onset(&right)) / RATE_F * 1e6;
            let gap = |low: f32, high: f32| {
                spectrum_db(&right, low, high, 1.0)[0] - spectrum_db(&left, low, high, 1.0)[0]
            };
            let sphere = |hz: f32| sphere_db(hz, 90.0 - azimuth) - sphere_db(hz, 90.0 + azimuth);
            let a = azimuth.to_radians();
            Ok(PositionCue {
                azimuth,
                time_us,
                woodworth_us: HEAD / SPEED_IN_AIR * (a + a.sin()) * 1e6,
                level_500_db: gap(353.0, 708.0),
                sphere_500_db: sphere(500.0),
                level_1000_db: gap(707.0, 1416.0),
                sphere_1000_db: sphere(1000.0),
            })
        })
        .collect()
}

/// Pression (dB) à la surface d'une sphère rigide, source lointaine à `incidence` degrés :
/// série de Duda et Martens, « Range dependence of the response of a spherical head model »,
/// JASA 104, 1998.
fn sphere_db(hz: f32, incidence: f32) -> f32 {
    let mu = f64::from(TAU * hz * HEAD / SPEED_IN_AIR);
    let x = f64::from(incidence).to_radians().cos();
    // Fonctions de Hankel sphériques h_m(μ) = j_m + i y_m, par récurrence montante sur y et
    // descendante sur j (stable dans les deux cas).
    const ORDERS: usize = 40;
    let mut y = [0.0_f64; ORDERS + 1];
    y[0] = -mu.cos() / mu;
    y[1] = -mu.cos() / (mu * mu) - mu.sin() / mu;
    let mut j = [0.0_f64; ORDERS + 12];
    j[ORDERS + 10] = 1e-30;
    for m in (1..=ORDERS + 10).rev() {
        let next = j.get(m + 1).copied().unwrap_or(0.0);
        j[m - 1] = (2 * m + 1) as f64 / mu * j[m] - next;
        if j[m - 1].abs() > 1e200 {
            j.iter_mut().for_each(|v| *v *= 1e-200);
        }
    }
    let scale = mu.sin() / mu / j[0];
    j.iter_mut().for_each(|v| *v *= scale);
    let (mut re, mut im) = (0.0_f64, 0.0_f64);
    let (mut p, mut p_next) = (1.0_f64, x);
    for m in 0..ORDERS {
        if m >= 1 {
            y[m + 1] = (2 * m + 1) as f64 / mu * y[m] - y[m - 1];
        }
        // h'_m = (m / μ) h_m − h_{m+1}
        let dj = m as f64 / mu * j[m] - j[m + 1];
        let dy = m as f64 / mu * y[m] - y[m + 1];
        // Pression de surface : Σ (−i)ᵐ⁻¹ (2m + 1) P_m(x) / (μ² h'_m).
        let size = (2 * m + 1) as f64 * p / (mu * mu * (dj * dj + dy * dy));
        let (a, b) = (dj * size, -dy * size);
        let (tr, ti) = match (5 - m % 4) % 4 {
            0 => (a, b),
            1 => (-b, a),
            2 => (-a, -b),
            _ => (b, -a),
        };
        re += tr;
        im += ti;
        let after = ((2 * m + 3) as f64 * x * p_next - (m + 1) as f64 * p) / (m + 2) as f64;
        (p, p_next) = (p_next, after);
    }
    (10.0 * (re * re + im * im).log10()) as f32
}

/// Résultat du modèle d'auditeur devant, derrière, dessus.
///
/// Question posée : « le son vient-il de devant, de derrière ou de dessus ? », source à moins
/// de 20° de l'une des trois directions.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocalizationCheck {
    /// Part de bonnes réponses, de 0 à 1 : devant, derrière, dessus.
    pub front: f32,
    /// Derrière.
    pub back: f32,
    /// Dessus.
    pub above: f32,
    /// Moyenne des trois.
    pub correct: f32,
    /// La même sans son en relief : le hasard, un tiers.
    pub without_relief: f32,
    /// La même quand l'auditeur tourne la tête (ou la caméra) de 10° pendant le son : l'écart
    /// de temps entre les oreilles change à l'endroit devant, à l'envers derrière, à peine
    /// au-dessus (Wallach, 1940).
    pub turning: f32,
    /// Question plus dure : l'auditeur peut répondre n'importe quel angle, de 40° sous
    /// l'horizon devant à 40° derrière. Part des réponses dans le bon secteur.
    pub free_answer: f32,
    /// Directions essayées.
    pub directions: usize,
}

/// Finesse du modèle (dB) : valeur retenue par Langendijk et Bronkhorst.
const TEMPLATE_SPREAD_DB: f32 = 2.0;
/// Bandes comparées : le pavillon joue de 4 à 16 kHz.
const PINNA_BAND: (f32, f32) = (4000.0, 16_000.0);

/// Position dans le plan médian : 0 = devant, 90 = dessus, 180 = derrière.
fn median(angle: f32) -> (f32, f32) {
    if angle <= 90.0 {
        (0.0, angle)
    } else {
        (180.0, 180.0 - angle)
    }
}

/// Rang de la réponse : devant, derrière, dessus.
fn side(angle: f32) -> usize {
    if angle < 45.0 {
        0
    } else if angle > 135.0 {
        1
    } else {
        2
    }
}

/// Parts de bonnes réponses.
struct Answers {
    /// Choix entre trois directions.
    three: [f32; 3],
    /// Le même choix en tournant la tête.
    turning: f32,
    /// Réponse libre dans le plan médian.
    free: f32,
    directions: usize,
}

/// Spectre d'oreille attendu à un angle du plan médian, en `count` bandes d'un sixième d'octave.
fn template(angle: f32, count: usize) -> Option<[Vec<f32>; 2]> {
    let hz: Vec<f32> = (0..count * 8)
        .map(|i| PINNA_BAND.0 * 2.0_f32.powf((i as f32 + 0.5) / 48.0))
        .collect();
    let (azimuth, elevation) = median(angle);
    let (_, db) = reference(azimuth, elevation, &hz)?;
    Some(db.map(|d| {
        let power = |c: &[f32; 8]| c.iter().map(|x| 10_f32.powf(x / 10.0)).sum::<f32>() / 8.0;
        let bands = d.as_chunks::<8>().0.iter();
        bands.map(|c| 10.0 * power(c).log10()).collect()
    }))
}

/// Ressemblance de deux spectres : seule compte leur forme, pas le volume.
fn likeness(heard: &[Vec<f32>; 2], known: &[Vec<f32>; 2]) -> f32 {
    let spread = |ear: usize| {
        let gap: Vec<f32> = heard[ear]
            .iter()
            .zip(&known[ear])
            .map(|(a, b)| a - b)
            .collect();
        let mean = gap.iter().sum::<f32>() / gap.len() as f32;
        (gap.iter().map(|g| (g - mean).powi(2)).sum::<f32>() / gap.len() as f32).sqrt()
    };
    let distance = 0.5 * (spread(0) + spread(1));
    (-0.5 * (distance / TEMPLATE_SPREAD_DB).powi(2)).exp()
}

/// Rotation de la tête pendant l'écoute (degrés).
const TURN: f32 = 10.0;
/// Finesse avec laquelle on suit l'écart de temps pendant qu'on tourne (µs). Tête fixe, on
/// distingue 10 à 20 µs ; on compte large.
const TURN_SPREAD_US: f32 = 40.0;

/// La direction vue après avoir tourné la tête de `degrees` vers la droite.
fn turned(d: Vec3, degrees: f32) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Vec3::new(d.x * cos - d.z * sin, d.y, d.x * sin + d.z * cos)
}

/// Changement d'écart de temps attendu quand on tourne la tête, d'après les mesures (µs).
fn expected_shift_us(d: Vec3) -> f32 {
    let gap = |d: Vec3| {
        let (azimuth, elevation) = crate::hrtf::angles(d);
        reference(azimuth, elevation, &[1000.0]).map_or(0.0, |(delay, _)| delay[0] - delay[1])
    };
    (gap(turned(d, TURN)) - gap(d)) * 1e6
}

/// Le même, mesuré sur le son produit.
fn turn_shift_us(d: Vec3, listening: Listening) -> Result<f32, AudioError> {
    let mut click = vec![0.0; 1024];
    click[512] = 0.5;
    let gap = |d: Vec3| -> Result<f32, AudioError> {
        let [left, right] = render_ears(&click, 0.04, listening, None, |_| toward(d))?;
        Ok((smooth_onset(&left) - smooth_onset(&right)) / RATE_F * 1e6)
    };
    Ok(gap(turned(d, TURN))? - gap(d)?)
}

fn localization(listening: Listening) -> Result<Answers, AudioError> {
    let count = spectrum_db(&vec![0.0; 4096], PINNA_BAND.0, PINNA_BAND.1, 6.0).len();
    let known = |angles: &[f32]| -> Vec<(f32, [Vec<f32>; 2])> {
        angles
            .iter()
            .filter_map(|a| Some((*a, template(*a, count)?)))
            .collect()
    };
    let three = known(&[0.0, 180.0, 90.0]);
    let all: Vec<f32> = (-4..=22).map(|k| k as f32 * 10.0).collect();
    let everywhere = known(&all);
    let burst: Vec<f32> = noise(RATE as usize / 4, 0x9E37_79B9)
        .iter()
        .map(|x| x * 0.2)
        .collect();
    let plain = spectrum_db(&burst, PINNA_BAND.0, PINNA_BAND.1, 6.0);
    let mut out = Answers {
        three: [0.0; 3],
        turning: 0.0,
        free: 0.0,
        directions: 0,
    };
    let offsets = [-20.0_f32, -10.0, 0.0, 10.0, 20.0];
    for center in [0.0, 180.0, 90.0] {
        for offset in offsets {
            let target = center + offset;
            let (azimuth, elevation) = median(target);
            let ears = render_ears(&burst, 0.3, listening, None, |_| {
                from_direction(azimuth, elevation)
            })?;
            // Rapporté au bruit joué ; la durée analysée ne change qu'une constante.
            let heard = ears.map(|e| {
                let s = spectrum_db(&e, PINNA_BAND.0, PINNA_BAND.1, 6.0);
                s.iter().zip(&plain).map(|(a, b)| a - b).collect::<Vec<_>>()
            });
            let k = side(target);
            let odds: Vec<f32> = three.iter().map(|(_, t)| likeness(&heard, t)).collect();
            out.three[k] += odds[k] / odds.iter().sum::<f32>().max(1e-30) / offsets.len() as f32;
            let shift = turn_shift_us(direction(azimuth, elevation), listening)?;
            let with_turn: Vec<f32> = three
                .iter()
                .zip(&odds)
                .map(|((angle, _), o)| {
                    let (azimuth, elevation) = median(*angle);
                    let want = expected_shift_us(direction(azimuth, elevation));
                    o * (-0.5 * ((shift - want) / TURN_SPREAD_US).powi(2)).exp()
                })
                .collect();
            out.turning += with_turn[k] / with_turn.iter().sum::<f32>().max(1e-30);
            let (mut good, mut total) = (0.0, 0.0);
            for (angle, t) in &everywhere {
                let l = likeness(&heard, t);
                total += l;
                if side(*angle) == k {
                    good += l;
                }
            }
            out.free += good / f32::max(total, 1e-30);
            out.directions += 1;
        }
    }
    out.free /= out.directions as f32;
    out.turning /= out.directions as f32;
    Ok(out)
}

/// Fait reconnaître devant, derrière et dessus au modèle d'auditeur.
///
/// # Errors
/// Moteur muet impossible à créer.
pub fn check_localization() -> Result<LocalizationCheck, AudioError> {
    let relief = localization(Listening::Headphones)?;
    let flat = localization(Listening::Speakers)?;
    Ok(LocalizationCheck {
        front: relief.three[0],
        back: relief.three[1],
        above: relief.three[2],
        correct: relief.three.iter().sum::<f32>() / 3.0,
        without_relief: flat.three.iter().sum::<f32>() / 3.0,
        turning: relief.turning,
        free_answer: relief.free,
        directions: relief.directions,
    })
}

/// Durée de réverbération mesurée face à la formule de Sabine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RoomCheck {
    /// Taille de la pièce (m).
    pub size: Vec3,
    /// Bandes comparées (Hz).
    pub band_hz: [f32; 6],
    /// Durée mesurée sur le son produit (s).
    pub measured: [f32; 6],
    /// Formule de Sabine, air compris (s).
    pub sabine: [f32; 6],
    /// Plus grand écart (0,1 = 10 %).
    pub worst: f32,
}

/// Murs, sol et plafond d'une pièce fermée centrée sur l'origine.
fn closed_room(size: Vec3, surface: Surface) -> Vec<Obstacle> {
    let mut walls = Vec::new();
    for axis in 0..3 {
        for sign in [-1.0, 1.0] {
            let mut center = Vec3::ZERO;
            center[axis] = sign * (size[axis] / 2.0 + 0.1);
            let mut full = size + Vec3::splat(0.4);
            full[axis] = 0.2;
            let block = Block::new(center, full, Quat::IDENTITY);
            walls.push(Obstacle::new(block, surface));
        }
    }
    walls
}

/// Durée pour perdre 60 dB d'après la pente de l'énergie qui reste (Schroeder, 1965), entre
/// −5 et −25 dB, dans la bande d'octave `hz`.
fn decay_time(signal: &[f32], hz: f32) -> f32 {
    let n = signal.len().next_power_of_two();
    let mut re = signal.to_vec();
    re.resize(n, 0.0);
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im, false);
    for k in 0..n {
        let f = k.min(n - k) as f32 * RATE_F / n as f32;
        // Un tiers d'octave au centre de la bande, à bords doux : l'absorption publiée vaut
        // là, pas aux frontières où elle passe d'une bande à l'autre.
        let x = (f.max(1.0) / hz).log2().abs();
        let g = ((0.25 - x) / 0.17).clamp(0.0, 1.0);
        let g = 0.5 - 0.5 * (PI * g).cos();
        re[k] *= g;
        im[k] *= g;
    }
    fft(&mut re, &mut im, true);
    let mut left: f64 = re[..signal.len()].iter().map(|x| f64::from(x * x)).sum();
    let total = left.max(1e-30);
    let (mut sx, mut sy, mut sxx, mut sxy, mut count) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, x) in re[..signal.len()].iter().enumerate() {
        let db = 10.0 * (left / total).max(1e-30).log10();
        if (-25.0..=-5.0).contains(&db) {
            let t = i as f64 / f64::from(RATE);
            sx += t;
            sy += db;
            sxx += t * t;
            sxy += t * db;
            count += 1.0;
        }
        left -= f64::from(x * x);
    }
    let slope = (count * sxy - sx * sy) / (count * sxx - sx * sx);
    (-60.0 / slope) as f32
}

/// Fait claquer un son dans une pièce fermée de `size` mètres, aux murs de `material`, et
/// compare l'extinction à la formule de Sabine.
///
/// # Errors
/// Matière inconnue ou moteur impossible à créer.
pub fn check_room(size: Vec3, material: &str) -> Result<RoomCheck, AudioError> {
    let size = size.abs().clamp(Vec3::splat(2.0), Vec3::splat(60.0));
    let surface = Surface::named(material, 0.2).ok_or_else(|| {
        AudioError::Limit(format!(
            "matière « {material} » inconnue ; matières : {}",
            crate::OCCLUDER_MATERIALS.join(", ")
        ))
    })?;
    let acoustics = Acoustics::new(Vec::new(), closed_room(size, surface), Vec::new());
    let listener = Listener::new(size * Vec3::new(0.2, 0.0, -0.15), Vec3::X);
    let source = Source {
        position: size * Vec3::new(-0.25, 0.1, 0.2),
        volume: 1.0,
        min_distance: 1.0,
        max_distance: 100.0,
        velocity: Vec3::ZERO,
    };
    let ambience = acoustics.ambience(listener.position);
    let hearing = acoustics.hear(&listener, &source);
    let volume = size.x * size.y * size.z;
    let area = 2.0 * (size.x * size.y + size.y * size.z + size.x * size.z);
    let sabine = RoomSound::sabine(volume, area, &surface.absorption);
    let longest = sabine.iter().copied().fold(0.3, f32::max).min(20.0);
    let mut click = vec![0.0; 64];
    click[8] = 1.0;
    let ears = render_ears(
        &click,
        longest * 0.6 + 0.1,
        Listening::Headphones,
        Some(&ambience),
        |_| hearing.clone(),
    )?;
    let band_hz: [f32; 6] = std::array::from_fn(|i| BAND_HZ[i + 1]);
    let measured = band_hz.map(|hz| 0.5 * (decay_time(&ears[0], hz) + decay_time(&ears[1], hz)));
    let sabine: [f32; 6] = std::array::from_fn(|i| sabine[i + 1]);
    let worst = measured
        .iter()
        .zip(&sabine)
        .map(|(m, s)| (m / s - 1.0).abs())
        .fold(0.0, f32::max);
    Ok(RoomCheck {
        size,
        band_hz,
        measured,
        sabine,
        worst,
    })
}

/// Ce que retire une porte en bois qu'on ferme.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DoorCheck {
    /// Bandes (Hz).
    pub band_hz: Bands,
    /// Niveau perdu quand on ferme la porte, mesuré sur le son produit (dB).
    pub loss_db: Bands,
    /// Moyenne sous 250 Hz (dB).
    pub bass_db: f32,
    /// Moyenne à partir de 2 kHz (dB).
    pub treble_db: f32,
}

/// Mesure ce que devient un bruit derrière une porte en bois, ouverte puis fermée.
///
/// # Errors
/// Moteur muet impossible à créer.
pub fn check_door() -> Result<DoorCheck, AudioError> {
    let block = |center: [f32; 3], size: [f32; 3], material: &str| {
        let size = Vec3::from(size);
        let surface = Surface::named(material, size.min_element()).unwrap_or_else(Surface::plain);
        Obstacle::new(Block::new(center.into(), size, Quat::IDENTITY), surface)
    };
    // Deux pièces fermées, séparées par un mur de briques percé d'une porte de 0,9 × 2,1 m.
    let walls = vec![
        block([-3.45, 1.5, 0.0], [6.0, 3.0, 0.2], "brick"),
        block([3.45, 1.5, 0.0], [6.0, 3.0, 0.2], "brick"),
        block([0.0, 2.55, 0.0], [0.9, 0.9, 0.2], "brick"),
        block([0.0, -0.1, 0.0], [13.0, 0.2, 12.0], "concrete"),
        block([0.0, 3.1, 0.0], [13.0, 0.2, 12.0], "concrete"),
        block([-6.4, 1.5, 0.0], [0.2, 3.0, 12.0], "brick"),
        block([6.4, 1.5, 0.0], [0.2, 3.0, 12.0], "brick"),
        block([0.0, 1.5, -5.9], [13.0, 3.0, 0.2], "brick"),
        block([0.0, 1.5, 5.9], [13.0, 3.0, 0.2], "brick"),
    ];
    let mut closed = walls.clone();
    let mut door = block([0.0, 1.05, 0.0], [0.9, 2.1, 0.04], "door");
    door.surface = door.surface.with_leak(DOOR_GAP / 2.1);
    closed.push(door);
    let burst: Vec<f32> = noise(RATE as usize / 2, 0x1234_5678)
        .iter()
        .map(|x| x * 0.3)
        .collect();
    let mut levels = [[0.0_f32; BANDS]; 2];
    for (level, walls) in levels.iter_mut().zip([walls, closed]) {
        let acoustics = Acoustics::new(Vec::new(), walls, Vec::new());
        let hearing = acoustics.hear(
            &Listener::new(Vec3::new(0.2, 1.7, 2.0), Vec3::X),
            &Source {
                position: Vec3::new(-0.2, 1.2, -2.0),
                volume: 1.0,
                min_distance: 1.0,
                max_distance: 50.0,
                velocity: Vec3::ZERO,
            },
        );
        let ears = render_ears(&burst, 0.6, Listening::Headphones, None, |_| {
            hearing.clone()
        })?;
        for (b, out) in level.iter_mut().enumerate() {
            let (low, high) = (
                BAND_HZ[b] / std::f32::consts::SQRT_2,
                BAND_HZ[b] * std::f32::consts::SQRT_2,
            );
            let power: f32 = ears
                .iter()
                .map(|e| 10_f32.powf(spectrum_db(e, low, high, 1.0)[0] / 10.0))
                .sum();
            *out = 10.0 * power.log10();
        }
    }
    let loss_db: Bands = std::array::from_fn(|b| levels[0][b] - levels[1][b]);
    Ok(DoorCheck {
        band_hz: BAND_HZ,
        loss_db,
        bass_db: (loss_db[0] + loss_db[1]) / 2.0,
        treble_db: (loss_db[5] + loss_db[6] + loss_db[7]) / 3.0,
    })
}

/// Retard et effet Doppler.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MotionCheck {
    /// Distance d'un claquement (m).
    pub distance: f32,
    /// Temps d'arrivée mesuré (s).
    pub delay: f32,
    /// Distance / 343 m/s (s).
    pub expected_delay: f32,
    /// Vitesse d'approche d'une note de 1000 Hz (m/s).
    pub speed: f32,
    /// Hauteur entendue (Hz).
    pub heard_hz: f32,
    /// 1000 / (1 − v / c).
    pub expected_hz: f32,
}

/// Mesure le retard d'un son lointain et la note d'une source qui approche.
///
/// # Errors
/// Moteur muet impossible à créer.
pub fn check_motion() -> Result<MotionCheck, AudioError> {
    let acoustics = Acoustics::default();
    let listener = Listener::new(Vec3::ZERO, Vec3::X);
    let at = |distance: f32, speed: f32| {
        acoustics.hear(
            &listener,
            &Source {
                position: Vec3::new(0.0, 0.0, -distance),
                volume: 1.0,
                min_distance: 20.0,
                max_distance: 500.0,
                velocity: Vec3::new(0.0, 0.0, speed),
            },
        )
    };
    let distance = 171.5;
    let mut click = vec![0.0; 64];
    click[0] = 1.0;
    // Le moteur a lui-même quelques millisecondes de retard (limiteur) : on les retire.
    let arrival = |distance: f32| -> Result<f32, AudioError> {
        let ears = render_ears(&click, 0.7, Listening::Speakers, None, |_| {
            at(distance, 0.0)
        })?;
        Ok(onset(&ears[0]) / RATE_F)
    };
    let near = 3.43;
    let delay = arrival(distance)? - arrival(near)? + near / SPEED_IN_AIR;
    let speed = 30.0;
    let tone: Vec<f32> = (0..RATE as usize * 3)
        .map(|i| 0.5 * (TAU * 1000.0 * i as f32 / RATE_F % TAU).sin())
        .collect();
    let ears = render_ears(&tone, 2.5, Listening::Speakers, None, |t| {
        at(120.0 - speed * t, speed)
    })?;
    // Passages par zéro sur une seconde, interpolés.
    let part = &ears[0][RATE as usize..RATE as usize * 2];
    let mut crossings: Vec<f32> = Vec::new();
    for (i, w) in part.windows(2).enumerate() {
        if w[0] < 0.0 && w[1] >= 0.0 {
            crossings.push(i as f32 + w[0] / (w[0] - w[1]));
        }
    }
    let span = crossings.last().copied().unwrap_or(1.0) - crossings.first().copied().unwrap_or(0.0);
    Ok(MotionCheck {
        distance,
        delay,
        expected_delay: distance / SPEED_IN_AIR,
        speed,
        heard_hz: crossings.len().saturating_sub(1) as f32 / span * RATE_F,
        expected_hz: 1000.0 / (1.0 - speed / SPEED_IN_AIR),
    })
}

/// Toutes les vérifications, avec leur verdict.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReliefCheck {
    /// Indices de position.
    pub cues: Vec<PositionCue>,
    /// Devant, derrière, dessus.
    pub localization: LocalizationCheck,
    /// Pièce simple.
    pub room: RoomCheck,
    /// Porte en bois.
    pub door: DoorCheck,
    /// Retard et Doppler.
    pub motion: MotionCheck,
    /// Critère de la phase, point par point.
    pub verdicts: Vec<(String, bool)>,
    /// `true` si tout est tenu.
    pub ok: bool,
}

/// Refait le critère de validation de la phase 129.
///
/// # Errors
/// Matière inconnue ou moteur impossible à créer.
pub fn check_relief(size: Vec3, material: &str) -> Result<ReliefCheck, AudioError> {
    let cues = check_position_cues()?;
    let localization = check_localization()?;
    let room = check_room(size, material)?;
    let door = check_door()?;
    let motion = check_motion()?;
    let time_ok = cues
        .iter()
        .all(|c| (c.time_us - c.woodworth_us).abs() < 60.0);
    let level_ok = cues.iter().all(|c| {
        (c.level_500_db - c.sphere_500_db).abs() < 4.0
            && (c.level_1000_db - c.sphere_1000_db).abs() < 4.0
    });
    let verdicts = vec![
        (
            "écart de temps entre les oreilles à moins de 60 µs de Woodworth".to_owned(),
            time_ok,
        ),
        (
            "écart de niveau à moins de 4 dB de la tête sphérique, à 500 Hz et 1 kHz".to_owned(),
            level_ok,
        ),
        (
            "devant, derrière et dessus reconnus dans 8 cas sur 10 par le modèle d'auditeur qui \
             tourne la tête de 10°"
                .to_owned(),
            localization.turning >= 0.8,
        ),
        (
            "durée de réverbération à moins de 10 % de Sabine".to_owned(),
            room.worst < 0.1,
        ),
        (
            "la porte en bois retire au moins 6 dB de plus aux aigus qu'aux graves".to_owned(),
            door.treble_db > door.bass_db + 6.0,
        ),
        (
            "retard et note à moins de 1 % du calcul".to_owned(),
            (motion.delay / motion.expected_delay - 1.0).abs() < 0.01
                && (motion.heard_hz / motion.expected_hz - 1.0).abs() < 0.01,
        ),
    ];
    Ok(ReliefCheck {
        ok: verdicts.iter().all(|(_, ok)| *ok),
        cues,
        localization,
        room,
        door,
        motion,
        verdicts,
    })
}

/// Un son de l'essai à l'aveugle : fichier, et d'où il vient.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlindSound {
    /// Fichier WAV.
    pub file: String,
    /// `devant`, `derrière` ou `dessus`.
    pub answer: &'static str,
}

/// Prépare l'essai à l'aveugle de la phase 129 : `count` sons WAV à écouter au casque, venus de
/// devant, de derrière ou de dessus, dans un ordre tiré de `seed`. Les réponses sont renvoyées,
/// pas écrites à côté des sons.
///
/// # Errors
/// Écriture impossible, ou moteur muet impossible à créer.
pub fn write_blind_test(
    folder: &Path,
    count: usize,
    seed: u32,
) -> Result<Vec<BlindSound>, AudioError> {
    const PLACES: [(&str, f32, f32); 3] = [
        ("devant", 0.0, 0.0),
        ("derrière", 180.0, 0.0),
        ("dessus", 0.0, 90.0),
    ];
    let failed = |path: &Path, e: std::io::Error| AudioError::Write {
        path: path.to_path_buf(),
        reason: e.to_string(),
    };
    std::fs::create_dir_all(folder).map_err(|e| failed(folder, e))?;
    // Trois bouffées de bruit de 0,25 s : large bande, donc tous les indices sont là.
    let mut burst = vec![0.0; RATE as usize];
    for (k, sound) in noise(RATE as usize / 4 * 3, seed | 1)
        .chunks(RATE as usize / 4)
        .enumerate()
    {
        let start = k * RATE as usize / 3;
        for (i, x) in sound.iter().enumerate() {
            let edge = i.min(sound.len() - 1 - i) as f32 / (0.01 * RATE_F);
            burst[start + i] = x * 0.3 * edge.min(1.0);
        }
    }
    let draws = noise(count, seed.rotate_left(11) | 1);
    let mut out = Vec::with_capacity(count);
    for (k, draw) in draws.iter().enumerate() {
        let place = (((draw + 1.0) * 1.5) as usize).min(2);
        let (answer, azimuth, elevation) = PLACES[place];
        let hearing = Acoustics::default().hear(
            &Listener::new(Vec3::ZERO, Vec3::X),
            &Source {
                // Repère du monde : devant est vers −Z.
                position: direction(azimuth, elevation) * Vec3::new(1.5, 1.5, -1.5),
                volume: 1.0,
                min_distance: 1.5,
                max_distance: 50.0,
                velocity: Vec3::ZERO,
            },
        );
        let ears = render_ears(&burst, 1.2, Listening::Headphones, None, |_| {
            hearing.clone()
        })?;
        let file = format!("{:02}.wav", k + 1);
        let path = folder.join(&file);
        write_wav(&path, &ears).map_err(|e| failed(&path, e))?;
        out.push(BlindSound { file, answer });
    }
    Ok(out)
}
