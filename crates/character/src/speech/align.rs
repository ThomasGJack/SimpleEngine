//! Calage : où tombe chaque son du texte dans une voix enregistrée.
//!
//! La voix est découpée en tranches de 10 ms ; de chacune on tire la force, la part de voix, et le
//! grave et l'aigu du spectre. On cherche ensuite, parmi toutes les façons de placer les sons du
//! texte dans l'ordre, celle qui colle le mieux (programmation dynamique avec la durée de chaque
//! son, comme un alignement forcé). Un silence peut se glisser entre deux mots.

use super::phone::{Kind, Phone};
use super::{Said, Speech};

/// Pas des tranches (s).
const HOP: f32 = 0.01;
const WINDOW: usize = 512;
/// Fréquence de travail (Hz).
const RATE: f32 = 16_000.0;
const FEATURES: usize = 6;

/// Sons calés sur une voix.
#[derive(Debug, Clone, PartialEq)]
pub struct Aligned {
    /// Parole dont les durées sont celles de la voix.
    pub speech: Speech,
    /// Confiance de 0 à 1 : à quel point la voix ressemble au texte.
    pub confidence: f32,
}

/// Transformée de Fourier rapide en place (base 2).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let step = -std::f32::consts::TAU / len as f32;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (step * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                re[a] += x;
                im[a] += y;
            }
        }
        len <<= 1;
    }
}

fn resample(samples: &[f32], rate: u32) -> Vec<f32> {
    let step = rate as f32 / RATE;
    if (step - 1.0).abs() < 1e-3 {
        return samples.to_vec();
    }
    // Moyenne glissante de la largeur du pas : elle retire l'aigu qui se replierait.
    let n = (samples.len() as f32 / step) as usize;
    (0..n)
        .map(|i| {
            let a = (i as f32 * step) as usize;
            let b = (((i + 1) as f32 * step) as usize).clamp(a + 1, samples.len().max(a + 1));
            let part = samples.get(a..b).unwrap_or(&[]);
            part.iter().sum::<f32>() / part.len().max(1) as f32
        })
        .collect()
}

/// Ce qu'on entend dans une tranche : force, voix, part au-dessus de 3 kHz, part sous 500 Hz,
/// centre du premier formant, centre du deuxième (tous de 0 à 1).
type Heard = [f32; FEATURES];

fn listen(samples: &[f32]) -> Vec<Heard> {
    let hop = (HOP * RATE) as usize;
    let count = samples.len() / hop;
    let window: Vec<f32> = (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos())
        .collect();
    let bin = RATE / WINDOW as f32;
    let mut out = Vec::with_capacity(count);
    let mut db = Vec::with_capacity(count);
    let (mut re, mut im) = (vec![0.0f32; WINDOW], vec![0.0f32; WINDOW]);
    for f in 0..count {
        let mid = (f * hop + hop / 2) as isize;
        let at = |i: usize| {
            usize::try_from(mid - (WINDOW / 2) as isize + i as isize)
                .ok()
                .and_then(|k| samples.get(k))
                .copied()
                .unwrap_or(0.0)
        };
        for i in 0..WINDOW {
            re[i] = at(i) * window[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        let power: Vec<f32> = (0..WINDOW / 2)
            .map(|k| re[k] * re[k] + im[k] * im[k])
            .collect();
        let band = |low: f32, high: f32| -> f32 {
            power[(low / bin) as usize..((high / bin) as usize).min(WINDOW / 2)]
                .iter()
                .sum()
        };
        let centre = |low: f32, high: f32| {
            let (mut s, mut w) = (0.0, 1e-12);
            let (first, end) = ((low / bin) as usize, (high / bin) as usize);
            for (k, level) in power.iter().enumerate().take(end).skip(first) {
                // La racine réduit l'effet des harmoniques les plus fortes.
                let p = level.sqrt();
                s += p * k as f32 * bin;
                w += p;
            }
            (s / w - low) / (high - low)
        };
        let total = band(60.0, 7900.0) + 1e-9;
        // Force sur 20 ms, plus vive que la fenêtre du spectre : les bords des sons en dépendent.
        let short: f32 = (WINDOW / 2 - 160..WINDOW / 2 + 160)
            .map(|i| at(i) * at(i))
            .sum::<f32>()
            / 320.0;
        db.push(10.0 * (short + 1e-10).log10());
        // Voix : ressemblance du signal avec lui-même une période plus tard (60 à 400 Hz).
        let energy: f32 = (0..320).map(|i| at(i) * at(i)).sum::<f32>() + 1e-9;
        let mut voiced = 0.0f32;
        for lag in (40..190).step_by(2) {
            let (mut dot, mut e) = (0.0, 1e-9);
            for i in (0..320).step_by(2) {
                dot += at(i) * at(i + lag);
                e += at(i + lag) * at(i + lag);
            }
            voiced = voiced.max(dot / (e * energy * 0.5).sqrt());
        }
        out.push([
            0.0,
            voiced.clamp(0.0, 1.0),
            band(3000.0, 7900.0) / total,
            band(60.0, 500.0) / total,
            centre(200.0, 1000.0),
            centre(800.0, 3000.0),
        ]);
    }
    // Force ramenée entre le bruit de fond et la voix la plus forte.
    let mut sorted = db.clone();
    sorted.sort_by(f32::total_cmp);
    let pick = |p: f32| {
        sorted
            .get(((sorted.len() as f32 - 1.0).max(0.0) * p) as usize)
            .copied()
            .unwrap_or(0.0)
    };
    let high = pick(0.95);
    let low = pick(0.03).clamp(high - 60.0, high - 25.0);
    for (h, d) in out.iter_mut().zip(db) {
        h[0] = ((d - low) / (high - low)).clamp(0.0, 1.0);
    }
    out
}

/// Ce qu'on s'attend à entendre pendant `phone`, et ce que vaut chaque écart.
fn expected(phone: Phone) -> (Heard, Heard) {
    let f = phone.formants();
    let f1 = ((f[0] - 200.0) / 800.0).clamp(0.0, 1.0) * 0.5 + 0.2;
    let f2 = ((f[1] - 800.0) / 2200.0).clamp(0.0, 1.0) * 0.6 + 0.2;
    match phone.kind() {
        Kind::Silence => (
            [0.0, 0.2, 0.3, 0.3, 0.4, 0.4],
            [5.0, 0.3, 0.0, 0.0, 0.0, 0.0],
        ),
        Kind::Vowel => (
            [0.92, 0.95, 0.04, 0.55, f1, f2],
            [2.2, 1.0, 1.5, 0.2, 1.6, 2.0],
        ),
        Kind::Glide => (
            [0.8, 0.95, 0.03, 0.75, f1, f2],
            [1.8, 1.0, 1.5, 0.3, 1.2, 1.5],
        ),
        Kind::Nasal => (
            [0.7, 0.95, 0.02, 0.9, 0.2, 0.35],
            [2.2, 1.0, 1.5, 0.9, 1.4, 0.5],
        ),
        Kind::Stop => (
            [0.25, 0.2, 0.3, 0.3, 0.4, 0.4],
            [3.2, 1.2, 0.0, 0.0, 0.0, 0.0],
        ),
        Kind::VoicedStop => (
            [0.5, 0.85, 0.05, 0.85, 0.2, 0.4],
            [2.2, 0.6, 0.8, 0.5, 0.6, 0.0],
        ),
        Kind::Hiss => {
            let high = if matches!(phone, Phone::H | Phone::X) {
                0.3
            } else {
                0.8
            };
            (
                [0.55, 0.15, high, 0.05, 0.5, 0.6],
                [1.4, 1.4, 1.8, 0.8, 0.0, 0.0],
            )
        }
        Kind::Buzz => (
            [0.6, 0.75, 0.3, 0.6, 0.25, 0.5],
            [1.6, 0.6, 0.8, 0.2, 0.4, 0.0],
        ),
    }
}

/// Cale les sons de `said` sur la voix `samples` (mono, `rate` Hz).
///
/// # Errors
/// Voix vide, trop courte pour le texte, ou texte sans aucun son.
pub fn align(said: &[Said], samples: &[f32], rate: u32) -> Result<Aligned, String> {
    let spoken = said.iter().filter(|s| s.phone != Phone::Pause).count();
    if spoken == 0 {
        return Err("aucun son à caler : le texte ne contient pas de mot".into());
    }
    if rate < 8000 {
        return Err(format!("voix à {rate} Hz : il faut au moins 8000 Hz"));
    }
    let heard = listen(&resample(samples, rate));
    let frames = heard.len();
    // Un son dure au moins deux tranches.
    if frames < spoken * 2 {
        return Err(format!(
            "la voix dure {:.2} s, trop peu pour les {spoken} sons du texte",
            samples.len() as f32 / rate as f32
        ));
    }
    // Un silence possible au début, à la fin et entre deux mots.
    let mut list: Vec<(Said, bool)> = Vec::new();
    for s in said {
        let pause = s.phone == Phone::Pause;
        if s.word && !pause && list.last().is_none_or(|(l, _)| l.phone != Phone::Pause) {
            list.push((
                Said {
                    phone: Phone::Pause,
                    duration: 0.0,
                    accent: 0.0,
                    ..*s
                },
                true,
            ));
        }
        if pause && list.last().is_some_and(|(l, _)| l.phone == Phone::Pause) {
            continue;
        }
        list.push((*s, pause));
    }
    if let Some((last, _)) = list.last()
        && last.phone != Phone::Pause
    {
        let last = *last;
        list.push((
            Said {
                phone: Phone::Pause,
                duration: 0.0,
                accent: 0.0,
                ..last
            },
            true,
        ));
    }
    // Débit de cette voix : le temps où l'on entend quelque chose, contre celui des sons.
    let talking = heard.iter().filter(|h| h[0] > 0.3).count() as f32 * HOP;
    let planned: f32 = said
        .iter()
        .filter(|s| s.phone != Phone::Pause)
        .map(|s| s.duration)
        .sum();
    let pace = (talking / planned.max(0.01)).clamp(0.4, 3.0);

    // best[i][t] : meilleur prix quand les i premiers sons finissent à la tranche t.
    let n = list.len();
    let mut best = vec![f32::INFINITY; frames + 1];
    best[0] = 0.0;
    let mut from = vec![0u32; n * (frames + 1)];
    let mut costs = vec![0.0f32; frames + 1];
    for (i, (s, optional)) in list.iter().enumerate() {
        let (mean, weight) = expected(s.phone);
        for (t, h) in heard.iter().enumerate() {
            let gap: f32 = (0..FEATURES)
                .map(|k| weight[k] * (h[k] - mean[k]).abs())
                .sum();
            costs[t + 1] = costs[t] + gap;
        }
        let mut next = vec![f32::INFINITY; frames + 1];
        let usual = (s.duration * pace / HOP).max(1.5);
        let longest = if *optional {
            frames
        } else {
            (usual * 4.5) as usize + 4
        };
        let shortest = if *optional { 0 } else { 2 };
        let price: Vec<f32> = (0..=longest)
            .map(|d| {
                if *optional {
                    // Un vrai silence dure au moins 40 ms : en dessous, autant s'en passer.
                    if d == 0 || d > 3 { 0.0 } else { 1.5 }
                } else {
                    let r = (d.max(1) as f32 / usual).ln();
                    2.2 * r * r
                }
            })
            .collect();
        for t in shortest..=frames {
            let row = i * (frames + 1) + t;
            for (d, price) in price
                .iter()
                .enumerate()
                .take(longest.min(t) + 1)
                .skip(shortest)
            {
                let before = best[t - d];
                if before.is_infinite() {
                    continue;
                }
                let total = before + costs[t] - costs[t - d] + price;
                if total < next[t] {
                    next[t] = total;
                    from[row] = d as u32;
                }
            }
        }
        best = next;
    }
    let total = best[frames];
    if total.is_infinite() {
        return Err("la voix est trop longue ou trop courte pour ce texte".into());
    }
    let mut t = frames;
    for (i, (s, _)) in list.iter_mut().enumerate().rev() {
        let d = from[i * (frames + 1) + t] as usize;
        s.duration = d as f32 * HOP;
        t -= d;
    }
    let kept = list
        .into_iter()
        .map(|(s, _)| s)
        .filter(|s| s.duration > 0.0)
        .collect();
    Ok(Aligned {
        speech: Speech::new(kept),
        confidence: (1.6 - total / frames as f32).clamp(0.0, 1.0),
    })
}
