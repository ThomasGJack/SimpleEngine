//! Contrôle d'un bruit de moteur sans oreille : spectre à un régime donné, et essai complet
//! (ralenti, montée des rapports, lever de pied) à écouter.

use std::f32::consts::TAU;

use serde::Serialize;

use super::design::EngineSound;
use super::drive::{EarGearbox, TyreGround};
use super::synth::{MotorState, Synth};
use super::tyres::{TYRES, TyreNoise};
use crate::spectrum::power;

const RATE: u32 = 48_000;
/// Points du spectre : 0,7 Hz près.
const POINTS: usize = 65_536;

/// Une raie du spectre.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SoundPeak {
    /// Hauteur (Hz).
    pub hz: f32,
    /// Niveau (dB, 0 = pleine échelle).
    pub db: f32,
}

/// Mesures d'un moteur à un régime.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EngineSoundCheck {
    /// Régime essayé (tr/min).
    pub rpm: f32,
    /// Charge essayée (0 à 1).
    pub load: f32,
    /// Explosions par seconde attendues : régime × cylindres / 120.
    pub firing_hz: f32,
    /// Raie la plus forte autour de cette fréquence.
    pub found: SoundPeak,
    /// Énergie des demi-ordres (irrégularité du moteur) par rapport aux explosions (dB).
    pub unevenness_db: f32,
    /// Niveau efficace (dB).
    pub level_db: f32,
    /// Hauteur moyenne du son (Hz) : plus elle est haute, plus il est clair.
    pub brightness_hz: f32,
    /// Coût du calcul pour une voiture (% d'un cœur).
    pub core_percent: f32,
}

/// Puissance de chaque fréquence (fenêtre de Hann).
fn spectrum(samples: &[f32]) -> Vec<f32> {
    let n = samples.len().min(POINTS).next_power_of_two();
    power(
        (0..n)
            .map(|i| {
                let w = 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
                samples.get(i).copied().unwrap_or(0.0) * w * 4.0 / n as f32
            })
            .collect(),
    )
}

fn db(power: f32) -> f32 {
    10.0 * power.max(1e-14).log10()
}

/// Raie la plus forte de `samples` entre `low` et `high` (Hz).
#[must_use]
pub fn spectrum_peak(samples: &[f32], rate: u32, low: f32, high: f32) -> SoundPeak {
    let power = spectrum(samples);
    let hz = rate as f32 / (2 * power.len()) as f32;
    let (i, p) = power
        .iter()
        .enumerate()
        .skip((low / hz) as usize)
        .take_while(|(i, _)| *i as f32 * hz <= high)
        .fold(
            (0, 0.0_f32),
            |best, (i, p)| {
                if *p > best.1 { (i, *p) } else { best }
            },
        );
    // Le sommet est rarement au milieu d'un point : la parabole de ses voisins le place.
    let near = |k: usize| db(power.get(k).copied().unwrap_or(0.0));
    let off = if i > 0 && p > 1e-13 {
        let (a, b, c) = (near(i - 1), near(i), near(i + 1));
        (0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-3)).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    SoundPeak {
        hz: (i as f32 + off) * hz,
        db: db(p),
    }
}

/// Mesure le bruit d'un moteur tenu à `rpm` sous la charge `load`.
#[must_use]
pub fn check_engine_sound(design: &EngineSound, rpm: f32, load: f32) -> EngineSoundCheck {
    let design = design.safe();
    let rpm = rpm.clamp(design.idle_rpm, design.redline_rpm);
    let mut synth = Synth::new(&design);
    synth.set(MotorState {
        rpm,
        load,
        ..MotorState::default()
    });
    let mut warm = vec![0.0; RATE as usize / 2];
    synth.render(&mut warm);
    let mut samples = vec![0.0; POINTS];
    let start = std::time::Instant::now();
    synth.render(&mut samples);
    let core_percent = 100.0 * start.elapsed().as_secs_f32() / (POINTS as f32 / RATE as f32);

    let firing = design.firing_hz(rpm);
    let power = spectrum(&samples);
    let hz = RATE as f32 / POINTS as f32;
    let around = |f: f32, width: f32| -> f32 {
        let (a, b) = (
            ((f - width) / hz).max(1.0) as usize,
            ((f + width) / hz) as usize,
        );
        power[a..=b.min(power.len() - 1)].iter().sum()
    };
    // Explosions et leurs multiples, contre tous les demi-tours du vilebrequin entre eux.
    let cycle = rpm / 120.0;
    let (mut even, mut odd) = (0.0, 0.0);
    for k in 1..=(design.cylinders * 6) {
        let p = around(cycle * k as f32, cycle * 0.2);
        if k % design.cylinders == 0 {
            even += p;
        } else {
            odd += p;
        }
    }
    // Avec huit cylindres, le multiple voisin n'est qu'à un huitième de là.
    let near = (0.15 * firing).min(0.45 * cycle);
    let total: f32 = power.iter().sum();
    let weighted: f32 = power
        .iter()
        .enumerate()
        .map(|(i, p)| i as f32 * hz * p)
        .sum();
    let level = samples.iter().map(|v| v * v).sum::<f32>() / samples.len() as f32;
    EngineSoundCheck {
        rpm,
        load,
        firing_hz: firing,
        found: spectrum_peak(&samples, RATE, firing - near, firing + near),
        unevenness_db: db(odd) - db(even),
        level_db: db(level),
        brightness_hz: weighted / total.max(1e-20),
        core_percent,
    }
}

/// Moteur tenu à un régime, une fois stable (48 kHz).
#[must_use]
pub fn steady(design: &EngineSound, rpm: f32, load: f32) -> Vec<f32> {
    let mut synth = Synth::new(design);
    synth.set(MotorState {
        rpm,
        load,
        ..MotorState::default()
    });
    synth.render(&mut vec![0.0; RATE as usize / 2]);
    let mut samples = vec![0.0; POINTS];
    synth.render(&mut samples);
    samples
}

/// Énergie par tiers d'octave, de 50 Hz à 5 kHz : fréquence centrale (Hz) et niveau (dB).
#[must_use]
pub fn third_octaves(samples: &[f32], rate: u32) -> Vec<[f32; 2]> {
    let power = spectrum(samples);
    let hz = rate as f32 / (2 * power.len()) as f32;
    (-13..=7_i8)
        .map(|i| 1000.0 * 2f32.powf(f32::from(i) / 3.0))
        .map(|center| {
            let low = (center * 2f32.powf(-1.0 / 6.0) / hz).ceil() as usize;
            let high = ((center * 2f32.powf(1.0 / 6.0) / hz) as usize).min(power.len() - 1);
            let sum = power.get(low..=high).map_or(0.0, |p| p.iter().sum());
            [center, db(sum)]
        })
        .collect()
}

/// Régime d'un moteur enregistré, d'après la fréquence de ses explosions (tr/min), cherché entre
/// les deux bornes. `None` : aucune fréquence ne s'en détache.
#[must_use]
pub fn find_rpm(samples: &[f32], rate: u32, cylinders: u32, within: [f32; 2]) -> Option<f32> {
    let power = spectrum(samples);
    let hz = rate as f32 / (2 * power.len()) as f32;
    let cylinders = cylinders.clamp(1, 16);
    // Une raie, avec ce qu'il faut de large pour un régime qui tremble.
    let line = |f: f32, width: f32| -> f32 {
        let (a, b) = ((f - width) / hz, (f + width) / hz);
        let range = (a.max(1.0) as usize)..=(b as usize).min(power.len() - 1);
        power.get(range).map_or(0.0, |p| p.iter().sum())
    };
    let steps = (within[1] / within[0]).ln() / 0.002;
    let score = |rpm: f32, wide: f32| {
        // Tous les demi-tours du cycle, les explosions comptant le plus, contre le bruit entre eux.
        let cycle = rpm / 120.0;
        let width = wide * cycle;
        (1..=cylinders * 6)
            .map(|k| {
                let weight = if k % cylinders == 0 { 1.0 } else { 0.3 };
                let at = cycle * k as f32;
                let (on, off) = (line(at, width), line(at + 0.5 * cycle, width));
                weight * (on.sqrt() - off.sqrt()) / (k as f32).sqrt()
            })
            .sum::<f32>()
    };
    let whole = power.iter().sum::<f32>().sqrt();
    let best = (0..=steps as u32)
        .map(|i| within[0] * (0.002 * i as f32).exp())
        .map(|rpm| (rpm, score(rpm, 0.12)))
        .fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
    if best.1 <= 0.1 * whole || whole <= 1e-6 {
        return None;
    }
    // Autour de ce régime, des raies plus fines le précisent.
    let fine = (-20..=20)
        .map(|i| best.0 * (1.0 + 0.001 * i as f32))
        .map(|rpm| (rpm, score(rpm, 0.03)))
        .fold((best.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
    Some(fine.0)
}

/// Un moteur calculé face à un vrai.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimbreCheck {
    /// Régime du vrai moteur (tr/min), donné ou trouvé dans le son.
    pub rpm: f32,
    /// Fréquence (Hz), niveau réel et niveau calculé de chaque tiers d'octave (dB sous le total).
    pub bands: Vec<[f32; 3]>,
    /// Écart moyen quadratique, chaque bande comptant selon ce qu'on en entend (dB).
    pub gap_db: f32,
}

/// Compare le timbre d'un enregistrement stable à celui de `design` au même régime. Le niveau, qui
/// dépend du micro, ne compte pas. `rpm` : celui du vrai moteur s'il est connu.
///
/// # Errors
/// Régime introuvable, ou enregistrement trop court.
pub fn compare_timbre(
    samples: &[f32],
    rate: u32,
    design: &EngineSound,
    rpm: Option<f32>,
) -> Result<TimbreCheck, String> {
    if samples.len() < rate as usize / 2 {
        return Err("une demi-seconde de moteur stable au moins".to_owned());
    }
    let design = design.safe();
    let within = [0.6 * design.idle_rpm, design.redline_rpm];
    let rpm = rpm
        .or_else(|| find_rpm(samples, rate, design.cylinders, within))
        .ok_or("régime introuvable dans ce son : donner `rpm`")?;
    compare_bands(&third_octaves(samples, rate), &design, rpm)
}

/// [`compare_timbre`], d'après les seuls niveaux par tiers d'octave d'un vrai moteur
/// ([`third_octaves`]).
///
/// # Errors
/// Aucun niveau.
pub fn compare_bands(
    real: &[[f32; 2]],
    design: &EngineSound,
    rpm: f32,
) -> Result<TimbreCheck, String> {
    compare_played(real, rpm, |load| steady(design, rpm, load))
}

/// [`compare_bands`] pour n'importe quel calcul : `play` rend le son stable (48 kHz) du moteur au
/// régime `rpm`, à la charge qu'on lui donne (0 à 1).
///
/// # Errors
/// Aucun niveau.
pub fn compare_played(
    real: &[[f32; 2]],
    rpm: f32,
    play: impl Fn(f32) -> Vec<f32>,
) -> Result<TimbreCheck, String> {
    if real.is_empty() {
        return Err("aucun niveau par tiers d'octave".to_owned());
    }
    let level = |bands: &[[f32; 2]]| db(bands.iter().map(|b| 10f32.powf(0.1 * b[1])).sum::<f32>());
    let own = level(real);
    // La pédale est inconnue : celle qui ressemble le plus.
    let mut best: Option<TimbreCheck> = None;
    for load in [0.0, 0.15, 0.4, 0.7, 1.0] {
        let made = third_octaves(&play(load), RATE);
        let whole = level(&made);
        let bands: Vec<[f32; 3]> = real
            .iter()
            .zip(&made)
            .map(|(r, m)| [r[0], r[1] - own, m[1] - whole])
            .collect();
        // Une bande 40 dB sous le total ne s'entend plus.
        let (sum, weight) = bands.iter().fold((0.0, 0.0), |(sum, all), b| {
            let heard = (1.0 + b[1].max(b[2]) / 40.0).clamp(0.0, 1.0);
            let gap = b[1].max(-45.0) - b[2].max(-45.0);
            (sum + heard * gap * gap, all + heard)
        });
        let gap_db = (sum / weight.max(1e-3)).sqrt();
        if best.as_ref().is_none_or(|b| gap_db < b.gap_db) {
            best = Some(TimbreCheck { rpm, bands, gap_db });
        }
    }
    best.ok_or_else(|| "aucun essai".to_owned())
}

/// Essai à écouter (48 kHz, mono) : ralenti, deux coups d'accélérateur, montée des rapports,
/// lever de pied et retour au ralenti. `inside` : entendu de l'habitacle.
#[must_use]
pub fn demo_drive(design: &EngineSound, top_speed: f32, inside: bool) -> Vec<f32> {
    let design = design.safe();
    let mut synth = Synth::new(&design);
    let mut gearbox = EarGearbox::default();
    let mut speed = 0.0_f32;
    let mut out = Vec::new();
    let dt = 0.02;
    let mut block = [0.0; (RATE as f32 * 0.02) as usize];
    let mut t = 0.0;
    let mut released = f32::MAX;
    while t < 40.0 {
        let (throttle, held) = match t {
            t if t < 2.5 => (0.0, true),
            t if (2.5..2.85).contains(&t) || (3.7..4.15).contains(&t) => (1.0, true),
            t if t < 5.6 => (0.0, true),
            _ if speed < top_speed * 0.86 && released == f32::MAX => (1.0, false),
            _ => {
                released = released.min(t);
                (0.0, false)
            }
        };
        let share = speed / top_speed;
        let pull = if throttle > 0.0 && !held && gearbox.shift <= 0.0 {
            8.5 * (1.0 - share.powi(2)) * (1.0 - 0.45 * share)
        } else if speed > 0.0 {
            -(0.6 + 5.5 * share.powi(2) + f32::from(t - released > 2.0) * 5.0)
        } else {
            0.0
        };
        speed = (speed + pull * dt).max(0.0);
        // Arrêtée : deux secondes de ralenti pour finir.
        if released != f32::MAX && speed <= 0.0 && t < 38.0 {
            t = 38.0;
        }
        gearbox.step(&design, speed, top_speed, Some(throttle), held, dt);
        synth.set(MotorState {
            rpm: gearbox.rpm,
            load: gearbox.load,
            speed,
            inside: f32::from(inside),
            front: if inside { 0.0 } else { -0.6 },
            ..MotorState::default()
        });
        synth.render(&mut block);
        out.extend_from_slice(&block);
        t += dt;
    }
    out
}

/// Mesures d'un dérapage sur un sol.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SkidCheck {
    /// Raie la plus forte entre 600 et 2 500 Hz : la note du crissement, s'il y en a un.
    pub note: SoundPeak,
    /// De combien cette raie sort du bruit qui l'entoure (dB) : plus de 12, on entend une note.
    pub tone_db: f32,
    /// Niveau efficace (dB).
    pub level_db: f32,
    /// Hauteur moyenne du son (Hz).
    pub brightness_hz: f32,
}

/// Roues d'une voiture au frein à main qui glisse à `slide` m/s : l'arrière part, l'avant suit.
fn skidding(ground: TyreGround, slide: f32) -> [TyreNoise; TYRES] {
    std::array::from_fn(|i| {
        let rear = i >= 2;
        TyreNoise {
            slide: slide * if rear { 1.0 } else { 0.45 },
            load: [1.35, 1.05, 0.85, 0.55][i],
            loose: (slide / 1.5).min(1.0) * if rear { 1.0 } else { 0.6 },
            ground,
        }
    })
}

/// Mesure un dérapage tenu à `slide` m/s sur `ground`, `water` : eau sur le sol (0 à 1).
#[must_use]
pub fn check_skid(ground: TyreGround, slide: f32, water: f32) -> SkidCheck {
    let mut synth = Synth::new(&EngineSound::default());
    synth.set(MotorState {
        running: false,
        speed: slide,
        tyres: skidding(ground, slide),
        ground,
        wet: water,
        ..MotorState::default()
    });
    synth.render(&mut vec![0.0; RATE as usize]);
    let mut samples = vec![0.0; POINTS];
    synth.render(&mut samples);
    let power = spectrum(&samples);
    let hz = RATE as f32 / POINTS as f32;
    // La note tremble : on ramasse l'énergie par bandes d'un douzième d'octave.
    let band = |f: f32| -> f32 {
        let (a, b) = ((f * 0.971 / hz) as usize, (f * 1.03 / hz) as usize);
        power[a..=b.min(power.len() - 1)].iter().sum::<f32>() / f
    };
    let bands: Vec<(f32, f32)> = (0..26)
        .map(|i| 600.0 * 2f32.powf(i as f32 / 12.0))
        .map(|f| (f, band(f)))
        .collect();
    let top = bands
        .iter()
        .copied()
        .fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
    let mut around: Vec<f32> = bands.iter().map(|b| b.1).collect();
    around.sort_unstable_by(f32::total_cmp);
    let total: f32 = power.iter().sum();
    let weighted: f32 = power
        .iter()
        .enumerate()
        .map(|(i, p)| i as f32 * hz * p)
        .sum();
    SkidCheck {
        note: SoundPeak {
            hz: top.0,
            db: db(top.1 * top.0),
        },
        tone_db: db(top.1) - db(around[around.len() / 3]),
        level_db: db(samples.iter().map(|v| v * v).sum::<f32>() / samples.len() as f32),
        brightness_hz: weighted / total.max(1e-20),
    }
}

/// Dérapage à écouter (48 kHz, mono) : la voiture arrive, part au frein à main et s'arrête en
/// travers sur `ground`.
#[must_use]
pub fn demo_skid(design: &EngineSound, ground: TyreGround, water: f32) -> Vec<f32> {
    let mut synth = Synth::new(design);
    let mut block = [0.0; (RATE as f32 * 0.02) as usize];
    let mut out = Vec::new();
    for i in 0..230 {
        let t = i as f32 * 0.02;
        let speed = (16.0 - (t - 1.0).max(0.0) * 5.5).max(0.0);
        let slide = if t < 1.0 {
            0.0
        } else {
            speed * ((t - 1.0) / 0.25).min(1.0) * 0.8
        };
        synth.set(MotorState {
            rpm: 1600.0,
            speed,
            tyres: skidding(ground, slide),
            ground,
            wet: water,
            ..MotorState::default()
        });
        synth.render(&mut block);
        out.extend_from_slice(&block);
    }
    out
}

/// Niveau de chaque ordre du moteur, tenu à `rpm` : multiples du demi-tour, jusqu'à trois fois
/// l'ordre des explosions. dB sous le plus fort ; une mesure sans rapport avec la distance.
#[must_use]
pub fn engine_orders(samples: &[f32], rate: u32, rpm: f32, cylinders: u32) -> Vec<[f32; 2]> {
    let power = spectrum(samples);
    let hz = rate as f32 / (2 * power.len()) as f32;
    let cycle = rpm.max(1.0) / 120.0;
    let mut orders: Vec<[f32; 2]> = (1..=cylinders.clamp(1, 24) * 3)
        .map(|k| {
            // Le régime d'un vrai moteur tremble : on ramasse l'énergie autour de la raie.
            let at = cycle * k as f32;
            let low = ((at - 0.3 * cycle) / hz).max(1.0) as usize;
            let high = (((at + 0.3 * cycle) / hz) as usize).min(power.len() - 1);
            let sum = power.get(low..=high).map_or(0.0, |p| p.iter().sum());
            [k as f32 / 2.0, db(sum)]
        })
        .collect();
    let top = orders
        .iter()
        .map(|o| o[1])
        .fold(f32::NEG_INFINITY, f32::max);
    for o in &mut orders {
        o[1] -= top;
    }
    orders
}

#[cfg(test)]
mod tests {
    use super::super::{ENGINE_SOUND_PRESETS, EngineLayout, Exhaust};
    use super::*;

    #[test]
    fn explosions_are_heard_at_the_right_pitch() {
        for (name, _) in ENGINE_SOUND_PRESETS {
            let design = EngineSound::preset(name).unwrap();
            if design.electric() {
                continue;
            }
            for share in [0.35, 0.6, 0.9] {
                let rpm = design.redline_rpm * share;
                let c = check_engine_sound(&design, rpm, 0.9);
                let off = (c.found.hz / c.firing_hz - 1.0).abs();
                assert!(off < 0.015, "{name} : {c:?}");
                assert!((-40.0..0.0).contains(&c.level_db), "{name} : {c:?}");
            }
        }
    }

    #[test]
    fn rubber_squeals_on_dry_hard_ground_and_nowhere_else() {
        for (name, ground) in TyreGround::ALL {
            for slide in [2.0, 6.0, 12.0] {
                let c = check_skid(ground, slide, 0.0);
                assert!(
                    (-45.0..-6.0).contains(&c.level_db),
                    "{name} {slide} : {c:?}"
                );
                if ground.squeals() && ground != TyreGround::Wood {
                    // Notes des vrais dérapages enregistrés : 750 à 1 900 Hz.
                    assert!(c.tone_db > 11.0, "{name} {slide} : {c:?}");
                    assert!((700.0..2000.0).contains(&c.note.hz), "{name} : {c:?}");
                } else if !ground.squeals() {
                    assert!(c.tone_db < 11.0, "{name} {slide} : {c:?}");
                }
            }
        }
        // L'eau empêche la gomme de coller.
        let wet = check_skid(TyreGround::Asphalt, 6.0, 1.0);
        assert!(wet.tone_db < 9.0, "{wet:?}");
    }

    #[test]
    fn the_squeal_drops_as_the_car_slows_and_grass_is_duller_than_gravel() {
        let at = |ground, slide| check_skid(ground, slide, 0.0);
        let (fast, slow) = (at(TyreGround::Asphalt, 12.0), at(TyreGround::Asphalt, 2.0));
        assert!(fast.note.hz > 1.12 * slow.note.hz, "{fast:?} {slow:?}");
        assert!(fast.level_db > slow.level_db + 3.0, "{fast:?} {slow:?}");
        let (gravel, grass) = (at(TyreGround::Gravel, 6.0), at(TyreGround::Grass, 6.0));
        assert!(gravel.brightness_hz > 2.5 * grass.brightness_hz);
        assert!(gravel.level_db > grass.level_db + 3.0);
        assert!(at(TyreGround::Asphalt, 6.0).brightness_hz > 2.5 * grass.brightness_hz);
    }

    #[test]
    fn a_skid_starts_and_ends_without_a_click() {
        let design = EngineSound::default();
        for (name, ground) in TyreGround::ALL {
            let s = demo_skid(&design, ground, 0.0);
            assert!(s.iter().all(|v| v.is_finite()), "{name}");
            let peak = s.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
            assert!((0.05..1.6).contains(&peak), "{name} : crête {peak}");
            // Voiture arrêtée : il ne reste que le ralenti.
            let end = &s[s.len() - RATE as usize / 4..];
            let calm = end.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
            assert!(calm < 0.6 * peak, "{name} : {calm} {peak}");
        }
    }

    #[test]
    fn layouts_do_not_sound_alike() {
        let measure = |cross_plane: bool| {
            let design = EngineSound {
                cross_plane,
                roughness: 0.1,
                ..EngineSound::preset("muscle").unwrap()
            };
            check_engine_sound(&design, 3000.0, 1.0).unevenness_db
        };
        let (cross, flat) = (measure(true), measure(false));
        assert!(cross > flat + 3.0, "croix {cross} dB, plat {flat} dB");
    }

    #[test]
    fn load_makes_it_louder_and_brighter_and_the_cabin_muffles_it() {
        for name in ["sportive", "muscle", "berline"] {
            let design = EngineSound::preset(name).unwrap();
            let rpm = design.redline_rpm * 0.6;
            let (off, full) = (
                check_engine_sound(&design, rpm, 0.0),
                check_engine_sound(&design, rpm, 1.0),
            );
            assert!(
                full.level_db > off.level_db + 6.0,
                "{name} : {off:?} {full:?}"
            );
            let idle = check_engine_sound(&design, design.idle_rpm, 0.0);
            assert!(idle.level_db < full.level_db - 8.0, "{name} : {idle:?}");
            assert!(idle.level_db > -52.0, "{name} : ralenti inaudible {idle:?}");
        }
    }

    #[test]
    fn a_whole_drive_never_clicks_nor_clips() {
        for (name, _) in ENGINE_SOUND_PRESETS {
            let design = EngineSound::preset(name).unwrap();
            for inside in [false, true] {
                let s = demo_drive(&design, 60.0, inside);
                let peak = s.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
                assert!(s.iter().all(|v| v.is_finite()), "{name}");
                assert!(
                    (0.02..1.6).contains(&peak),
                    "{name} {inside} : crête {peak}"
                );
            }
        }
    }

    #[test]
    fn a_changed_part_is_heard() {
        // Écart moyen entre les deux timbres, niveau compris (dB par tiers d'octave).
        let gap = |a: &EngineSound, b: &EngineSound| -> (f32, f32) {
            let (a, b) = (steady(a, 3000.0, 0.9), steady(b, 3000.0, 0.9));
            let (x, y) = (third_octaves(&a, RATE), third_octaves(&b, RATE));
            let each: Vec<f32> = (x.iter().zip(&y))
                .map(|(a, b)| (a[1] - b[1]).abs())
                .collect();
            let mean = each.iter().sum::<f32>() / each.len() as f32;
            // Le rythme se lit dans les multiples du demi-tour, assez forts pour s'entendre.
            let orders = |s: &[f32]| engine_orders(s, RATE, 3000.0, 6);
            let (x, y) = (orders(&a), orders(&b));
            let beat = (x.iter().zip(&y))
                .filter(|(a, b)| a[1].max(b[1]) > -25.0)
                .map(|(a, b)| (a[1] - b[1]).abs());
            (mean, each.iter().copied().chain(beat).fold(0.0, f32::max))
        };
        let base = EngineSound {
            cylinders: 6,
            layout: EngineLayout::V,
            displacement: 3.0,
            ..EngineSound::default()
        };
        let parts = base.exhaust_parts();
        let free = Exhaust {
            muffler_l: 0.0,
            resonator_l: 0.0,
            ..parts
        };
        for (what, other) in [
            (
                "sans silencieux",
                EngineSound {
                    exhaust: Some(free),
                    ..base.clone()
                },
            ),
            (
                "V à 90°",
                EngineSound {
                    bank_angle: 90.0,
                    ..base.clone()
                },
            ),
            (
                "ordre par rangée",
                EngineSound {
                    firing_order: vec![1, 2, 3, 4, 5, 6],
                    ..base.clone()
                },
            ),
            (
                "compresseur",
                EngineSound {
                    supercharger: 1.0,
                    ..base.clone()
                },
            ),
            (
                "usé",
                EngineSound {
                    wear: 1.0,
                    ..base.clone()
                },
            ),
        ] {
            // Un timbre différent partout, ou une note de plus (le sifflement d'un compresseur).
            let (mean, most) = gap(&base, &other);
            assert!(
                mean > 1.5 || most > 6.0,
                "{what} : {mean} dB, {most} au plus"
            );
        }
        // Sans silencieux, il est aussi plus fort.
        let open = EngineSound {
            exhaust: Some(free),
            ..base.clone()
        };
        let level = |d| check_engine_sound(d, 3000.0, 0.9).level_db;
        assert!(
            level(&open) > level(&base) + 3.0,
            "{} {}",
            level(&open),
            level(&base)
        );
    }

    #[test]
    fn the_gas_leaves_no_fizz_above_the_exhaust() {
        // Les gaz se calculent un échantillon sur deux : un point intercalé au mauvais endroit
        // s'entend comme un grésillement (−22 dB au lieu de −50).
        for name in ["berline", "muscle", "gt"] {
            let design = EngineSound::preset(name).unwrap();
            let power = spectrum(&steady(&design, 0.6 * design.redline_rpm, 1.0));
            let hz = RATE as f32 / (2 * power.len()) as f32;
            let whole: f32 = power.iter().sum();
            let high: f32 = power[(10_000.0 / hz) as usize..].iter().sum();
            let fizz = db(high / whole);
            assert!(fizz < -38.0, "{name} : {fizz} dB au-dessus de 10 kHz");
        }
    }

    #[test]
    fn no_engine_ever_blows_up() {
        // Les gaz se calculent en boucle fermée : une onde qui grandit à chaque tour finirait en
        // bruit assourdissant.
        let narrow = Exhaust {
            header_mm: 12.0,
            header_length: 2.0,
            pipe_mm: 12.0,
            outlet_mm: 12.0,
            ..EngineSound::default().exhaust_parts()
        };
        let wide = Exhaust {
            header_mm: 150.0,
            header_length: 0.08,
            pipe_mm: 250.0,
            outlet_mm: 250.0,
            muffler_l: 0.0,
            ..narrow
        };
        for (cylinders, displacement, redline_rpm) in [
            (1, 0.05, 22_000.0),
            (1, 60.0, 22_000.0),
            (4, 0.05, 1000.0),
            (8, 60.0, 9000.0),
            (12, 1.0, 22_000.0),
            (16, 60.0, 22_000.0),
        ] {
            for exhaust in [None, Some(narrow), Some(wide)] {
                for (turbo, diesel) in [(0.0, 0.0), (1.0, 1.0)] {
                    let design = EngineSound {
                        cylinders,
                        displacement,
                        redline_rpm,
                        turbo,
                        diesel,
                        exhaust,
                        crackle: 1.0,
                        roughness: 1.0,
                        wear: 1.0,
                        ..EngineSound::default()
                    }
                    .safe();
                    let mut synth = Synth::new(&design);
                    for rate in [48_000.0, 24_000.0] {
                        synth.set_rate(rate);
                        for (share, load) in [(0.0, 0.0), (0.5, 1.0), (1.05, 1.0), (0.9, 0.0)] {
                            synth.set(MotorState {
                                rpm: design.redline_rpm * share,
                                load,
                                ..MotorState::default()
                            });
                            let mut out = vec![0.0; 9600];
                            synth.render(&mut out);
                            let peak = out.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
                            let whole = out.iter().all(|v| v.is_finite());
                            let steady = synth.calm();
                            assert!(whole && steady && peak < 1.3, "{design:?} {share} {load}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn one_to_sixteen_cylinders_fire_on_time() {
        for cylinders in 1..=16 {
            let design = EngineSound {
                cylinders,
                roughness: 0.1,
                ..EngineSound::default()
            };
            for rpm in [1200.0, 3000.0, 5500.0] {
                let c = check_engine_sound(&design, rpm, 0.9);
                let off = (c.found.hz / c.firing_hz - 1.0).abs();
                assert!(off < 0.005, "{cylinders} : {c:?}");
            }
        }
    }

    #[test]
    fn the_speed_of_a_sound_is_found_and_its_timbre_judged() {
        for (name, rpm) in [("muscle", 1800.0), ("berline", 2500.0), ("moto", 3000.0)] {
            let design = EngineSound::preset(name).unwrap();
            let samples = steady(&design, rpm, 0.8);
            let found = find_rpm(&samples, RATE, design.cylinders, [600.0, 5000.0]).unwrap();
            assert!(
                (found / rpm - 1.0).abs() < 0.02,
                "{name} : {found} au lieu de {rpm}"
            );
            let own = compare_timbre(&samples, RATE, &design, None).unwrap();
            let other = EngineSound::preset("camion").unwrap();
            let far = compare_timbre(&samples, RATE, &other, Some(rpm)).unwrap();
            assert!(
                own.gap_db < 2.0 && far.gap_db > own.gap_db + 2.0,
                "{name} : {own:?} {far:?}"
            );
        }
        assert!(find_rpm(&[0.0; 48_000], RATE, 4, [600.0, 5000.0]).is_none());
    }
}
