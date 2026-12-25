//! Contrôle d'un bruit de moteur sans oreille : spectre à un régime donné, et essai complet
//! (ralenti, montée des rapports, lever de pied) à écouter.

use std::f32::consts::TAU;

use serde::Serialize;

use super::design::EngineSound;
use super::drive::EarGearbox;
use super::synth::{MotorState, Synth};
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
    SoundPeak {
        hz: i as f32 * hz,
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
        found: spectrum_peak(&samples, RATE, firing * 0.85, firing * 1.15),
        unevenness_db: db(odd) - db(even),
        level_db: db(level),
        brightness_hz: weighted / total.max(1e-20),
        core_percent,
    }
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
    use super::super::ENGINE_SOUND_PRESETS;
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
}
