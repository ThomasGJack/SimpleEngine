//! Sons et musique d'une course, synthétisés : rien à télécharger, rien sous licence.

use std::f32::consts::TAU;

use se_gen::{Rng, SAMPLE_RATE, encode_wav};

use crate::scene::BuiltFile;

const RATE: f32 = SAMPLE_RATE as f32;

/// Dossier des sons, dans les assets.
pub const SOUND_DIR: &str = "audio/race";

fn render(seconds: f32, mut f: impl FnMut(f32) -> f32) -> Vec<f32> {
    (0..(seconds * RATE) as usize)
        .map(|i| f(i as f32 / RATE))
        .collect()
}

fn sine(f: f32, t: f32) -> f32 {
    (f * t * TAU).sin()
}

/// Dent de scie adoucie : harmoniques jusqu'à `n`.
fn saw(f: f32, t: f32, n: i32) -> f32 {
    (1..=n)
        .map(|k| sine(f * k as f32, t) / k as f32)
        .sum::<f32>()
        * 0.55
}

/// Moteur au ralenti, bouclable : explosions de quatre cylindres, monte dans les tours par
/// la vitesse de lecture.
fn engine() -> Vec<f32> {
    // 1 s pile, fréquences entières : la boucle ne claque pas.
    let base = 46.0;
    let mut rng = Rng::new(3);
    // Souffle périodique : le même bruit à chaque tour de boucle.
    let hiss: Vec<f32> = (0..SAMPLE_RATE as usize)
        .map(|_| rng.range(-1.0, 1.0))
        .collect();
    let mut low = 0.0f32;
    let mut out = render(1.0, |t| {
        let fire = (0.5 + 0.5 * sine(base, t)).powi(3);
        let body = saw(base, t, 14) + 0.55 * saw(base * 0.5, t, 10) + 0.3 * sine(base * 3.0, t);
        let i = (t * RATE) as usize % hiss.len();
        low += (hiss[i] - low) * 0.12;
        ((body * (0.65 + 0.5 * fire) + low * fire * 1.6) * 0.9).tanh() * 0.7
    });
    // Le filtre du souffle part de zéro : raccord des derniers millisecondes avec le début.
    let n = 600;
    let len = out.len();
    let start = out[0];
    let end = out[len - 1];
    for k in 0..n {
        out[len - n + k] += (start - end) * (k as f32 / n as f32).powi(2);
    }
    out
}

/// Pneus qui crissent, bouclable.
fn squeal() -> Vec<f32> {
    let mut rng = Rng::new(9);
    let mut band = (0.0f32, 0.0f32);
    let mut out = render(1.2, |t| {
        // Résonance étroite autour de 1 kHz, qui flotte.
        let f = 980.0 + 60.0 * sine(5.0, t / 1.2 * 1.2);
        let w = TAU * f / RATE;
        let x = rng.range(-1.0, 1.0);
        let y = 2.0 * 0.992 * w.cos() * band.0 - 0.992 * 0.992 * band.1 + x * 0.05;
        band = (y, band.0);
        (y * 0.5 + 0.12 * x).tanh() * 0.6
    });
    crossfade(&mut out, 4000);
    out
}

/// Fond la fin d'une boucle dans son début.
fn crossfade(out: &mut Vec<f32>, n: usize) {
    let len = out.len();
    for k in 0..n {
        let f = k as f32 / n as f32;
        out[k] = out[k] * f.sqrt() + out[len - n + k] * (1.0 - f).sqrt();
    }
    out.truncate(len - n);
}

fn beep(f: f32, seconds: f32) -> Vec<f32> {
    render(seconds, |t| {
        let env = (t * 120.0).min(1.0) * ((seconds - t) * 25.0).clamp(0.0, 1.0);
        (sine(f, t) + 0.25 * sine(2.0 * f, t)) * 0.42 * env
    })
}

/// Notes l'une après l'autre : (fréquence, début, durée).
fn notes(list: &[(f32, f32, f32)], seconds: f32) -> Vec<f32> {
    render(seconds, |t| {
        list.iter()
            .filter(|(_, start, _)| t >= *start)
            .map(|(f, start, length)| {
                let u = t - start;
                let env = (u * 90.0).min(1.0) * (-u / length * 3.0).exp();
                (sine(*f, u) + 0.35 * sine(f * 2.0, u) + 0.12 * sine(f * 3.0, u)) * env * 0.33
            })
            .sum()
    })
}

fn thud() -> Vec<f32> {
    let mut rng = Rng::new(21);
    let mut low = 0.0f32;
    render(0.45, |t| {
        low += (rng.range(-1.0, 1.0) - low) * 0.25;
        ((sine(70.0 * (1.0 - 0.6 * t), t) * 1.1 + low * 1.4) * (-t * 13.0).exp()).tanh() * 0.8
    })
}

/// Musique de course, bouclable : batterie, basse en croches, nappes et arpège.
fn music() -> Vec<f32> {
    let bpm = 128.0;
    let beat = 60.0 / bpm;
    let bars = 16;
    let total = bars as f32 * 4.0 * beat;
    let count = (total * RATE) as usize;
    let mut out = vec![0.0f32; count];
    let hz = |midi: f32| 440.0 * 2f32.powf((midi - 69.0) / 12.0);
    // La mineur, fa, do, sol.
    let roots = [45.0, 41.0, 48.0, 43.0];
    let thirds = [3.0, 4.0, 4.0, 4.0];
    let mut add = |start: f32, length: f32, f: &mut dyn FnMut(f32) -> f32| {
        let from = (start * RATE) as usize;
        for i in 0..(length * RATE) as usize {
            // La queue d'une note de fin repasse au début : la boucle est parfaite.
            out[(from + i) % count] += f(i as f32 / RATE);
        }
    };
    let mut rng = Rng::new(5);
    for bar in 0..bars {
        let at = bar as f32 * 4.0 * beat;
        let chord = bar % 4;
        let root = roots[chord];
        let full = bar >= 4;
        // Nappe.
        for semis in [12.0, 12.0 + thirds[chord], 19.0] {
            let f = hz(root + semis);
            add(at, 4.0 * beat, &mut |t| {
                let env = (t * 3.0).min(1.0) * ((4.0 * beat - t) * 6.0).clamp(0.0, 1.0);
                (saw(f, t, 5) + saw(f * 1.006, t, 5)) * 0.035 * env
            });
        }
        for step in 0..8 {
            let t0 = at + step as f32 * beat * 0.5;
            // Basse.
            let f = hz(root - if step % 4 == 3 { 0.0 } else { 12.0 });
            add(t0, beat * 0.46, &mut |t| {
                (saw(f, t, 8) * 1.3).tanh() * 0.24 * (-t * 5.0).exp() * (t * 300.0).min(1.0)
            });
            // Charleston.
            if full || step % 2 == 1 {
                let gain = if step % 2 == 1 { 0.075 } else { 0.035 };
                let mut last = 0.0;
                add(t0, 0.06, &mut |t| {
                    let x = rng.range(-1.0, 1.0);
                    let y = x - last;
                    last = x;
                    y * gain * (-t * 70.0).exp()
                });
            }
        }
        for step in 0..4 {
            let t0 = at + step as f32 * beat;
            add(t0, 0.28, &mut |t| {
                let phase = 48.0 * t + 95.0 / 30.0 * (1.0 - (-t * 30.0).exp());
                (phase * TAU).sin() * 0.5 * (-t * 11.0).exp()
            });
            if step % 2 == 1 && bar >= 2 {
                add(t0, 0.2, &mut |t| {
                    (rng.range(-1.0, 1.0) * 0.2 + sine(190.0, t) * 0.14) * (-t * 20.0).exp()
                });
            }
        }
        // Arpège, à partir de la cinquième mesure.
        if full {
            let scale = [0.0, thirds[chord], 7.0, 12.0, 7.0, thirds[chord], 12.0, 7.0];
            for step in 0..16 {
                let lift = if bar >= 12 { 12.0 } else { 0.0 };
                let f = hz(root + 24.0 + scale[step % 8] + lift * f32::from(step % 4 == 3));
                add(at + step as f32 * beat * 0.25, beat * 0.5, &mut |t| {
                    (sine(f, t) + 0.3 * sine(f * 2.0, t))
                        * 0.075
                        * (-t * 9.0).exp()
                        * (t * 400.0).min(1.0)
                });
            }
        }
    }
    let peak = out.iter().fold(0.1f32, |m, v| m.max(v.abs()));
    out.iter_mut().for_each(|v| *v *= 0.78 / peak);
    out
}

/// Tous les sons d'une course : chemin relatif aux assets, contenu.
#[must_use]
pub fn sound_files() -> Vec<BuiltFile> {
    [
        ("moteur", engine()),
        ("crissement", squeal()),
        ("bip", beep(660.0, 0.16)),
        ("depart", beep(1320.0, 0.55)),
        (
            "tour",
            notes(&[(784.0, 0.0, 0.3), (1046.5, 0.11, 0.6)], 0.9),
        ),
        (
            "arrivee",
            notes(
                &[
                    (523.3, 0.0, 0.4),
                    (659.3, 0.13, 0.4),
                    (784.0, 0.26, 0.4),
                    (1046.5, 0.39, 1.6),
                    (1318.5, 0.39, 1.4),
                ],
                2.0,
            ),
        ),
        ("choc", thud()),
        ("musique", music()),
    ]
    .into_iter()
    .map(|(name, samples)| (format!("{SOUND_DIR}/{name}.wav"), encode_wav(&samples)))
    .collect()
}

/// Musique de course par défaut.
#[must_use]
pub fn default_music() -> String {
    format!("{SOUND_DIR}/musique.wav")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_audible_and_loops_do_not_click() {
        for (path, bytes) in sound_files() {
            let seconds = se_gen::check_wav(&bytes).unwrap();
            assert!(seconds > 0.1, "{path}");
        }
        for (name, s) in [
            ("moteur", engine()),
            ("crissement", squeal()),
            ("musique", music()),
        ] {
            let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!((0.2..=1.0).contains(&peak), "{name} : crête {peak}");
            // Le saut de la boucle n'est pas plus fort que ceux du son lui-même.
            let jump = (s[0] - s[s.len() - 1]).abs();
            let usual = s
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max);
            assert!(jump <= usual * 1.2 + 0.02, "{name} : {jump} contre {usual}");
        }
    }
}
