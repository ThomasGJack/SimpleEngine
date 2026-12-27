//! Mesure de l'accord entre le son et les lèvres, dans l'échantillon et dans l'image : sur chaque p, b
//! et m, l'instant où la voix se tait contre celui où les lèvres se touchent.
//!
//! La recommandation UIT-R BT.1359 donne les bornes : on remarque un son en avance de 45 ms sur les
//! lèvres, ou en retard de 125 ms.

use super::{Phone, Speech};

/// Avance permise du son sur les lèvres (s).
pub const SOUND_AHEAD: f32 = 0.045;
/// Retard permis du son sur les lèvres (s).
pub const SOUND_LATE: f32 = 0.125;

/// Avance donnée aux lèvres affichées sur le son (s) : on supporte trois fois mieux un son en retard qu'un
/// son en avance, et une image reste à l'écran après son instant.
pub const LIPS_LEAD: f32 = 0.015;

/// Part du niveau des voyelles voisines sous laquelle la voix se tait.
const QUIET: f32 = 0.12;

/// Écart mesuré sur un son à lèvres jointes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offset {
    /// Son.
    pub phone: Phone,
    /// Milieu de l'occlusion entendue (s).
    pub heard: f32,
    /// Milieu de la fermeture vue (s).
    pub seen: f32,
}

impl Offset {
    /// Retard du son sur les lèvres (s) ; négatif : le son est en avance.
    #[must_use]
    pub fn sound_late(&self) -> f32 {
        self.heard - self.seen
    }

    /// Dans les bornes de l'UIT-R BT.1359.
    #[must_use]
    pub fn holds(&self) -> bool {
        (-SOUND_AHEAD..=SOUND_LATE).contains(&self.sound_late())
    }
}

/// Niveau du son au-dessus de 500 Hz, toutes les 5 ms : le bourdon d'un « b » ou d'un « m », grave,
/// n'y compte presque pas, une voyelle si.
fn bright(samples: &[f32], rate: u32) -> Vec<f32> {
    let hop = (rate as usize / 200).max(1);
    // Deux passages d'un filtre passe-haut du premier ordre.
    let keep = (-std::f32::consts::TAU * 500.0 / rate.max(1) as f32).exp();
    let mut out = Vec::with_capacity(samples.len() / hop + 1);
    let (mut low, mut low2, mut sum) = (0.0f32, 0.0f32, 0.0f32);
    for (i, x) in samples.iter().enumerate() {
        low = x + (low - x) * keep;
        let y = x - low;
        low2 = y + (low2 - y) * keep;
        sum += (y - low2).powi(2);
        if (i + 1) % hop == 0 {
            out.push((sum / hop as f32).sqrt());
            sum = 0.0;
        }
    }
    out
}

/// Décalage d'ensemble de la voix sur les lèvres (s) : celui où la voix faiblit le plus quand elles
/// se touchent. Il évite de prendre l'occlusion d'un son pour celle du voisin.
fn lag(levels: &[f32], step: f32, lips: impl Fn(f32) -> bool) -> f32 {
    /// Plus grand décalage cherché, en pas.
    const FAR: isize = 60;
    let shut: Vec<usize> = (0..levels.len())
        .filter(|k| lips(*k as f32 * step))
        .collect();
    let loud = levels.iter().fold(1e-9f32, |a, b| a.max(*b));
    let heard = |by: isize| -> f32 {
        (shut.iter())
            .map(|k| {
                let at = (*k as isize + by).max(0) as usize;
                // Le bourdon d'un « m » vaut un silence : sinon la pause d'à côté l'emporte.
                (levels.get(at).copied().unwrap_or(0.0) / loud - QUIET).clamp(0.0, 0.3)
            })
            .sum::<f32>()
            // Il y a des silences ailleurs aussi : à peu près égal, le plus petit décalage est le bon.
            + shut.len() as f32 * 0.08 * by.unsigned_abs() as f32 / FAR as f32
    };
    let best = (-FAR..=FAR)
        .map(|by| (heard(by), by.abs(), by))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    best.map_or(0.0, |(.., by)| by as f32 * step)
}

/// Écarts de chaque p, b, m de `speech`, entre la voix `samples` et la bouche vue par des images à
/// `fps`. `closed(t)` : lèvres jointes, 0 à 1, à l'instant `t`. Un son dont l'occlusion ne s'entend pas
/// (fin de phrase, deux sons collés) n'est pas compté.
#[must_use]
pub fn offsets(
    speech: &Speech,
    samples: &[f32],
    rate: u32,
    fps: f32,
    closed: impl Fn(f32) -> f32,
) -> Vec<Offset> {
    const STEP: f32 = 0.005;
    /// Un son voisin d'autant peut être pris pour lui (s).
    const REACH: f32 = 0.20;
    let levels = bright(samples, rate);
    let level = |k: usize| levels.get(k).copied().unwrap_or(0.0);
    let lips = |t: f32| closed((t * fps).floor() / fps) > 0.95;
    // Suite d'instants fermés la plus proche de `near` : son milieu, et sa durée. D'une suite plus
    // longue que `most`, seule la fin compte : un silence entre deux mots s'y est ajouté avant.
    let closure = |from: f32, to: f32, near: f32, most: f32, shut: &dyn Fn(f32) -> bool| {
        let (mut best, mut start): (Option<(f32, f32)>, Option<f32>) = (None, None);
        for k in 0..((to - from) / STEP) as usize {
            let t = from + k as f32 * STEP;
            match (shut(t), start) {
                (true, None) => start = Some(t),
                (false, Some(s)) => {
                    let long = (t - s).min(most);
                    let mid = t - long * 0.5;
                    if long >= 0.02 && best.is_none_or(|b| (mid - near).abs() < (b.0 - near).abs())
                    {
                        best = Some((mid, long));
                    }
                    start = None;
                }
                _ => {}
            }
        }
        best
    };
    let shift = lag(&levels, STEP, |t| closed(t) > 0.95);
    let sounds: Vec<_> = (speech.timed())
        .filter(|(said, ..)| matches!(said.phone, Phone::P | Phone::B | Phone::M))
        .collect();
    let mut out = Vec::new();
    for &(said, start, end) in &sounds {
        let near = (start + end) * 0.5;
        let (from, to) = (
            (start - REACH + shift.min(0.0)).max(0.0),
            end + REACH + shift.max(0.0),
        );
        let (a, b) = ((from / STEP) as usize, (to / STEP) as usize);
        let loud = (a..b).map(level).fold(0.0f32, f32::max);
        let quiet = |t: f32| level((t / STEP) as usize) < loud * QUIET;
        let Some((seen, long)) = closure(from, to, near, REACH, &lips) else {
            continue;
        };
        if let Some((heard, _)) = closure(from, to, near + shift, long, &quiet) {
            // Un « m » bourdonne toujours : un vrai silence est la pause d'avant.
            if said.phone == Phone::M && level((heard / STEP) as usize) < loud * 0.02 {
                continue;
            }
            // L'occlusion d'un voisin n'est pas la sienne.
            let theirs = |at: f32| {
                (sounds.iter())
                    .map(|(_, s, e)| (s + e) * 0.5)
                    .any(|other| (at - other).abs() < (at - near).abs() - STEP)
            };
            if theirs(heard - shift) || theirs(seen) {
                continue;
            }
            out.push(Offset {
                phone: said.phone,
                heard,
                seen,
            });
        }
    }
    out
}
